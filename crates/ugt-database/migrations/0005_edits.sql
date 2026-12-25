-- История правок в редакторе: по ней отменяется последнее действие.
CREATE TABLE edit_steps (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    game_id    TEXT NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    -- Что сделал пользователь, его словами: «правка», «проверено».
    label      TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
CREATE INDEX idx_edit_steps_game ON edit_steps (game_id);

-- Каким был перевод строки до этого действия.
CREATE TABLE edit_changes (
    step_id         INTEGER NOT NULL REFERENCES edit_steps (id) ON DELETE CASCADE,
    string_id       TEXT NOT NULL REFERENCES strings (id) ON DELETE CASCADE,
    -- NULL: перевода не было.
    translated_text TEXT,
    origin          TEXT CHECK (origin IN ('model', 'user', 'import')),
    status          TEXT CHECK (status IN ('draft', 'reviewed', 'rejected')),
    issue           TEXT,
    PRIMARY KEY (step_id, string_id),
    CHECK ((translated_text IS NULL) = (origin IS NULL)),
    CHECK ((translated_text IS NULL) = (status IS NULL))
) STRICT;
CREATE INDEX idx_edit_changes_string ON edit_changes (string_id);

-- Строка памяти по месту в игре: редактор меняет её вместе с переводом.
CREATE INDEX idx_memory_game_key ON translation_memory (game_id, string_key);
