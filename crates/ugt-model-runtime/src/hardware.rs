//! Что за компьютер у пользователя: от этого зависит, какой моделью переводить и
//! нужно ли ускорение.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::HSTRING;

use crate::llama::CREATE_NO_WINDOW;

const NVIDIA: u32 = 0x10de;
/// Ускорение собрано для CUDA 13: ей нужен драйвер не старше этого и видеокарта
/// GTX 16, RTX 20 или новее.
const CUDA_DRIVER: u32 = 580;
const CUDA_GENERATION: (u32, u32) = (7, 5);

const GIGABYTE: u64 = 1 << 30;
/// С меньшей памятью видеокарта почти не помогает умной модели. Карта на 4 ГБ
/// показывает чуть меньше четырёх.
const SMART_CARD: u64 = 7 * GIGABYTE / 2;
/// То же для обычной памяти: на компьютере с 8 ГБ видно чуть меньше восьми.
const SMART_MEMORY: u64 = 7 * GIGABYTE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub is_nvidia: bool,
    /// Собственная память видеокарты. У встроенных её почти нет.
    pub memory: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hardware {
    /// Самая подходящая видеокарта.
    pub card: Option<Card>,
    /// Обычная память компьютера.
    pub memory: u64,
    pub cuda: Cuda,
}

/// Заработает ли на этом компьютере ускорение для NVIDIA.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cuda {
    Works,
    /// Видеокарта подходит, а драйвер старый.
    OldDriver,
    #[default]
    No,
}

impl Hardware {
    /// Занимает доли секунды.
    #[must_use]
    pub fn detect() -> Self {
        let card = cards().into_iter().max_by_key(|card| card.memory);
        let cuda = match &card {
            Some(card) if card.is_nvidia => ask_nvidia(),
            _ => Cuda::No,
        };
        Self {
            card,
            memory: memory(),
            cuda,
        }
    }

    /// Умная модель будет переводить с приемлемой скоростью.
    #[must_use]
    pub fn suits_smart(&self) -> bool {
        self.memory >= SMART_MEMORY
            && self
                .card
                .as_ref()
                .is_some_and(|card| card.memory >= SMART_CARD)
    }

    #[must_use]
    pub fn suits_booster(&self) -> bool {
        self.cuda == Cuda::Works && self.suits_smart()
    }
}

/// Видеокарты, которые сейчас есть в компьютере.
#[allow(unsafe_code)]
fn cards() -> Vec<Card> {
    // SAFETY: обычные вызовы Windows без указателей с нашей стороны, а полученные
    // объекты освобождаются сами.
    unsafe {
        let factory: IDXGIFactory1 = match CreateDXGIFactory1() {
            Ok(factory) => factory,
            Err(error) => {
                tracing::warn!(%error, "видеокарты не определены");
                return Vec::new();
            }
        };
        (0..)
            .map_while(|index| factory.EnumAdapters1(index).ok())
            .filter_map(|adapter| adapter.GetDesc1().ok())
            .filter(|about| about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned() == 0)
            .map(|about| {
                let end = about.Description.iter().position(|letter| *letter == 0);
                let name = &about.Description[..end.unwrap_or(about.Description.len())];
                Card {
                    name: String::from_utf16_lossy(name).trim().to_owned(),
                    is_nvidia: about.VendorId == NVIDIA,
                    memory: about.DedicatedVideoMemory as u64,
                }
            })
            .collect()
    }
}

#[allow(unsafe_code)]
fn memory() -> u64 {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: структура своя, и её размер указан.
    match unsafe { GlobalMemoryStatusEx(&raw mut status) } {
        Ok(()) => status.ullTotalPhys,
        Err(error) => {
            tracing::warn!(%error, "память компьютера не определена");
            0
        }
    }
}

/// Сколько места на диске, где лежит папка. Самой папки может ещё не быть.
#[must_use]
#[allow(unsafe_code)]
pub fn free_space(folder: &Path) -> Option<u64> {
    let existing = folder.ancestors().find(|path| path.is_dir())?;
    let mut free = 0;
    // SAFETY: строка живёт до конца вызова, а число своё.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(existing.as_os_str()),
            Some(&raw mut free),
            None,
            None,
        )
    }
    .ok()?;
    Some(free)
}

/// Драйвер NVIDIA ставит вместе с собой программу, которая всё о нём знает.
fn ask_nvidia() -> Cuda {
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let output = Command::new(windows.join(r"System32\nvidia-smi.exe"))
        .args([
            "--query-gpu=driver_version,compute_cap",
            "--format=csv,noheader",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match output {
        Ok(output) => read_nvidia(&String::from_utf8_lossy(&output.stdout)),
        Err(error) => {
            tracing::warn!(%error, "сведения о драйвере NVIDIA не получены");
            Cuda::No
        }
    }
}

/// Строки вида `621.24, 8.6`, по одной на видеокарту.
fn read_nvidia(text: &str) -> Cuda {
    let mut result = Cuda::No;
    for line in text.lines() {
        let Some((driver, generation)) = line.split_once(',') else {
            continue;
        };
        if numbers(generation).is_none_or(|generation| generation < CUDA_GENERATION) {
            continue;
        }
        if numbers(driver).is_some_and(|(driver, _)| driver >= CUDA_DRIVER) {
            return Cuda::Works;
        }
        result = Cuda::OldDriver;
    }
    result
}

fn numbers(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.trim().split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn computer(gigabytes: u64, card: u64, cuda: Cuda) -> Hardware {
        Hardware {
            card: Some(Card {
                name: "Карта".to_owned(),
                is_nvidia: cuda != Cuda::No,
                memory: card * GIGABYTE,
            }),
            memory: gigabytes * GIGABYTE,
            cuda,
        }
    }

    #[test]
    fn models_are_chosen_by_the_computer() {
        for (hardware, smart, booster) in [
            (computer(16, 8, Cuda::Works), true, true),
            (computer(16, 8, Cuda::OldDriver), true, false),
            // AMD, Intel Arc и старые NVIDIA.
            (computer(16, 8, Cuda::No), true, false),
            (computer(16, 2, Cuda::Works), false, false),
            // Встроенная видеокарта.
            (computer(32, 0, Cuda::No), false, false),
            (computer(4, 8, Cuda::Works), false, false),
            (Hardware::default(), false, false),
        ] {
            assert_eq!(hardware.suits_smart(), smart, "{hardware:?}");
            assert_eq!(hardware.suits_booster(), booster, "{hardware:?}");
        }
    }

    #[test]
    fn driver_and_generation_decide_about_the_booster() {
        for (text, expected) in [
            ("621.24, 8.6\n", Cuda::Works),
            ("580.88, 7.5\r\n", Cuda::Works),
            ("560.94, 8.6\n", Cuda::OldDriver),
            // GTX 1080: CUDA 13 её уже не поддерживает.
            ("581.10, 6.1\n", Cuda::No),
            ("581.10, 6.1\n581.10, 8.9\n", Cuda::Works),
            ("NVIDIA-SMI has failed\n", Cuda::No),
            ("391.35, [N/A]\n", Cuda::No),
            ("", Cuda::No),
        ] {
            assert_eq!(read_nvidia(text), expected, "{text}");
        }
    }

    #[test]
    fn this_computer_is_described() {
        let hardware = Hardware::detect();
        assert!(hardware.memory > GIGABYTE, "{hardware:?}");
        let folder = std::env::temp_dir().join("такой папки нет");
        assert!(free_space(&folder).is_some());
    }
}
