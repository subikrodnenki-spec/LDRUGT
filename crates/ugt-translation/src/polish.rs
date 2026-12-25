//! Подготовка фразы для модели и мелкие исправления после неё.

/// Слова меню, которые модель без контекста переводит неверно.
const COMMON: [(&str, &str); 98] = [
    ("about", "Об игре"),
    ("apply", "Применить"),
    ("attack", "Атака"),
    ("audio", "Звук"),
    ("auto save", "Автосохранение"),
    ("auto-save", "Автосохранение"),
    ("autosave", "Автосохранение"),
    ("back", "Назад"),
    ("buy", "Купить"),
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
    Some(match_source(source, translation))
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

/// Приводит фразу к виду, на котором обучена модель.
pub fn prepare(source: &str) -> String {
    let text = source
        .replace(['’', '‘'], "'")
        .replace(['“', '”'], "\"")
        .replace('…', "...")
        .replace(" & ", " and ");
    if is_shouting(&text) {
        let lower = text.to_lowercase();
        with_first_letter(&lower, true)
    } else {
        text
    }
}

/// Возвращает переводу конец и регистр оригинала.
pub fn match_source(source: &str, translation: &str) -> String {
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
    let mut result = if is_shouting(source) {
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

/// Фраза целиком заглавными. Короткие сокращения вроде HP не считаются.
fn is_shouting(text: &str) -> bool {
    !text.chars().any(char::is_lowercase)
        && text
            .split(|c: char| !c.is_alphabetic())
            .any(|word| word.chars().count() >= 4)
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
    fn common_words_do_not_need_the_model() {
        assert_eq!(common("Yes!").as_deref(), Some("Да!"));
        assert_eq!(common("no").as_deref(), Some("нет"));
        assert_eq!(common("Yes sir"), None);
        assert_eq!(common("Y E S").as_deref(), Some("Д А"));
        assert_eq!(common("C L O S E").as_deref(), Some("З А К Р Ы Т Ь"));
        assert_eq!(common("A B"), None);
    }

    #[test]
    fn input_is_normalized_for_the_model() {
        assert_eq!(prepare("I’m “fine”…"), "I'm \"fine\"...");
        assert_eq!(prepare("GAME OVER!"), "Game over!");
        assert_eq!(prepare("HP"), "HP");
        assert_eq!(prepare("Fitness & Charm"), "Fitness and Charm");
    }
}
