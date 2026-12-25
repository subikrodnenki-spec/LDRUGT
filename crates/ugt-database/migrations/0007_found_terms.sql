-- Слова мира игры, которым перевод выбрала программа. В отличие от слов
-- пользователя они только подсказывают модели, а строки по ним не отмечаются.
ALTER TABLE glossary
    ADD COLUMN origin TEXT NOT NULL DEFAULT 'user' CHECK (origin IN ('user', 'found'));
