//! Маленький `data.win` для проверок: всё нужное есть, а лишнего нет.

use std::collections::HashMap;

/// Что бывает в разных играх по-разному.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Usual,
    /// Код собран внутри программы.
    Compiled,
    /// После строк идёт раздел, которого LDRUGT не знает.
    Unusual,
}

/// Реплики: их передают функции `scr_say`.
const SAID: [&str; 7] = [
    "* Hello^1, my friend./",
    "* You found the key./",
    "* The door is closed./%",
    "* It is a cold night./",
    "* What are you doing?/",
    "* Do you have it?/%",
    "Yes",
];
/// Имена музыки, их видит только сама игра.
const PLAYED: [&str; 5] = ["battle", "town", "night", "shop theme", "end"];

#[derive(Default)]
struct Sheet {
    bytes: Vec<u8>,
    /// Где что лежит: в первый проход ещё неизвестно, во второй уже да.
    known: HashMap<String, usize>,
    found: HashMap<String, usize>,
    start: usize,
}

impl Sheet {
    fn number(&mut self, value: usize) {
        let value = u32::try_from(value).expect("число небольшое");
        self.bytes.extend(value.to_le_bytes());
    }

    fn short(&mut self, value: usize) {
        let value = u16::try_from(value).expect("число небольшое");
        self.bytes.extend(value.to_le_bytes());
    }

    fn mark(&mut self, name: impl Into<String>) {
        self.found.insert(name.into(), self.bytes.len());
    }

    fn place(&mut self, name: &str) {
        let place = self.known.get(name).copied().unwrap_or(0);
        self.number(place);
    }

    fn open(&mut self, name: &[u8; 4]) {
        self.bytes.extend(name);
        self.number(0);
        self.start = self.bytes.len();
    }

    fn close(&mut self) {
        let size = u32::try_from(self.bytes.len() - self.start).expect("раздел небольшой");
        self.bytes[self.start - 4..self.start].copy_from_slice(&size.to_le_bytes());
    }

    fn align(&mut self) {
        self.bytes.resize(self.bytes.len().next_multiple_of(128), 0);
    }

    /// Команда кода: число, вид и номер.
    fn command(&mut self, value: usize, kind: u8, code: u8) {
        self.short(value);
        self.bytes.extend([kind, code]);
    }

    fn push(&mut self, strings: &mut Vec<&'static str>, text: &'static str) {
        self.command(0, 6, 0xC0);
        self.number(index(strings, text));
        self.command(0, 0x56, 0x07);
    }

    fn call(&mut self, function: &str, arguments: usize, calls: &mut Vec<(String, usize)>) {
        calls.push((function.to_owned(), self.bytes.len()));
        self.command(arguments, 2, 0xD9);
        self.number(0);
        self.command(0, 5, 0x9E);
    }
}

fn index(strings: &mut Vec<&'static str>, text: &'static str) -> usize {
    strings
        .iter()
        .position(|own| *own == text)
        .unwrap_or_else(|| {
            strings.push(text);
            strings.len() - 1
        })
}

const LETTERS: &str = "0123ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const PAGE: usize = 256;

pub fn data(kind: Kind) -> Vec<u8> {
    let first = sheet(kind, HashMap::new());
    sheet(kind, first.found).bytes
}

fn sheet(kind: Kind, known: HashMap<String, usize>) -> Sheet {
    let mut strings = vec!["main", "scr_say", "scr_music", "font", "Some Font"];
    let mut sheet = Sheet {
        known,
        ..Sheet::default()
    };
    sheet.bytes.extend(b"FORM\0\0\0\0");
    sheet.open(b"GEN8");
    sheet.bytes.extend([0, 17, 0, 0]);
    sheet.close();
    font(&mut sheet);
    if kind != Kind::Compiled {
        code(&mut sheet, &mut strings);
    }

    sheet.open(b"STRG");
    sheet.number(strings.len());
    for text in &strings {
        sheet.place(&format!("string {text}"));
    }
    for text in &strings {
        sheet.mark(format!("string {text}"));
        sheet.number(text.len());
        sheet.mark(format!("text {text}"));
        sheet.bytes.extend(text.as_bytes());
        sheet.bytes.push(0);
    }
    sheet.align();
    sheet.close();
    if kind == Kind::Unusual {
        sheet.open(b"NEWS");
        sheet.close();
    }

    sheet.open(b"TXTR");
    sheet.number(1);
    sheet.place("page");
    sheet.mark("page");
    sheet.number(1);
    sheet.number(0);
    sheet.place("picture");
    sheet.align();
    sheet.mark("picture");
    picture(&mut sheet);
    sheet.align();
    sheet.close();

    sheet.open(b"AUDO");
    sheet.number(2);
    sheet.place("first sound");
    sheet.place("second sound");
    for (name, sound) in [("first sound", "RIFF one"), ("second sound", "OggS two")] {
        sheet.mark(name);
        sheet.number(sound.len());
        sheet.bytes.extend(sound.as_bytes());
    }
    sheet.close();
    let size = u32::try_from(sheet.bytes.len() - 8).expect("файл небольшой");
    sheet.bytes[4..8].copy_from_slice(&size.to_le_bytes());
    sheet
}

fn font(sheet: &mut Sheet) {
    sheet.open(b"FONT");
    sheet.number(1);
    sheet.place("font");
    sheet.mark("font");
    sheet.place("text font");
    sheet.place("text Some Font");
    for value in [0, 0, 0, 32, 127] {
        sheet.number(value);
    }
    sheet.place("place");
    for value in [0, 0, 0] {
        sheet.number(value);
    }
    sheet.number(LETTERS.len());
    for letter in LETTERS.chars() {
        sheet.place(&format!("letter {letter}"));
    }
    for (index, letter) in LETTERS.chars().enumerate() {
        sheet.mark(format!("letter {letter}"));
        for value in [
            letter as usize,
            index % 16 * 8,
            index / 16 * 12,
            5,
            9,
            6,
            0,
            0,
        ] {
            sheet.short(value);
        }
    }
    sheet.close();
    sheet.open(b"TPAG");
    sheet.number(1);
    sheet.place("place");
    sheet.mark("place");
    for value in [0, 0, 128, 64, 0, 0, 128, 64, 128, 64, 0] {
        sheet.short(value);
    }
    sheet.short(0);
    sheet.close();
}

fn code(sheet: &mut Sheet, strings: &mut Vec<&'static str>) {
    let mut calls = Vec::new();
    sheet.open(b"CODE");
    sheet.number(1);
    sheet.place("code");
    let start = sheet.bytes.len();
    for text in SAID {
        sheet.push(strings, text);
        sheet.call("scr_say", 1, &mut calls);
    }
    for text in PLAYED {
        sheet.push(strings, text);
        sheet.call("scr_music", 1, &mut calls);
    }
    // Сравнение с ответом: переводить его нельзя.
    sheet.push(strings, "You are here");
    sheet.push(strings, "Name");
    sheet.command(0x0300, 0x55, 0x15);
    sheet.command(0, 5, 0x9E);
    // Слово по языку игрока: `английский ? "Play" : "プレイ"`.
    sheet.command(1, 15, 0x84);
    sheet.command(5, 0, 0xB8);
    sheet.push(strings, "Play");
    sheet.command(4, 0, 0xB6);
    sheet.push(strings, "プレイ");
    sheet.command(0, 0x55, 0x45);
    sheet.number(0);
    // «Chapter » игра показывает, поэтому и `word = "Chapter"` это текст, а
    // про `word = "Hidden"` ничего не известно.
    sheet.push(strings, "Chapter ");
    sheet.call("scr_say", 1, &mut calls);
    for word in ["Chapter", "Hidden"] {
        sheet.push(strings, word);
        sheet.command(0, 0x55, 0x45);
        sheet.number(0);
    }
    let end = sheet.bytes.len();
    sheet.mark("code");
    sheet.place("text main");
    sheet.number(end - start);
    sheet.number(0);
    let shift = i32::try_from(start).expect("мало") - i32::try_from(end + 12).expect("мало");
    sheet.bytes.extend(shift.to_le_bytes());
    sheet.number(0);
    sheet.close();

    sheet.open(b"FUNC");
    let functions = ["scr_say", "scr_music"];
    sheet.number(functions.len());
    for function in functions {
        let own: Vec<_> = calls.iter().filter(|(name, _)| name == function).collect();
        sheet.place(&format!("text {function}"));
        sheet.number(own.len());
        sheet.number(own[0].1);
        for pair in own.windows(2) {
            let step = u32::try_from(pair[1].1 - pair[0].1).expect("мало");
            sheet.bytes[pair[0].1 + 4..pair[0].1 + 8].copy_from_slice(&step.to_le_bytes());
        }
    }
    sheet.close();
}

/// Страница, на которой нарисованы буквы: заглавные выше строчных.
fn picture(sheet: &mut Sheet) {
    let mut pixels = vec![false; PAGE * PAGE];
    for (index, letter) in LETTERS.chars().enumerate() {
        let top = if letter.is_lowercase() { 3 } else { 1 };
        for y in top..=7 {
            let row = (index / 16 * 12 + y) * PAGE + index % 16 * 8;
            pixels[row] = true;
            pixels[row + 4] = true;
        }
    }
    sheet.bytes.extend(b"fioq");
    sheet.short(PAGE);
    sheet.short(PAGE);
    sheet.number(PAGE * PAGE * 5);
    for is_drawn in pixels {
        sheet
            .bytes
            .extend([255, 255, 255, 255, if is_drawn { 255 } else { 0 }]);
    }
}
