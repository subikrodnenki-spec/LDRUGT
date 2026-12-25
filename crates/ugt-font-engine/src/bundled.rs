//! Свободные шрифты, которыми UGT заменяет шрифты без русских букв.

pub const LICENSE: (&str, &[u8]) = ("OFL.txt", include_bytes!("../../../mod/fonts/OFL.txt"));

pub const BUNDLED: [(&str, &[u8]); 5] = [
    (
        "PressStart2P.ttf",
        include_bytes!("../../../mod/fonts/PressStart2P.ttf"),
    ),
    (
        "PTSans.ttf",
        include_bytes!("../../../mod/fonts/PTSans.ttf"),
    ),
    (
        "PTSans-Bold.ttf",
        include_bytes!("../../../mod/fonts/PTSans-Bold.ttf"),
    ),
    (
        "PTSerif.ttf",
        include_bytes!("../../../mod/fonts/PTSerif.ttf"),
    ),
    ("Tiny5.ttf", include_bytes!("../../../mod/fonts/Tiny5.ttf")),
];

/// Какой из наших шрифтов больше похож на шрифт с таким названием. По самим
/// буквам точнее выбирает `mod/Letters.cs`, но он работает только внутри Unity.
#[must_use]
pub fn similar(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["pixel", "8bit", "8-bit", "bitmap"]) {
        "PressStart2P.ttf"
    } else if !name.contains("sans")
        && has(&[
            "serif",
            "times",
            "garamond",
            "georgia",
            "playfair",
            "roman",
            "caslon",
            "baskerville",
        ])
    {
        "PTSerif.ttf"
    } else if has(&["bold", "black", "heavy"]) {
        "PTSans-Bold.ttf"
    } else {
        "PTSans.ttf"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similar_font_exists_and_matches_the_name() {
        for (name, expected) in [
            ("Playfair Display", "PTSerif.ttf"),
            ("Open Sans Serif Bold", "PTSans-Bold.ttf"),
            ("Pixel Operator", "PressStart2P.ttf"),
            ("Verily", "PTSans.ttf"),
        ] {
            assert_eq!(similar(name), expected);
            assert!(BUNDLED.iter().any(|(file, _)| *file == expected));
        }
    }
}
