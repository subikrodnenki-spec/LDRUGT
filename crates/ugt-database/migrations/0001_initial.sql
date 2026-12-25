-- Начальная структура базы UGT.
-- Номера записей: UUID в виде текста. Даты: UTC, ISO 8601.

CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL CHECK (json_valid(value_json)),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE TABLE games (
    id           TEXT PRIMARY KEY,
    title        TEXT NOT NULL CHECK (length(trim(title)) > 0),
    install_path TEXT NOT NULL COLLATE NOCASE UNIQUE,
    exe_path     TEXT NOT NULL,
    engine       TEXT NOT NULL CHECK (engine IN ('unity', 'unknown')),
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

-- Одна запись на каждую сборку игры: после патча появляется новая.
CREATE TABLE game_versions (
    id                 TEXT PRIMARY KEY,
    game_id            TEXT NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    fingerprint        TEXT NOT NULL,
    game_version       TEXT,
    engine_version     TEXT,
    scripting_backend  TEXT CHECK (scripting_backend IN ('mono', 'il2cpp')),
    architecture       TEXT CHECK (architecture IN ('x86', 'x64')),
    support_mode       TEXT NOT NULL CHECK (support_mode IN ('files', 'plugin', 'none')),
    unsupported_reason TEXT,
    has_anticheat      INTEGER NOT NULL CHECK (has_anticheat IN (0, 1)),
    is_online          INTEGER NOT NULL CHECK (is_online IN (0, 1)),
    has_russian        INTEGER NOT NULL CHECK (has_russian IN (0, 1)),
    scanned_at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (game_id, fingerprint),
    -- Режим плагина запрещён для сетевых игр и игр с античитом.
    CHECK (support_mode <> 'plugin' OR (has_anticheat = 0 AND is_online = 0)),
    -- Если перевести нельзя, причина обязательна.
    CHECK (support_mode <> 'none' OR unsupported_reason IS NOT NULL)
) STRICT;

CREATE TABLE assets (
    id              TEXT PRIMARY KEY,
    game_version_id TEXT NOT NULL REFERENCES game_versions (id) ON DELETE CASCADE,
    relative_path   TEXT NOT NULL COLLATE NOCASE,
    format          TEXT NOT NULL CHECK (format IN ('json', 'xml', 'csv', 'unity_string_table')),
    sha256          TEXT NOT NULL CHECK (length(sha256) = 64),
    size_bytes      INTEGER NOT NULL CHECK (size_bytes >= 0),
    UNIQUE (game_version_id, relative_path)
) STRICT;

CREATE TABLE strings (
    id                TEXT PRIMARY KEY,
    asset_id          TEXT NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    -- Постоянное место строки в ресурсе, а не её содержимое.
    string_key        TEXT NOT NULL,
    source_text       TEXT NOT NULL,
    source_sha256     TEXT NOT NULL CHECK (length(source_sha256) = 64),
    context           TEXT,
    placeholders_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(placeholders_json)),
    formatting_json   TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(formatting_json)),
    max_length        INTEGER CHECK (max_length > 0),
    duplicate_of      TEXT REFERENCES strings (id) ON DELETE SET NULL,
    UNIQUE (asset_id, string_key)
) STRICT;
CREATE INDEX idx_strings_source ON strings (source_sha256);
CREATE INDEX idx_strings_duplicate ON strings (duplicate_of);

CREATE TABLE models (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    version      TEXT NOT NULL,
    source_lang  TEXT NOT NULL,
    target_lang  TEXT NOT NULL,
    path         TEXT NOT NULL,
    sha256       TEXT NOT NULL CHECK (length(sha256) = 64),
    size_bytes   INTEGER NOT NULL CHECK (size_bytes >= 0),
    license      TEXT NOT NULL,
    installed_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (name, version)
) STRICT;

CREATE TABLE translations (
    id              TEXT PRIMARY KEY,
    string_id       TEXT NOT NULL REFERENCES strings (id) ON DELETE CASCADE,
    target_lang     TEXT NOT NULL,
    translated_text TEXT NOT NULL,
    origin          TEXT NOT NULL CHECK (origin IN ('model', 'user', 'import')),
    status          TEXT NOT NULL CHECK (status IN ('draft', 'reviewed', 'rejected')),
    -- Что не так со строкой (потеряна переменная, слишком длинная); NULL, если всё в порядке.
    issue           TEXT,
    model_id        TEXT REFERENCES models (id) ON DELETE SET NULL,
    created_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (string_id, target_lang)
) STRICT;
CREATE INDEX idx_translations_status ON translations (status);
CREATE INDEX idx_translations_model ON translations (model_id);

-- Общая память переводов для всех игр. Переживает удаление игры.
CREATE TABLE translation_memory (
    id                TEXT PRIMARY KEY,
    source_text       TEXT NOT NULL,
    normalized_source TEXT NOT NULL,
    translated_text   TEXT NOT NULL,
    source_lang       TEXT NOT NULL,
    target_lang       TEXT NOT NULL,
    context           TEXT,
    game_id           TEXT REFERENCES games (id) ON DELETE SET NULL,
    string_key        TEXT,
    model_version     TEXT,
    origin            TEXT NOT NULL CHECK (origin IN ('model', 'user', 'import')),
    status            TEXT NOT NULL CHECK (status IN ('draft', 'reviewed', 'rejected')),
    usage_count       INTEGER NOT NULL DEFAULT 0 CHECK (usage_count >= 0),
    created_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
CREATE INDEX idx_memory_lookup
    ON translation_memory (source_lang, target_lang, normalized_source, status);
-- Один и тот же перевод одной строки игры хранится один раз. Записи без игры
-- не ограничены: при удалении игр их тексты могут совпасть.
CREATE UNIQUE INDEX idx_memory_game_string
    ON translation_memory (game_id, string_key, source_lang, target_lang, source_text, translated_text)
    WHERE game_id IS NOT NULL AND string_key IS NOT NULL;

CREATE TABLE glossary (
    id          TEXT PRIMARY KEY,
    -- NULL: термин из общего словаря.
    game_id     TEXT REFERENCES games (id) ON DELETE CASCADE,
    source_term TEXT NOT NULL CHECK (length(trim(source_term)) > 0),
    -- NULL: термин не переводится.
    translation TEXT,
    note        TEXT,
    created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
CREATE UNIQUE INDEX idx_glossary_term
    ON glossary (coalesce(game_id, ''), source_term COLLATE NOCASE);
CREATE INDEX idx_glossary_game ON glossary (game_id);

CREATE TABLE font_profiles (
    id              TEXT PRIMARY KEY,
    game_version_id TEXT NOT NULL REFERENCES game_versions (id) ON DELETE CASCADE,
    font_name       TEXT NOT NULL,
    has_cyrillic    INTEGER NOT NULL CHECK (has_cyrillic IN (0, 1)),
    missing_chars   TEXT NOT NULL DEFAULT '',
    fallback_font   TEXT,
    UNIQUE (game_version_id, font_name)
) STRICT;

CREATE TABLE localization_jobs (
    id              TEXT PRIMARY KEY,
    game_version_id TEXT NOT NULL REFERENCES game_versions (id) ON DELETE CASCADE,
    mode            TEXT NOT NULL CHECK (mode IN ('files', 'plugin')),
    state           TEXT NOT NULL CHECK (state IN (
        'idle', 'scanning', 'analyzing', 'extracting', 'translating', 'analyzing_fonts', 'building',
        'validating', 'backing_up', 'installing', 'completed', 'failed', 'cancelled')),
    progress_done   INTEGER NOT NULL DEFAULT 0 CHECK (progress_done >= 0),
    progress_total  INTEGER NOT NULL DEFAULT 0 CHECK (progress_total >= 0),
    error_message   TEXT,
    started_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    finished_at     TEXT,
    CHECK (state <> 'failed' OR error_message IS NOT NULL)
) STRICT;
CREATE INDEX idx_jobs_version ON localization_jobs (game_version_id);

CREATE TABLE build_artifacts (
    id            TEXT PRIMARY KEY,
    job_id        TEXT NOT NULL REFERENCES localization_jobs (id) ON DELETE CASCADE,
    relative_path TEXT NOT NULL COLLATE NOCASE,
    sha256        TEXT NOT NULL CHECK (length(sha256) = 64),
    size_bytes    INTEGER NOT NULL CHECK (size_bytes >= 0),
    UNIQUE (job_id, relative_path)
) STRICT;

-- Игру нельзя удалить из базы, пока на неё ссылаются копия или установка:
-- иначе пропали бы сведения, нужные для возврата оригинала.
CREATE TABLE backups (
    id              TEXT PRIMARY KEY,
    game_version_id TEXT NOT NULL REFERENCES game_versions (id) ON DELETE RESTRICT,
    directory       TEXT NOT NULL UNIQUE,
    created_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    restored_at     TEXT
) STRICT;
CREATE INDEX idx_backups_version ON backups (game_version_id);

CREATE TABLE backup_files (
    backup_id        TEXT NOT NULL REFERENCES backups (id) ON DELETE CASCADE,
    relative_path    TEXT NOT NULL COLLATE NOCASE,
    -- modified: файл игры изменён, есть копия; created: файл создан приложением.
    kind             TEXT NOT NULL CHECK (kind IN ('modified', 'created')),
    original_sha256  TEXT CHECK (length(original_sha256) = 64),
    installed_sha256 TEXT CHECK (length(installed_sha256) = 64),
    PRIMARY KEY (backup_id, relative_path),
    CHECK ((kind = 'modified') = (original_sha256 IS NOT NULL))
) STRICT;

CREATE TABLE installed_packages (
    id              TEXT PRIMARY KEY,
    game_version_id TEXT NOT NULL REFERENCES game_versions (id) ON DELETE RESTRICT,
    backup_id       TEXT NOT NULL UNIQUE REFERENCES backups (id) ON DELETE RESTRICT,
    mode            TEXT NOT NULL CHECK (mode IN ('files', 'plugin')),
    installed_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    uninstalled_at  TEXT
) STRICT;
-- На одну сборку игры может быть установлен только один перевод одновременно.
CREATE UNIQUE INDEX idx_installed_active
    ON installed_packages (game_version_id) WHERE uninstalled_at IS NULL;

CREATE TABLE imported_packages (
    id             TEXT PRIMARY KEY,
    game_id        TEXT REFERENCES games (id) ON DELETE SET NULL,
    file_name      TEXT NOT NULL,
    package_sha256 TEXT NOT NULL UNIQUE CHECK (length(package_sha256) = 64),
    manifest_json  TEXT NOT NULL CHECK (json_valid(manifest_json)),
    is_compatible  INTEGER NOT NULL CHECK (is_compatible IN (0, 1)),
    imported_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
CREATE INDEX idx_imported_game ON imported_packages (game_id);
