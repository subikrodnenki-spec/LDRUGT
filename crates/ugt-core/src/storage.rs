use std::path::PathBuf;

use thiserror::Error;

use crate::{
    Backup, Cast, Character, Game, GameId, JobState, Origin, Recalled, ReviewStatus, Rules,
    ScanReport, SourceString, Term,
};

/// Ошибка хранилища в терминах приложения, без деталей конкретной базы.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("игра из папки «{}» уже добавлена", .0.display())]
    GameAlreadyAdded(PathBuf),
    #[error("такой игры нет в списке")]
    GameNotFound,
    #[error("такой строки больше нет: игра могла обновиться. Откройте страницу заново")]
    StringNotFound,
    #[error("в пути «{}» есть символы, которые нельзя сохранить", .0.display())]
    UnsupportedPath(PathBuf),
    #[error("в базе данных повреждена запись: {0}")]
    CorruptedRecord(String),
    #[error("ошибка базы данных")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Хранилище игр пользователя.
pub trait GameRepository {
    /// Все игры, по алфавиту.
    fn list_games(&self) -> Result<Vec<Game>, StorageError>;

    /// Добавляет игру вместе с результатом анализа.
    fn add_game(&self, report: &ScanReport) -> Result<Game, StorageError>;

    /// Последний сохранённый анализ игры.
    fn game_report(&self, id: GameId) -> Result<ScanReport, StorageError>;
}

/// Номер сборки игры в хранилище.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionId(pub String);

/// Номер задачи русификации.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobId(pub String);

/// Сохранённый перевод строки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTranslation {
    pub text: String,
    /// Что не так со строкой, если что-то не так.
    pub issue: Option<String>,
    /// Модель, которая только что перевела строку. `None`: перевод уже есть в
    /// памяти или его написал человек.
    pub model: Option<String>,
    pub origin: Origin,
    pub status: ReviewStatus,
}

/// Перевод, установленный в игру.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub id: String,
    /// Сборка игры, на которую он ставился.
    pub version: VersionId,
    pub backup: Backup,
}

/// Всё, что нужно сохранять во время русификации.
pub trait LocalizationStore: Send + Sync {
    fn game(&self, id: GameId) -> Result<Game, StorageError>;

    /// Последняя сборка игры.
    fn current_version(&self, game: GameId) -> Result<(VersionId, ScanReport), StorageError>;

    /// Сохраняет новую сборку. Если такая уже была, возвращает её.
    fn save_version(&self, game: GameId, report: &ScanReport) -> Result<VersionId, StorageError>;

    /// Что было известно об этой сборке при проверке.
    fn version_report(&self, version: &VersionId) -> Result<ScanReport, StorageError>;

    /// Сборка, на которую перевод ставили последний раз, даже если он уже убран.
    fn last_translated(&self, game: GameId) -> Result<Option<VersionId>, StorageError>;

    /// Строки этой сборки из файлов игры.
    fn version_strings(&self, version: &VersionId) -> Result<Vec<SourceString>, StorageError>;

    /// После обновления игры те же строки оказались на новом месте: переводы и
    /// правки остаются за ними. Пары: какой строка была и какой стала.
    fn move_translations(
        &self,
        game: GameId,
        moved: &[(&SourceString, &SourceString)],
    ) -> Result<(), StorageError>;

    /// Переносит в новую сборку строки, которые мод прислал в прежней.
    fn copy_live_strings(&self, from: &VersionId, to: &VersionId) -> Result<(), StorageError>;

    fn start_job(&self, version: &VersionId) -> Result<JobId, StorageError>;

    /// `error` обязателен для состояния `Failed`.
    fn update_job(
        &self,
        job: &JobId,
        state: JobState,
        error: Option<&str>,
    ) -> Result<(), StorageError>;

    fn save_strings(
        &self,
        version: &VersionId,
        strings: &[SourceString],
    ) -> Result<(), StorageError>;

    /// Ищет готовые переводы. Подходит перевод той же строки той же игры или
    /// проверенный человеком перевод того же текста с тем же контекстом. Если
    /// для игры загружен перевод другого игрока, он важнее черновиков модели,
    /// но не правок пользователя.
    ///
    /// `best`: лучшая модель из имеющихся. Черновики остальных больше не
    /// годятся. Правок пользователя это не касается. `None`: годятся любые.
    fn recall(
        &self,
        game: GameId,
        strings: &[SourceString],
        best: Option<&str>,
    ) -> Result<Vec<Option<Recalled>>, StorageError>;

    /// Отмечает, что переводы другого игрока этим строкам не подходят: больше
    /// они не предлагаются.
    fn skip_shared(&self, game: GameId, strings: &[&SourceString]) -> Result<(), StorageError>;

    /// Последние удачные переводы этой игры, от старых к новым: по ним модель
    /// узнаёт, как здесь переводятся слова.
    fn known_translations(
        &self,
        game: GameId,
        best: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, String)>, StorageError>;

    /// Кто есть в игре: персонажи, найденные раньше, и главный герой.
    fn cast(&self, game: GameId) -> Result<Cast, StorageError>;

    /// Словарь игры вместе с общим и допустимая длина строк.
    fn rules(&self, game: GameId) -> Result<Rules, StorageError>;

    /// Запоминает найденных персонажей. Правки пользователя не меняются.
    fn save_characters(&self, game: GameId, characters: &[Character]) -> Result<(), StorageError>;

    /// Запоминает найденные слова мира игры. Слова пользователя не меняются.
    fn save_found_terms(&self, game: GameId, terms: &[Term]) -> Result<(), StorageError>;

    /// Сохраняет переводы. Правки пользователя не меняются.
    fn save_translations(
        &self,
        game: GameId,
        version: &VersionId,
        translations: &[(&SourceString, StoredTranslation)],
    ) -> Result<(), StorageError>;

    /// Переводы строк, которые UGT заранее взял из файлов этой сборки: текст и
    /// его перевод. Строки, присланные модом, сюда не входят.
    fn ready_translations(
        &self,
        version: &VersionId,
    ) -> Result<Vec<(String, String)>, StorageError>;

    /// Строки этой сборки, которые мод присылал во время игры.
    fn live_strings(&self, version: &VersionId) -> Result<Vec<SourceString>, StorageError>;

    /// Запоминает строки, которые игра покажет через мод. Все они должны лежать
    /// в [`LIVE_RESOURCE`](crate::LIVE_RESOURCE).
    fn save_live_strings(
        &self,
        version: &VersionId,
        strings: &[SourceString],
    ) -> Result<(), StorageError>;

    /// Сохраняет перевод строки, которую мод прислал во время игры.
    fn save_live_translation(
        &self,
        game: GameId,
        version: &VersionId,
        string: &SourceString,
        translation: StoredTranslation,
    ) -> Result<(), StorageError>;

    /// Записывает установку. Вызывается до изменения файлов игры, чтобы после
    /// сбоя посреди установки игру можно было вернуть.
    fn save_installation(
        &self,
        version: &VersionId,
        job: &JobId,
        backup: &Backup,
    ) -> Result<Installation, StorageError>;

    fn installation(&self, game: GameId) -> Result<Option<Installation>, StorageError>;

    /// Отмечает, что оригинал возвращён.
    fn finish_installation(&self, installation: &Installation) -> Result<(), StorageError>;
}
