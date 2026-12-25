use ttf_parser::{Face, name_id};

pub const RUSSIAN: &str = "АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюяЁё";

/// Название шрифта и есть ли в нём все русские буквы. `None`, если это не
/// шрифт или формат незнакомый.
#[must_use]
pub fn check(bytes: &[u8]) -> Option<(Option<String>, bool)> {
    let face = Face::parse(bytes, 0).ok()?;
    let name = face
        .names()
        .into_iter()
        .filter(|name| name.name_id == name_id::FAMILY && name.is_unicode())
        .find_map(|name| name.to_string());
    let has_russian = RUSSIAN
        .chars()
        .all(|letter| face.glyph_index(letter).is_some());
    Some((name, has_russian))
}

/// Шрифт с английскими буквами, но без русских: его название. Шрифты со
/// значками кнопок и с другой письменностью сюда не попадают.
#[must_use]
pub fn needs_russian(bytes: &[u8]) -> Option<String> {
    let (name, has_russian) = check(bytes)?;
    let face = Face::parse(bytes, 0).ok()?;
    let has_letters = ('a'..='z')
        .chain('A'..='Z')
        .all(|letter| face.glyph_index(letter).is_some());
    let name = name.unwrap_or_default();
    let lower = name.to_lowercase();
    let is_icons = ["icon", "symbol", "button", "keyboard"]
        .iter()
        .any(|word| lower.contains(word));
    (has_letters && !has_russian && !is_icons).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Шрифты дополнения заменяют шрифты игр, поэтому сами обязаны быть полными.
    #[test]
    fn bundled_fonts_have_every_russian_letter() {
        for (_, bytes) in crate::BUNDLED {
            let (name, has_russian) = check(bytes).expect("шрифт читается");
            assert!(has_russian, "{name:?}");
            assert!(name.is_some());
        }
    }

    #[test]
    fn other_files_are_not_fonts() {
        assert_eq!(check(b"wOFF"), None);
        assert_eq!(check(b""), None);
    }
}
