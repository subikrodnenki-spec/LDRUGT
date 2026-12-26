//! Файл Unity на диске или внутри бандла. Читаются только нужные места:
//! рядом с текстом лежат гигабайты картинок и звука.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use super::bundle::{self, Block};
use crate::FormatError;

pub trait Source {
    fn size(&self) -> u64;
    fn read_at(&mut self, start: u64, size: usize) -> Result<Vec<u8>, FormatError>;
}

pub struct OnDisk {
    file: File,
    size: u64,
}

impl OnDisk {
    pub fn open(path: &Path) -> Result<Self, FormatError> {
        let open = || {
            let file = File::open(path)?;
            let size = file.metadata()?.len();
            Ok(Self { file, size })
        };
        open().map_err(unreadable)
    }
}

impl Source for OnDisk {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, start: u64, size: usize) -> Result<Vec<u8>, FormatError> {
        if start.saturating_add(size as u64) > self.size {
            return Err(FormatError::new("файл обрывается"));
        }
        let mut bytes = vec![0; size];
        self.file
            .seek(SeekFrom::Start(start))
            .and_then(|_| self.file.read_exact(&mut bytes))
            .map_err(unreadable)?;
        Ok(bytes)
    }
}

/// Файл внутри бандла. Бандл сжат кусками, и распаковываются только нужные.
pub struct InBundle<'a> {
    bundle: &'a mut OnDisk,
    blocks: Arc<Vec<Block>>,
    start: u64,
    size: u64,
    /// Последний распакованный кусок: объекты читаются подряд.
    last: Option<(usize, Vec<u8>)>,
}

impl<'a> InBundle<'a> {
    pub fn new(bundle: &'a mut OnDisk, blocks: Arc<Vec<Block>>, start: u64, size: u64) -> Self {
        Self {
            bundle,
            blocks,
            start,
            size,
            last: None,
        }
    }
}

impl Source for InBundle<'_> {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, start: u64, size: usize) -> Result<Vec<u8>, FormatError> {
        let end = start.saturating_add(size as u64);
        if end > self.size {
            return Err(FormatError::new("файл обрывается"));
        }
        let (mut place, end) = (self.start + start, self.start + end);
        let mut bytes = Vec::with_capacity(size);
        let mut index = self
            .blocks
            .partition_point(|block| block.start + block.size as u64 <= place);
        while place < end {
            let block = self
                .blocks
                .get(index)
                .ok_or_else(|| FormatError::new("файл обрывается"))?;
            if self.last.as_ref().is_none_or(|(known, _)| *known != index) {
                let packed = self.bundle.read_at(block.packed_start, block.packed_size)?;
                let unpacked = bundle::unpack(&packed, block.size, block.compression)?;
                self.last = Some((index, unpacked));
            }
            let Some((_, unpacked)) = &self.last else {
                break;
            };
            let from = usize::try_from(place - block.start).unwrap_or(usize::MAX);
            let left = usize::try_from(end - place).unwrap_or(usize::MAX);
            let part = &unpacked[from..unpacked.len().min(from.saturating_add(left))];
            bytes.extend(part);
            place += part.len() as u64;
            index += 1;
        }
        Ok(bytes)
    }
}

fn unreadable(error: std::io::Error) -> FormatError {
    FormatError::new(format!("файл не читается: {error}"))
}
