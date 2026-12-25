//! Даёт шрифту чужое название. Старые игры ищут шрифт только по названию, и
//! замена должна называться так же, как шрифт игры.

/// Семейство, начертание, полное имя, имя для печати.
const NAMES: [u16; 4] = [1, 2, 4, 6];
/// Автор и лицензия остаются от настоящего шрифта.
const KEPT: [u16; 5] = [0, 8, 9, 13, 14];

/// Шрифт `font` с названием шрифта `original`. `None`, если один из них
/// повреждён.
#[must_use]
pub fn renamed(font: &[u8], original: &[u8]) -> Option<Vec<u8>> {
    let mut records = names(font)?;
    records.retain(|record| KEPT.contains(&record.id));
    let mut taken = names(original)?;
    taken.retain(|record| NAMES.contains(&record.id));
    if !taken.iter().any(|record| record.id == 1) {
        return None;
    }
    records.append(&mut taken);
    records.sort_by_key(|record| (record.platform, record.encoding, record.language, record.id));
    replace_table(font, *b"name", &name_table(&records)?)
}

struct Record {
    platform: u16,
    encoding: u16,
    language: u16,
    id: u16,
    text: Vec<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Части шрифта: имя и содержимое.
fn tables(font: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    (0..usize::from(u16_at(font, 4)?))
        .map(|index| {
            let at = 12 + index * 16;
            let tag = font.get(at..at + 4)?.try_into().ok()?;
            let start = u32_at(font, at + 8)? as usize;
            let length = u32_at(font, at + 12)? as usize;
            Some((tag, font.get(start..start.checked_add(length)?)?))
        })
        .collect()
}

fn names(font: &[u8]) -> Option<Vec<Record>> {
    let tables = tables(font)?;
    let (_, table) = tables.iter().find(|(tag, _)| tag == b"name")?;
    let storage = usize::from(u16_at(table, 4)?);
    (0..usize::from(u16_at(table, 2)?))
        .map(|index| {
            let field = |number: usize| u16_at(table, 6 + index * 12 + number * 2);
            let start = storage + usize::from(field(5)?);
            let end = start + usize::from(field(4)?);
            Some(Record {
                platform: field(0)?,
                encoding: field(1)?,
                language: field(2)?,
                id: field(3)?,
                text: table.get(start..end)?.to_vec(),
            })
        })
        .collect()
}

fn name_table(records: &[Record]) -> Option<Vec<u8>> {
    let count = u16::try_from(records.len()).ok()?;
    let mut table = Vec::new();
    for number in [0, count, count.checked_mul(12)?.checked_add(6)?] {
        table.extend(number.to_be_bytes());
    }
    let mut storage: Vec<u8> = Vec::new();
    for record in records {
        for number in [
            record.platform,
            record.encoding,
            record.language,
            record.id,
            u16::try_from(record.text.len()).ok()?,
            u16::try_from(storage.len()).ok()?,
        ] {
            table.extend(number.to_be_bytes());
        }
        storage.extend(&record.text);
    }
    table.extend(storage);
    Some(table)
}

fn replace_table(font: &[u8], tag: [u8; 4], content: &[u8]) -> Option<Vec<u8>> {
    let tables = tables(font)?;
    let mut offset = 12 + tables.len() * 16;
    let mut header = font.get(..12)?.to_vec();
    let mut body = Vec::new();
    let mut head = None;
    for (name, original) in &tables {
        let mut data = if *name == tag { content } else { original }.to_vec();
        if name == b"head" {
            // Сумма всего файла считается без самой себя.
            data.get_mut(8..12)?.fill(0);
            head = Some(offset + 8);
        }
        header.extend(name);
        header.extend(checksum(&data).to_be_bytes());
        header.extend(u32::try_from(offset).ok()?.to_be_bytes());
        header.extend(u32::try_from(data.len()).ok()?.to_be_bytes());
        data.resize(data.len().next_multiple_of(4), 0);
        offset += data.len();
        body.append(&mut data);
    }
    header.append(&mut body);
    let sum = 0xB1B0_AFBA_u32.wrapping_sub(checksum(&header));
    let at = head?;
    header
        .get_mut(at..at + 4)?
        .copy_from_slice(&sum.to_be_bytes());
    Some(header)
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4)
        .map(|chunk| {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            u32::from_be_bytes(word)
        })
        .fold(0, u32::wrapping_add)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BUNDLED, check};

    #[test]
    fn font_gets_the_name_of_another_and_keeps_its_letters() {
        let font = |name: &str| {
            let found = BUNDLED.iter().find(|(file, _)| *file == name);
            found.expect("шрифт вшит").1
        };
        let (target, original) = (font("PTSans.ttf"), font("PressStart2P.ttf"));
        let family = check(original).expect("шрифт читается").0;
        let result = renamed(target, original).expect("название меняется");
        assert_eq!(check(&result), Some((family, true)));
        assert_eq!(checksum(&result), 0xB1B0_AFBA);
        assert!(renamed(&target[..100], original).is_none());
    }
}
