//! Подготовка фразы для модели и мелкие исправления после неё.

use std::sync::LazyLock;

use regex::{NoExpand, Regex};

use crate::{japanese, shout};

/// Одна большая буква вплотную к числу: `1H`, `2H`. Число может быть скрытым.
static VARIABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{[^}]*\}").expect("выражение проверено тестами"));
static LETTER_AT_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\{#[C-\\]\}|\b\d+)([A-Z])\b").expect("выражение проверено тестами")
});

/// Слова меню, которые модель без контекста переводит неверно.
const COMMON: [(&str, &str); 104] = [
    ("about", "Об игре"),
    ("apply", "Применить"),
    ("attack", "Атака"),
    ("audio", "Звук"),
    ("auto save", "Автосохранение"),
    ("auto-save", "Автосохранение"),
    ("autosave", "Автосохранение"),
    ("back", "Назад"),
    ("buy", "Купить"),
    ("call home", "Позвонить домой"),
    ("cancel", "Отмена"),
    ("close", "Закрыть"),
    ("confirm", "Подтвердить"),
    ("continue", "Продолжить"),
    ("controls", "Управление"),
    ("credits", "Авторы"),
    ("default", "По умолчанию"),
    ("defend", "Защита"),
    ("delete", "Удалить"),
    ("delete save", "Удалить сохранение"),
    ("delete save file", "Удалить сохранение"),
    ("difficulty", "Сложность"),
    ("discord", "Discord"),
    ("easy", "Легко"),
    ("empty slot", "Пустая ячейка"),
    ("equip", "Снаряжение"),
    ("escape", "Сбежать"),
    ("exit", "Выход"),
    ("exit game", "Выйти из игры"),
    ("fight", "Бой"),
    ("fullscreen", "Полный экран"),
    ("gallery", "Галерея"),
    ("game over", "Игра окончена"),
    ("general", "Общие"),
    ("graphics", "Графика"),
    ("guard", "Защита"),
    ("hard", "Сложно"),
    ("help", "Справка"),
    ("inventory", "Инвентарь"),
    ("item", "Предмет"),
    ("join our discord", "Наш Discord"),
    ("language", "Язык"),
    ("level", "Уровень"),
    ("load", "Загрузить"),
    ("load game", "Загрузить игру"),
    ("loading", "Загрузка"),
    ("main menu", "Главное меню"),
    ("map", "Карта"),
    ("master volume", "Общая громкость"),
    ("menu", "Меню"),
    ("music", "Музыка"),
    ("new game", "Новая игра"),
    ("new save", "Новое сохранение"),
    ("next", "Далее"),
    ("no", "Нет"),
    ("normal", "Нормально"),
    ("off", "Выкл"),
    ("ok", "ОК"),
    ("on", "Вкл"),
    ("options", "Настройки"),
    ("overwrite", "Перезаписать"),
    ("overwrite auto-save", "Перезаписать автосохранение"),
    ("overwrite save", "Перезаписать сохранение"),
    ("pause", "Пауза"),
    ("paused", "Пауза"),
    ("play", "Играть"),
    ("press any button", "Нажмите любую кнопку"),
    ("press any button to continue", "Нажмите любую кнопку"),
    ("press any key", "Нажмите любую клавишу"),
    ("press any key to continue", "Нажмите любую клавишу"),
    ("previous", "Назад"),
    ("protagonist", "Главный герой"),
    ("q.load", "Б.загр"),
    ("q.save", "Б.сохр"),
    ("qload", "Б.загр"),
    ("qsave", "Б.сохр"),
    ("quit", "Выход"),
    ("reset", "Сбросить"),
    ("resolution", "Разрешение"),
    ("restart", "Начать заново"),
    ("resume", "Продолжить"),
    ("return", "Назад"),
    ("retry", "Ещё раз"),
    ("save", "Сохранить"),
    ("save file", "Сохранение"),
    ("save game", "Сохранить игру"),
    ("scroll", "Прокрутка"),
    ("select a save file", "Выберите сохранение"),
    ("select save file", "Выберите сохранение"),
    ("sell", "Продать"),
    ("settings", "Настройки"),
    ("shop", "Магазин"),
    ("skill", "Навык"),
    ("sound", "Звук"),
    ("space", "Пробел"),
    ("start", "Начать"),
    ("start game", "Начать игру"),
    ("upgrade", "Улучшить"),
    ("video", "Видео"),
    ("voice", "Голос"),
    ("voice language", "Язык озвучки"),
    ("volume", "Громкость"),
    ("windowed", "В окне"),
    ("yes", "Да"),
];

/// То же для тесных мест: в рамке для «HP 20/20» слово «Здоровье» не помещается.
const SHORT: [(&str, &str); 4] = [
    ("hp", "ОЗ"),
    ("item", "Вещи"),
    ("items", "Вещи"),
    ("mp", "ОМ"),
];

const ENDS: [char; 4] = ['.', '!', '?', '…'];

/// Готовый перевод частого слова, с тем же концом, что в оригинале.
pub fn common(source: &str) -> Option<String> {
    if let Some(word) = spaced_word(source) {
        let mut translation = common(&word)?;
        if word.bytes().all(|byte| byte.is_ascii_uppercase()) {
            translation = translation.to_uppercase();
        }
        let letters: Vec<_> = translation.chars().map(String::from).collect();
        return Some(letters.join(" "));
    }
    let word = source.trim_end_matches(ENDS);
    let (_, translation) = COMMON
        .iter()
        .find(|(english, _)| english.eq_ignore_ascii_case(word))?;
    // «OFF» слишком короткое слово, чтобы по нему судить о любой строке, но в
    // этом списке сокращений вроде HP нет.
    if word.len() > 1 && !word.contains(|c: char| c.is_ascii_lowercase()) {
        return Some(match_source(source, &translation.to_uppercase()));
    }
    Some(match_source(source, translation))
}

/// Короткий перевод надписи из одного слова, рядом с которым могут быть числа и
/// переменные.
pub fn short(source: &str) -> Option<String> {
    let bare = VARIABLE.replace_all(source, "");
    let word = bare.trim_matches(|c: char| !c.is_ascii_alphabetic());
    let (_, translation) = SHORT
        .iter()
        .find(|(english, _)| english.eq_ignore_ascii_case(word))?;
    if source.matches(word).count() != 1 {
        return None;
    }
    let translation = if word.contains(|c: char| c.is_ascii_lowercase()) {
        (*translation).to_owned()
    } else {
        translation.to_uppercase()
    };
    Some(source.replace(word, &translation))
}

/// Слово, которое написали через пробел: «C L O S E».
fn spaced_word(source: &str) -> Option<String> {
    let letters: Vec<_> = source.trim().split(' ').collect();
    let is_spaced = letters.len() > 1
        && letters.iter().all(|letter| {
            letter.len() == 1 && letter.bytes().all(|byte| byte.is_ascii_alphabetic())
        });
    is_spaced.then(|| letters.concat())
}

/// «1H» на оружии значит «одноручное», а модель видит здесь здоровье и пишет
/// «1Здоровья». Что значит буква, знает только игра, поэтому она остаётся.
/// Короткие слова вроде «10млн» вместо `10M` правильные.
pub fn keep_letters_at_numbers(source: &str, translation: String) -> String {
    let mut text = translation;
    for found in LETTER_AT_NUMBER.captures_iter(source) {
        let word = format!(r"{}[А-Яа-яЁё]{{5,}}", regex::escape(&found[1]));
        if let Ok(word) = Regex::new(&word) {
            text = word.replace(&text, NoExpand(&found[0])).into_owned();
        }
    }
    text
}

/// Приводит фразу к виду, на котором обучена модель.
pub fn prepare(source: &str) -> String {
    source
        .replace(['’', '‘'], "'")
        .replace(['“', '”'], "\"")
        .replace('…', "...")
        .replace(" & ", " and ")
}

/// Возвращает переводу конец и регистр оригинала.
pub fn match_source(source: &str, translation: &str) -> String {
    // По японской фразе не видно, какой буквой начинать, а знаки у неё свои.
    if japanese::is_japanese(source) {
        return japanese::russian_signs(translation.trim());
    }
    // В обучающих текстах модели встречалась разметка веб-страниц.
    let translation = translation
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt; &lt;", "«")
        .replace("&gt; &gt;", "»")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("« ", "«")
        .replace(" »", "»");
    let body = translation
        .trim()
        .trim_start_matches(['-', '–', '—', ' '])
        .trim_end_matches(ENDS)
        .trim_end();
    if body.is_empty() {
        return String::new();
    }
    let mut result = if shout::is_shout(source) {
        body.to_uppercase()
    } else {
        match source.chars().next() {
            Some(first) if first.is_alphabetic() => with_first_letter(body, first.is_uppercase()),
            _ => body.to_owned(),
        }
    };
    result.push_str(&source[source.trim_end_matches(ENDS).len()..]);
    result
}

fn with_first_letter(text: &str, upper: bool) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if upper => first.to_uppercase().chain(chars).collect(),
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_at_numbers_are_not_words() {
        let keep = |source, text: &str| keep_letters_at_numbers(source, text.to_owned());
        assert_eq!(
            keep("Dagger<b>  {#D}H</b>", "Кинжал<b> {#D}Здоровья</b>"),
            "Кинжал<b> {#D}H</b>"
        );
        assert_eq!(keep("Sword (2H)", "Меч (2Здоровья)"), "Меч (2H)");
        for (source, text) in [
            ("10M gold", "10млн золота"),
            ("Sword 1H", "Меч 1H"),
            ("5 HP left", "Осталось 5 здоровья"),
        ] {
            assert_eq!(keep(source, text), text);
        }
    }

    #[test]
    fn end_and_case_follow_the_original() {
        for (source, translation, expected) in [
            ("What?!", "Что?", "Что?!"),
            ("Sexy", "Сексуально.", "Сексуально"),
            ("and then", "И потом", "и потом"),
            ("Hi.", "- Привет.", "Привет."),
            ("GAME OVER", "Игра окончена", "ИГРА ОКОНЧЕНА"),
            ("Hm…", "Хм...", "Хм…"),
            ("Hm", "...", ""),
            ("Gong", "&lt; &lt; Гонг &gt; &gt;", "«Гонг»"),
            ("Dami Band", "Группа &quot;Дами&quot;", "Группа \"Дами\""),
        ] {
            assert_eq!(match_source(source, translation), expected, "{source}");
        }
    }

    #[test]
    fn tight_places_get_a_short_word() {
        assert_eq!(short("HP  {~1}/{~2}").as_deref(), Some("ОЗ  {~1}/{~2}"));
        assert_eq!(short("ITEM").as_deref(), Some("ВЕЩИ"));
        assert_eq!(short("Item").as_deref(), Some("Вещи"));
        assert_eq!(short("Heals 20 HP"), None);
        assert_eq!(short("{HP} HP"), None);
        assert_eq!(short("20/20"), None);
    }

    #[test]
    fn common_words_do_not_need_the_model() {
        assert_eq!(common("Yes!").as_deref(), Some("Да!"));
        assert_eq!(common("no").as_deref(), Some("нет"));
        assert_eq!(common("OFF").as_deref(), Some("ВЫКЛ"));
        assert_eq!(common("NO!").as_deref(), Some("НЕТ!"));
        assert_eq!(common("Yes sir"), None);
        assert_eq!(
            common("PRESS ANY KEY...").as_deref(),
            Some("НАЖМИТЕ ЛЮБУЮ КЛАВИШУ...")
        );
        assert_eq!(common("Y E S").as_deref(), Some("Д А"));
        assert_eq!(common("C L O S E").as_deref(), Some("З А К Р Ы Т Ь"));
        assert_eq!(common("A B"), None);
    }

    #[test]
    fn input_is_normalized_for_the_model() {
        assert_eq!(prepare("I’m “fine”…"), "I'm \"fine\"...");
        assert_eq!(prepare("HP"), "HP");
        assert_eq!(prepare("Fitness & Charm"), "Fitness and Charm");
    }
}
