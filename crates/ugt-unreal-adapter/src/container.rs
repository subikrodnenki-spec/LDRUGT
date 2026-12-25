//! Хранилище ресурсов новых версий Unreal Engine: список в `.utoc`, содержимое
//! в `.ucas`. UGT его только читает, перевод подключается отдельным архивом.

use ugt_core::GameFiles;

use crate::bytes::Reader;
use crate::loose::{self, Loose};
use crate::pak::{PakError, unpack};

const MAGIC: &[u8] = b"-==--==--==--==-";
/// Флаги хранилища.
const ENCRYPTED: u8 = 2;
const SIGNED: u8 = 4;
/// Конец списка папок и файлов.
const NONE: u32 = u32::MAX;
/// Описания с текстом больше не бывают: это уже карты и картинки.
const LARGEST: usize = 64 << 20;

pub struct Container {
    pub path: String,
    pub assets: Vec<Asset>,
    blocks: Vec<Block>,
    block_size: usize,
    /// Большое хранилище разрезано на несколько файлов.
    part_size: u64,
    methods: Vec<String>,
}

pub struct Asset {
    /// Путь от папки игры.
    pub name: String,
    /// Место в распакованном содержимом.
    pub start: usize,
    pub size: usize,
}

struct Block {
    start: u64,
    size: usize,
    full_size: usize,
    method: usize,
}

/// Число из нескольких байт, младшие впереди.
fn small(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .rev()
        .fold(0, |number, byte| number << 8 | u64::from(*byte))
}

fn small_size(bytes: &[u8]) -> Option<usize> {
    usize::try_from(small(bytes)).ok()
}

impl Container {
    /// `path`: файл `.utoc`.
    pub fn open(files: &dyn GameFiles, path: &str) -> Result<Self, PakError> {
        let bytes = files.read(path)?;
        if bytes.get(80).is_some_and(|flags| flags & ENCRYPTED != 0) {
            return Err(PakError::Encrypted);
        }
        parse(&bytes, path).ok_or(PakError::Unknown)
    }

    pub fn lines(&self, files: &dyn GameFiles, asset: &Asset) -> Result<Vec<Loose>, PakError> {
        Ok(loose::lines(&asset.name, &self.read(files, asset)?))
    }

    pub fn read(&self, files: &dyn GameFiles, asset: &Asset) -> Result<Vec<u8>, PakError> {
        if asset.size > LARGEST {
            return Ok(Vec::new());
        }
        let mut result = Vec::with_capacity(asset.size);
        let mut skip = asset.start % self.block_size;
        for block in self.blocks.iter().skip(asset.start / self.block_size) {
            if result.len() >= asset.size {
                break;
            }
            let part = block
                .start
                .checked_div(self.part_size)
                .ok_or(PakError::Unknown)?;
            let base = self.path.trim_end_matches(".utoc");
            let file = if part == 0 {
                format!("{base}.ucas")
            } else {
                format!("{base}_s{part}.ucas")
            };
            let packed = files.read_part(&file, block.start % self.part_size, block.size)?;
            if packed.len() != block.size {
                return Err(PakError::Unknown);
            }
            let data = if block.method == 0 {
                packed
            } else {
                let method = self.methods.get(block.method - 1);
                let mut data = vec![0; block.full_size];
                method
                    .and_then(|method| unpack(method, &packed, &mut data))
                    .ok_or(PakError::Unknown)?;
                data
            };
            result.extend(data.get(skip..).ok_or(PakError::Unknown)?);
            skip = 0;
        }
        if result.len() < asset.size {
            return Err(PakError::Unknown);
        }
        result.truncate(asset.size);
        Ok(result)
    }
}

fn parse(bytes: &[u8], path: &str) -> Option<Container> {
    let mut reader = Reader::new(bytes);
    if reader.take(16)? != MAGIC {
        return None;
    }
    let version = reader.byte()?;
    reader.take(3)?;
    let header = reader.count()?;
    let count = reader.count()?;
    let block_count = reader.count()?;
    if reader.count()? != 12 {
        return None;
    }
    let (method_count, method_length) = (reader.count()?, reader.count()?);
    let block_size = reader.count().filter(|size| *size > 0)?;
    let index_size = reader.count()?;
    let parts = reader.u32()?;
    reader.take(24)?;
    let flags = reader.byte()?;
    reader.take(3)?;
    let seeds = reader.count()?;
    let part_size = reader.u64()?;
    let unhashed = reader.count()?;

    reader.at = header;
    reader.take(count.checked_mul(12)?)?;
    let places = reader.take(count.checked_mul(10)?)?;
    // С четвёртой версии рядом лежат числа для быстрого поиска.
    if version >= 4 {
        reader.take(seeds.checked_mul(4)?)?;
    }
    if version >= 5 {
        reader.take(unhashed.checked_mul(4)?)?;
    }
    let mut blocks = Vec::new();
    for block in reader.take(block_count.checked_mul(12)?)?.chunks(12) {
        blocks.push(Block {
            start: small(&block[..5]),
            size: small_size(&block[5..8])?,
            full_size: small_size(&block[8..11])?,
            method: usize::from(block[11]),
        });
    }
    let mut methods = Vec::new();
    for _ in 0..method_count {
        let name = reader.take(method_length)?;
        let name = name.split(|byte| *byte == 0).next()?;
        methods.push(String::from_utf8_lossy(name).into_owned());
    }
    if flags & SIGNED != 0 {
        let size = reader.count()?;
        reader.take(size.checked_mul(2)?)?;
        reader.take(block_count.checked_mul(20)?)?;
    }
    let mut assets = Vec::new();
    for (name, index) in names(reader.take(index_size)?)? {
        if !name.ends_with(".uasset") && !name.ends_with(".umap") {
            continue;
        }
        let place = places.get(index.checked_mul(10)?..)?.get(..10)?;
        // Эти числа записаны старшими байтами вперёд.
        let number = |bytes: &[u8]| {
            let bytes: Vec<_> = bytes.iter().rev().copied().collect();
            small_size(&bytes)
        };
        assets.push(Asset {
            name,
            start: number(&place[..5])?,
            size: number(&place[5..])?,
        });
    }
    assets.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Some(Container {
        path: path.to_owned(),
        assets,
        blocks,
        block_size,
        // До третьей версии хранилище не разрезалось.
        part_size: if version < 3 || parts <= 1 {
            u64::MAX
        } else {
            part_size
        },
        methods,
    })
}

/// Пути файлов и их номера. В хранилище без путей список пустой.
fn names(bytes: &[u8]) -> Option<Vec<(String, usize)>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let mut reader = Reader::new(bytes);
    let mount = reader.string()?;
    let mut folders = Vec::new();
    for _ in 0..reader.count()? {
        folders.push([reader.u32()?, reader.u32()?, reader.u32()?, reader.u32()?]);
    }
    let mut files = Vec::new();
    for _ in 0..reader.count()? {
        files.push([reader.u32()?, reader.u32()?, reader.u32()?]);
    }
    let mut words = Vec::new();
    for _ in 0..reader.count()? {
        words.push(reader.string()?);
    }
    let root = mount
        .trim_start_matches("../")
        .trim_start_matches('/')
        .to_owned();
    let mut found = Vec::new();
    let mut waiting = vec![(0_u32, root)];
    // Больше шагов, чем папок, бывает только в испорченном списке.
    let mut left = folders.len();
    while let Some((folder, parent)) = waiting.pop() {
        left = left.checked_sub(1)?;
        let [name, child, sibling, mut file] = *folders.get(folder as usize)?;
        let path = if name == NONE {
            parent.clone()
        } else {
            format!("{parent}{}/", words.get(name as usize)?)
        };
        while file != NONE {
            let [name, next, index] = *files.get(file as usize)?;
            found.push((
                format!("{path}{}", words.get(name as usize)?),
                index as usize,
            ));
            if found.len() > files.len() {
                return None;
            }
            file = next;
        }
        if sibling != NONE {
            waiting.push((sibling, parent));
        }
        if child != NONE {
            waiting.push((child, path));
        }
    }
    Some(found)
}

#[cfg(test)]
pub mod tests {
    use std::collections::HashMap;
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;
    use crate::bytes::{put_count, put_string};
    use crate::pak::tests::Memory;

    const BLOCK: usize = 64;

    /// Список и содержимое хранилища. Все файлы лежат в папке `folder`.
    pub fn container(version: u8, folder: &str, files: &[(&str, &[u8])]) -> (Vec<u8>, Vec<u8>) {
        let (mut places, mut blocks) = (Vec::<u8>::new(), Vec::<u8>::new());
        let mut content = Vec::<u8>::new();
        let mut count = 0;
        for (_, data) in files {
            places.extend(&((count * BLOCK) as u64).to_be_bytes()[3..]);
            places.extend(&(data.len() as u64).to_be_bytes()[3..]);
            for block in data.chunks(BLOCK) {
                let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(block).expect("сжимается");
                let packed = encoder.finish().expect("сжимается");
                blocks.extend(&(content.len() as u64).to_le_bytes()[..5]);
                blocks.extend(&(packed.len() as u64).to_le_bytes()[..3]);
                blocks.extend(&(block.len() as u64).to_le_bytes()[..3]);
                blocks.push(1);
                content.extend(packed);
                count += 1;
            }
        }
        let mut index = Vec::new();
        put_string(&mut index, "../../../").expect("пишется");
        // Корень и одна папка внутри него.
        put_count(&mut index, 2).expect("пишется");
        for number in [NONE, 1, NONE, NONE, 0, NONE, NONE, 0] {
            index.extend(number.to_le_bytes());
        }
        put_count(&mut index, files.len()).expect("пишется");
        for number in 0..files.len() {
            let next = if number + 1 == files.len() {
                NONE
            } else {
                u32::try_from(number + 1).expect("мало")
            };
            let number = u32::try_from(number).expect("мало");
            for number in [number + 1, next, number] {
                index.extend(number.to_le_bytes());
            }
        }
        put_count(&mut index, files.len() + 1).expect("пишется");
        for name in [folder]
            .into_iter()
            .chain(files.iter().map(|(name, _)| *name))
        {
            put_string(&mut index, name).expect("пишется");
        }

        let mut list = MAGIC.to_vec();
        list.extend([version, 0, 0, 0]);
        for number in [144, files.len(), count, 12, 1, 32, BLOCK, index.len(), 1] {
            put_count(&mut list, number).expect("пишется");
        }
        list.extend([0; 24]);
        list.extend([9, 0, 0, 0]);
        list.extend(1_u32.to_le_bytes());
        list.extend(u64::MAX.to_le_bytes());
        list.resize(144, 0);
        list.extend(vec![0; files.len() * 12]);
        list.extend(places);
        if version >= 4 {
            list.extend([0; 4]);
        }
        list.extend(blocks);
        let mut method = b"Zlib".to_vec();
        method.resize(32, 0);
        list.extend(method);
        list.extend(index);
        (list, content)
    }

    fn memory(version: u8) -> Memory {
        let long = [b'a'; 150];
        let files: [(&str, &[u8]); 3] =
            [("A.uasset", b"first"), ("B.ubulk", b"-"), ("C.umap", &long)];
        let (list, content) = container(version, "Game", &files);
        Memory(HashMap::from([
            ("x.utoc".to_owned(), list),
            ("x.ucas".to_owned(), content),
        ]))
    }

    #[test]
    fn resources_are_read_in_every_version() {
        for version in [2, 3, 5] {
            let files = memory(version);
            let container = Container::open(&files, "x.utoc").expect("хранилище читается");
            let read: Vec<_> = container
                .assets
                .iter()
                .map(|asset| {
                    let bytes = container.read(&files, asset).expect("ресурс читается");
                    (asset.name.as_str(), bytes)
                })
                .collect();
            let expected = [
                ("Game/A.uasset", b"first".to_vec()),
                ("Game/C.umap", vec![b'a'; 150]),
            ];
            assert_eq!(read, expected, "{version}");
        }
    }

    #[test]
    fn protected_and_damaged_containers_are_refused() {
        let mut files = memory(5);
        let list = files.0["x.utoc"].clone();
        for length in [0, 100, 200, list.len() - 1] {
            files.0.insert("x.utoc".to_owned(), list[..length].to_vec());
            let opened = Container::open(&files, "x.utoc");
            assert!(matches!(opened, Err(PakError::Unknown)), "{length}");
        }
        let mut protected = list.clone();
        protected[80] |= ENCRYPTED;
        files.0.insert("x.utoc".to_owned(), protected);
        let opened = Container::open(&files, "x.utoc");
        assert!(matches!(opened, Err(PakError::Encrypted)));

        files.0.insert("x.utoc".to_owned(), list);
        files.0.insert("x.ucas".to_owned(), vec![0; 4]);
        let container = Container::open(&files, "x.utoc").expect("хранилище читается");
        assert!(container.read(&files, &container.assets[1]).is_err());
    }
}
