//! На каком языке написан текст: по письменности и по названию языка.

/// Письменность, по которой судим о языке текста.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Latin,
    Cyrillic,
    Asian,
}

impl Script {
    /// Письменность большинства букв.
    #[must_use]
    pub fn of(text: &str) -> Option<Self> {
        let mut counts = [0_usize; 3];
        for letter in text.chars().filter(|c| c.is_alphabetic()) {
            match letter {
                '\u{0400}'..='\u{04FF}' => counts[1] += 1,
                '\u{1100}'..='\u{11FF}' | '\u{3040}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' => {
                    counts[2] += 1;
                }
                _ => counts[0] += 1,
            }
        }
        let scripts = [Self::Latin, Self::Cyrillic, Self::Asian];
        let (index, count) = counts.iter().enumerate().max_by_key(|(_, count)| **count)?;
        (*count > 0).then(|| scripts[index])
    }
}

/// Японская ли это буква: слоговая азбука или иероглиф.
#[must_use]
pub const fn is_japanese_letter(c: char) -> bool {
    is_kana(c) || matches!(c, '\u{3005}' | '\u{3400}'..='\u{9FFF}')
}

/// Буквы, которые есть только в японском. По ним он отличается от китайского.
const fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}')
}

/// Язык, с которого переводит LDRUGT.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Language {
    #[default]
    English,
    Japanese,
}

impl Language {
    /// На каком языке строка. В переведённых играх в английском остаются
    /// отдельные японские буквы («Ahhぅぅ»), а в японских строках английские
    /// сокращения, поэтому букв должно быть заметное число.
    #[must_use]
    pub fn of(text: &str) -> Self {
        const SHARE: usize = 3;
        let (mut latin, mut japanese) = (0, 0);
        for c in text.chars() {
            latin += usize::from(c.is_ascii_alphabetic());
            japanese += usize::from(is_japanese_letter(c));
        }
        if japanese > 0 && japanese * SHARE >= latin {
            Self::Japanese
        } else {
            Self::English
        }
    }

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Japanese => "ja",
        }
    }
}

/// Частые слова, которых нет в других языках на латинице.
const ENGLISH_WORDS: [&str; 18] = [
    "the", "you", "is", "are", "and", "of", "it", "this", "that", "what", "not", "with", "have",
    "your", "was", "my", "they", "there",
];

/// Частые слова других языков на латинице, которых нет в английском.
const OTHER_WORDS: [&str; 36] = [
    "que", "de", "la", "el", "los", "las", "una", "por", "para", "não", "você", "uma", "les",
    "des", "une", "vous", "est", "und", "der", "das", "ist", "nicht", "ich", "sie", "che", "di",
    "il", "sono", "nie", "się", "jest", "bir", "ve", "een", "het", "yang",
];

/// Считает строки по письменности.
#[derive(Debug, Default)]
pub struct ScriptCounter {
    latin: usize,
    cyrillic: usize,
    asian: usize,
    /// Строки, в которых есть буквы только из японского.
    kana: usize,
    english_words: usize,
    other_words: usize,
}

impl ScriptCounter {
    /// Строки без букв (`...`, `100%`) не учитываются.
    pub fn add(&mut self, text: &str) {
        match Script::of(text) {
            Some(Script::Latin) => {
                self.latin += 1;
                self.count_words(text);
            }
            Some(Script::Cyrillic) => self.cyrillic += 1,
            Some(Script::Asian) => {
                self.asian += 1;
                self.kana += usize::from(text.chars().any(is_kana));
            }
            None => {}
        }
    }

    #[must_use]
    pub const fn total(&self) -> usize {
        self.latin + self.cyrillic + self.asian
    }

    fn count_words(&mut self, text: &str) {
        for word in text.split(|c: char| !c.is_alphabetic()) {
            let is = |known: &str| known.eq_ignore_ascii_case(word);
            if ENGLISH_WORDS.iter().any(|known| is(known)) {
                self.english_words += 1;
            } else if OTHER_WORDS.iter().any(|known| is(known)) {
                self.other_words += 1;
            }
        }
    }

    /// Большинство строк на английском, и это видно по самим словам, а не
    /// только по буквам. На паре коротких надписей этого не понять.
    #[must_use]
    pub fn reads_english(&self) -> bool {
        self.main() == Some(Script::Latin)
            && self.english_words >= 5
            && self.english_words > self.other_words * 3
    }

    /// Насколько текст похож на английский. `None`: это другой язык. По этому
    /// числу из нескольких столбцов таблицы выбирается английский.
    #[must_use]
    pub fn english_lead(&self) -> Option<usize> {
        self.reads_english()
            .then(|| self.english_words - self.other_words)
    }

    /// Большинство строк на японском, а не на китайском или корейском. Названия
    /// вещей бывают из одних иероглифов, а реплик без слоговых букв не бывает.
    #[must_use]
    pub fn reads_japanese(&self) -> bool {
        self.main() == Some(Script::Asian) && self.kana * 3 >= self.asian
    }

    /// Письменность большинства строк.
    #[must_use]
    pub fn main(&self) -> Option<Script> {
        [
            (self.latin, Script::Latin),
            (self.cyrillic, Script::Cyrillic),
            (self.asian, Script::Asian),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .max_by_key(|(count, _)| *count)
        .map(|(_, script)| script)
    }
}

#[must_use]
pub fn is_english(name: &str) -> bool {
    matches!(
        name.trim().to_lowercase().as_str(),
        "en" | "eng" | "english" | "en_us" | "en-us" | "en_gb" | "en-gb"
    )
}

#[must_use]
pub fn is_russian(name: &str) -> bool {
    matches!(
        name.trim().to_lowercase().as_str(),
        "ru" | "rus" | "russian" | "ru_ru" | "ru-ru" | "русский" | "рус"
    )
}

/// Локаль языка, который пишется латиницей, но не английского.
#[must_use]
pub fn is_other_latin_language(locale: &str) -> bool {
    let language = locale.split(['_', '-']).next().unwrap_or_default();
    matches!(
        language.to_lowercase().as_str(),
        "de" | "fr" | "es" | "it" | "pt" | "pl" | "tr" | "vi" | "cs" | "nl" | "id"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_is_what_most_letters_are() {
        for (text, expected) in [
            ("Hello, мир", Some(Script::Latin)),
            ("Привет, Bob", Some(Script::Cyrillic)),
            ("彼は寝た", Some(Script::Asian)),
            ("100%...", None),
        ] {
            assert_eq!(Script::of(text), expected, "{text}");
        }
    }

    #[test]
    fn japanese_is_told_from_english_and_chinese() {
        for (text, language) in [
            ("彼は寝た", Language::Japanese),
            ("HPを回復", Language::Japanese),
            ("攻撃", Language::Japanese),
            ("Ahhhh, stop itぅぅ", Language::English),
            ("It hurts゛", Language::English),
            ("100%", Language::English),
        ] {
            assert_eq!(Language::of(text), language, "{text}");
        }
        for (lines, expected) in [
            (&["おはよう", "剣", "剣を手に入れた！"][..], true),
            (&["你好", "再见", "什么", "の"], false),
            (&["안녕", "공격"], false),
            (&["Hello", "Sword", "おはよう"], false),
        ] {
            let mut scripts = ScriptCounter::default();
            lines.iter().for_each(|line| scripts.add(line));
            assert_eq!(scripts.reads_japanese(), expected, "{lines:?}");
        }
    }

    #[test]
    fn english_is_told_from_other_languages_by_words() {
        for (lines, expected) in [
            (
                &[
                    "What took you so long?",
                    "This is not the place.",
                    "You have it, and that is all.",
                ][..],
                true,
            ),
            (
                &[
                    "¿Qué es lo que quieres?",
                    "No es una de las cartas de la reina, you know.",
                    "It is el rey.",
                ],
                false,
            ),
            (
                &["Das ist nicht der Weg.", "Ich bin müde und hungrig."],
                false,
            ),
            (&["Attack", "Potion"], false),
            (
                &["你好", "再见", "什么", "The end of the day, you and that"],
                false,
            ),
        ] {
            let mut scripts = ScriptCounter::default();
            lines.iter().for_each(|line| scripts.add(line));
            assert_eq!(scripts.reads_english(), expected, "{lines:?}");
        }
    }
}
