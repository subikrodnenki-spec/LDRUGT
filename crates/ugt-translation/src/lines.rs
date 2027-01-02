//! Перевод целыми строками. Большая модель понимает текст вместе с тегами и
//! соседними строками, поэтому получает их сразу, а не по фразам.

use std::collections::{HashSet, VecDeque};

use ugt_core::layout::width;
use ugt_core::{Character, Gender, Language, Term};

use crate::colors::Colors;
use crate::pauses::Pauses;
use crate::shout::Names;
use crate::{Issue, Line, braces, check, japanese, markup, speaker};

/// Строки, которые переводятся вместе: они помогают понять друг друга.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineRequest {
    /// С какого языка переводить эти строки.
    pub language: Language,
    /// Название игры.
    pub game: String,
    /// Главный герой, если известно, кто он.
    pub hero: Option<Gender>,
    /// Персонажи, о которых идёт речь.
    pub characters: Vec<Character>,
    /// Слова из словаря, которые есть в этих строках.
    pub terms: Vec<Term>,
    /// Прежние переводы строк, которые нужно переделать.
    pub rejected: Vec<Option<String>>,
    /// Перевод не помещается: в нём должно быть не больше стольких знаков.
    pub at_most: Option<usize>,
    /// Похожие строки этой же игры и их готовые переводы.
    pub examples: Vec<(String, String)>,
    /// Что было в этой сцене перед этими строками.
    pub before: Vec<Previous>,
    /// Кто произносит каждую из строк, если это известно.
    pub speakers: Vec<Option<String>>,
    pub lines: Vec<String>,
    /// С первого раза не получилось: лучше медленнее, но без зацикливания.
    pub careful: bool,
}

/// Строка перед теми, которые нужно перевести.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Previous {
    pub source: String,
    pub translation: Option<String>,
}

const MAX_LINES: usize = 12;
/// Меньше строк в просьбе невыгодно: тогда к ним добавляются строки другой
/// сцены.
const MIN_LINES: usize = 6;
/// Длинный текст модель переводит хуже, если дать его сразу много.
const MAX_CHARS: usize = 1200;
const MAX_EXAMPLES: usize = 8;
const LONGEST_EXAMPLE: usize = 200;
/// Последние строки пригодятся, даже если общих слов нет: это тот же разговор.
const RECENT: usize = 3;
/// Сколько переводов одной игры держать под рукой.
pub const HISTORY: usize = 600;

/// Перенос строки внутри текста: сами строки модель получает по одной.
pub const BREAK: char = '⏎';
const BREAKS: [&str; 4] = ["⏎", "<br>", "<br/>", "<BR>"];

/// Что уже переведено в этой игре. Благодаря этому одно и то же слово
/// переводится одинаково.
#[derive(Debug, Clone, Default)]
pub struct History {
    pairs: VecDeque<Known>,
    sources: HashSet<String>,
}

#[derive(Debug, Clone)]
struct Known {
    source: String,
    translation: String,
    /// Значимые слова оригинала: они нужны для каждой просьбы.
    words: HashSet<String>,
    /// Длинная строка примером не служит.
    is_short: bool,
}

impl History {
    pub fn add(&mut self, source: &str, translation: &str) {
        let (source, translation) = speaker::bodies(source, translation);
        if !self.sources.insert(source.to_owned()) {
            return;
        }
        if self.pairs.len() == HISTORY
            && let Some(oldest) = self.pairs.pop_front()
        {
            self.sources.remove(&oldest.source);
        }
        self.pairs.push_back(Known {
            source: source.to_owned(),
            translation: translation.to_owned(),
            words: words(source).collect(),
            is_short: width(source) <= LONGEST_EXAMPLE,
        });
    }

    /// Строки, где больше всего общих слов, и, если нужно, несколько последних.
    pub fn relevant(
        &self,
        lines: &[String],
        with_recent: bool,
        names: &Names,
    ) -> Vec<(String, String)> {
        let wanted: HashSet<String> = lines.iter().flat_map(|line| words(line)).collect();
        let recent = if with_recent { RECENT } else { 0 };
        let recent = self.pairs.len().saturating_sub(recent);
        let mut scored: Vec<(usize, usize)> = self
            .pairs
            .iter()
            .enumerate()
            .filter(|(_, known)| {
                let is_wanted = |line: &String| *line == names.quiet(&known.source);
                known.is_short && !lines.iter().any(is_wanted)
            })
            .map(|(index, Known { words, .. })| {
                let common = words.iter().filter(|word| wanted.contains(*word)).count();
                // Короткая строка с тем же словом полезнее длинной.
                (common * 100 / (words.len() + 2), index)
            })
            .filter(|(score, index)| *score > 0 || *index >= recent)
            .collect();
        scored.sort_unstable_by(|left, right| right.cmp(left));
        scored.truncate(MAX_EXAMPLES);
        scored.sort_unstable_by_key(|(_, index)| *index);
        scored
            .into_iter()
            .map(|(_, index)| {
                let known = &self.pairs[index];
                (
                    show(&names.quiet(&known.source)),
                    show_translation(&known.source, &known.translation, names),
                )
            })
            .collect()
    }
}

/// Значимые слова: без тегов, предлогов и чисел.
fn words(text: &str) -> impl Iterator<Item = String> {
    if japanese::is_japanese(text) {
        let words: Vec<_> = japanese::words(text)
            .into_iter()
            .map(str::to_owned)
            .collect();
        return words.into_iter();
    }
    let words: Vec<_> = markup::split(text)
        .into_iter()
        .filter_map(|piece| match piece {
            markup::Piece::Text(text) => Some(text),
            markup::Piece::Markup(_) => None,
        })
        .flat_map(|text| text.split(|c: char| !c.is_alphabetic()))
        .filter(|word| word.chars().count() > 3)
        .map(str::to_lowercase)
        .collect();
    words.into_iter()
}

/// Строка такой, какой её увидит модель.
pub fn show(source: &str) -> String {
    show_with(source, source)
}

/// Перевод этой строки: числа в нём те же, что и в показанном оригинале.
pub fn show_with(source: &str, translation: &str) -> String {
    let (text, _) = Pauses::hide(&encode(&braces::hide(translation)));
    let (text, _) = Colors::hide(&text);
    Numbers::new(source).show(&text)
}

/// То же самое, но перевод ЗАГЛАВНЫМИ показывается обычными буквами, как и сама
/// строка.
pub fn show_translation(source: &str, translation: &str, names: &Names) -> String {
    show_with(source, &names.quiet_translation(source, translation))
}

pub fn show_pair(source: &str, translation: Option<&str>, names: &Names) -> Previous {
    Previous {
        source: show(&names.quiet(source)),
        translation: translation.map(|text| show_translation(source, text, names)),
    }
}

/// Такая строка всегда занимает целую просьбу: соседей у неё не бывает.
pub fn is_alone(text: &str) -> bool {
    width(text) >= MAX_CHARS
}

/// Делит строки на просьбы, сохраняя порядок. Разные сцены вместе попадают,
/// только если строк слишком мало, а разные языки никогда.
pub fn groups(all: &[Line<'_>], wanted: &[usize]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut size = 0;
    for index in wanted {
        let line = &all[*index];
        let length = width(line.text);
        let language = Language::of(line.text);
        match groups.last_mut() {
            Some(group)
                if group.len() < MAX_LINES
                    && Language::of(all[group[0]].text) == language
                    && size + length <= MAX_CHARS
                    && (group.len() < MIN_LINES
                        || all[group[group.len() - 1]].scene == line.scene) =>
            {
                size += length;
                group.push(*index);
            }
            _ => {
                size = length;
                groups.push(vec![*index]);
            }
        }
    }
    groups
}

/// Метки `{#C}`, за которыми мод прячет числа. Модели вместо них показываются
/// обычные числа: «7 урона» она напишет верно, а «{#C} урона» нет.
struct Numbers<'a>(Vec<(&'a str, &'static str)>);

/// После этих чисел в русском нужен родительный падеж множественного числа,
/// как и после большинства чисел в играх.
const SAMPLES: [&str; 12] = [
    "7", "8", "9", "15", "16", "17", "18", "19", "25", "26", "27", "28",
];

impl<'a> Numbers<'a> {
    fn new(source: &'a str) -> Self {
        let mut labels: Vec<&str> = Vec::new();
        for piece in markup::split(source) {
            match piece {
                markup::Piece::Markup(label) if label.starts_with("{#") => {
                    if !labels.contains(&label) {
                        labels.push(label);
                    }
                }
                markup::Piece::Text(text) if text.contains(|c: char| c.is_ascii_digit()) => {
                    return Self(Vec::new());
                }
                _ => {}
            }
        }
        if labels.len() > SAMPLES.len() {
            return Self(Vec::new());
        }
        Self(labels.into_iter().zip(SAMPLES).collect())
    }

    fn show(&self, text: &str) -> String {
        self.0
            .iter()
            .fold(text.to_owned(), |text, (label, number)| {
                text.replace(label, number)
            })
    }

    /// Возвращает метки. `None`, если какое-то число пропало или изменилось:
    /// тогда их количество в ответе будет другим.
    fn hide(&self, text: &str) -> Option<String> {
        if self.0.is_empty() {
            return Some(text.to_owned());
        }
        let mut result = String::with_capacity(text.len());
        for piece in markup::split(text) {
            let mut text = match piece {
                markup::Piece::Text(text) => text,
                markup::Piece::Markup(code) => {
                    result.push_str(code);
                    continue;
                }
            };
            while let Some(start) = text.find(|c: char| c.is_ascii_digit()) {
                let number = &text[start..];
                let end = number
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(number.len());
                let (label, _) = self.0.iter().find(|(_, shown)| *shown == &number[..end])?;
                result.push_str(&text[..start]);
                result.push_str(label);
                text = &number[end..];
            }
            result.push_str(text);
        }
        Some(result)
    }
}

fn encode(text: &str) -> String {
    text.trim()
        .replace("\r\n", "\n")
        .replace('\n', &BREAK.to_string())
}

/// Ответ модели в виде строки игры. `None`, если ставить его нельзя.
pub fn accept(source: &str, answer: &str) -> Option<String> {
    let body = source.trim();
    let (shown, pauses) = Pauses::hide(&encode(&braces::hide(body)));
    let mut answer = with_same_gaps(&shown, answer.trim());
    // В японском предложения часто стоят на разных строках, и модель добавляет
    // перенос туда, где его нет.
    if japanese::is_japanese(body) && !shown.contains(BREAK) {
        answer = answer.replace(BREAK, " ");
    }
    // Проверяется сам ответ: с возвращёнными кодами он уже не выглядел бы пустым.
    if has_lost_line(&shown, &answer) {
        return None;
    }
    let answer = Colors::hide(&shown).1.restore(&answer);
    let answer = Numbers::new(body).hide(&pauses.restore(&answer)?)?;
    let spaced = body.contains(" \n") || body.contains("\n ");
    let mut text = String::with_capacity(answer.len());
    for (index, line) in answer.split(BREAK).enumerate() {
        if index > 0 {
            text.push('\n');
        }
        text.push_str(if spaced { line } else { line.trim() });
    }
    let text = braces::restore(body, text);
    if text.matches('\n').count() != body.matches('\n').count()
        || braces::count(&text) != braces::count(body)
        || tags(body) != tags(&text)
        || colors(body) != colors(&text)
        || has_invented_numbers(body, &text)
        || matches!(check(body, &text), Some(issue) if issue.is_fatal() || issue == Issue::TooLong)
    {
        return None;
    }
    let start = source.len() - source.trim_start().len();
    let end = source.trim_end().len();
    Some(format!("{}{text}{}", &source[..start], &source[end..]))
}

/// Между абзацами модель иногда ставит один перенос вместо двух. Если самих
/// абзацев столько же, переносов между ними должно быть как в оригинале.
fn with_same_gaps(shown: &str, answer: &str) -> String {
    let paragraphs = |text: &str| -> Vec<(String, usize)> {
        let mut found: Vec<(String, usize)> = Vec::new();
        for line in text.split(BREAK) {
            match found.last_mut() {
                Some((_, breaks)) if line.trim().is_empty() => *breaks += 1,
                Some((_, breaks)) => {
                    *breaks += 1;
                    found.push((line.to_owned(), 0));
                }
                None => found.push((line.to_owned(), 0)),
            }
        }
        found
    };
    let (wanted, given) = (paragraphs(shown), paragraphs(answer));
    if wanted.len() != given.len() {
        return answer.to_owned();
    }
    let mut text = String::with_capacity(answer.len());
    for ((line, _), (_, breaks)) in given.iter().zip(&wanted) {
        text.push_str(line);
        text.extend(std::iter::repeat_n(BREAK, *breaks));
    }
    text
}

/// Пуст ли ответ целиком или там, где в оригинале был текст.
fn has_lost_line(shown: &str, answer: &str) -> bool {
    let is_blank = |line: &str| {
        markup::split(line)
            .iter()
            .all(|piece| !matches!(piece, markup::Piece::Text(text) if !text.trim().is_empty()))
    };
    (is_blank(answer) && !is_blank(shown))
        || (shown.matches(BREAK).count() == answer.matches(BREAK).count()
            && shown
                .split(BREAK)
                .zip(answer.split(BREAK))
                .any(|(source, line)| !is_blank(source) && is_blank(line)))
}

/// Есть ли в ответе числа, которых нет в строке: модель могла взять их из
/// примеров.
fn has_invented_numbers(source: &str, answer: &str) -> bool {
    let numbers = |text: &str| -> Vec<String> {
        markup::split(text)
            .into_iter()
            .filter_map(|piece| match piece {
                markup::Piece::Text(text) => Some(text),
                markup::Piece::Markup(_) => None,
            })
            .flat_map(|text| text.split(|c: char| !c.is_ascii_digit()))
            .filter(|number| !number.is_empty())
            .map(str::to_owned)
            .collect()
    };
    if japanese::is_japanese(source) && japanese::has_numerals(source) {
        return false;
    }
    let source = japanese::plain_signs(source);
    let known = numbers(&source);
    numbers(answer).iter().any(|number| !known.contains(number))
}

/// Возвращает переносы, если модель потеряла только их: столько же, сколько в
/// оригинале, и примерно на тех же местах, но между словами.
pub fn repair_breaks(source: &str, answer: &str) -> Option<String> {
    let source = encode(source);
    let breaks = |text: &str| {
        BREAKS
            .iter()
            .map(|mark| text.matches(mark).count())
            .sum::<usize>()
    };
    let wanted = breaks(&source);
    if wanted == 0 || breaks(answer) >= wanted {
        return None;
    }
    let mark = BREAKS.iter().find(|mark| source.contains(**mark))?;
    if BREAKS
        .iter()
        .any(|other| other != mark && source.contains(other))
    {
        return None;
    }
    let total = visible(&source).max(1);
    let mut places = Vec::new();
    let mut before = 0;
    for piece in source.split(mark).take(wanted) {
        before += visible(piece);
        places.push(before);
    }

    let mut text = answer.replace(mark, " ");
    while text.contains("  ") {
        text = text.replace("  ", " ");
    }
    let length = visible(&text);
    let mut spaces: Vec<(usize, usize)> = Vec::new();
    let mut seen = 0;
    let mut offset = 0;
    for piece in markup::split(&text) {
        match piece {
            markup::Piece::Text(piece) => {
                for (index, c) in piece.char_indices() {
                    if c == ' ' {
                        spaces.push((offset + index, seen));
                    }
                    seen += 1;
                }
                offset += piece.len();
            }
            markup::Piece::Markup(piece) => offset += piece.len(),
        }
    }
    let mut chosen = Vec::new();
    let mut free = 0;
    for (index, place) in places.iter().enumerate() {
        let target = place * length / total;
        // Для следующих переносов тоже должно остаться место.
        let last = spaces.len().checked_sub(wanted - index - 1)?;
        let best = (free..last).min_by_key(|space| spaces[*space].1.abs_diff(target))?;
        chosen.push(spaces[best].0);
        free = best + 1;
    }
    for position in chosen.into_iter().rev() {
        text.replace_range(position..=position, mark);
    }
    Some(text)
}

/// Сколько букв увидит игрок.
fn visible(text: &str) -> usize {
    markup::split(text)
        .into_iter()
        .map(|piece| match piece {
            markup::Piece::Text(text) => text.chars().count(),
            markup::Piece::Markup(_) => 0,
        })
        .sum()
}

/// Теги вида `<b>` в том порядке, в каком стоят. Переставленные теги
/// закрывались бы не там, где открылись.
fn tags(text: &str) -> Vec<&str> {
    markup::split(text)
        .into_iter()
        .filter_map(|piece| match piece {
            markup::Piece::Markup(tag) if tag.starts_with('<') => Some(tag),
            _ => None,
        })
        .collect()
}

/// Коды цвета по порядку: переставленные, они покрасили бы не те слова.
fn colors(text: &str) -> Vec<&str> {
    let codes = markup::split(text)
        .into_iter()
        .filter_map(|piece| match piece {
            markup::Piece::Markup(code) if code.starts_with("\\c[") || code.starts_with("\\C[") => {
                Some(if code.ends_with("[0]") { "0" } else { "" })
            }
            _ => None,
        });
    codes.collect()
}

/// Текст на другом языке, например название языка в настройках: «Español».
pub fn is_foreign(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains(['¿', '¡', 'ñ', 'ß', 'ã', 'õ', 'ı', 'ł'])
}

/// Одна английская буква без слов: клавиша, кнопка геймпада или ранг. Модель
/// переводит «X» как «И», и нужную кнопку уже не найти. «I…» это начало фразы.
#[must_use]
pub fn is_key(text: &str) -> bool {
    let mut letters = text.chars().filter(|c| c.is_alphabetic());
    let (Some(letter), None) = (letters.next(), letters.next()) else {
        return false;
    };
    let is_speech = letter == 'I' && text.contains(['.', '…', '!', '?', ',', '-', '—']);
    letter.is_ascii() && !is_speech
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_numbers_are_the_same_numbers() {
        for (source, answer, good) in [
            ("体力が１０回復", "Восстановлено 10 здоровья", true),
            ("三人の勇者", "3 героя", true),
            ("体力が回復", "Восстановлено 10 здоровья", false),
        ] {
            assert_eq!(accept(source, answer).is_some(), good, "{source}");
        }
    }

    #[test]
    fn extra_break_in_a_japanese_line_becomes_a_space() {
        assert_eq!(
            accept("ねえ、\\N[1]。通れるの？", "Эй, \\N[1].⏎Можно пройти?").as_deref(),
            Some("Эй, \\N[1]. Можно пройти?")
        );
    }

    #[test]
    fn languages_are_never_asked_about_together() {
        let all = [Line::new("Save"), Line::new("勇者"), Line::new("Hello")];
        assert_eq!(groups(&all, &[0, 1, 2]), [[0], [1], [2]]);
    }

    #[test]
    fn gaps_between_paragraphs_are_kept() {
        let source = "First day.\n\nSecond day.\nEnd.";
        let kept = "Первый день.\n\nВторой день.\nКонец.";
        for answer in [
            "Первый день.⏎Второй день.⏎Конец.",
            "Первый день.⏎ ⏎Второй день.⏎⏎Конец.",
        ] {
            assert_eq!(accept(source, answer).as_deref(), Some(kept));
        }
        assert_eq!(accept(source, "Первый день.⏎Второй день. Конец."), None);
    }

    #[test]
    fn hidden_numbers_are_shown_as_numbers_and_come_back() {
        let source = "Deal <b>{#C} Damage</b> and {#D} Weak, {#C} total";
        let numbers = Numbers::new(source);
        let shown = numbers.show(source);
        assert_eq!(shown, "Deal <b>7 Damage</b> and 8 Weak, 7 total");
        assert_eq!(
            numbers
                .hide("Нанесите <b>7 урона</b> и 8 слабости, всего 7")
                .as_deref(),
            Some("Нанесите <b>{#C} урона</b> и {#D} слабости, всего {#C}")
        );
        assert_eq!(
            accept(source, "Нанесите <b>7 урона</b>"),
            None,
            "число потеряно"
        );
        assert_eq!(numbers.hide("Нанесите 7 и 78, 7"), None);
        // Свои числа строки спутались бы с подставленными.
        assert_eq!(Numbers::new("{#C} of 10").show("{#C} of 10"), "{#C} of 10");
    }

    #[test]
    fn answer_keeps_breaks_spaces_and_tags_of_the_original() {
        assert_eq!(
            accept(
                " Deal <b>5 Damage</b>\nnow ",
                "Нанесите <b>5 урона</b> ⏎ сейчас"
            ),
            Some(" Нанесите <b>5 урона</b>\nсейчас ".to_owned())
        );
        for wrong in [
            "Нанесите 5 урона⏎сейчас",
            "Нанесите <b>5 урона</b> сейчас",
            "Нанесите </b>5 урона<b>⏎сейчас",
            "",
        ] {
            assert_eq!(accept("Deal <b>5 Damage</b>\nnow", wrong), None, "{wrong}");
        }
    }

    /// Коды возвращает UGT, поэтому пустой ответ нельзя принять за перевод.
    #[test]
    fn things_in_braces_are_translated() {
        let source = r"Find \C[3]{Healing Spray}\C[0].";
        assert_eq!(show(source), "Find <c3>[Healing Spray]</c3>.");
        assert_eq!(
            accept(source, "Найдите <c3>[Лечебный спрей]</c3>.").as_deref(),
            Some(r"Найдите \C[3]{Лечебный спрей}\C[0].")
        );
        assert_eq!(accept(source, "Найдите <c3>спрей</c3>."), None);
        assert_eq!(accept("Hello, {name}!", "Привет, {имя}!"), None);
    }

    #[test]
    fn empty_answer_is_not_hidden_by_codes() {
        for (source, wrong) in [
            ("\\et[9]For we are...", ""),
            ("\\>Run!\\!", " "),
            ("\\c[2]Shield\\c[0]", "<c2></c2>"),
            ("\\et[9]One\\!\ntwo", "⏎Два"),
        ] {
            assert_eq!(accept(source, wrong), None, "{source}");
        }
        assert_eq!(
            accept("\\et[9]One\\!\ntwo", "Раз⏎два").as_deref(),
            Some("\\et[9]Раз\\!\nдва")
        );
    }

    #[test]
    fn numbers_from_nowhere_are_not_accepted() {
        assert_eq!(accept("Singe Injury", "Карта 7 ожогов"), None);
        assert_eq!(accept("Floor 7", "Этаж 7").as_deref(), Some("Этаж 7"));
        assert_eq!(accept("7th floor", "7-й этаж").as_deref(), Some("7-й этаж"));
    }

    /// Мод прячет и цифры внутри цвета: `#ff9d73` приходит как `#ff{#D}d{#E}`.
    #[test]
    fn colors_with_hidden_digits_stay_whole() {
        let source = "Gain <b>{#C} Strength</b><br><b><color=#ff{#D}d{#E}>Consume</color></b>";
        let numbers = Numbers::new(source);
        assert_eq!(
            numbers.show(source),
            "Gain <b>7 Strength</b><br><b><color=#ff{#D}d{#E}>Consume</color></b>"
        );
        assert_eq!(
            accept(
                source,
                "Получите <b>7 силы</b><br><b><color=#ff{#D}d{#E}>Расходуется</color></b>"
            )
            .as_deref(),
            Some("Получите <b>{#C} силы</b><br><b><color=#ff{#D}d{#E}>Расходуется</color></b>")
        );
    }

    #[test]
    fn lost_breaks_return_between_words() {
        let source = "Deal <b>Shield Damage</b><br> equal to<br>your <b>Shield</b>";
        let repaired = repair_breaks(
            source,
            "Нанесите <b>урон щиту</b><br> равный вашему <b>щиту</b>",
        )
        .expect("переносы возвращаются");
        assert_eq!(
            repaired,
            "Нанесите <b>урон щиту</b><br>равный<br>вашему <b>щиту</b>"
        );
        assert_eq!(accept(source, &repaired), Some(repaired));
        assert_eq!(
            repair_breaks("One<br>two", "Одно"),
            None,
            "пробелов не хватает"
        );
        assert_eq!(repair_breaks("One two", "Один два"), None);
    }

    #[test]
    fn examples_share_words_or_are_recent() {
        let mut history = History::default();
        history.add("Shield", "Щит");
        for index in 0..20 {
            history.add(&format!("Nothing alike {index}"), "Ничего похожего");
        }
        let lines = ["Gain <b>5 Shield</b>".to_owned()];
        let examples = history.relevant(&lines, true, &Names::default());
        assert_eq!(examples[0].0, "Shield");
        assert_eq!(examples.len(), 1 + RECENT);
        assert_eq!(history.relevant(&lines, false, &Names::default()).len(), 1);
    }

    #[test]
    fn lines_are_split_into_requests_in_order() {
        let texts: Vec<_> = (0..MAX_LINES + 1).map(|i| format!("Line {i}")).collect();
        let mut lines: Vec<_> = texts.iter().map(|text| Line::new(text)).collect();
        let all: Vec<_> = (0..lines.len()).collect();
        let sizes = |lines: &[Line<'_>], wanted: &[usize]| -> Vec<usize> {
            groups(lines, wanted).iter().map(Vec::len).collect()
        };
        assert_eq!(sizes(&lines, &all), [MAX_LINES, 1]);

        for line in &mut lines[MIN_LINES + 1..] {
            line.scene = "другая";
        }
        assert_eq!(sizes(&lines, &all), [MIN_LINES + 1, MAX_LINES - MIN_LINES]);
        for line in &mut lines[2..] {
            line.scene = "другая";
        }
        assert_eq!(sizes(&lines, &all), [MAX_LINES, 1]);

        let long = "a ".repeat(MAX_CHARS);
        assert_eq!(sizes(&[Line::new(&long), Line::new("b")], &[0, 1]), [1, 1]);
    }

    #[test]
    fn other_languages_are_noticed() {
        assert!(is_foreign("Español"));
        assert!(is_foreign("¡Juega!"));
        assert!(!is_foreign("Café in Paris"));
    }

    #[test]
    fn buttons_are_told_from_words() {
        for key in ["X", "B", "[Y]", "x2", "A+", "I"] {
            assert!(is_key(key), "{key}");
        }
        for text in ["I...", "I?", "OK", "Up", "12", "", "Я", "X button"] {
            assert!(!is_key(text), "{text}");
        }
    }
}
