//! Разговоры. Строки в файле перевода часто лежат по алфавиту, а не так, как
//! их произносят. Но в номерах озвученных реплик обычно видно и разговор, и
//! порядок, и того, кто говорит: `GATE_FIRST_VISIT_A_OLD_GUARD_002`.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

/// В меньшем разделе порядок строк ничего не даст.
const FEW_NUMBERED: usize = 20;
/// Столько разговоров нужно, чтобы поверить, что слово в номере это имя.
const MIN_TALKS: usize = 3;

/// Место строки в новом порядке: её прежний номер и имя говорящего.
pub type Placed = (usize, Option<String>);

struct Entry<'a> {
    index: usize,
    /// Слова до числа: разговор и говорящий.
    head: Vec<&'a str>,
    number: Option<u64>,
    /// Слова после числа, например номер варианта.
    rest: Vec<&'a str>,
}

impl<'a> Entry<'a> {
    fn new(index: usize, key: &'a str) -> Self {
        let mut head: Vec<_> = key
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        // После числа бывает только короткая пометка.
        let place = (0..head.len())
            .rev()
            .take(2)
            .find(|place| head[*place].bytes().all(|byte| byte.is_ascii_digit()));
        let mut number = None;
        let mut rest = Vec::new();
        if let Some(place) = place {
            rest = head.split_off(place + 1);
            number = head.pop().and_then(|word| word.parse().ok());
        }
        Self {
            index,
            head,
            number,
            rest,
        }
    }
}

/// Ставит реплики одного разговора подряд. `None`, если по ключам раздела
/// порядка не понять.
pub fn arrange(keys: &[&str]) -> Option<Vec<Placed>> {
    let entries: Vec<_> = keys
        .iter()
        .enumerate()
        .map(|(index, key)| Entry::new(index, key))
        .collect();
    let numbered = entries
        .iter()
        .filter(|entry| entry.number.is_some() && !entry.head.is_empty())
        .count();
    if numbered < FEW_NUMBERED || numbered * 2 < entries.len() {
        return None;
    }
    let mut talks = Vec::new();
    split(entries, 0, &mut talks);
    let names = names(&talks);
    Some(
        talks
            .iter()
            .flatten()
            .map(|entry| (entry.index, speaker(&entry.head, &names)))
            .collect(),
    )
}

/// Делит строки по словам номера, пока в каждой части числа не перестанут
/// повторяться: тогда это один разговор.
fn split<'a>(mut entries: Vec<Entry<'a>>, depth: usize, talks: &mut Vec<Vec<Entry<'a>>>) {
    let mut owners: HashMap<u64, &[&str]> = HashMap::new();
    let is_talk = entries.iter().all(|entry| {
        // Под одним числом могут стоять варианты одной реплики, но не слова
        // разных людей.
        entry
            .number
            .is_some_and(|number| *owners.entry(number).or_insert(&entry.head) == entry.head)
    });
    let is_last = entries.iter().all(|entry| entry.head.len() <= depth);
    if is_talk || is_last {
        entries.sort_by(|left, right| {
            (left.number, &left.rest, left.index).cmp(&(right.number, &right.rest, right.index))
        });
        talks.push(entries);
        return;
    }
    let mut parts: BTreeMap<Natural<'a>, Vec<Entry<'a>>> = BTreeMap::new();
    for entry in entries {
        let word = entry.head.get(depth).copied().unwrap_or_default();
        parts.entry(Natural(word)).or_default().push(entry);
    }
    for part in parts.into_values() {
        split(part, depth + 1, talks);
    }
}

/// Слово, в котором `9` идёт раньше, чем `10`.
#[derive(PartialEq, Eq)]
struct Natural<'a>(&'a str);

impl Ord for Natural<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        let number = |word: &str| word.parse::<u64>().ok();
        match (number(self.0), number(other.0)) {
            (Some(left), Some(right)) => left.cmp(&right).then(self.0.cmp(other.0)),
            _ => self.0.cmp(other.0),
        }
    }
}

impl PartialOrd for Natural<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Слова имени и число разговоров, где оно видно.
type Names<'a> = HashMap<Vec<&'a str>, usize>;

/// Имена видно там, где говорят хотя бы двое: разговор у них общий, а
/// последние слова номера разные.
fn names<'a>(talks: &[Vec<Entry<'a>>]) -> Names<'a> {
    let mut counts = Names::new();
    for talk in talks {
        let Some(first) = talk.first() else { continue };
        let common = talk
            .iter()
            .map(|entry| {
                (first.head.iter().zip(&entry.head))
                    .take_while(|(left, right)| left == right)
                    .count()
            })
            .min()
            .unwrap_or(0);
        let tails: HashSet<_> = talk.iter().map(|entry| &entry.head[common..]).collect();
        if tails.len() < 2 || !tails.iter().all(|tail| is_name(tail)) {
            continue;
        }
        for tail in tails {
            *counts.entry(tail.to_vec()).or_default() += 1;
        }
    }
    counts.retain(|_, count| *count >= MIN_TALKS);
    counts
}

fn is_name(words: &[&str]) -> bool {
    words.len() <= 5
        && words.first().is_some_and(|word| {
            word.chars().count() > 1 && word.chars().all(|c| c.is_ascii_alphabetic())
        })
}

fn speaker(head: &[&str], names: &Names<'_>) -> Option<String> {
    let (name, count) =
        (0..head.len()).find_map(|start| Some((&head[start..], *names.get(&head[start..])?)))?;
    // `RITA_SOLO` и `RITA_NPC` это всё та же Рита.
    let name = (1..name.len())
        .map(|length| &name[..length])
        .find(|short| names.get(*short).is_some_and(|known| *known >= count))
        .unwrap_or(name);
    let words: Vec<_> = name.iter().map(|word| capitalized(word)).collect();
    Some(words.join(" "))
}

fn capitalized(word: &str) -> String {
    let (first, rest) = word.split_at(word.chars().next().map_or(0, char::len_utf8));
    first.to_uppercase() + &rest.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn talks_are_restored_from_the_names_of_lines() {
        let mut keys = Vec::new();
        for place in ["GATE", "INN", "PORT", "ROAD_2", "ROAD_10"] {
            for (who, number) in [
                ("OLD_GUARD", 1),
                ("RITA", 2),
                ("OLD_GUARD", 3),
                (if place == "GATE" { "RITA" } else { "RITA_SOLO" }, 10),
            ] {
                keys.push(format!("ACT_{place}_FIRST_VISIT_A_{who}_{number:03}"));
            }
            keys.push(format!("ACT_{place}_FIRST_VISIT_B_RITA_001_N1"));
        }
        keys.sort_by_key(|key| key.bytes().rev().collect::<Vec<_>>());
        let keys: Vec<_> = keys.iter().map(String::as_str).collect();
        let placed = arrange(&keys).expect("порядок виден");
        let shown: Vec<_> = placed
            .iter()
            .map(|(index, speaker)| (keys[*index], speaker.as_deref().unwrap_or("?")))
            .collect();
        assert_eq!(
            shown[..5],
            [
                ("ACT_GATE_FIRST_VISIT_A_OLD_GUARD_001", "Old Guard"),
                ("ACT_GATE_FIRST_VISIT_A_RITA_002", "Rita"),
                ("ACT_GATE_FIRST_VISIT_A_OLD_GUARD_003", "Old Guard"),
                ("ACT_GATE_FIRST_VISIT_A_RITA_010", "Rita"),
                ("ACT_GATE_FIRST_VISIT_B_RITA_001_N1", "Rita"),
            ]
        );
        assert!(
            shown
                .iter()
                .all(|(_, name)| ["Old Guard", "Rita"].contains(name))
        );
        assert!(
            shown[24].0.starts_with("ACT_ROAD_10"),
            "2 идёт раньше, чем 10"
        );
        let all: HashSet<_> = placed.iter().map(|(index, _)| index).collect();
        assert_eq!(all.len(), keys.len(), "ни одна строка не потеряна");
    }

    #[test]
    fn random_keys_keep_their_order() {
        let keys: Vec<_> = (0..200_u64)
            .map(|number| format!("{:032X}", number.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
            .collect();
        let keys: Vec<_> = keys.iter().map(String::as_str).collect();
        assert_eq!(arrange(&keys), None);
        assert_eq!(arrange(&["Item_1", "Item_2"]), None);
    }

    #[test]
    fn ordinary_words_are_not_speakers() {
        let keys: Vec<_> = (1..60).map(|id| format!("Item_{id}_Name")).collect();
        let keys: Vec<_> = keys.iter().map(String::as_str).collect();
        let placed = arrange(&keys).expect("порядок виден");
        assert!(placed.iter().all(|(_, speaker)| speaker.is_none()));
        assert!(placed.iter().map(|(index, _)| *index).eq(0..keys.len()));
    }
}
