//! Что изменилось в тексте игры после её обновления.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::Serialize;
use ugt_core::{SourceString, StringId};

/// Сколько строк изменило обновление игры.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    /// Текст прежний, хотя место могло поменяться.
    pub same: usize,
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    /// Изменённые строки, которые раньше перевёл или проверил человек.
    pub edited: usize,
}

/// Сравнение двух сборок игры построчно.
#[derive(Debug, Default)]
pub struct Comparison<'a> {
    pub counts: Changes,
    /// Строки с прежним текстом на новом месте: откуда и куда.
    pub moved: Vec<(&'a SourceString, &'a SourceString)>,
    /// Строки, текст которых изменился: какая была и какая стала.
    pub changed: Vec<(&'a SourceString, &'a SourceString)>,
}

/// Место строки во многих играх это её номер, и одна вставленная фраза сдвигает
/// все следующие. Поэтому у строки, которой нет на прежнем месте, сначала
/// ищется тот же текст в другом.
pub fn compare<'a>(old: &'a [SourceString], new: &'a [SourceString]) -> Comparison<'a> {
    let now: HashMap<&StringId, &str> = new.iter().map(|s| (&s.id, s.text.as_str())).collect();
    let stays = |string: &SourceString| now.get(&string.id) == Some(&string.text.as_str());
    let before: HashMap<&StringId, &SourceString> = old.iter().map(|s| (&s.id, s)).collect();

    // Прежние строки, которых на своём месте уже нет.
    let mut same_file: HashMap<(&str, &str), VecDeque<&SourceString>> = HashMap::new();
    let mut any_file: HashMap<&str, VecDeque<&SourceString>> = HashMap::new();
    let mut gone = 0;
    for string in old.iter().filter(|string| !stays(string)) {
        gone += 1;
        same_file
            .entry((&string.text, &string.id.resource))
            .or_default()
            .push_back(string);
        any_file.entry(&string.text).or_default().push_back(string);
    }

    let mut result = Comparison::default();
    let mut taken: HashSet<&StringId> = HashSet::new();
    let mut take = |queue: Option<&mut VecDeque<&'a SourceString>>| {
        let queue = queue?;
        while let Some(string) = queue.pop_front() {
            if taken.insert(&string.id) {
                return Some(string);
            }
        }
        None
    };
    let (mut fresh, mut elsewhere) = (Vec::new(), Vec::new());
    for string in new {
        if before
            .get(&string.id)
            .is_some_and(|old| old.text == string.text)
        {
            result.counts.same += 1;
        } else if let Some(old) =
            take(same_file.get_mut(&(string.text.as_str(), string.id.resource.as_str())))
        {
            result.moved.push((old, string));
        } else {
            elsewhere.push(string);
        }
    }
    for string in elsewhere {
        match take(any_file.get_mut(string.text.as_str())) {
            Some(old) => result.moved.push((old, string)),
            None => fresh.push(string),
        }
    }
    pair_changed(old, new, &fresh, &mut taken, &mut result);
    result.counts.added = fresh.len() - result.changed.len();
    result.counts.same += result.moved.len();
    result.counts.changed = result.changed.len();
    result.counts.removed = gone - result.moved.len() - result.changed.len();
    result
}

/// Находит, какой строка была до изменения. Сначала на том же месте, если текст
/// похож. Потом по соседям: идёт ли она после той же строки, что и раньше. И
/// только потом просто на том же месте.
fn pair_changed<'a>(
    old: &'a [SourceString],
    new: &'a [SourceString],
    fresh: &[&'a SourceString],
    taken: &mut HashSet<&'a StringId>,
    result: &mut Comparison<'a>,
) {
    let positions: HashMap<&StringId, usize> = old.iter().map(|s| &s.id).zip(0..).collect();
    let kept: HashSet<&StringId> = new
        .iter()
        .filter(|string| {
            let index = positions.get(&string.id);
            index.is_some_and(|index| old[*index].text == string.text)
        })
        .map(|string| &string.id)
        .collect();
    // Где каждая новая строка была раньше.
    let mut origin: HashMap<&StringId, usize> = kept
        .iter()
        .map(|id| (*id, positions[*id]))
        .chain(
            result
                .moved
                .iter()
                .map(|(old, new)| (&new.id, positions[&old.id])),
        )
        .collect();
    let mut pair = |origin: &mut HashMap<&'a StringId, usize>, index: usize, string| {
        let was: &'a SourceString = &old[index];
        let string: &'a SourceString = string;
        if !kept.contains(&was.id) && taken.insert(&was.id) {
            origin.insert(&string.id, index);
            result.changed.push((was, string));
        }
    };

    for string in fresh {
        if let Some(index) = positions.get(&string.id)
            && are_similar(&old[*index].text, &string.text)
        {
            pair(&mut origin, *index, string);
        }
    }
    let fresh_ids: HashSet<&StringId> = fresh.iter().map(|string| &string.id).collect();
    for pairs in new.windows(2) {
        let [previous, string] = pairs else { continue };
        if fresh_ids.contains(&string.id)
            && !origin.contains_key(&string.id)
            && let Some(index) = origin.get(&previous.id).map(|index| index + 1)
            && old
                .get(index)
                .is_some_and(|was| was.id.resource == string.id.resource)
        {
            pair(&mut origin, index, string);
        }
    }
    for string in fresh {
        if !origin.contains_key(&string.id)
            && let Some(index) = positions.get(&string.id)
        {
            pair(&mut origin, *index, string);
        }
    }
}

/// Хотя бы половина слов общая.
fn are_similar(left: &str, right: &str) -> bool {
    let words = |text: &str| -> HashSet<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (left, right) = (words(left), words(right));
    left.intersection(&right).count() * 4 >= left.len() + right.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(lines: &[(&str, &str, &str)]) -> Vec<SourceString> {
        lines
            .iter()
            .map(|(resource, key, text)| SourceString {
                id: StringId {
                    resource: (*resource).to_owned(),
                    key: (*key).to_owned(),
                },
                text: (*text).to_owned(),
                context: None,
            })
            .collect()
    }

    #[test]
    fn inserted_line_does_not_make_the_rest_new() {
        let old = strings(&[("a", "0", "Hi"), ("a", "1", "Yes"), ("a", "2", "Bye")]);
        let new = strings(&[
            ("a", "0", "Hi"),
            ("a", "1", "Wait"),
            ("a", "2", "Yes"),
            ("a", "3", "Bye"),
        ]);
        let result = compare(&old, &new);
        assert_eq!(
            result.counts,
            Changes {
                same: 3,
                added: 1,
                ..Changes::default()
            }
        );
        let moved: Vec<_> = result
            .moved
            .iter()
            .map(|(old, new)| (old.id.key.as_str(), new.id.key.as_str()))
            .collect();
        assert_eq!(moved, [("1", "2"), ("2", "3")]);
    }

    #[test]
    fn changed_line_is_found_by_its_neighbours_after_a_shift() {
        let old = strings(&[
            ("a", "0", "Hi"),
            ("a", "1", "Come here"),
            ("a", "2", "Take this"),
            ("a", "3", "Farewell"),
        ]);
        let new = strings(&[
            ("a", "0", "Hi"),
            ("a", "1", "Who are you?"),
            ("a", "2", "Come here"),
            ("a", "3", "Take that"),
        ]);
        let result = compare(&old, &new);
        let (was, now) = result.changed[0];
        assert_eq!(
            (was.text.as_str(), now.text.as_str()),
            ("Take this", "Take that")
        );
        assert_eq!((result.counts.added, result.counts.removed), (1, 1));

        // У строк с постоянными именами вставка соседей не сбивает.
        let old = strings(&[("a", "menu", "Play"), ("a", "end", "The end of the story")]);
        let new = strings(&[
            ("a", "menu", "Play"),
            ("a", "extra", "Credits"),
            ("a", "end", "The end of this story"),
        ]);
        let result = compare(&old, &new);
        assert_eq!(result.changed[0].1.id.key, "end");
        assert_eq!((result.counts.changed, result.counts.added), (1, 1));
    }

    #[test]
    fn changed_removed_and_moved_lines_are_told_apart() {
        let old = strings(&[
            ("a", "0", "Hi"),
            ("a", "1", "Yes"),
            ("a", "2", "Yes"),
            ("b", "0", "Yes"),
            ("b", "1", "Old"),
        ]);
        let new = strings(&[
            ("a", "0", "Hello"),
            ("a", "1", "Yes"),
            // Из того же файла, хотя такой текст есть и в другом.
            ("a", "7", "Yes"),
            ("c", "0", "Yes"),
            ("c", "1", "Yes"),
        ]);
        let result = compare(&old, &new);
        assert_eq!(
            result.counts,
            Changes {
                same: 3,
                added: 1,
                changed: 1,
                removed: 1,
                edited: 0,
            }
        );
        let from: Vec<_> = result
            .moved
            .iter()
            .map(|(old, _)| &old.id.resource)
            .collect();
        assert_eq!(from, ["a", "b"]);
        assert_eq!(result.changed[0].1.text, "Hello");
    }
}
