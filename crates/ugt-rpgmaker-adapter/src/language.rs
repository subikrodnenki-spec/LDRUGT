use ugt_core::{Script, ScriptCounter};

/// С какого языка переводится игра.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    English,
    /// Рядом лежат строки на всех языках, и латиница с диакритикой означает не
    /// английский.
    EnglishAmongOthers,
    /// Английские слова в японской игре тоже переводятся.
    Japanese,
}

impl Source {
    /// Судит по всем строкам игры без управляющих кодов.
    pub fn of(scripts: &ScriptCounter) -> Self {
        if scripts.reads_japanese() {
            Self::Japanese
        } else {
            Self::English
        }
    }

    /// Есть ли в строке текст, который нужно перевести.
    pub fn is_in(self, text: &str) -> bool {
        let text = without_codes(text);
        match Script::of(&text) {
            Some(Script::Latin) => {
                self != Self::EnglishAmongOthers
                    || text.chars().all(|c| c.is_ascii() || !c.is_alphabetic())
            }
            Some(Script::Asian) => self == Self::Japanese,
            Some(Script::Cyrillic) | None => false,
        }
    }
}

/// Убирает управляющие коды: `\c[6]`, `\say[key]`, `\G`, а также ссылки
/// плагина языков вида `!Say key`.
pub fn without_codes(text: &str) -> String {
    if text
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("!say "))
    {
        return String::new();
    }
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('\\') {
        result.push_str(&rest[..start]);
        rest = rest[start + 1..].trim_start_matches(|c: char| c.is_ascii_alphabetic());
        if rest.starts_with('[')
            && let Some(end) = rest.find(']')
        {
            rest = &rest[end + 1..];
        }
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_is_detected_without_control_codes() {
        for (text, expected) in [
            ("\\c[6]Hello\\c[0]!", Some(Script::Latin)),
            ("\\C[2]Привет, Bob", Some(Script::Cyrillic)),
            ("\\N[1]は寝た", Some(Script::Asian)),
            ("\\say[sk_learn01]", None),
            ("!Say item_01", None),
            ("\\G 100%...", None),
        ] {
            assert_eq!(Script::of(&without_codes(text)), expected, "{text}");
        }
    }

    #[test]
    fn only_english_lines_are_translated() {
        assert!(Source::English.is_in("\\c[6]Café"));
        assert!(!Source::EnglishAmongOthers.is_in("Diễn Xuất"));
        assert!(Source::EnglishAmongOthers.is_in("I’m “fine”…"));
        for text in ["!say name01", "歌藝", "Привет", "100%", "\\say[a1]"] {
            assert!(!Source::English.is_in(text), "{text}");
        }
        for (text, expected) in [("勇者", true), ("HP", true), ("Привет", false)] {
            assert_eq!(Source::Japanese.is_in(text), expected, "{text}");
        }
    }

    #[test]
    fn unfinished_code_does_not_break_parsing() {
        assert_eq!(without_codes("текст\\"), "текст");
        assert_eq!(without_codes("\\c[6"), "[6");
    }
}
