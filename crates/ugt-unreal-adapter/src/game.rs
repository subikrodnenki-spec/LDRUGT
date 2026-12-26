//! Архивы игры и то, где в них лежит текст.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use memchr::memmem;
use rayon::prelude::*;
use ugt_core::layout::{join, typical_width, visible_length, wrap};
use ugt_core::{
    BuiltFile, GameFiles, LocalizeError, Script, ScriptCounter, SourceString, StringId, TextFormat,
    TextResource, is_russian,
};
use ugt_font_engine::{BUNDLED, needs_russian, similar};

use crate::FEW_LINES;
use crate::asset::{Asset, Object, is_unreadable};
use crate::container::Container;
use crate::locres::{self, Locres};
use crate::loose::{self, Loose, is_service};
use crate::pak::{Pak, PakError};
use crate::properties::{Kind, visit};
use crate::talk;

/// Архив с переводом. Движок загружает его сам, а номер ставит его выше
/// остальных дополнений игры.
pub const PATCH: &str = "UGT_999_P.pak";

/// Почему игру нельзя перевести.
pub enum Problem {
    Read(ugt_core::InspectError),
    Reason(String),
}

impl From<Problem> for LocalizeError {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Read(error) => Self::Read(error),
            Problem::Reason(reason) => Self::Format {
                path: PathBuf::from(PATCH),
                reason,
            },
        }
    }
}

pub struct Game<'a> {
    files: &'a dyn GameFiles,
    /// Чем дальше архив в списке, тем он главнее.
    paks: Vec<Pak>,
    /// Хранилища ресурсов новых версий движка.
    containers: Vec<Container>,
}

/// Место движка в очереди дополнений: `…_2_P.pak` главнее, чем `…_P.pak`.
fn priority(path: &str) -> u32 {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some(name) = name.strip_suffix("_P.pak") else {
        return 0;
    };
    let number = name.rsplit_once('_').and_then(|(_, n)| n.parse().ok());
    number.unwrap_or(0_u32).saturating_add(1)
}

/// Принимает файл, номер строки, текст и того, кто его говорит.
type AddLine<'a> = dyn FnMut(&str, &str, &str, Option<String>) + 'a;

/// Архивы игры от главного к дополнениям. Перевод UGT сюда не входит.
pub fn sort_paks(mut paths: Vec<String>) -> Vec<String> {
    paths.retain(|path| path.ends_with(".pak") && !path.ends_with(PATCH));
    paths.sort_by_cached_key(|path| (priority(path), path.clone()));
    paths
}

impl<'a> Game<'a> {
    pub fn open(files: &'a dyn GameFiles, resources: &[TextResource]) -> Result<Self, Problem> {
        let paths = resources
            .iter()
            .filter(|resource| resource.format == TextFormat::UnrealArchive)
            .map(|resource| resource.relative_path.clone())
            .collect();
        let mut paks = Vec::new();
        for path in sort_paks(paths) {
            paks.push(Pak::open(files, &path).map_err(|error| problem(error, &path))?);
        }
        let mut containers = Vec::new();
        for resource in resources {
            let path = &resource.relative_path;
            if path.ends_with(".utoc") {
                let opened = Container::open(files, path);
                containers.push(opened.map_err(|error| problem(error, path))?);
            }
        }
        Ok(Self {
            files,
            paks,
            containers,
        })
    }

    /// Все файлы игры: если файл есть в нескольких архивах, один раз.
    fn names(&self) -> Vec<&str> {
        let names: HashSet<_> = self
            .paks
            .iter()
            .flat_map(|pak| pak.entries.keys().map(String::as_str))
            .filter(|name| !name.starts_with("Engine/"))
            .collect();
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort_unstable();
        names
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, Problem> {
        let mut paks = self.paks.iter().rev();
        let pak = paks
            .find(|pak| pak.entries.contains_key(name))
            .ok_or_else(|| Problem::Reason(format!("в архивах игры нет файла {name}")))?;
        pak.read(self.files, name)
            .map_err(|error| problem(error, &pak.path))
    }

    /// Файлы перевода `.locres` и их языки.
    fn locres(&self) -> Vec<(&str, &str)> {
        self.names()
            .into_iter()
            .filter(|name| name.ends_with(".locres") && name.contains("/Localization/"))
            .filter_map(|name| Some((name, name.rsplit('/').nth(1)?)))
            .collect()
    }

    pub fn languages(&self) -> Vec<String> {
        let mut languages: Vec<_> = self
            .locres()
            .into_iter()
            .map(|(_, language)| language.to_owned())
            .collect();
        languages.sort_unstable();
        languages.dedup();
        languages
    }

    /// Есть ли в игре настоящий русский язык, а не пустая заготовка.
    pub fn has_russian(&self) -> Result<bool, Problem> {
        let mut scripts = ScriptCounter::default();
        for (name, language) in self.locres() {
            if is_russian(language) {
                let bytes = self.read(name)?;
                for line in Locres::parse(&bytes).iter().flat_map(|file| &file.lines) {
                    scripts.add(&line.text);
                }
            }
        }
        Ok(scripts.main() == Some(Script::Cyrillic))
    }

    /// Все английские строки, которые видит игрок.
    pub fn strings(&self) -> Result<Vec<SourceString>, Problem> {
        Ok(self.text()?.strings)
    }

    /// Сколько строк в файлах перевода на английский.
    pub fn translated_lines(&self) -> Result<usize, Problem> {
        let mut count = 0;
        for (name, language) in self.locres() {
            if is_english(language) {
                count += Locres::parse(&self.read(name)?).map_or(0, |file| file.lines.len());
            }
        }
        Ok(count)
    }

    pub fn text(&self) -> Result<Text, Problem> {
        let resource = self
            .paks
            .first()
            .map(|pak| pak.path.clone())
            .unwrap_or_default();
        let mut strings = Vec::new();
        let mut scripts = ScriptCounter::default();
        let mut add = |file: &str, key: &str, text: &str, speaker: Option<String>| {
            scripts.add(text);
            if Script::of(text) != Some(Script::Latin) {
                return;
            }
            strings.push(SourceString {
                id: StringId {
                    resource: resource.clone(),
                    key: format!("{file}:{key}"),
                },
                text: text.to_owned(),
                context: speaker,
            });
        };
        // Тексты ресурсов, которые движок всё равно возьмёт из `.locres`.
        let mut covered = HashSet::new();
        for (name, language) in self.locres() {
            if !is_english(language) {
                continue;
            }
            let bytes = self.read(name)?;
            let file = Locres::parse(&bytes)
                .ok_or_else(|| Problem::Reason(format!("файл {name} записан незнакомо")))?;
            for section in file.lines.chunk_by(|a, b| a.section == b.section) {
                let keys: Vec<_> = section.iter().map(|line| line.key.as_str()).collect();
                let order = talk::arrange(&keys)
                    .unwrap_or_else(|| (0..keys.len()).map(|index| (index, None)).collect());
                for (index, speaker) in order {
                    let line = &section[index];
                    if !is_service(&line.text) {
                        let key = format!("{}/{}", line.section, line.key);
                        add(name, &key, &line.text, speaker);
                    }
                }
            }
            covered.extend(file.lines.into_iter().map(|line| (line.section, line.key)));
        }
        let is_enough = covered.len() >= FEW_LINES;
        let mut loose = Vec::new();
        for name in self.assets() {
            if !self.asset_strings(name, &covered, &mut add)? && !is_enough {
                loose.push(name);
            }
        }
        // Когда перевод на английский есть, в нём собран весь текст игры.
        if !is_enough {
            for line in self.loose(&loose)? {
                if covered.insert((line.section.clone(), line.key.clone())) {
                    add(&line.asset, &line.id(), &line.text, None);
                }
            }
        }
        Ok(Text { strings, scripts })
    }

    /// Текст ресурсов, у которых не записаны названия свойств.
    fn loose(&self, names: &[&str]) -> Result<Vec<Loose>, Problem> {
        let mut found: Vec<_> = names
            .par_iter()
            .filter(|name| loose::is_wanted(name))
            .map(|name| Ok(loose::lines(name, &self.read(&body_name(name))?)))
            .collect::<Result<Vec<_>, Problem>>()?;
        for container in &self.containers {
            let mut assets: Vec<_> = container
                .assets
                .iter()
                .filter(|asset| loose::is_wanted(&asset.name))
                .collect();
            // По порядку на диске чтение намного быстрее.
            assets.sort_unstable_by_key(|asset| asset.start);
            found.extend(
                assets
                    .par_iter()
                    .map(|asset| {
                        container
                            .lines(self.files, asset)
                            .map_err(|error| problem(error, &container.path))
                    })
                    .collect::<Result<Vec<_>, Problem>>()?,
            );
        }
        let mut found = found.concat();
        found.sort_unstable();
        Ok(found)
    }

    /// Письменности части текста из хранилищ: для проверки игры этого хватает,
    /// а чтение их целиком с медленного диска заняло бы несколько минут.
    pub fn sample(&self) -> Result<ScriptCounter, Problem> {
        const MOST_BYTES: usize = 1 << 30;
        const PORTION: usize = 256;
        let mut scripts = ScriptCounter::default();
        let mut left = MOST_BYTES;
        for container in &self.containers {
            let mut assets: Vec<_> = container
                .assets
                .iter()
                .filter(|asset| loose::is_wanted(&asset.name))
                .collect();
            assets.sort_by_cached_key(|asset| (!loose::is_likely(&asset.name), asset.start));
            for portion in assets.chunks(PORTION) {
                let lines = portion
                    .par_iter()
                    .map(|asset| container.lines(self.files, asset))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|error| problem(error, &container.path))?;
                for line in lines.concat() {
                    scripts.add(&line.text);
                }
                let size = portion.iter().map(|asset| asset.size).sum();
                left = left.saturating_sub(size);
                if left == 0 || scripts.total() >= FEW_LINES * 10 {
                    return Ok(scripts);
                }
            }
        }
        Ok(scripts)
    }

    /// Ресурсы, в которых может быть текст.
    fn assets(&self) -> Vec<&str> {
        let names = self.names();
        let known: HashSet<_> = names.iter().copied().collect();
        names
            .iter()
            .copied()
            .filter(|name| {
                name.strip_suffix(".uasset").is_some_and(|stem| {
                    known.contains(format!("{stem}.uexp").as_str())
                        && !known.contains(format!("{stem}.ubulk").as_str())
                        && !is_other_language(stem, &known)
                })
            })
            .collect()
    }

    fn asset_strings(
        &self,
        name: &str,
        covered: &HashSet<(String, String)>,
        add: &mut AddLine<'_>,
    ) -> Result<bool, Problem> {
        let header = self.read(name)?;
        if is_unreadable(&header) {
            return Ok(false);
        }
        // Описание короткое, и по нему видно, стоит ли читать содержимое.
        let has = |word: &[u8]| memmem::find(&header, word).is_some();
        if !has(b"TextProperty") && !has(b"StrProperty") && !has(b"StringTable") {
            return Ok(true);
        }
        let body = self.read(&body_name(name))?;
        let Some(asset) = Asset::parse(&header, &body) else {
            return Ok(true);
        };
        for (index, object) in asset.objects.iter().enumerate() {
            let width = line_width(&asset, object);
            let mut found = Vec::new();
            let mut columns: HashMap<String, (usize, usize)> = HashMap::new();
            visit(&asset, object, &mut |line| {
                let column = match line.kind {
                    Kind::Text { section, key } => {
                        if covered.contains(&(section.to_owned(), key.to_owned())) {
                            return None;
                        }
                        None
                    }
                    Kind::Plain { column } => {
                        let (phrases, all) = columns.entry(column.to_owned()).or_default();
                        *phrases += usize::from(is_phrase(line.text));
                        *all += usize::from(!line.text.is_empty());
                        Some(column.to_owned())
                    }
                };
                if !is_service(line.text) {
                    found.push((line.key.to_owned(), line.text.to_owned(), column));
                }
                None
            });
            for (key, text, column) in found {
                let is_text = column.is_none_or(|column| {
                    let (phrases, all) = columns[&column];
                    // Простая строка бывает и служебной. Столбец с текстом для
                    // игрока видно по тому, что в нём много целых фраз.
                    phrases * 10 >= all * 3
                });
                if is_text {
                    add(
                        name,
                        &format!("{index}/{key}"),
                        &without_breaks(&text, width),
                        None,
                    );
                }
            }
        }
        Ok(true)
    }

    /// Архив с переводом. `None`, если переводить нечего.
    pub fn build(
        &self,
        translations: &HashMap<StringId, String>,
    ) -> Result<Option<BuiltFile>, Problem> {
        let mut by_file: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
        for (id, text) in translations {
            if let Some((file, key)) = id.key.split_once(':') {
                by_file.entry(file).or_default().insert(key, text);
            }
        }
        if by_file.is_empty() {
            return Ok(None);
        }
        let mut result = BTreeMap::new();
        let mut new_lines = Vec::new();
        for (name, lines) in by_file {
            let (ids, lines): (HashMap<_, _>, HashMap<_, _>) = lines
                .into_iter()
                .partition(|(key, _)| key.starts_with(loose::MARK));
            new_lines.extend(
                ids.into_iter()
                    .filter_map(|(id, text)| loose::new_line(id, text)),
            );
            if lines.is_empty() {
                continue;
            }
            let broken = || Problem::Reason(format!("файл {name} не удалось собрать"));
            if name.ends_with(".locres") {
                let bytes = self.read(name)?;
                let file = Locres::parse(&bytes).ok_or_else(broken)?;
                let bytes = file.replace(&mut |line| {
                    let key = format!("{}/{}", line.section, line.key);
                    lines.get(key.as_str()).map(|text| (*text).to_owned())
                });
                result.insert(name.to_owned(), bytes.ok_or_else(broken)?);
                continue;
            }
            let (header, body) = (self.read(name)?, self.read(&body_name(name))?);
            let asset = Asset::parse(&header, &body).ok_or_else(broken)?;
            let changed: Vec<_> = asset
                .objects
                .iter()
                .enumerate()
                .map(|(index, object)| {
                    let width = line_width(&asset, object);
                    visit(&asset, object, &mut |line| {
                        let text = *lines.get(format!("{index}/{}", line.key).as_str())?;
                        Some(if line.text.contains('\n') {
                            wrap(text, width).concat().join("\n")
                        } else {
                            text.to_owned()
                        })
                    })
                })
                .collect();
            let (header, new_body) = asset.rebuild(&changed).ok_or_else(broken)?;
            result.insert(name.to_owned(), header);
            result.insert(body_name(name), new_body);
        }
        self.fonts(&mut result)?;

        let base = self
            .paks
            .first()
            .ok_or_else(|| Problem::Reason("в игре не нашлось ни одного архива".to_owned()))?;
        if !new_lines.is_empty() {
            new_lines.sort_unstable();
            let bytes = locres::create(&new_lines).ok_or_else(|| {
                Problem::Reason("файл с переводом получился слишком большим".to_owned())
            })?;
            for path in self.new_files(&base.path) {
                result.insert(path, bytes.clone());
            }
        }
        let folder = Path::new(&base.path)
            .parent()
            .map(|folder| folder.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let bytes = base.create(&result).ok_or_else(|| {
            Problem::Reason("архив с переводом получился слишком большим".to_owned())
        })?;
        Ok(Some(BuiltFile {
            relative_path: format!("{folder}/{PATCH}"),
            bytes,
        }))
    }

    /// Куда положить текст, для которого в игре нет файла перевода. Язык игры
    /// остаётся английским, а русский нужен там, где игра сама берёт язык
    /// Windows.
    fn new_files(&self, base: &str) -> Vec<String> {
        let content = base
            .rsplit_once("/Paks/")
            .map_or("", |(content, _)| content);
        let path = |language: &str, name: &str| {
            format!("{content}/Localization/Game/{language}/{name}.locres")
        };
        if self.locres().is_empty() {
            return vec![path("en", "Game"), path("ru", "Game")];
        }
        let own = path("en", "Game");
        let is_taken = self.paks.iter().any(|pak| pak.entries.contains_key(&own));
        vec![if is_taken { path("en", "UGT") } else { own }]
    }

    /// Шрифты без русских букв заменяются похожими.
    fn fonts(&self, result: &mut BTreeMap<String, Vec<u8>>) -> Result<(), Problem> {
        for name in self.names() {
            let is_font = [".ufont", ".ttf", ".otf"]
                .iter()
                .any(|extension| name.to_ascii_lowercase().ends_with(extension));
            if !is_font {
                continue;
            }
            if let Some(family) = needs_russian(&self.read(name)?) {
                let similar = similar(&format!("{name} {family}"));
                if let Some((_, font)) = BUNDLED.iter().find(|(file, _)| *file == similar) {
                    result.insert(name.to_owned(), font.to_vec());
                }
            }
        }
        Ok(())
    }

    /// Изменился ли в архиве с переводом только текст.
    pub fn is_same(&self, patch: &Game<'_>) -> Result<bool, Problem> {
        for name in patch.names() {
            if name.ends_with(".uexp") {
                continue;
            }
            let is_new = name.ends_with(".locres")
                && !self.paks.iter().any(|pak| pak.entries.contains_key(name));
            if is_new {
                if Locres::parse(&patch.read(name)?).is_none() {
                    return Ok(false);
                }
                continue;
            }
            let (old, new) = (self.read(name)?, patch.read(name)?);
            let same = if name.ends_with(".locres") {
                blank_locres(&old).is_some_and(|old| blank_locres(&new) == Some(old))
            } else if name.ends_with(".uasset") {
                let body = body_name(name);
                let (old_body, new_body) = (self.read(&body)?, patch.read(&body)?);
                blank_asset(&old, &old_body)
                    .is_some_and(|old| blank_asset(&new, &new_body) == Some(old))
            } else {
                BUNDLED.iter().any(|(_, font)| *font == new.as_slice())
            };
            if !same {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Текст игры и письменности всех её строк, а не только английских.
pub struct Text {
    pub strings: Vec<SourceString>,
    pub scripts: ScriptCounter,
}

/// Ширина окна в знаках, если по тексту её не определить.
const WIDTH: usize = 50;

/// Самые длинные строки там, где разработчик расставил переносы сам.
fn line_width(asset: &Asset<'_>, object: &Object) -> usize {
    let mut lengths = Vec::new();
    visit(asset, object, &mut |line| {
        if line.text.contains('\n') {
            lengths.extend(line.text.lines().map(|line| visible_length(line.trim())));
        }
        None
    });
    typical_width(lengths, WIDTH)
}

/// Цельные фразы вместо разрезанных переносами: так перевод получается точнее.
fn without_breaks(text: &str, width: usize) -> String {
    if text.contains('\n') {
        join(text.lines().map(str::trim_end), width)
    } else {
        text.to_owned()
    }
}

const BLANK: &str = "-";

fn blank_locres(bytes: &[u8]) -> Option<Vec<u8>> {
    Locres::parse(bytes)?.replace(&mut |_| Some(BLANK.to_owned()))
}

fn blank_asset(header: &[u8], body: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let asset = Asset::parse(header, body)?;
    let changed: Vec<_> = asset
        .objects
        .iter()
        .map(|object| visit(&asset, object, &mut |_| Some(BLANK.to_owned())))
        .collect();
    asset.rebuild(&changed)
}

fn body_name(name: &str) -> String {
    format!("{}.uexp", name.trim_end_matches(".uasset"))
}

fn problem(error: PakError, path: &str) -> Problem {
    match error {
        PakError::Read(error) => Problem::Read(error),
        PakError::Encrypted => Problem::Reason(
            "разработчик зашифровал архивы игры, а такую защиту LDRUGT не обходит".to_owned(),
        ),
        PakError::Unknown => Problem::Reason(format!(
            "архив {path} повреждён или записан необычным способом"
        )),
    }
}

fn is_english(language: &str) -> bool {
    let language = language.to_ascii_lowercase();
    language == "en" || language.starts_with("en-") || language.starts_with("en_")
}

const LANGUAGES: [&str; 27] = [
    "de", "es", "fr", "it", "ja", "jp", "ko", "kr", "pl", "pt", "pt_br", "ptbr", "ru", "tr", "cs",
    "nl", "zh", "zh_cn", "zh_tw", "zh_ch", "zh_hans", "zh_hant", "cn", "tw", "sc", "tc", "ar",
];

/// `GameTextDE`, рядом с которым есть `GameTextEN`: английский текст уже взят
/// из соседа, а этот файл игра в английском не показывает.
fn is_other_language(stem: &str, known: &HashSet<&str>) -> bool {
    LANGUAGES.iter().any(|language| {
        let Some(start) = stem.len().checked_sub(language.len()) else {
            return false;
        };
        stem.get(start..)
            .is_some_and(|end| end.replace('-', "_").eq_ignore_ascii_case(language))
            && ["EN", "en", "En"].iter().any(|english| {
                known.contains(format!("{}{english}.uasset", &stem[..start]).as_str())
            })
    })
}

/// Два слова или больше.
fn is_phrase(text: &str) -> bool {
    !is_service(text)
        && text
            .split_whitespace()
            .filter(|word| word.chars().any(char::is_alphabetic))
            .count()
            >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_patches_win_and_own_archive_is_skipped() {
        let paths = [
            "a/X_P.pak",
            "a/X_2_P.pak",
            "a/X.pak",
            "a/UGT_999_P.pak",
            "a/X_1_P.pak",
        ];
        let sorted = sort_paks(paths.map(str::to_owned).to_vec());
        assert_eq!(
            sorted,
            ["a/X.pak", "a/X_P.pak", "a/X_1_P.pak", "a/X_2_P.pak"]
        );
    }

    #[test]
    fn service_names_are_not_words() {
        for text in ["Start", "Save the world!", "New game (100%)"] {
            assert!(!is_service(text), "{text}");
        }
        for text in ["UI_Start", "/Game/Maps/Town", "Item02", "123"] {
            assert!(is_service(text), "{text}");
        }
    }

    #[test]
    fn neighbour_in_another_language_is_skipped() {
        let known = HashSet::from(["a/TextEN.uasset", "a/TextDE.uasset", "a/Code.uasset"]);
        assert!(is_other_language("a/TextDE", &known));
        assert!(is_other_language("a/TextZH_CN", &known));
        assert!(!is_other_language("a/TextEN", &known));
        assert!(!is_other_language("a/Code", &known));
    }
}
