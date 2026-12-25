-- Сканер: новые движки и форматы, полный отчёт об анализе игры.
--
-- Списки допустимых движков и форматов больше не дублируются в базе: они
-- растут с каждым новым адаптером, и их проверяет код (Engine, TextFormat).
-- Внешние ключи на время миграций отключены, поэтому таблицы можно пересоздать.

CREATE TABLE new_games (
    id           TEXT PRIMARY KEY,
    title        TEXT NOT NULL CHECK (length(trim(title)) > 0),
    install_path TEXT NOT NULL COLLATE NOCASE UNIQUE,
    exe_path     TEXT NOT NULL,
    engine       TEXT NOT NULL,
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
INSERT INTO new_games SELECT id, title, install_path, exe_path, engine, created_at FROM games;
DROP TABLE games;
ALTER TABLE new_games RENAME TO games;

CREATE TABLE new_assets (
    id              TEXT PRIMARY KEY,
    game_version_id TEXT NOT NULL REFERENCES game_versions (id) ON DELETE CASCADE,
    relative_path   TEXT NOT NULL COLLATE NOCASE,
    format          TEXT NOT NULL,
    sha256          TEXT NOT NULL CHECK (length(sha256) = 64),
    size_bytes      INTEGER NOT NULL CHECK (size_bytes >= 0),
    UNIQUE (game_version_id, relative_path)
) STRICT;
INSERT INTO new_assets
    SELECT id, game_version_id, relative_path, format, sha256, size_bytes FROM assets;
DROP TABLE assets;
ALTER TABLE new_assets RENAME TO assets;

ALTER TABLE game_versions ADD COLUMN report_json TEXT CHECK (json_valid(report_json));
