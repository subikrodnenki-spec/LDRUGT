//! Файлы данных RPG Maker 2000 и 2003 (`.ldb`, `.lmu`): вложенные части вида
//! «номер, длина, содержимое». Меняются только нужные, остальное переносится
//! как есть.

/// Части одной записи по порядку. Запись заканчивается нулевым номером.
pub type Parts = Vec<(u32, Vec<u8>)>;

pub struct Reader<'a> {
    pub rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn number(&mut self) -> Option<u32> {
        let mut number = 0_u32;
        // Число занимает до пяти байт, по семь бит в каждом.
        for _ in 0..5 {
            let (byte, rest) = self.rest.split_first()?;
            self.rest = rest;
            number = number << 7 | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                return Some(number);
            }
        }
        None
    }

    /// Содержимое, перед которым записана его длина.
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = self.number()? as usize;
        let (taken, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        Some(taken)
    }

    pub fn parts(&mut self) -> Option<Parts> {
        let mut parts = Vec::new();
        loop {
            let id = self.number()?;
            if id == 0 {
                return Some(parts);
            }
            parts.push((id, self.bytes()?.to_vec()));
        }
    }
}

pub fn write_number(to: &mut Vec<u8>, number: u32) {
    for shift in [28, 21, 14, 7] {
        if number >> shift != 0 {
            to.push((number >> shift & 0x7F) as u8 | 0x80);
        }
    }
    to.push((number & 0x7F) as u8);
}

pub fn write_bytes(to: &mut Vec<u8>, bytes: &[u8]) -> Option<()> {
    write_number(to, u32::try_from(bytes.len()).ok()?);
    to.extend(bytes);
    Some(())
}

pub fn write_parts(to: &mut Vec<u8>, parts: &Parts) -> Option<()> {
    for (id, data) in parts {
        write_number(to, *id);
        write_bytes(to, data)?;
    }
    to.push(0);
    Some(())
}

pub fn part(parts: &mut Parts, id: u32) -> Option<&mut Vec<u8>> {
    let found = parts.iter_mut().find(|(own, _)| *own == id);
    found.map(|(_, data)| data)
}

/// Обходит пронумерованный список записей: персонажей, предметов, событий.
pub fn edit_list(
    data: &mut Vec<u8>,
    edit: &mut dyn FnMut(u32, &mut Parts) -> Option<()>,
) -> Option<()> {
    let mut reader = Reader { rest: data };
    let count = reader.number()?;
    let mut result = Vec::with_capacity(data.len());
    write_number(&mut result, count);
    for _ in 0..count {
        let id = reader.number()?;
        let mut parts = reader.parts()?;
        edit(id, &mut parts)?;
        write_number(&mut result, id);
        write_parts(&mut result, &parts)?;
    }
    if !reader.rest.is_empty() {
        return None;
    }
    *data = result;
    Some(())
}

/// Команда события.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub code: u32,
    pub indent: u32,
    pub text: Vec<u8>,
    pub parameters: Vec<u32>,
}

pub fn commands(data: &[u8]) -> Option<Vec<Command>> {
    let mut reader = Reader { rest: data };
    let mut commands = Vec::new();
    while !reader.rest.is_empty() {
        let (code, indent) = (reader.number()?, reader.number()?);
        let text = reader.bytes()?.to_vec();
        let count = reader.number()?;
        let parameters: Option<_> = (0..count).map(|_| reader.number()).collect();
        commands.push(Command {
            code,
            indent,
            text,
            parameters: parameters?,
        });
    }
    Some(commands)
}

pub fn write_commands(commands: &[Command]) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    for command in commands {
        write_number(&mut data, command.code);
        write_number(&mut data, command.indent);
        write_bytes(&mut data, &command.text)?;
        write_number(&mut data, u32::try_from(command.parameters.len()).ok()?);
        for parameter in &command.parameters {
            write_number(&mut data, *parameter);
        }
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_every_size_survive() {
        for number in [0, 1, 127, 128, 16_383, 16_384, 1 << 21, 1 << 28, u32::MAX] {
            let mut bytes = Vec::new();
            write_number(&mut bytes, number);
            let mut reader = Reader { rest: &bytes };
            assert_eq!(reader.number(), Some(number));
            assert!(reader.rest.is_empty());
        }
    }

    #[test]
    fn damaged_data_is_refused() {
        assert!(Reader { rest: &[0xFF; 9] }.number().is_none());
        assert!(Reader { rest: &[1, 5, 1] }.parts().is_none());
        assert!(edit_list(&mut vec![2, 1, 0], &mut |_, _| Some(())).is_none());
        assert!(edit_list(&mut vec![1, 1, 0, 9], &mut |_, _| Some(())).is_none());
        assert!(commands(&[1, 1, 200]).is_none());
    }
}
