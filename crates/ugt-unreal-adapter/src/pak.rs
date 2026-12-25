//! Архив Unreal Engine (`.pak`). Читаются архивы версий 3–11 без шифрования.
//! Зашифрованные UGT не открывает: ключ от них есть только у разработчика.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use flate2::read::{GzDecoder, ZlibDecoder};
use sha1::{Digest, Sha1};
use ugt_core::{GameFiles, InspectError};

use crate::bytes::{Reader, put_count, put_string};

/// Пути внутри архива считаются от папки игры, а движок запущен тремя
/// папками глубже.
const MOUNT: &str = "../../../";
const MAGIC: [u8; 4] = [0xE1, 0x12, 0x6F, 0x5A];
/// Длина записи о файле без сжатия.
const RECORD: u64 = 53;
/// Файлы с текстом и шрифтами больше не бывают.
const LARGEST: usize = 512 << 20;

#[derive(Debug)]
pub enum PakError {
    Read(InspectError),
    Encrypted,
    /// Повреждён или устроен незнакомо.
    Unknown,
}

impl From<InspectError> for PakError {
    fn from(error: InspectError) -> Self {
        Self::Read(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    start: u64,
    size: usize,
    full_size: usize,
    /// Номер способа сжатия, ноль без сжатия.
    method: usize,
    /// Сжатые куски: откуда и сколько байт.
    blocks: Vec<(u64, usize)>,
    /// Сколько байт в каждом куске после распаковки, кроме последнего.
    block_size: usize,
    is_encrypted: bool,
}

pub struct Pak {
    pub path: String,
    /// Полный путь от папки игры и место файла.
    pub entries: HashMap<String, Entry>,
    methods: Vec<String>,
    footer: Footer,
}

/// Конец архива: у нового он такой же, меняется только место списка файлов.
struct Footer {
    bytes: Vec<u8>,
    magic: usize,
    version: u32,
}

impl Footer {
    /// В версии 4.22 способ сжатия занимал один байт вместо четырёх.
    const fn has_short_method(&self) -> bool {
        self.version == 8 && self.bytes.len() == self.magic + 44 + 4 * 32
    }
}

impl Pak {
    pub fn open(files: &dyn GameFiles, path: &str) -> Result<Self, PakError> {
        const TAIL: u64 = 300;
        let size = files.size(path)?;
        let tail_start = size.saturating_sub(TAIL);
        let tail = files.read_part(path, tail_start, 300)?;
        let (footer, index) = footer(&tail).ok_or(PakError::Unknown)?;
        if footer.version >= 4 && footer.bytes[footer.magic - 1] != 0 {
            return Err(PakError::Encrypted);
        }
        let (start, length) = index;
        if start
            .checked_add(length as u64)
            .is_none_or(|end| end > size)
        {
            return Err(PakError::Unknown);
        }
        let index = files.read_part(path, start, length)?;
        let entries = if footer.version >= 10 {
            let directory = directory_place(&index).ok_or(PakError::Unknown)?;
            let directory = files.read_part(path, directory.0, directory.1)?;
            encoded_entries(&index, &directory)
        } else {
            plain_entries(&index, &footer)
        };
        Ok(Self {
            path: path.to_owned(),
            entries: entries.ok_or(PakError::Unknown)?,
            methods: methods(&footer),
            footer,
        })
    }

    pub fn read(&self, files: &dyn GameFiles, name: &str) -> Result<Vec<u8>, PakError> {
        let entry = self.entries.get(name).ok_or(PakError::Unknown)?;
        if entry.is_encrypted {
            return Err(PakError::Encrypted);
        }
        if entry.full_size > LARGEST {
            return Err(PakError::Unknown);
        }
        if entry.method == 0 {
            let data = files.read_part(&self.path, entry.start + RECORD, entry.full_size)?;
            return (data.len() == entry.full_size)
                .then_some(data)
                .ok_or(PakError::Unknown);
        }
        let method = self
            .methods
            .get(entry.method - 1)
            .ok_or(PakError::Unknown)?;
        // Куски лежат подряд, поэтому читаются за один раз.
        let first = entry.blocks.first().ok_or(PakError::Unknown)?.0;
        let packed = files.read_part(&self.path, first, entry.size)?;
        let mut data = vec![0; entry.full_size];
        let block_size = match entry.blocks.len() {
            1 => entry.full_size,
            _ => entry.block_size,
        };
        // Размер меньше такого означал бы, что архив повреждён.
        if block_size.saturating_mul(entry.blocks.len()) < entry.full_size.max(1) {
            return Err(PakError::Unknown);
        }
        for ((start, length), target) in entry.blocks.iter().zip(data.chunks_mut(block_size)) {
            let start = start
                .checked_sub(first)
                .and_then(|at| usize::try_from(at).ok());
            let block = start
                .and_then(|start| packed.get(start..start.checked_add(*length)?))
                .ok_or(PakError::Unknown)?;
            unpack(method, block, target).ok_or(PakError::Unknown)?;
        }
        Ok(data)
    }

    /// Новый архив той же версии, что и этот, с другими файлами.
    pub fn create(&self, files: &BTreeMap<String, Vec<u8>>) -> Option<Vec<u8>> {
        let mut result = Vec::new();
        let mut places = Vec::new();
        for (name, data) in files {
            let start = result.len() as u64;
            let sum: [u8; 20] = Sha1::digest(data).into();
            self.put_record(&mut result, 0, data.len(), sum);
            result.extend(data);
            places.push((name.as_str(), start, data.len(), sum));
        }
        let index_start = result.len() as u64;
        let index = if self.footer.version >= 10 {
            encoded_index(&places, index_start)?
        } else {
            let mut index = Vec::new();
            put_string(&mut index, MOUNT)?;
            put_count(&mut index, places.len())?;
            for (name, start, size, sum) in &places {
                put_string(&mut index, name)?;
                self.put_record(&mut index, *start, *size, *sum);
            }
            (index, Vec::new())
        };
        let (index, rest) = index;
        let mut footer = self.footer.bytes.clone();
        footer[..self.footer.magic].fill(0);
        let place = footer.get_mut(self.footer.magic + 8..self.footer.magic + 44)?;
        place[..8].copy_from_slice(&index_start.to_le_bytes());
        place[8..16].copy_from_slice(&(index.len() as u64).to_le_bytes());
        place[16..].copy_from_slice(&Sha1::digest(&index));
        result.extend(index);
        result.extend(rest);
        result.extend(footer);
        Some(result)
    }

    fn put_record(&self, to: &mut Vec<u8>, start: u64, size: usize, sum: [u8; 20]) {
        for number in [start, size as u64, size as u64] {
            to.extend(number.to_le_bytes());
        }
        let method: &[u8] = if self.footer.has_short_method() {
            &[0]
        } else {
            &[0; 4]
        };
        to.extend(method);
        to.extend(sum);
        // Не зашифрован, размер куска нулевой.
        to.extend([0; 5]);
    }
}

fn footer(tail: &[u8]) -> Option<(Footer, (u64, usize))> {
    let magic = tail.windows(4).rposition(|part| part == MAGIC)?;
    let mut reader = Reader::new(tail);
    reader.at = magic + 4;
    let version = reader.u32()?;
    let index = (reader.u64()?, reader.size()?);
    let before = match version {
        3 => 0,
        4..=6 => 1,
        7..=9 | 11 => 17,
        _ => return None,
    };
    let start = magic.checked_sub(before)?;
    let bytes = tail[start..].to_vec();
    let is_complete = bytes.len() >= before + 44;
    // Замороженный список версии 9: его устройство зависит от сборки движка.
    let is_frozen = version == 9 && bytes.get(before + 44) != Some(&0);
    (is_complete && !is_frozen).then_some((
        Footer {
            bytes,
            magic: before,
            version,
        },
        index,
    ))
}

fn methods(footer: &Footer) -> Vec<String> {
    if footer.version < 8 {
        return vec!["Zlib".to_owned(), "Gzip".to_owned()];
    }
    let start = footer.magic + 44 + usize::from(footer.version == 9);
    footer
        .bytes
        .get(start..)
        .unwrap_or_default()
        .chunks(32)
        .map(|name| {
            let end = name
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(name.len());
            String::from_utf8_lossy(&name[..end]).into_owned()
        })
        .collect()
}

/// Путь от папки игры.
fn full_name(mount: &str, name: &str) -> String {
    let path = format!("{mount}{name}");
    path.trim_start_matches("../")
        .trim_start_matches('/')
        .to_owned()
}

fn plain_entries(index: &[u8], footer: &Footer) -> Option<HashMap<String, Entry>> {
    let mut reader = Reader::new(index);
    let mount = reader.string()?;
    let count = reader.count()?;
    let mut entries = HashMap::new();
    for _ in 0..count {
        let name = reader.string()?;
        let start = reader.u64()?;
        let (size, full_size) = (reader.size()?, reader.size()?);
        let method = if footer.has_short_method() {
            usize::from(reader.byte()?)
        } else {
            reader.u32()? as usize
        };
        reader.take(20)?;
        let mut blocks = Vec::new();
        if method != 0 {
            for _ in 0..reader.count()? {
                let (from, to) = (reader.u64()?, reader.u64()?);
                // С версии 5 места кусков считаются от начала самого файла.
                let base = if footer.version >= 5 { start } else { 0 };
                blocks.push((
                    base.checked_add(from)?,
                    usize::try_from(to.checked_sub(from)?).ok()?,
                ));
            }
        }
        let is_encrypted = reader.byte()? & 1 != 0;
        let block_size = reader.u32()? as usize;
        entries.insert(
            full_name(&mount, &name),
            Entry {
                start,
                size,
                full_size,
                method,
                blocks,
                block_size,
                is_encrypted,
            },
        );
    }
    Some(entries)
}

pub fn unpack(method: &str, block: &[u8], target: &mut [u8]) -> Option<()> {
    match method.to_ascii_lowercase().as_str() {
        "zlib" => ZlibDecoder::new(block).read_exact(target).ok(),
        "gzip" => GzDecoder::new(block).read_exact(target).ok(),
        "lz4" => {
            let size = lz4_flex::block::decompress_into(block, target).ok()?;
            (size == target.len()).then_some(())
        }
        "oodle" if block.len() == target.len() => {
            target.copy_from_slice(block);
            Some(())
        }
        "oodle" => {
            let size = oozextract::Extractor::new()
                .read_from_slice(block, target)
                .ok()?;
            (size == target.len()).then_some(())
        }
        _ => None,
    }
}

/// Где лежит список папок в архивах новых версий.
fn directory_place(index: &[u8]) -> Option<(u64, usize)> {
    let mut reader = Reader::new(index);
    reader.string()?;
    reader.take(12)?;
    if reader.u32()? != 0 {
        reader.take(36)?;
    }
    if reader.u32()? == 0 {
        return None;
    }
    Some((reader.u64()?, reader.size()?))
}

fn encoded_entries(index: &[u8], directory: &[u8]) -> Option<HashMap<String, Entry>> {
    let mut reader = Reader::new(index);
    let mount = reader.string()?;
    reader.take(12)?;
    for _ in 0..2 {
        if reader.u32()? != 0 {
            reader.take(36)?;
        }
    }
    let length = reader.count()?;
    let encoded = reader.take(length)?;

    let mut reader = Reader::new(directory);
    let mut entries = HashMap::new();
    for _ in 0..reader.count()? {
        let folder = reader.string()?;
        for _ in 0..reader.count()? {
            let name = reader.string()?;
            // Отрицательное место бывает у удалённых файлов и у записанных отдельно.
            let Ok(place) = usize::try_from(reader.i32()?) else {
                continue;
            };
            let folder = folder.trim_start_matches('/');
            let name = full_name(&mount, &format!("{folder}{name}"));
            entries.insert(name, decode(encoded, place)?);
        }
    }
    Some(entries)
}

/// Запись о файле, сжатая до нескольких чисел.
fn decode(encoded: &[u8], place: usize) -> Option<Entry> {
    let mut reader = Reader::new(encoded);
    reader.at = place;
    let flags = reader.u32()?;
    let block_size = if flags & 0x3F == 0x3F {
        reader.u32()?
    } else {
        (flags & 0x3F) << 11
    };
    let mut number = |bit: u32| {
        if flags >> bit & 1 != 0 {
            reader.u32().map(u64::from)
        } else {
            reader.u64()
        }
    };
    let start = number(31)?;
    let full_size = usize::try_from(number(30)?).ok()?;
    let method = (flags >> 23 & 0x3F) as usize;
    let size = if method == 0 {
        full_size
    } else {
        usize::try_from(number(29)?).ok()?
    };
    let is_encrypted = flags >> 22 & 1 != 0;
    let count = (flags >> 6 & 0xFFFF) as usize;
    let mut blocks = Vec::with_capacity(count);
    let mut at = start.checked_add(RECORD + 4 + 16 * count as u64)?;
    if count == 1 && !is_encrypted {
        blocks.push((at, size));
    } else {
        for _ in 0..count {
            let length = reader.u32()?;
            blocks.push((at, length as usize));
            let step = if is_encrypted {
                length.checked_next_multiple_of(16)?
            } else {
                length
            };
            at = at.checked_add(step.into())?;
        }
    }
    Some(Entry {
        start,
        size,
        full_size,
        method,
        blocks,
        block_size: block_size as usize,
        is_encrypted,
    })
}

type Place<'a> = (&'a str, u64, usize, [u8; 20]);

/// Список файлов новых версий: сам список и две части после него, по хешам
/// путей и по папкам.
fn encoded_index(places: &[Place<'_>], index_start: u64) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut encoded = Vec::new();
    let mut hashes = Vec::new();
    let mut folders: BTreeMap<String, Vec<(&str, i32)>> = BTreeMap::new();
    folders.insert("/".to_owned(), Vec::new());
    put_count(&mut hashes, places.len())?;
    for (name, start, size, _) in places {
        let place = i32::try_from(encoded.len()).ok()?;
        // Без сжатия, место и размер записаны четырьмя байтами.
        encoded.extend((0b111_u32 << 29).to_le_bytes());
        encoded.extend(u32::try_from(*start).ok()?.to_le_bytes());
        encoded.extend(u32::try_from(*size).ok()?.to_le_bytes());

        hashes.extend(path_hash(name).to_le_bytes());
        hashes.extend(place.to_le_bytes());

        let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
        let mut parent = String::new();
        for part in folder.split('/').filter(|part| !part.is_empty()) {
            parent.push_str(part);
            parent.push('/');
            folders.entry(parent.clone()).or_default();
        }
        let folder = if parent.is_empty() {
            "/".to_owned()
        } else {
            parent
        };
        folders.entry(folder).or_default().push((file, place));
    }
    // Сокращённый список папок не нужен.
    hashes.extend([0; 4]);

    let mut directory = Vec::new();
    put_count(&mut directory, folders.len())?;
    for (folder, files) in &folders {
        put_string(&mut directory, folder)?;
        put_count(&mut directory, files.len())?;
        for (file, place) in files {
            put_string(&mut directory, file)?;
            directory.extend(place.to_le_bytes());
        }
    }

    let mut index = Vec::new();
    put_string(&mut index, MOUNT)?;
    put_count(&mut index, places.len())?;
    index.extend(SEED.to_le_bytes());
    let after = index.len() + 40 * 2 + 4 + encoded.len() + 4;
    let mut start = index_start + after as u64;
    for part in [&hashes, &directory] {
        index.extend(1_u32.to_le_bytes());
        index.extend(start.to_le_bytes());
        index.extend((part.len() as u64).to_le_bytes());
        index.extend(Sha1::digest(part));
        start += part.len() as u64;
    }
    put_count(&mut index, encoded.len())?;
    index.extend(encoded);
    index.extend([0; 4]);
    hashes.extend(directory);
    Some((index, hashes))
}

const SEED: u64 = 0;

fn path_hash(name: &str) -> u64 {
    name.to_lowercase()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .fold(
            0xCBF2_9CE4_8422_2325_u64.wrapping_add(SEED),
            |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3),
        )
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Файлы в памяти.
    pub struct Memory(pub HashMap<String, Vec<u8>>);

    impl GameFiles for Memory {
        fn read(&self, path: &str) -> Result<Vec<u8>, InspectError> {
            Ok(self.0[path].clone())
        }

        fn list(&self, folder: &str) -> Result<Vec<String>, InspectError> {
            let mut names: Vec<_> = self
                .0
                .keys()
                .filter(|name| name.starts_with(&format!("{folder}/")))
                .cloned()
                .collect();
            names.sort_unstable();
            Ok(names)
        }
    }

    /// Пустой архив нужной версии: по его образцу собираются остальные.
    pub fn template(version: u32) -> Pak {
        let (before, after) = match version {
            3 => (0, 0),
            4..=6 => (1, 0),
            7 => (17, 0),
            9 => (17, 1 + 5 * 32),
            _ => (17, 5 * 32),
        };
        let mut bytes = vec![0; before + 44 + after];
        bytes[before..before + 4].copy_from_slice(&MAGIC);
        bytes[before + 4..before + 8].copy_from_slice(&version.to_le_bytes());
        Pak {
            path: String::new(),
            entries: HashMap::new(),
            methods: Vec::new(),
            footer: Footer {
                bytes,
                magic: before,
                version,
            },
        }
    }

    pub fn pack(version: u32, files: &[(&str, &[u8])]) -> Vec<u8> {
        let files = files
            .iter()
            .map(|(name, data)| ((*name).to_owned(), data.to_vec()))
            .collect();
        template(version).create(&files).expect("архив собирается")
    }

    fn open(bytes: Vec<u8>) -> (Memory, Result<Pak, PakError>) {
        let files = Memory(HashMap::from([("a.pak".to_owned(), bytes)]));
        let pak = Pak::open(&files, "a.pak");
        (files, pak)
    }

    #[test]
    fn archives_of_every_version_are_written_and_read() {
        for version in [3, 4, 5, 7, 8, 9, 11] {
            let bytes = pack(
                version,
                &[
                    ("Game/Content/A.uasset", b"first"),
                    ("Game/b.ini", b"second!"),
                ],
            );
            let (files, pak) = open(bytes);
            let pak = pak.expect("архив читается");
            assert_eq!(pak.entries.len(), 2, "{version}");
            let read = |name| pak.read(&files, name).expect("файл читается");
            assert_eq!(read("Game/Content/A.uasset"), b"first");
            assert_eq!(read("Game/b.ini"), b"second!");
        }
    }

    #[test]
    fn encrypted_and_damaged_archives_are_refused() {
        let mut bytes = pack(11, &[("a", b"text")]);
        let magic = bytes
            .windows(4)
            .rposition(|part| part == MAGIC)
            .expect("пометка есть");
        let whole = bytes.clone();
        bytes[magic - 1] = 1;
        assert!(matches!(open(bytes).1, Err(PakError::Encrypted)));
        for damaged in [&whole[..whole.len() - 210], &whole[60..], b"text"] {
            assert!(matches!(open(damaged.to_vec()).1, Err(PakError::Unknown)));
        }
    }

    #[test]
    fn every_supported_compression_is_unpacked() {
        use flate2::write::ZlibEncoder;
        use std::io::Write;
        let text = b"the same words, the same words, the same words".to_vec();
        let mut zlib = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        zlib.write_all(&text).expect("сжимается");
        let zlib = zlib.finish().expect("сжимается");
        let lz4 = lz4_flex::block::compress(&text);
        for (method, block) in [("Zlib", &zlib), ("LZ4", &lz4), ("Oodle", &text)] {
            let mut target = vec![0; text.len()];
            assert!(unpack(method, block, &mut target).is_some(), "{method}");
            assert_eq!(target, text);
        }
        assert!(unpack("Oodle", b"\xFF\xFF\xFF", &mut [0; 9]).is_none());
        assert!(unpack("Zstd", b"", &mut [0; 9]).is_none());
    }
}
