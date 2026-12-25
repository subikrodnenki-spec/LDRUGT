-- Установка перевода знает задачу, которая её сделала: из задачи видно,
-- чем закончилась установка и сколько строк переведено.
ALTER TABLE installed_packages
    ADD COLUMN job_id TEXT REFERENCES localization_jobs (id) ON DELETE SET NULL;
