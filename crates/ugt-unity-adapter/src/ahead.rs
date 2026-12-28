//! Текст, который игра покажет сама: надписи сцен, таблицы языков, описания
//! предметов и фразы, записанные прямо в коде. Менять эти файлы нельзя, зато перевести их текст можно ещё до
//! запуска, и во время игры ждать его не придётся.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use rayon::prelude::*;
use regex::Regex;
use sha2::{Digest, Sha256};
use ugt_asset_extractor::loose::{self, Format, language};
use ugt_asset_extractor::unity::scripts::{self, Found, LanguageTable, Object};
use ugt_asset_extractor::unity::speech;
use ugt_asset_extractor::{dotnet, has_english_words};
use ugt_core::{InspectError, LIVE_RESOURCE, ScriptCounter, SourceString, StringId};

/// Компоненты, которые рисуют текст. Их первая строка и есть надпись.
const LABELS: [&str; 4] = ["TextMeshProUGUI", "TextMeshPro", "Text", "TextMesh"];
/// Скрипты самой Unity и плагинов: строки в них игрок не увидит.
const SERVICE: [&str; 24] = [
    "ActionAnim",
    "ActionsManager",
    "ActivationTrack",
    "AnimationTrack",
    "AudioTrack",
    "Button",
    "CinemachineBlenderSettings",
    "CinemachineTrack",
    "EventTrigger",
    "HardwareJoystickMap",
    "HardwareJoystickTemplateMap",
    "InputActionAsset",
    "InputManager",
    "Localize",
    "PlayerInput",
    "Slider",
    "SoundBank",
    "StandaloneInputModule",
    "TMP_FontAsset",
    "TMP_Settings",
    "TMP_SpriteAsset",
    "TMP_StyleSheet",
    "Toggle",
    "VisualEffectAsset",
];
/// Объекты `Adventure Creator`, текст которых уже собран в общей таблице реплик
/// на всех языках. В самих объектах остаются черновики автора на его языке.
const SPOKEN: [&str; 5] = [
    "ActionSpeech",
    "InventoryManager",
    "SettingsManager",
    "SpeechPlayableClip",
    "SpeechTrack",
];
const MAX_DEPTH: usize = 8;
/// Код самой игры. Рядом лежат библиотеки, в них текста для игрока нет.
const CODE: &str = "Managed/Assembly-CSharp.dll";
/// Пропуск в готовой фразе: «Delivery in XXX days».
static BLANK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:X{3,}|Y{3,}|Z{3,})\b").expect("выражение проверено тестами")
});

/// Английский текст из файлов Unity, без повторов.
pub fn strings(root: &Path, data: &Path) -> Result<Vec<SourceString>, InspectError> {
    let mut paths = Vec::new();
    let data = root.join(data);
    collect(&data, 0, &mut paths)?;
    paths.sort_unstable();
    let files: Vec<(String, Found)> = paths
        .par_iter()
        .filter_map(|path| match scripts::read(path) {
            Ok(found) => {
                let name = path.strip_prefix(&data).unwrap_or(path);
                Some((name.to_string_lossy().replace('\\', "/"), found))
            }
            // Этот текст мод всё равно увидит во время игры.
            Err(reason) => {
                tracing::debug!(file = %path.display(), %reason, "файл Unity не прочитан");
                None
            }
        })
        .collect();
    let mut texts = Texts::default();
    texts.fill(&files);
    texts.add_code(&data.join(CODE));
    tracing::info!(
        files = files.len(),
        strings = texts.found.len(),
        "текст Unity прочитан"
    );
    Ok(texts.found)
}

/// Условие или команда сценария: `Var.Story >= 3`, `@back id:Room`.
static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:@[a-z]\w*(?:\s|$)|[\w.#\[\]]+\s*(?:[=!<>]=|[-+*/]?=|[<>])\s*[\w.\x22-]+\s*$|\w+(?:\.\w+)+\s*$)")
        .expect("выражение проверено тестами")
});

/// Файлы с объектами: `level3`, `*.assets`, `data.unity3d` и бандлы.
fn collect(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) -> Result<(), InspectError> {
    for entry in fs::read_dir(folder).map_err(InspectError::at(folder))? {
        let entry = entry.map_err(InspectError::at(folder))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let kind = entry.file_type().map_err(InspectError::at(&path))?;
        if kind.is_dir() {
            let is_code = ["managed", "plugins", "il2cpp_data", "monobleedingedge"];
            if depth < MAX_DEPTH && !is_code.contains(&name.as_str()) {
                collect(&path, depth + 1, found)?;
            }
        } else if kind.is_file() {
            let level = name.strip_prefix("level");
            let is_scene = level.is_some_and(|number| number.bytes().all(|b| b.is_ascii_digit()));
            let is_data = [".assets", ".bundle", ".unity3d", ".ab"]
                .iter()
                .any(|end| name.ends_with(end));
            if is_scene || is_data {
                found.push(path);
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Texts {
    found: Vec<SourceString>,
    seen: HashSet<String>,
    /// Реплики, вместо которых игра покажет английские: их перевод не нужен.
    foreign: HashSet<String>,
}

impl Texts {
    fn fill(&mut self, files: &[(String, Found)]) {
        let classes: HashMap<_, _> = files
            .iter()
            .flat_map(|(_, found)| &found.scripts)
            .map(|(id, class)| (id, class.as_str()))
            .collect();
        let class_of = |object: &Object| classes.get(&object.script).copied().unwrap_or_default();
        for lines in speeches(files) {
            self.foreign.extend(foreign(lines));
        }
        // Сначала надписи: их видно в меню сразу после запуска.
        for (file, found) in files {
            for object in &found.objects {
                if LABELS.contains(&class_of(object))
                    && let Some(text) = object.texts.first()
                    && !is_code(text)
                {
                    self.add(text, file);
                }
            }
        }
        for (file, found) in files {
            for object in &found.objects {
                if let Some(table) = &object.table {
                    for text in english(table) {
                        self.add(text, file);
                    }
                }
            }
            for lines in found.objects.iter().filter_map(|it| it.speech.as_deref()) {
                let Some(place) = english_place(lines) else {
                    continue;
                };
                for text in lines.iter().flat_map(|line| spoken(&line[place])) {
                    if !is_code(text) {
                        self.add(text, file);
                    }
                }
            }
            for (name, text) in &found.documents {
                for text in document(name, text) {
                    self.add(&text, name);
                }
            }
        }
        let has_speech = speeches(files).any(|lines| english_place(lines).is_some());
        for (file, found) in files {
            for object in &found.objects {
                let class = class_of(object);
                if LABELS.contains(&class)
                    || SERVICE.contains(&class)
                    || (has_speech && SPOKEN.contains(&class))
                {
                    continue;
                }
                let scene = format!("{file}/{class}");
                for text in object.texts.iter().filter(|text| is_phrase(text)) {
                    self.add(text, &scene);
                }
            }
        }
    }

    /// Текст из кода идёт последним: среди него бывают и сообщения для
    /// разработчика. Куски с пробелом на краю игра склеивает с другими, и такой
    /// строки целиком она никогда не покажет.
    fn add_code(&mut self, path: &Path) {
        // У игр с кодом IL2CPP этого файла нет.
        let Ok(bytes) = fs::read(path) else { return };
        match dotnet::strings(&bytes) {
            Ok(found) => {
                for text in found {
                    if text.trim() == text
                        && !text.starts_with(char::is_lowercase)
                        && is_phrase(&text)
                    {
                        self.add(&text, CODE);
                    }
                }
            }
            Err(reason) => tracing::debug!(%reason, "код игры не прочитан"),
        }
    }

    fn add(&mut self, text: &str, scene: &str) {
        // Вместо `XXX` игра сама подставит число или имя, как и вместо `{0}`.
        let text = &*BLANK.replace_all(text, "{$0}");
        if !has_english_words(text)
            || self.foreign.contains(text)
            || !self.seen.insert(text.to_owned())
        {
            return;
        }
        self.found.push(SourceString {
            // Тот же номер строка получит, когда её пришлёт мод.
            id: StringId {
                resource: LIVE_RESOURCE.to_owned(),
                key: format!("{:x}", Sha256::digest(text)),
            },
            text: text.to_owned(),
            context: Some(scene.to_owned()),
        });
    }
}

fn speeches(files: &[(String, Found)]) -> impl Iterator<Item = &[speech::Line]> {
    files
        .iter()
        .flat_map(|(_, found)| &found.objects)
        .filter_map(|object| object.speech.as_deref())
}

/// Каким по счёту в каждой реплике стоит английский текст. Названия языков
/// игра хранит по-разному, поэтому он узнаётся по словам.
fn english_place(lines: &[speech::Line]) -> Option<usize> {
    let count = lines.first()?.len();
    (0..count)
        .filter_map(|place| {
            let mut words = ScriptCounter::default();
            for line in lines {
                words.add(&line[place]);
            }
            Some((words.english_lead()?, place))
        })
        .max()
        .map(|(_, place)| place)
}

/// Реплики на остальных языках. Одинаковые с английскими («No!») остаются.
fn foreign(lines: &[speech::Line]) -> HashSet<String> {
    let Some(place) = english_place(lines) else {
        return HashSet::new();
    };
    let english: HashSet<_> = lines.iter().map(|line| line[place].as_str()).collect();
    let others = lines.iter().flatten().map(String::as_str);
    others
        .filter(|text| !english.contains(text))
        .map(str::to_owned)
        .collect()
}

/// Делит реплику так, как её покажет `Adventure Creator`: `[break]` начинает
/// новую надпись, а паузы и смену лица игрок не видит. Реплику с переменной
/// или меткой самой игры соберёт игра, и переведётся она во время игры.
fn spoken(line: &str) -> Vec<&str> {
    static UNSEEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\[(?:break|continue|hold|wait(?::[^\]]*)?|expression:[^\]]*)\]")
            .expect("выражение проверено тестами")
    });
    static VARIABLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[\w+(?::[^\]]*)?\]").expect("выражение проверено тестами"));
    let parts = UNSEEN.split(line).map(str::trim);
    parts
        .filter(|part| !part.is_empty() && !VARIABLE.is_match(part))
        .collect()
}

fn english(table: &LanguageTable) -> impl Iterator<Item = &str> {
    let place = table
        .languages
        .iter()
        .position(|name| language::of_name(name) == Some(language::Language::English));
    table
        .terms
        .iter()
        .filter_map(move |(_, texts)| texts.get(place?).map(String::as_str))
}

/// Файл локализации, который разработчик вложил в ресурсы игры.
fn document(name: &str, text: &str) -> Vec<String> {
    let format = match text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .chars()
        .next()
    {
        Some('{' | '[') => Format::Json,
        Some('<') => Format::Xml,
        _ => Format::Csv,
    };
    let entries = loose::read(format, name, text.as_bytes()).unwrap_or_default();
    // Настройки бывают в тех же форматах, но на текст они не похожи.
    if language::of_path(name).is_none() && !language::looks_english(&entries) {
        return Vec::new();
    }
    entries.into_iter().map(|entry| entry.text).collect()
}

/// Предложение или название, а не служебное имя.
fn is_phrase(text: &str) -> bool {
    const COMMON: [&str; 36] = [
        "the", "a", "an", "and", "you", "your", "to", "of", "is", "are", "for", "with", "this",
        "that", "have", "not", "will", "can", "it", "be", "my", "we", "they", "from", "by", "but",
        "if", "in", "on", "at", "no", "all", "i", "me", "what", "do",
    ];
    /// Короткую строку по частым словам не проверить: «Cash Counter».
    const LONG: usize = 6;
    let words: Vec<_> = text
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|word| !word.is_empty())
        .collect();
    // Одно такое слово найдётся и во французской фразе: «me», «on».
    let common = words
        .iter()
        .filter(|word| COMMON.contains(&word.to_lowercase().as_str()))
        .count();
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    words.len() > 1
        && text.trim().contains(' ')
        && !is_code(text)
        && !text.lines().all(|line| COMMAND.is_match(line))
        && !text.chars().any(|c| c.is_alphabetic() && !c.is_ascii())
        && letters * 10 >= text.chars().filter(|c| !c.is_whitespace()).count() * 6
        && (words.len() < LONG || common * LONG >= words.len())
}

fn is_code(text: &str) -> bool {
    /// Имя ролика, звука или картинки: «Intro 02.webm».
    static FILE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^[^\n]*\w\.(?:webm|mp4|mov|avi|wav|ogg|mp3|png|jpe?g|tga|psd|fbx|prefab|unity|json|xml|txt|asset)$")
            .expect("выражение проверено тестами")
    });
    FILE.is_match(text)
        || [
            ", Version=",
            ", Assembly-CSharp",
            ", UnityEngine",
            ", mscorlib",
            "://",
            "Assets/",
            "();",
            "#pragma",
            "Lorem ipsum",
        ]
        .iter()
        .any(|mark| text.contains(mark))
        || matches!(
            text,
            "New Text" | "Enter text..." | "Option A" | "Option B" | "Option C"
        )
}

#[cfg(test)]
mod tests {
    use ugt_asset_extractor::unity::samples;

    use super::*;

    #[test]
    fn labels_come_first_and_service_names_are_left_out() {
        let dir = tempfile::tempdir().expect("временная папка");
        let data = dir.path().join("Quest_Data");
        fs::create_dir_all(data.join("Managed")).expect("папка создана");
        let write = |name: &str, bytes| fs::write(data.join(name), bytes).expect("файл пишется");
        write(
            "level0",
            samples::scene(&[
                (
                    "Npc",
                    &["You shall not pass", "npc_guard", "Привет and hello"],
                ),
                ("TextMeshProUGUI", &["Play"]),
                ("Button", &["Load the next level"]),
                ("Text", &["Play"]),
            ]),
        );
        write(
            "resources.assets",
            samples::language_table(
                &[("German", "de"), ("English", "en")],
                &[
                    ("a", &["Zurück", "Back"]),
                    ("b", &["In XXX Tagen", "In XXX days"]),
                ],
            ),
        );
        write("level1.resS", b"UnityFS".to_vec());
        let code = [
            "Gold Axe",
            "axe_1",
            "You found ",
            "loading failed again",
            "Play",
        ];
        write(CODE, dotnet::sample(&code));
        let found = strings(dir.path(), Path::new("Quest_Data")).expect("папка читается");
        let texts: Vec<_> = found.iter().map(|string| string.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Play",
                "Back",
                "In {XXX} days",
                "You shall not pass",
                "Gold Axe"
            ]
        );
        assert!(
            found
                .iter()
                .all(|string| string.id.resource == LIVE_RESOURCE)
        );
    }

    #[test]
    fn only_english_lines_of_the_game_with_many_languages_are_taken() {
        let dir = tempfile::tempdir().expect("временная папка");
        let write = |name: &str, bytes| {
            fs::write(dir.path().join(name), bytes).expect("файл пишется");
        };
        // Автор писал то по-итальянски, то по-английски.
        write(
            "resources.assets",
            samples::speech(&[
                (
                    "La porta non si apre",
                    &[
                        "La porta non si apre",
                        "The door is locked",
                        "Die Tür ist zu",
                    ],
                ),
                (
                    "Where are you?[break] What was that?",
                    &[
                        "Dove sei?",
                        "Where are you?[break] What was that?",
                        "Wo bist du?",
                    ],
                ),
                (
                    "Raccogli [var:3] fiori",
                    &[
                        "Raccogli [var:3] fiori",
                        "Pick [var:3] of the flowers",
                        "Pflücke sie",
                    ],
                ),
                ("No!", &["No!", "No!", "Nein!"]),
                (
                    "Usa la leva[nextPage]Corri",
                    &[
                        "Usa la leva[nextPage]Corri",
                        "Use the lever[nextPage]Run",
                        "Hebel",
                    ],
                ),
            ]),
        );
        write(
            "level0",
            samples::scene(&[
                (
                    "ActionSpeech",
                    &["Prendi questo fiore", "La porta non si apre"],
                ),
                ("Npc", &["Look at this", "Dove sei?"]),
                ("HardwareJoystickMap", &["Pro Flight Stick"]),
            ]),
        );
        let found = strings(dir.path(), Path::new("")).expect("папка читается");
        let texts: Vec<_> = found.iter().map(|string| string.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "The door is locked",
                "Where are you?",
                "What was that?",
                "No!",
                "Look at this"
            ]
        );
    }

    #[test]
    fn phrases_are_told_from_code_and_other_languages() {
        for text in [
            "Cash Counter",
            "I'm not here to fight you today",
            "Wait... what?",
            "Speed = 10 and more",
            "Mr. Smith < you",
        ] {
            assert!(is_phrase(text), "{text}");
        }
        for text in [
            "Healing",
            "UnityEngine.Object, UnityEngine",
            "Je ne suis pas venu ici pour me battre",
            "Schöne Grüße",
            "0 0 0 1 rgb",
            "Var.Story_Main == 905",
            "Item.Milk >= 1\nVar.HP < 10",
            "Nani.Main_004.Change\nVar.Salt = 1",
            "@back 9 id:HCG26",
            "Intro Viaggio Past.webm",
        ] {
            assert!(!is_phrase(text), "{text}");
        }
    }
}
