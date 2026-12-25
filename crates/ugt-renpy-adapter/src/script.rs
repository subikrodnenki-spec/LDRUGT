//! Текст из скомпилированного сценария (`.rpyc`).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::archive::unzip;
use crate::pickle::{Id, Pickle};

const SIGNATURE: &[u8] = b"RENPY RPC2";

/// Фраза, которую увидит игрок.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phrase {
    /// Место в сценарии. Движок сам хранит эти номера от версии к версии.
    pub key: String,
    pub text: String,
    /// Переменная персонажа, который это говорит.
    pub speaker: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Script {
    pub phrases: Vec<Phrase>,
    /// Переменные персонажей и их имена.
    pub names: HashMap<String, String>,
    pub title: Option<String>,
    /// Языки, на которые игру уже перевёл разработчик.
    pub languages: Vec<String>,
}

/// Строка, которую движок сам предлагает переводить: `_("Start")`.
static MARKED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b_\(\s*u?("(?:[^"\\]|\\.)+"|'(?:[^'\\]|\\.)+')\s*\)"#)
        .expect("проверено тестами")
});
static CHARACTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*(?:Dynamic|ADV|NVL)?Character\(\s*(?:_\(\s*)?u?("(?:[^"\\]|\\.)+"|'(?:[^'\\]|\\.)+')"#)
        .expect("проверено тестами")
});

/// `None`, если файл повреждён или защищён.
pub fn parse(bytes: &[u8]) -> Option<Script> {
    let pickle = Pickle::parse(&unzip(source(bytes)?)?)?;
    let mut reader = Reader {
        pickle: &pickle,
        script: Script::default(),
        seen: HashSet::new(),
    };
    reader.run();
    Some(reader.script)
}

/// В новых версиях файл состоит из частей. Первая хранит сценарий таким, каким
/// его написал автор.
fn source(bytes: &[u8]) -> Option<&[u8]> {
    let Some(mut table) = bytes.strip_prefix(SIGNATURE) else {
        return Some(bytes);
    };
    loop {
        let (entry, rest) = table.split_first_chunk::<12>()?;
        table = rest;
        let number = |at: usize| {
            u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
        };
        let (start, length) = (number(4) as usize, number(8) as usize);
        match number(0) {
            0 => return None,
            1 => return bytes.get(start..start.checked_add(length)?),
            _ => {}
        }
    }
}

struct Reader<'a> {
    pickle: &'a Pickle,
    script: Script,
    /// Тексты интерфейса: место для них не важно, хватит одного раза.
    seen: HashSet<String>,
}

impl<'a> Reader<'a> {
    fn run(&mut self) {
        let foreign = self.foreign();
        for id in 0..self.pickle.values.len() {
            if !matches!(self.pickle.values[id], crate::pickle::Value::Object { .. }) {
                continue;
            }
            match self.pickle.class(id).unwrap_or_default() {
                "renpy.ast.Say" | "renpy.ast.TranslateSay" if !foreign.contains(&id) => {
                    self.say(id);
                }
                "renpy.ast.Menu" => self.menu(id),
                "renpy.ast.Define" | "renpy.ast.Default" => self.define(id),
                "renpy.ast.PyExpr" | "renpy.astsupport.PyExpr" => {
                    if let Some(code) = self.pickle.text(id) {
                        self.marked(code);
                    }
                }
                "renpy.ast.PyCode" => {
                    if let Some(code) = self.code(id) {
                        self.marked(code);
                    }
                }
                "renpy.sl2.slast.SLDisplayable" => self.displayable(id),
                _ => {}
            }
        }
    }

    /// Реплики, которые относятся к готовым переводам на другие языки.
    fn foreign(&mut self) -> HashSet<Id> {
        let mut foreign = HashSet::new();
        for id in 0..self.pickle.values.len() {
            let class = self.pickle.class(id).unwrap_or_default();
            if !class.starts_with("renpy.ast.Translate") {
                continue;
            }
            let Some(language) = self.text_field(id, "language") else {
                continue;
            };
            if !self.script.languages.contains(&language) {
                self.script.languages.push(language);
            }
            foreign.insert(id);
            if let Some(block) = self.pickle.field(id, "block") {
                foreign.extend(self.pickle.list(block));
            }
        }
        foreign
    }

    fn say(&mut self, id: Id) {
        let Some(text) = self.text_field(id, "what") else {
            return;
        };
        let speaker = self.text_field(id, "who");
        let key = format!("say:{}", self.place(id));
        self.add(key, text, speaker);
    }

    fn menu(&mut self, id: Id) {
        let Some(items) = self.pickle.field(id, "items") else {
            return;
        };
        let place = self.place(id);
        for (number, item) in self.pickle.list(items).iter().enumerate() {
            let label = self.pickle.list(*item).first();
            if let Some(text) = label.and_then(|label| self.pickle.text(*label)) {
                self.add(format!("menu:{place}:{number}"), text.to_owned(), None);
            }
        }
    }

    /// `define e = Character("Eileen")` и `define config.name = "Игра"`.
    fn define(&mut self, id: Id) {
        let Some(name) = self.text_field(id, "varname") else {
            return;
        };
        let code = self.pickle.field(id, "code");
        let Some(code) = code.and_then(|code| self.code(code)) else {
            return;
        };
        let store = self.text_field(id, "store").unwrap_or_default();
        if store == "store.config" && name == "name" {
            let literal = MARKED.captures(code).map_or(code, |found| {
                found.get(1).map_or(code, |text| text.as_str())
            });
            self.script.title = unquote(literal.trim());
        } else if let Some(found) = CHARACTER.captures(code)
            && let Some(character) = unquote(&found[1])
        {
            self.script.names.insert(name, character.clone());
            self.interface(character);
        }
    }

    /// Надписи и кнопки экранов: `textbutton "Back"`.
    fn displayable(&mut self, id: Id) {
        let class = self.pickle.field(id, "displayable");
        let class = class.and_then(|class| self.pickle.class(class));
        if !class.is_some_and(|class| {
            [".Text", "_textbutton", "._label"]
                .iter()
                .any(|end| class.ends_with(end))
        }) {
            return;
        }
        let Some(arguments) = self.pickle.field(id, "positional") else {
            return;
        };
        for argument in self.pickle.list(arguments) {
            if let Some(text) = self.pickle.text(*argument).and_then(unquote) {
                self.interface(text);
            }
        }
    }

    fn marked(&mut self, code: &str) {
        for found in MARKED.captures_iter(code) {
            if let Some(text) = unquote(&found[1]) {
                self.interface(text);
            }
        }
    }

    fn interface(&mut self, text: String) {
        if self.seen.insert(text.clone()) {
            self.add(format!("text:{:016x}", hash(&text)), text, None);
        }
    }

    fn add(&mut self, key: String, text: String, speaker: Option<String>) {
        // Без букв переводить нечего.
        if text.contains(|c: char| c.is_alphabetic()) {
            self.script.phrases.push(Phrase { key, text, speaker });
        }
    }

    /// Исходный код выражения: `(1, "код", место, "eval")`.
    fn code(&self, id: Id) -> Option<&'a str> {
        let pickle = self.pickle;
        pickle.text(*pickle.state(id).get(1)?)
    }

    fn text_field(&self, id: Id, name: &str) -> Option<String> {
        let value = self.pickle.field(id, name)?;
        self.pickle.text(value).map(str::to_owned)
    }

    /// Номер команды: `("game/script.rpy", 1732723977, 6)`.
    fn place(&self, id: Id) -> String {
        let name = self.pickle.field(id, "name");
        let numbers: Vec<_> = name
            .map(|name| self.pickle.list(name))
            .unwrap_or_default()
            .iter()
            .filter_map(|part| self.pickle.int(*part))
            .map(|number| number.to_string())
            .collect();
        if numbers.is_empty() {
            id.to_string()
        } else {
            numbers.join(".")
        }
    }
}

/// Текст из записи Python. `None`, если это не просто строка в кавычках.
fn unquote(code: &str) -> Option<String> {
    let code = code.strip_prefix('u').unwrap_or(code);
    let quote = code.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = code.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut text = String::with_capacity(inner.len());
    let mut letters = inner.chars();
    while let Some(letter) = letters.next() {
        if letter == quote {
            return None;
        }
        if letter != '\\' {
            text.push(letter);
            continue;
        }
        match letters.next()? {
            'n' => text.push('\n'),
            't' => text.push('\t'),
            '\n' => {}
            other @ ('"' | '\'' | '\\') => text.push(other),
            _ => return None,
        }
    }
    Some(text)
}

/// FNV-1a: одинаковый при каждом запуске, в отличие от хеша из библиотеки.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_strings_are_unquoted() {
        assert_eq!(
            unquote(r#""It\'s \"me\"\n""#).as_deref(),
            Some("It's \"me\"\n")
        );
        assert_eq!(unquote("u'Hi'").as_deref(), Some("Hi"));
        for code in ["name", "\"a\" + \"b\"", "\"\\x41\"", "\"", ""] {
            assert_eq!(unquote(code), None, "{code}");
        }
    }

    #[test]
    fn marked_strings_are_found_in_code() {
        let found: Vec<_> = MARKED
            .captures_iter(r#"[_("Start"), _( 'It\'s' ), my_("no"), __("no"), _(name)]"#)
            .map(|found| found[1].to_owned())
            .collect();
        assert_eq!(found, [r#""Start""#, r"'It\'s'"]);
        assert!(CHARACTER.is_match("Character(_(\"Voice\"), color=\"#fff\")"));
        assert!(!CHARACTER.is_match("Character(None, kind=nvl)"));
    }
}
