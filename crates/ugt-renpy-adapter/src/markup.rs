//! Теги и переменные Ren'Py в общем для всех игр виде и обратно.
//!
//! В Ren'Py тег это `{i}`, а переменная `[name]`. Переводчик знает теги как
//! `<i>`, а переменные как `{name}`: в таком виде он их бережёт.

use std::sync::LazyLock;

use regex::{Captures, Regex};

static RENPY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\[|\{\{|\{(/?[A-Za-z#][^{}<>\n]*)\}|\[([^\[\]{}\n]+)\]")
        .expect("проверено тестами")
});
static COMMON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<(/?[A-Za-z#][^<>\n]*)>|\{([^{}\n]+)\}|\[|\{").expect("проверено тестами")
});

/// `None`, если вид текста необычный и вернуть его обратно без потерь нельзя.
pub fn to_common(text: &str) -> Option<String> {
    let common = RENPY.replace_all(text, |found: &Captures<'_>| {
        if let Some(tag) = found.get(1) {
            format!("<{}>", tag.as_str())
        } else if let Some(name) = found.get(2) {
            format!("{{{}}}", name.as_str())
        } else {
            found[0][..1].to_owned()
        }
    });
    (from_common(&common) == text).then(|| common.into_owned())
}

pub fn from_common(text: &str) -> String {
    COMMON
        .replace_all(text, |found: &Captures<'_>| {
            if let Some(tag) = found.get(1) {
                format!("{{{}}}", tag.as_str())
            } else if let Some(name) = found.get(2) {
                format!("[{}]", name.as_str())
            } else {
                found[0].repeat(2)
            }
        })
        .into_owned()
}

/// Можно ли показать перевод вместо оригинала. Из-за лишней скобки или
/// незакрытого тега движок остановил бы игру с ошибкой.
pub fn is_safe(original: &str, translation: &str) -> bool {
    let sorted = |text| {
        let mut markup = markup(text);
        markup.sort_unstable();
        markup
    };
    sorted(original) == sorted(translation)
        && (is_nested(translation) || !is_nested(original))
        && !translation.contains('\0')
}

/// Теги и переменные без двойных скобок: `[[` это просто знак «[».
fn markup(text: &str) -> Vec<&str> {
    RENPY
        .find_iter(text)
        .map(|found| found.as_str())
        .filter(|found| found.len() > 2)
        .collect()
}

/// Каждый закрывающий тег закрывает последний открытый.
fn is_nested(text: &str) -> bool {
    let tags: Vec<_> = markup(text)
        .into_iter()
        .filter(|markup| markup.starts_with('{'))
        .map(|tag| &tag[1..tag.len() - 1])
        .collect();
    let mut open = Vec::new();
    for tag in &tags {
        if let Some(name) = tag.strip_prefix('/') {
            if open.pop() != Some(name) {
                return false;
            }
        } else {
            // Паузы и картинки закрывать не нужно.
            let name = tag.split('=').next().unwrap_or(tag);
            if tags
                .iter()
                .any(|other| other.strip_prefix('/') == Some(name))
            {
                open.push(name);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_survives_the_round_trip() {
        for (renpy, common) in [
            (
                "{i}• (Explore) [[Take the blade.]{/i}",
                "<i>• (Explore) [Take the blade.]</i>",
            ),
            (
                "Hi, [player!t].{w=0.3} Go{nw}",
                "Hi, {player!t}.<w=0.3> Go<nw>",
            ),
            (
                "{color=#fff}100%{/color} I <3 you",
                "<color=#fff>100%</color> I <3 you",
            ),
            ("Просто текст", "Просто текст"),
        ] {
            assert_eq!(to_common(renpy).as_deref(), Some(common));
            assert_eq!(from_common(common), renpy);
        }
        // Такая запись в общем виде означала бы тег.
        assert_eq!(to_common("use <b> here"), None);
        assert_eq!(to_common("half {i"), None);
    }

    #[test]
    fn broken_markup_never_reaches_the_game() {
        let original = "{b}{i}Hi, [name]{/i}{/b}{w}";
        assert!(is_safe(original, "{w}{b}{i}[name], привет{/i}{/b}"));
        for translation in [
            "{b}{i}Привет{/i}{/b}{w}",
            "{b}{i}Привет, [name]{/b}{/i}{w}",
            "{i}Привет, [name]{/i}{w}",
            "{/b}{i}Привет, [name]{/i}{b}{w}",
        ] {
            assert!(!is_safe(original, translation), "{translation}");
        }
    }
}
