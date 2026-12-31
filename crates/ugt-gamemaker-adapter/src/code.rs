//! Код игры. По нему видно, какие строки показываются игроку, а какие служат
//! именами: имя музыки попадает в одни функции, реплика в другие.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use ugt_core::Script;

use crate::data::{Part, number, short};

/// Строка, которую код куда-то передаёт.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    /// Номер строки в общем списке игры.
    pub index: usize,
    /// Кусок кода, в котором она встретилась впервые, и её номер в нём.
    pub place: String,
    pub speaker: Option<String>,
}

/// Куда попала строка.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Use {
    /// Номер функции по порядку и номер аргумента.
    Argument(usize, usize),
    /// Часть большей строки.
    Joined,
    /// Записана в переменную.
    Kept,
    /// Выбирается вместе с такой же строкой на другом языке.
    Localized,
    /// Сравнивается с другой: перевод сломал бы проверку.
    Compared,
}

/// Функция, которой передают хотя бы столько разных строк, видна по ним.
const ENOUGH: usize = 5;

/// Несколько слов подряд или реплика со звёздочкой: у имён файлов, комнат и
/// команд такого не бывает.
pub fn is_phrase(text: &str) -> bool {
    static PHRASE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"[A-Za-z']{2,}[^A-Za-z]*[ &#\n]+[^A-Za-z]*[A-Za-z]|^(?:\\[A-Za-z].)*\* .*[A-Za-z]",
        )
        .expect("выражение проверено тестами")
    });
    PHRASE.is_match(text)
}

/// Имя внутри игры, а не слово: `scr_text_gml_3_0`, `battle.ogg`.
fn is_name(text: &str) -> bool {
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:\w*_\w*|[\w/\\-]+\.[A-Za-z0-9]{2,4}|[a-z]+:.*)$")
            .expect("выражение проверено тестами")
    });
    NAME.is_match(text)
}

/// Слово так, как его пишут для игрока: `Yes`, `ITEM`, `Chapter `.
fn is_word(text: &str) -> bool {
    text.starts_with(|letter: char| letter.is_ascii_uppercase())
        && (text.chars()).all(|letter| letter.is_ascii_alphabetic() || " '.!?:-".contains(letter))
}

/// Так движок записывает `["Yes", "No"]`.
fn makes_list(function: &str) -> bool {
    function.starts_with("@@NewGMLArray")
}

/// Функции движка, которым нужны имена, а не текст для игрока.
fn takes_names(function: &str) -> bool {
    const NAMES: [&str; 22] = [
        "ini_",
        "file_",
        "asset_",
        "variable_",
        "layer_",
        "audio_",
        "buffer_",
        "sprite_",
        "font_",
        "shader_",
        "ds_",
        "json_",
        "http_",
        "url_",
        "directory_",
        "environment_",
        "method_",
        "struct_",
        "array_",
        "steam_",
        "texturegroup_",
        "clipboard_",
    ];
    function.to_lowercase().contains("debug")
        || matches!(
            function,
            "get_string" | "get_string_async" | "parameter_string"
        )
        || NAMES.iter().any(|start| function.starts_with(start))
}

/// Разделы, нужные для разбора.
pub struct Code<'a> {
    pub code: &'a Part,
    pub functions: &'a Part,
    pub strings: &'a Part,
    /// Версия кода игры.
    pub version: u8,
}

/// Строки игры, которые видит игрок, в том порядке, в каком они идут в коде.
/// `None`: код записан незнакомым способом.
pub fn literals(parts: &Code<'_>) -> Option<Vec<Literal>> {
    let texts = parts.strings.list()?;
    let text = |index: usize| parts.strings.text(texts.get(index)?.checked_add(4)?);
    let (names, calls) = calls(parts)?;
    let mut walker = Walker {
        parts,
        calls: &calls,
        names: &names,
        found: Vec::new(),
        uses: HashMap::new(),
        text: &text,
    };
    for at in parts.code.list()? {
        walker.entry(at)?;
    }
    let Walker { found, uses, .. } = walker;

    // Чему учат сами строки: если функции передают в основном фразы, то и
    // одно слово на том же месте тоже показывается игроку.
    let mut places: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    for (index, uses) in &uses {
        let is_phrase = text(*index).is_some_and(is_phrase);
        for used in uses {
            if let Use::Argument(function, argument) = used {
                let (all, phrases) = places.entry((*function, *argument)).or_default();
                *all += 1;
                *phrases += usize::from(is_phrase);
            }
        }
    }
    let shows = |function: usize, argument: usize| {
        !takes_names(&names[function])
            && (names[function].starts_with("draw_text")
                || places
                    .get(&(function, argument))
                    .is_some_and(|(all, phrases)| *all >= ENOUGH && phrases * 2 >= *all))
    };
    // Там, где почти всегда стоят имена, и несколько слов это тоже имя.
    let is_named = |function: usize, argument: usize| {
        takes_names(&names[function])
            || (!names[function].starts_with("draw_text")
                && places
                    .get(&(function, argument))
                    .is_some_and(|(all, phrases)| *all >= ENOUGH && phrases * 5 <= *all))
    };
    let is_shown = |literal: &Literal| {
        let (Some(text), Some(uses)) = (text(literal.index), uses.get(&literal.index)) else {
            return false;
        };
        let is_phrase = is_phrase(text);
        let is_word = is_word(text);
        let mut is_text = false;
        let mut is_kept = false;
        let is_localized = uses.contains(&Use::Localized) && is_word;
        for used in uses {
            match used {
                Use::Compared => return false,
                Use::Argument(function, _) if makes_list(&names[*function]) => is_kept = true,
                Use::Argument(function, argument) => {
                    if shows(*function, *argument) {
                        is_text = true;
                    } else if !is_phrase || is_named(*function, *argument) {
                        return false;
                    } else {
                        is_text = true;
                    }
                }
                Use::Joined => is_text |= is_phrase || (is_word && text.ends_with(' ')),
                Use::Kept => is_kept = true,
                Use::Localized => {}
            }
        }
        // Слово из переменной может быть и именем. Но если игра где-то
        // показывает его и с ним ничего не сравнивает, это «Yes» из меню.
        if is_kept {
            is_text = is_phrase || is_localized || (is_text && is_word);
        }
        is_text && !is_name(text)
    };
    // Слово из переменной может нигде больше не встретиться точно в таком виде,
    // но «Chapter » с пробелом игра показывает, значит и «Chapter» тоже текст.
    let words: HashSet<_> = found
        .iter()
        .filter(|literal| is_shown(literal))
        .filter_map(|literal| text(literal.index).map(str::trim))
        .collect();
    let is_same_word = |literal: &Literal| {
        text(literal.index).is_some_and(|text| is_word(text) && words.contains(text))
            && uses
                .get(&literal.index)
                .is_some_and(|uses| uses.iter().all(|used| *used == Use::Kept))
    };
    let is_text = |literal: &Literal| is_shown(literal) || is_same_word(literal);
    Some(
        found
            .iter()
            .filter(|&literal| is_text(literal))
            .cloned()
            .collect(),
    )
}

type Calls = HashMap<usize, usize>;

/// Имена функций и какая вызывается в каком месте. Места вызовов связаны в
/// цепочку: в каждом записано, сколько до следующего.
fn calls(parts: &Code<'_>) -> Option<(Vec<String>, Calls)> {
    const LINK: usize = 0x07FF_FFFF;
    let functions = parts.functions;
    let (start, count) = if parts.version <= 14 {
        (functions.start, functions.bytes.len() / 12)
    } else {
        (functions.start + 4, number(&functions.bytes, 0)?)
    };
    if count > functions.bytes.len() / 12 {
        return None;
    }
    let (mut names, mut calls) = (Vec::new(), Calls::new());
    for index in 0..count {
        let at = start + index * 12;
        names.push(parts.strings.text(functions.number(at)?)?.to_owned());
        let uses = functions.number(at + 4)?;
        let mut place = functions.number(at + 8)?;
        for step in 0..uses {
            // Место бывает записано и для всей команды, и для её второй части.
            let offset = place.checked_sub(parts.code.start)?;
            let is_command = is_call(*parts.code.bytes.get(offset + 3)?)
                && number(&parts.code.bytes, offset + 4)? & 0xF800_0000 == 0;
            let command = if is_command { place } else { place - 4 };
            calls.insert(command, index);
            if step + 1 < uses {
                place += parts.code.number(command + 4)? & LINK;
            }
        }
    }
    Some((names, calls))
}

const fn is_call(code: u8) -> bool {
    matches!(code, 0xD9 | 0xDA)
}

/// Номера строк, одна из которых окажется в этом месте. Пусто: там не строка.
/// Две и больше бывает после развилки: `язык == "en" ? "Yes" : "Да"`.
type Value = Vec<usize>;
type Stack = Vec<Value>;

/// Сводит вместе две дороги к одному месту кода. Одинаковы у них верхние
/// значения: нижние могли остаться от прошлых команд.
fn join(mut one: Stack, mut other: Stack) -> Stack {
    let common = one.len().min(other.len());
    let mut joined = one.split_off(one.len() - common);
    for (value, more) in joined.iter_mut().zip(other.split_off(other.len() - common)) {
        value.extend(more);
        value.sort_unstable();
        value.dedup();
    }
    joined
}

struct Walker<'a> {
    parts: &'a Code<'a>,
    calls: &'a Calls,
    names: &'a [String],
    found: Vec<Literal>,
    uses: HashMap<usize, HashSet<Use>>,
    text: &'a dyn Fn(usize) -> Option<&'a str>,
}

impl Walker<'_> {
    fn entry(&mut self, at: usize) -> Option<()> {
        let code = self.parts.code;
        let name = self.parts.strings.text(code.number(at)?)?.to_owned();
        let length = code.number(at + 4)?;
        let start = if self.parts.version <= 14 {
            at + 8
        } else {
            // Вложенная функция: её код уже внутри основного куска.
            if code.number(at + 16)? != 0 {
                return Some(());
            }
            let shift =
                i32::from_le_bytes(u32::try_from(code.number(at + 12)?).ok()?.to_le_bytes());
            (at + 12).checked_add_signed(isize::try_from(shift).ok()?)?
        };
        let from = start.checked_sub(code.start)?;
        self.block(
            &name,
            code.bytes.get(from..from.checked_add(length)?)?,
            start,
        )
    }

    fn block(&mut self, name: &str, bytes: &[u8], start: usize) -> Option<()> {
        let mut stack = Stack::new();
        // С чем приходят в место кода те, кто перешёл туда раньше.
        let mut arriving: HashMap<usize, Stack> = HashMap::new();
        let mut is_reached = true;
        let mut speaker = None;
        let mut count = 0;
        let mut at = 0;
        while at < bytes.len() {
            if let Some(other) = arriving.remove(&at) {
                let own = std::mem::take(&mut stack);
                stack = if is_reached { join(own, other) } else { other };
                is_reached = true;
            }
            let command = bytes.get(at..at + 4)?;
            let (code, kind) = (command[3], command[2] & 15);
            let jump = Jump::of(code, self.parts.version);
            match code {
                // Положить значение на стопку.
                0xC0..=0xC3 | 0x84 => stack.push(if code == 0xC0 && kind == 6 {
                    let index = number(bytes, at + 4)?;
                    if let Entry::Vacant(uses) = self.uses.entry(index) {
                        uses.insert(HashSet::new());
                        self.found.push(Literal {
                            index,
                            place: format!("{name}#{count}"),
                            speaker: speaker.clone(),
                        });
                        count += 1;
                    }
                    vec![index]
                } else {
                    Value::new()
                }),
                // Перевести в другой вид: значение то же.
                0x07 | 0x03 => {}
                0xD9 | 0xDA => {
                    let wanted = usize::from(short(command, 0)?);
                    let taken = stack.split_off(stack.len().saturating_sub(wanted));
                    if let Some(function) = self.calls.get(&(start + at)) {
                        for (argument, index) in taken.iter().rev().enumerate() {
                            self.add(index, &Use::Argument(*function, argument));
                        }
                        if self.names[*function].contains("speaker") {
                            speaker = taken
                                .last()
                                .and_then(|value| (self.text)(*value.first()?))
                                .and_then(person);
                        }
                    }
                    stack.push(Value::new());
                }
                // Сравнение. До версии 15 у каждого вида свой номер.
                0x15 => self.pair(&mut stack, &Use::Compared),
                0x11..=0x16 if self.parts.version <= 14 => self.pair(&mut stack, &Use::Compared),
                0x04..=0x14 => self.pair(&mut stack, &Use::Joined),
                // Записать в переменную.
                0x45 | 0x41 => {
                    // Над значением для списка лежат сам список и номер в нём.
                    let top = stack.iter().rev().take(3);
                    if let Some(value) = top.into_iter().find(|value| !value.is_empty()) {
                        self.add(value, &Use::Kept);
                    }
                    stack.clear();
                }
                // Переход: стопка пригодится там, куда он ведёт.
                _ if jump.is_some() => {
                    let is_always = jump == Some(Jump::Always);
                    if !is_always {
                        stack.pop();
                    }
                    if let Some(place) = target(command, at) {
                        let came = arriving.remove(&place);
                        let own = stack.clone();
                        arriving.insert(
                            place,
                            match came {
                                Some(came) => join(came, own),
                                None => own,
                            },
                        );
                    }
                    if is_always {
                        stack.clear();
                        is_reached = false;
                    }
                }
                // Прочие переходы, конец функции, выброс значения.
                0xB6..=0xBC | 0x9C..=0x9F => stack.clear(),
                _ => {}
            }
            at += size(code, kind);
        }
        // Команды другой длины: код устроен незнакомо.
        (at == bytes.len()).then_some(())
    }

    fn pair(&mut self, stack: &mut Stack, used: &Use) {
        for index in stack.split_off(stack.len().saturating_sub(2)) {
            self.add(&index, used);
        }
        stack.push(Value::new());
    }

    fn add(&mut self, value: &Value, used: &Use) {
        let is_foreign = |index: &usize| {
            (self.text)(*index).is_some_and(|text| Script::of(text) == Some(Script::Asian))
        };
        let is_localized = value.len() > 1 && value.iter().any(is_foreign);
        for index in value {
            if let Some(uses) = self.uses.get_mut(index) {
                uses.insert(used.clone());
                if is_localized {
                    uses.insert(Use::Localized);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Jump {
    Always,
    /// Снимает со стопки условие.
    Maybe,
}

impl Jump {
    /// До версии 15 номера этих команд были на единицу больше.
    const fn of(code: u8, version: u8) -> Option<Self> {
        match code - (version <= 14 && code > 0) as u8 {
            0xB6 => Some(Self::Always),
            0xB7 | 0xB8 => Some(Self::Maybe),
            _ => None,
        }
    }
}

/// Куда ведёт переход, если вперёд. Расстояние записано в командах по четыре
/// байта, в 23 младших битах и со знаком.
fn target(command: &[u8], at: usize) -> Option<usize> {
    let far = i32::from_le_bytes(command.try_into().ok()?) << 9 >> 9;
    let far = usize::try_from(far).ok().filter(|far| *far > 0)?;
    far.checked_mul(4)?.checked_add(at)
}

/// Сколько байт занимает команда вместе с тем, что за ней записано.
const fn size(code: u8, kind: u8) -> usize {
    match (code, kind) {
        (0xC0..=0xC3, 0 | 3) => 12,
        (0xC0..=0xC3 | 0x45 | 0x41, 15) => 4,
        (0xC0..=0xC3 | 0x45 | 0x41 | 0xD9 | 0xDA, _) | (0xFF, 2) => 8,
        _ => 4,
    }
}

/// Имя говорящего из служебного: `susie` это Susie.
fn person(name: &str) -> Option<String> {
    let mut letters = name.chars();
    let first = letters.next()?;
    let is_person = name.len() > 2 && name.chars().all(char::is_alphabetic);
    (is_person && !matches!(name, "none" | "noone"))
        .then(|| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_differ_from_names() {
        for text in [
            "Call Home",
            "* You held&the cards.",
            "Do not#play",
            "\\E1* Hi^1!/",
        ] {
            assert!(is_phrase(text), "{text}");
        }
        for text in ["scr_text_gml_3", "battle.ogg", "kris", "", "DELTARUNE", "A"] {
            assert!(!is_phrase(text), "{text}");
        }
        assert!(is_name("obj_hero") && is_name("mus/battle.ogg") && is_name("https://a b"));
        assert!(!is_name("Yes") && !is_name("Sweet.") && !is_name("* wow./"));
    }

    #[test]
    fn speaker_is_a_person() {
        assert_eq!(person("susie").as_deref(), Some("Susie"));
        assert_eq!(person("noelle").as_deref(), Some("Noelle"));
        assert_eq!(person("no_name"), None);
        assert_eq!(person("noone"), None);
        assert_eq!(person("0"), None);
    }
}
