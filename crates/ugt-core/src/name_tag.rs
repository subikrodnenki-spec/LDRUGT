//! Имя говорящего в начале реплики: `\n<Имя>` у распространённых плагинов RPG
//! Maker и `【Имя】` в японских играх. Это не часть реплики: игра рисует его в
//! отдельной рамке.

use crate::{Language, is_japanese_letter};

/// Реплика, разобранная на части. Вместе они дают её целиком.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameTag<'a> {
    pub before: &'a str,
    /// Пусто, если имя подставляет сама игра: `\n<\N[1]>`.
    pub name: &'a str,
    /// Закрывающий знак и промежуток до реплики.
    pub after: &'a str,
    pub body: &'a str,
}

impl<'a> NameTag<'a> {
    /// `None`, если имени нет или кроме него в строке ничего нет.
    #[must_use]
    pub fn find(text: &'a str) -> Option<Self> {
        let start = after_codes(text);
        let (open, close) = if text[start..].starts_with('【') {
            ('【'.len_utf8(), '】')
        } else {
            (plugin_mark(&text[start..])?, '>')
        };
        let inside = start + open;
        let length = text[inside..].find(['<', '>', '【', '】', '\n'])?;
        let end = inside + length;
        if !text[end..].starts_with(close) {
            return None;
        }
        let name_start = (inside + after_codes(&text[inside..])).min(end);
        let name_end = text[name_start..end]
            .find('\\')
            .map_or(end, |code| name_start + code);
        let name = &text[name_start..name_end];
        let rest = &text[end + close.len_utf8()..];
        let body = rest.trim_start();
        let is_apart = rest[..rest.len() - body.len()].contains('\n');
        let is_name = if close == '】' {
            // «【Warning】 Door» это не имя.
            is_apart || (Language::of(body) == Language::Japanese && !name.is_empty())
        } else {
            !is_tag(name, body)
        };
        (is_name && !body.is_empty()).then(|| Self {
            before: &text[..name_start],
            name,
            after: &text[name_end..text.len() - body.len()],
            body,
        })
    }

    /// Стоит ли имя в своей строке.
    #[must_use]
    pub fn is_apart(&self) -> bool {
        self.after.contains('\n')
    }

    /// Имя, если его видно в самой строке.
    #[must_use]
    pub fn speaker(&self) -> Option<&'a str> {
        let is_word = |c: char| c.is_alphabetic() || is_japanese_letter(c);
        self.name.contains(is_word).then_some(self.name)
    }

    /// Та же реплика с другими словами.
    #[must_use]
    pub fn with(&self, name: &str, body: &str) -> String {
        format!("{}{name}{}{body}", self.before, self.after)
    }

    /// Одинаково ли оформлено имя в оригинале и в переводе.
    #[must_use]
    pub fn is_like(&self, other: &NameTag<'_>) -> bool {
        self.before == other.before
            && self.after == other.after
            && self.name.is_empty() == other.name.is_empty()
    }
}

/// Длина `\n<`, `\nc<` и `\nr<` в начале текста.
fn plugin_mark(text: &str) -> Option<usize> {
    let rest = text.strip_prefix("\\n").or(text.strip_prefix("\\N"))?;
    let rest = rest.strip_prefix(['c', 'C', 'r', 'R']).unwrap_or(rest);
    rest.starts_with('<').then(|| text.len() - rest.len() + 1)
}

/// Где кончаются коды `\c[2]`, которые стоят в начале текста.
fn after_codes(text: &str) -> usize {
    let mut rest = text;
    while let Some(code) = rest.strip_prefix('\\') {
        let code = code.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let Some(number) = code.strip_prefix('[') else {
            break;
        };
        let Some(next) = number
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .strip_prefix(']')
        else {
            break;
        };
        rest = next;
    }
    text.len() - rest.len()
}

/// В других играх `\n<b>` это перенос строки и тег оформления.
fn is_tag(name: &str, body: &str) -> bool {
    name == "br" || name.contains(['=', '/', '#']) || body.contains(&format!("</{name}>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_is_separated_from_the_line() {
        for (text, name, body) in [
            ("\\n<ソフィ>行こう", "ソフィ", "行こう"),
            (
                "\\n<Lewd Cook>Hi!\nYou there?",
                "Lewd Cook",
                "Hi!\nYou there?",
            ),
            ("\\C[2]\\nc<\\c[6]Bob\\c[0]> Hi", "Bob", "Hi"),
            ("\\n<\\N[1]>Hi", "", "Hi"),
            ("【王様】\nよく来た。", "王様", "よく来た。"),
            ("【王様】よく来た。", "王様", "よく来た。"),
        ] {
            let tag = NameTag::find(text).expect("имя найдено");
            assert_eq!((tag.name, tag.body), (name, body), "{text}");
            assert_eq!(tag.with(name, body), text);
        }
        for text in [
            "Hi",
            "\\n[1]Hi",
            "\\n<Bob>",
            "\\n<b>Bold</b> text",
            "\\n<color=red>Hi",
            "剣【強】だ",
            "【Warning】 Door",
            "【村人>Hi",
        ] {
            assert_eq!(NameTag::find(text), None, "{text}");
        }
    }
}
