-- Обмен переводами. Таблица imported_packages так и не понадобилась: один и
-- тот же файл может подойти двум копиям игры, а у игры всегда один чужой перевод.
DROP TABLE imported_packages;

-- Перевод другого игрока, загруженный для игры из файла или каталога.
CREATE TABLE shared_packages (
    game_id        TEXT PRIMARY KEY REFERENCES games (id) ON DELETE CASCADE,
    package_sha256 TEXT NOT NULL CHECK (length(package_sha256) = 64),
    manifest_json  TEXT NOT NULL CHECK (json_valid(manifest_json)),
    -- Номер записи в каталоге; NULL, если перевод пришёл файлом.
    catalog_id     TEXT,
    -- Сколько строк игры нашлось в переводе и сколько их всего. NULL, если
    -- строки станут известны только во время игры.
    matched        INTEGER CHECK (matched >= 0),
    total          INTEGER CHECK (total >= 0),
    imported_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

-- Строки этого перевода. Английского текста в них нет, только его отпечаток,
-- поэтому они ждут здесь, пока игра не покажет такую же строку.
CREATE TABLE shared_strings (
    id              INTEGER PRIMARY KEY,
    game_id         TEXT NOT NULL REFERENCES shared_packages (game_id) ON DELETE CASCADE,
    resource        TEXT NOT NULL,
    string_key      TEXT NOT NULL,
    source_hash     TEXT NOT NULL CHECK (length(source_hash) = 32),
    -- NULL: этой строке чужой перевод больше не нужен.
    translated_text TEXT,
    is_reviewed     INTEGER NOT NULL DEFAULT 0 CHECK (is_reviewed IN (0, 1)),
    UNIQUE (game_id, source_hash, resource, string_key)
) STRICT;

-- Свои переводы, выложенные в каталог.
CREATE TABLE publications (
    game_id        TEXT PRIMARY KEY REFERENCES games (id) ON DELETE CASCADE,
    catalog_id     TEXT NOT NULL,
    title          TEXT NOT NULL,
    note           TEXT,
    package_sha256 TEXT NOT NULL CHECK (length(package_sha256) = 64),
    published_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
