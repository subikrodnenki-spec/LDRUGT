//! Готовые библиотеки, по которым видно, что это за игра.

use memchr::memmem;

type Libraries = [(&'static str, &'static str)];

/// Нужны только для игры по сети. Игра с собственным сетевым кодом так не
/// распознаётся, поэтому пустой результат не доказывает, что игра одиночная.
pub const NETWORK: [(&str, &str); 14] = [
    ("Photon3Unity3D", "Photon"),
    ("PhotonRealtime", "Photon"),
    ("PhotonUnityNetworking", "Photon"),
    ("Fusion.Runtime", "Photon Fusion"),
    ("Quantum.Engine", "Photon Quantum"),
    ("Mirror", "Mirror"),
    ("Unity.Netcode.Runtime", "Unity Netcode"),
    ("Unity.NetCode", "Unity Netcode"),
    ("FishNet.Runtime", "FishNet"),
    ("PurrNet.Runtime", "PurrNet"),
    ("LiteNetLib", "LiteNetLib"),
    ("RiptideNetworking", "Riptide"),
    ("DarkRift", "DarkRift"),
    (DEFAULT, DEFAULT_NAME),
];

/// Unity 2018 и 2019 добавляет её в каждую новую игру, даже одиночную. Важно
/// только, пользуется ли ею сама игра.
pub const DEFAULT: &str = "com.unity.multiplayer-hlapi.Runtime";
pub const DEFAULT_NAME: &str = "Unity HLAPI";

/// Встроенная защита от взлома чисел и сохранений.
pub const PROTECTION: [(&str, &str); 2] = [
    ("ACTk.Runtime", "Anti-Cheat Toolkit"),
    ("CodeStage.AntiCheat.Runtime", "Anti-Cheat Toolkit"),
];

/// Mono: библиотеки лежат отдельными файлами.
pub fn in_files(libraries: &Libraries, files: &[String]) -> Vec<String> {
    found(libraries, |library| {
        files.iter().any(|file| {
            file.strip_suffix(".dll")
                .is_some_and(|name| name.eq_ignore_ascii_case(library))
        })
    })
}

/// IL2CPP: имена библиотек остались в метаданных, каждое заканчивается нулём.
pub fn in_metadata(libraries: &Libraries, metadata: &[u8]) -> Vec<String> {
    found(libraries, |library| {
        let name = format!("{library}.dll\0");
        memmem::find_iter(metadata, name.as_bytes()).any(|start| {
            start == 0 || !matches!(metadata[start - 1], b'.' | b'_' | b'-' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z')
        })
    })
}

/// Обращается ли библиотека к `library`: имена всех нужных ей библиотек записаны
/// в ней открытым текстом.
pub fn refers_to(bytes: &[u8], library: &str) -> bool {
    memmem::find(bytes, format!("\0{library}\0").as_bytes()).is_some()
}

fn found(libraries: &Libraries, is_present: impl Fn(&str) -> bool) -> Vec<String> {
    let mut names: Vec<_> = libraries
        .iter()
        .filter(|(library, _)| is_present(library))
        .map(|(_, name)| (*name).to_owned())
        .collect();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_are_named_once() {
        let files = [
            "photonrealtime.dll",
            "Photon3Unity3D.dll",
            "Newtonsoft.Json.dll",
        ]
        .map(str::to_owned);
        assert_eq!(in_files(&NETWORK, &files), ["Photon"]);
        assert!(in_files(&NETWORK, &["MirrorEffect.dll".to_owned()]).is_empty());
    }

    #[test]
    fn reference_requires_whole_library_name() {
        let code = b"\0mscorlib\0com.unity.multiplayer-hlapi.Runtime\0";
        assert!(refers_to(code, DEFAULT));
        assert!(!refers_to(
            b"\0com.unity.multiplayer-hlapi.Runtime.dll\0",
            DEFAULT
        ));
    }

    #[test]
    fn metadata_requires_whole_library_name() {
        assert_eq!(
            in_metadata(&NETWORK, b"mscorlib.dll\0Mirror.dll\0"),
            ["Mirror"]
        );
        assert!(in_metadata(&NETWORK, b"WaterMirror.dll\0Mirror.dll.config\0").is_empty());
    }

    #[test]
    fn protection_inside_the_game_is_noticed() {
        assert_eq!(
            in_metadata(&PROTECTION, b"ACTk.Runtime.dll\0"),
            ["Anti-Cheat Toolkit"]
        );
        assert!(in_metadata(&PROTECTION, b"UnityEngine.UI.dll\0").is_empty());
    }
}
