-- Персонажи игры: по ним перевод не путает мужской и женский род.
CREATE TABLE characters (
    game_id     TEXT NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    -- Имя так, как оно написано в игре.
    name        TEXT NOT NULL CHECK (length(trim(name)) > 0),
    translation TEXT,
    -- NULL: из текста игры род не понятен.
    gender      TEXT CHECK (gender IN ('woman', 'man')),
    origin      TEXT NOT NULL DEFAULT 'found' CHECK (origin IN ('found', 'user')),
    PRIMARY KEY (game_id, name)
) STRICT;

-- Кто главный герой, если пользователь это указал.
ALTER TABLE games
    ADD COLUMN hero_gender TEXT CHECK (hero_gender IN ('woman', 'man'));
