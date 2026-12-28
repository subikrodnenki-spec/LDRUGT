//! Реплики `Adventure Creator`. Этот плагин хранит в одном объекте все фразы
//! игры сразу на всех языках.

use std::collections::HashMap;

use super::reader::Reader;
use super::scripts::{string, string_list};

/// Реплика на всех языках: сначала то, что написал автор игры (язык бывает
/// любым и даже разным), потом переводы. У всех реплик игры их поровну.
pub type Line = Vec<String>;

/// Меньше реплик в игре не бывает, а случайное совпадение возможно.
const FEWEST: usize = 3;
/// Видов реплик в плагине чуть больше десяти.
const MOST_KINDS: usize = 32;

/// Читает реплики, если объект состоит из них. Поля вокруг в каждой версии
/// плагина свои, а эти идут подряд во всех: текст, пометка, вид, переводы.
pub fn lines(start: &Reader<'_>) -> Option<Vec<Line>> {
    let mut reader = start.clone();
    let mut lines: Vec<Line> = Vec::new();
    while reader.left() > 16 {
        let mut ahead = reader.clone();
        match line(&mut ahead) {
            Some(found) => {
                lines.push(found);
                reader = ahead;
            }
            None => {
                reader.take(4).ok()?;
            }
        }
    }
    // На реплику бывают похожи и настройки перед ними, но языков в них меньше.
    let mut counts: HashMap<usize, usize> = HashMap::new();
    for line in &lines {
        *counts.entry(line.len()).or_default() += 1;
    }
    let (languages, _) = counts
        .into_iter()
        .max_by_key(|(size, count)| (*count, *size))?;
    lines.retain(|line| line.len() == languages);
    (lines.len() >= FEWEST).then_some(lines)
}

fn line(reader: &mut Reader<'_>) -> Option<Line> {
    let mut line = vec![string(reader).filter(|text| is_readable(text))?];
    string(reader).filter(|note| note.is_empty() || is_readable(note))?;
    reader.size().ok().filter(|kind| *kind <= MOST_KINDS)?;
    let translations = string_list(reader).filter(|list| !list.is_empty())?;
    if !translations
        .iter()
        .all(|text| text.is_empty() || is_readable(text))
    {
        return None;
    }
    line.extend(translations);
    Some(line)
}

fn is_readable(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
}

#[cfg(all(test, feature = "samples"))]
mod tests {
    use crate::unity::{samples, scripts};

    fn read(lines: &[(&str, &[&str])]) -> scripts::Object {
        let dir = tempfile::tempdir().expect("временная папка");
        let path = dir.path().join("speech.assets");
        std::fs::write(&path, samples::speech(lines)).expect("файл пишется");
        let mut found = scripts::read(&path).expect("файл читается");
        found.objects.remove(0)
    }

    #[test]
    fn lines_are_read_in_all_languages() {
        let object = read(&[
            ("È chiusa!", &["È chiusa!", "It's locked!"]),
            ("Hello", &["Ciao", "Hello"]),
            ("Vieni", &["Vieni", ""]),
        ]);
        let lines = object.speech.expect("реплики узнаны");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], ["È chiusa!", "È chiusa!", "It's locked!"]);
        assert_eq!(lines[2], ["Vieni", "Vieni", ""]);
        assert!(object.texts.is_empty());
    }

    #[test]
    fn a_couple_of_similar_records_is_not_speech() {
        let object = read(&[("Open the door", &["a", "b"]), ("Close it", &["c", "d"])]);
        assert!(object.speech.is_none());
        assert!(object.texts.contains(&"Open the door".to_owned()));
    }
}
