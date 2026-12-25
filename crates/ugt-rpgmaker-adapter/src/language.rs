use ugt_core::Script;

/// Есть ли в строке английский текст, который нужно перевести.
///
/// `ascii_only`: в игре с таблицей языков рядом лежат строки на всех языках, и
/// латиница с диакритикой означает там не английский.
pub fn is_translatable(text: &str, ascii_only: bool) -> bool {
    let text = without_codes(text);
    Script::of(&text) == Some(Script::Latin)
        && (!ascii_only || text.chars().all(|c| c.is_ascii() || !c.is_alphabetic()))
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
        assert!(is_translatable("\\c[6]Café", false));
        assert!(!is_translatable("Diễn Xuất", true));
        assert!(is_translatable("I’m “fine”…", true));
        for text in ["!say name01", "歌藝", "Привет", "100%", "\\say[a1]"] {
            assert!(!is_translatable(text, false), "{text}");
        }
    }

    #[test]
    fn unfinished_code_does_not_break_parsing() {
        assert_eq!(without_codes("текст\\"), "текст");
        assert_eq!(without_codes("\\c[6"), "[6");
    }
}
