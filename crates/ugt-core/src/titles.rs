//! Сравнение названий игр. Одна и та же игра называется чуть по-разному в
//! каталоге, в Steam, в списке программ Windows и в собственных файлах.

/// Такие названия движки ставят сами: по ним игры не различить.
const COMMON: [&str; 17] = [
    "game",
    "project",
    "project1",
    "newproject",
    "myproject",
    "mygame",
    "newgame",
    "untitled",
    "newunityproject",
    "defaultcompany",
    "rpgmaker",
    "rmmvgame",
    "rmmzgame",
    "windows",
    "build",
    "release",
    "launcher",
];

/// Названия одной игры: регистр, знаки, пробелы и номер версии не важны.
/// Ничего не говорящие названия вроде «Game» не совпадают ни с чем.
#[must_use]
pub fn same_title(left: &str, right: &str) -> bool {
    let left = plain(left);
    left.is_some() && left == plain(right)
}

fn plain(title: &str) -> Option<String> {
    let mut open = 0_usize;
    let outside: String = title
        .chars()
        .filter(|c| {
            match c {
                '(' | '[' => open += 1,
                ')' | ']' => {
                    open = open.saturating_sub(1);
                    return false;
                }
                _ => {}
            }
            open == 0
        })
        .collect();
    let name: String = outside
        .split_whitespace()
        .filter(|word| !is_version(word))
        .flat_map(str::chars)
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    (name.chars().count() > 1 && !COMMON.contains(&name.as_str())).then_some(name)
}

/// «v1.02», «1.0.3» и слово «version», но не «2» из «Magic Hands 2».
fn is_version(word: &str) -> bool {
    let word = word.to_lowercase();
    let number = word.strip_prefix('v').unwrap_or(&word);
    let is_number = number.starts_with(|c: char| c.is_ascii_digit())
        && number
            .chars()
            .all(|c| c == '.' || c.is_ascii_alphanumeric());
    word == "version" || is_number && (number != word || number.contains('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_game_is_recognised_under_slightly_different_names() {
        for (left, right) in [
            ("MoonPie", "Moon Pie (Deluxe Version)"),
            ("Magic Hands 2", "magic hands 2"),
            ("Quest: The Return™", "Quest - The Return v1.02"),
            ("Quest", "Quest version 1.0.3"),
            ("東方夜雀食堂", "東方夜雀食堂 [GOG]"),
        ] {
            assert!(same_title(left, right), "{left} и {right}");
        }
    }

    #[test]
    fn different_games_and_meaningless_names_do_not_match() {
        for (left, right) in [
            ("Magic Hands", "Magic Hands 2"),
            ("Game", "Game"),
            ("Project 1", "Project1"),
            ("(demo)", "[demo]"),
            ("", ""),
        ] {
            assert!(!same_title(left, right), "{left} и {right}");
        }
    }
}
