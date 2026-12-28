-- Каталог переводов LDRUGT для Supabase: переводы, оценки и жалобы.
--
-- Как поставить: в панели Supabase открыть SQL Editor, вставить этот файл
-- целиком и нажать Run. Запускать повторно можно: данные не пропадут.
--
-- Как это защищено. Ключ, который лежит в программе, виден всем, поэтому прямого
-- доступа к таблицам у него нет. Программа может вызвать только функции, которые
-- разрешены в конце файла, и каждая сама проверяет, что ей прислали.
--
-- Жалобы хозяин каталога читает в самой программе, на вкладке «Каталог». Кто
-- хозяин, записано в таблице catalog_owners.
--
-- Как спрятать чужой перевод: Table Editor, таблица catalog, поле hidden = true.
-- Как удалить совсем: удалить строку там же, файл удалится вместе с ней.

begin;

create table if not exists public.catalog (
    id          uuid primary key default gen_random_uuid(),
    -- Отпечаток тайного ключа автора. Аккаунтов нет: у кого ключ, тот и автор.
    author_hash bytea not null,
    title       text not null check (char_length(title) between 1 and 100),
    author      text check (char_length(author) between 1 and 100),
    note        text check (char_length(note) between 1 and 500),
    based_on    text check (char_length(based_on) between 1 and 100),
    engine      text not null check (engine ~ '^[a-z0-9_]{1,40}$'),
    steam_id    bigint check (steam_id > 0),
    fingerprint text not null check (char_length(fingerprint) between 1 and 128),
    lines       integer not null check (lines between 1 and 5000000),
    reviewed    integer not null check (reviewed between 0 and lines),
    ugt_version text not null check (ugt_version ~ '^[0-9A-Za-z.+-]{1,40}$'),
    size_bytes  integer not null,
    sha256      text not null,
    downloads   bigint not null default 0,
    hidden      boolean not null default false,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now()
);
create index if not exists catalog_by_time on public.catalog (updated_at desc);
create index if not exists catalog_by_author on public.catalog (author_hash);

-- Сами файлы лежат отдельно, чтобы список открывался быстро.
create table if not exists public.catalog_files (
    id      uuid primary key references public.catalog (id) on delete cascade,
    package bytea not null check (octet_length(package) between 100 and 4194304)
);
-- Файл уже сжат, второй раз сжимать его незачем.
alter table public.catalog_files alter column package set storage external;

-- Кто и когда выкладывал: только чтобы остановить спам. Вместо адреса хранится
-- его отпечаток, и живёт он сутки.
create table if not exists public.catalog_visits (
    address_hash bytea,
    at           timestamptz not null default now()
);
-- Что делали: publish, rate или report. target: какой перевод оценили.
alter table public.catalog_visits add column if not exists kind text not null default 'publish';
alter table public.catalog_visits add column if not exists target uuid;
create index if not exists catalog_visits_by_time on public.catalog_visits (at);

-- Случайная добавка: без неё адрес можно было бы подобрать по отпечатку.
create table if not exists public.catalog_salt (
    only_one boolean primary key default true check (only_one),
    salt     text not null default gen_random_uuid()::text || gen_random_uuid()::text
);
insert into public.catalog_salt default values on conflict do nothing;

-- Оценки. Один человек оценивает перевод один раз, но может передумать.
create table if not exists public.catalog_votes (
    catalog_id uuid not null references public.catalog (id) on delete cascade,
    voter_hash bytea not null,
    stars      smallint not null check (stars between 1 and 5),
    at         timestamptz not null default now(),
    primary key (catalog_id, voter_hash)
);

-- Жалобы. Кто пожаловался, не записывается.
create table if not exists public.catalog_reports (
    id             uuid primary key default gen_random_uuid(),
    title          text not null check (char_length(title) between 1 and 200),
    message        text not null check (char_length(message) between 10 and 2000),
    engine         text not null check (engine ~ '^[a-z0-9_]{1,40}$'),
    engine_version text check (char_length(engine_version) between 1 and 60),
    steam_id       bigint check (steam_id > 0),
    fingerprint    text check (char_length(fingerprint) between 1 and 128),
    -- Какой перевод стоит, словами. catalog_id: если он взят из каталога.
    translation    text not null check (char_length(translation) between 1 and 300),
    catalog_id     uuid references public.catalog (id) on delete set null,
    ugt_version    text not null check (ugt_version ~ '^[0-9A-Za-z.+-]{1,40}$'),
    size_bytes     integer not null default 0,
    created_at     timestamptz not null default now()
);
create index if not exists catalog_reports_by_time on public.catalog_reports (created_at desc);
create index if not exists catalog_reports_by_entry on public.catalog_reports (catalog_id);

-- Ответ на жалобу. reporter_hash: отпечаток тайного ключа того, кто пожаловался,
-- по нему его программа находит ответ. Хозяину каталога он не показывается.
-- closed: хозяин убрал жалобу, но ответ на неё ещё не прочитан.
alter table public.catalog_reports
    add column if not exists reporter_hash bytea,
    add column if not exists answer text check (char_length(answer) between 1 and 1000),
    add column if not exists answered_at timestamptz,
    add column if not exists seen_at timestamptz,
    add column if not exists closed boolean not null default false;
create index if not exists catalog_reports_by_reporter
    on public.catalog_reports (reporter_hash) where answer is not null;

create table if not exists public.catalog_report_pictures (
    report_id uuid not null references public.catalog_reports (id) on delete cascade,
    number    smallint not null check (number between 0 and 2),
    picture   bytea not null check (octet_length(picture) between 100 and 1000000),
    primary key (report_id, number)
);
alter table public.catalog_report_pictures alter column picture set storage external;

-- Кто видит жалобы и может прятать переводы.
create table if not exists public.catalog_owners (
    author_hash bytea primary key
);

alter table public.catalog enable row level security;
alter table public.catalog_files enable row level security;
alter table public.catalog_visits enable row level security;
alter table public.catalog_salt enable row level security;
alter table public.catalog_votes enable row level security;
alter table public.catalog_reports enable row level security;
alter table public.catalog_report_pictures enable row level security;
alter table public.catalog_owners enable row level security;
revoke all on public.catalog, public.catalog_files, public.catalog_visits, public.catalog_salt,
    public.catalog_votes, public.catalog_reports, public.catalog_report_pictures,
    public.catalog_owners
    from public, anon, authenticated;

-- Дальше сначала вспомогательные функции: программа вызвать их не может.

create or replace function public.catalog_hash(p_key text) returns bytea
language sql immutable set search_path = '' as $$
    select sha256(convert_to(coalesce(p_key, ''), 'UTF8'))
$$;

create or replace function public.catalog_check_key(p_key text) returns void
language plpgsql immutable set search_path = '' as $$
begin
    if coalesce(char_length(p_key), 0) not between 32 and 200 then
        raise exception 'bad_request';
    end if;
end $$;

create or replace function public.catalog_check_owner(p_key text) returns void
language plpgsql stable set search_path = '' as $$
begin
    if not exists (
        select from public.catalog_owners where author_hash = public.catalog_hash(p_key)
    ) then
        raise exception 'not_owner';
    end if;
end $$;

-- Управляющие знаки и знаки, которые меняют направление письма.
create or replace function public.catalog_has_unseen(p_text text) returns boolean
language sql immutable set search_path = '' as $$
    select coalesce(p_text ~ '[\u0001-\u0009\u000B-\u001F\u007F-\u009F\u200B-\u200F\u2028-\u202E\u2060-\u206F\uFEFF]', false)
$$;

-- Останавливает спам: не больше p_each с одного адреса и p_all от всех за сутки.
-- С p_same ещё и не больше p_same с одного адреса для одного перевода.
create or replace function public.catalog_visit(
    p_kind text, p_each integer, p_all integer, p_target uuid default null,
    p_same integer default null
) returns void
language plpgsql set search_path = '' as $$
declare
    headers json := nullif(current_setting('request.headers', true), '')::json;
    address text := coalesce(headers ->> 'cf-connecting-ip', headers ->> 'x-forwarded-for');
    visitor bytea;
begin
    -- Пишут по одному: иначе ограничения можно обойти одновременными запросами.
    perform pg_advisory_xact_lock(847201);
    delete from public.catalog_visits where at < now() - interval '1 day';
    if address is not null then
        visitor := public.catalog_hash((select salt from public.catalog_salt) || address);
    end if;
    if (select count(*) from public.catalog_visits
            where kind = p_kind and address_hash = visitor) >= p_each
        or (select count(*) from public.catalog_visits where kind = p_kind) >= p_all
        or (select count(*) from public.catalog_visits
            where kind = p_kind and address_hash = visitor and target = p_target) >= p_same then
        raise exception 'too_often';
    end if;
    insert into public.catalog_visits (address_hash, kind, target)
    values (visitor, p_kind, p_target);
end $$;

-- Все переводы, которые видны игрокам, их оценки и место в списке.
--
-- Рейтинг считается так, будто у перевода уже есть пять оценок по 3,5. Поэтому
-- одна пятёрка не обгоняет сотню четвёрок. Порядок: лучший по рейтингу, новый без
-- оценок, второй по рейтингу, ещё один новый и так далее. Перевод, который за две
-- недели никто не оценил, уступает своё место новым и уходит в конец.
create or replace function public.catalog_ranked()
returns table (id uuid, votes bigint, rating numeric, place bigint, turn integer)
language sql stable set search_path = '' as $$
    with rated as (
        select catalog.id, catalog.created_at, count(voted.stars) as votes,
            avg(voted.stars) as rating,
            (17.5 + coalesce(sum(voted.stars), 0)) / (5 + count(voted.stars)) as weight,
            case when count(voted.stars) > 0 then 0
                when catalog.created_at > now() - interval '14 days' then 1
                else 2 end as turn
        from public.catalog left join public.catalog_votes as voted
            on voted.catalog_id = catalog.id
        where not catalog.hidden
        group by catalog.id
    )
    select rated.id, rated.votes, round(rated.rating, 1),
        row_number() over (
            partition by rated.turn
            order by case when rated.turn = 0 then rated.weight end desc,
                rated.votes desc, rated.created_at desc, rated.id
        ), rated.turn
    from rated
$$;

-- Один перевод так, как его показывает программа.
create or replace function public.catalog_row(
    p_entry public.catalog, p_votes bigint, p_rating numeric, p_me bytea
) returns json
language sql stable set search_path = '' as $$
    select json_build_object(
        'id', p_entry.id, 'title', p_entry.title, 'author', p_entry.author,
        'note', p_entry.note, 'basedOn', p_entry.based_on, 'engine', p_entry.engine,
        'steamId', p_entry.steam_id, 'lines', p_entry.lines, 'reviewed', p_entry.reviewed,
        'sizeBytes', p_entry.size_bytes, 'sha256', p_entry.sha256,
        'downloads', p_entry.downloads, 'updatedAt', p_entry.updated_at,
        'mine', p_entry.author_hash = p_me,
        'votes', p_votes, 'rating', p_rating,
        'myStars', (select stars from public.catalog_votes
            where catalog_id = p_entry.id and voter_hash = p_me)
    )
$$;

-- Список переводов. p_key помогает узнать свои. Места считаются только среди
-- найденных: у каждой игры свой лучший перевод. reports: сколько жалоб ждут
-- ответа, видно только хозяину каталога.
create or replace function public.catalog_search(
    p_key text, p_search text, p_offset integer, p_limit integer
) returns json
language plpgsql stable security definer set search_path = '' as $$
declare
    wanted text := lower(trim(coalesce(p_search, '')));
    me     bytea := public.catalog_hash(p_key);
begin
    return (
        with found as (
            select entry, ranked.votes, ranked.rating, ranked.turn = 2 as is_last,
                2 * row_number() over (partition by ranked.turn order by ranked.place)
                    - (ranked.turn = 0)::integer as spot
            from public.catalog as entry join public.catalog_ranked() as ranked using (id)
            where wanted = '' or strpos(lower(entry.title), wanted) > 0
        ), page as (
            select * from found order by is_last, spot
            offset greatest(coalesce(p_offset, 0), 0)
            limit least(greatest(coalesce(p_limit, 20), 1), 50)
        )
        select json_build_object(
            'total', (select count(*) from found),
            'rows', coalesce((
                select json_agg(public.catalog_row(page.entry, page.votes, page.rating, me)
                    order by is_last, spot) from page
            ), '[]'::json),
            'reports', case when exists (
                select from public.catalog_owners where author_hash = me
            ) then (select count(*) from public.catalog_reports where answer is null) end
        )
    );
end $$;

-- Сведения об одном переводе.
create or replace function public.catalog_entry(p_key text, p_id uuid) returns json
language plpgsql stable security definer set search_path = '' as $$
declare
    answer json;
begin
    select public.catalog_row(entry, ranked.votes, ranked.rating, public.catalog_hash(p_key))
        into answer
        from public.catalog as entry join public.catalog_ranked() as ranked using (id)
        where entry.id = p_id;
    if answer is null then
        raise exception 'not_found';
    end if;
    return answer;
end $$;

-- Ставит или меняет оценку. Свой перевод оценить нельзя.
create or replace function public.catalog_rate(p_key text, p_id uuid, p_stars integer) returns json
language plpgsql security definer set search_path = '' as $$
declare
    me bytea := public.catalog_hash(p_key);
begin
    perform public.catalog_check_key(p_key);
    if p_stars is null or p_stars not between 1 and 5
        or exists (select from public.catalog where id = p_id and author_hash = me) then
        raise exception 'bad_request';
    end if;
    if not exists (select from public.catalog where id = p_id and not hidden) then
        raise exception 'not_found';
    end if;
    -- Новый тайный ключ придумать легко, поэтому считаются и адреса.
    perform public.catalog_visit('rate', 60, 5000, p_id, 6);
    insert into public.catalog_votes (catalog_id, voter_hash, stars) values (p_id, me, p_stars)
    on conflict (catalog_id, voter_hash) do update set stars = excluded.stars, at = now();
    return public.catalog_entry(p_key, p_id);
end $$;

-- Файл перевода. Заодно считает, сколько раз его взяли.
create or replace function public.catalog_download(p_id uuid) returns json
language plpgsql security definer set search_path = '' as $$
declare
    answer json;
begin
    update public.catalog set downloads = downloads + 1 where id = p_id and not hidden;
    if not found then
        raise exception 'not_found';
    end if;
    select json_build_object(
        'sha256', catalog.sha256,
        'package', translate(encode(files.package, 'base64'), E'\n', '')
    ) into answer
    from public.catalog join public.catalog_files as files using (id)
    where catalog.id = p_id;
    return answer;
end $$;

-- Выкладывает перевод или обновляет свой. Возвращает его номер.
create or replace function public.catalog_publish(
    p_key text, p_id uuid, p_title text, p_author text, p_note text, p_based_on text,
    p_engine text, p_steam_id bigint, p_fingerprint text, p_lines integer,
    p_reviewed integer, p_ugt_version text, p_package text
) returns json
language plpgsql security definer set search_path = '' as $$
declare
    me      bytea := public.catalog_hash(p_key);
    file    bytea;
    own     uuid;
begin
    perform public.catalog_check_key(p_key);
    if public.catalog_has_unseen(concat(p_title, p_author, p_note, p_based_on))
        or strpos(p_title || coalesce(p_author, '') || coalesce(p_based_on, ''), E'\n') > 0 then
        raise exception 'bad_request';
    end if;
    -- Файл в таком виде на треть больше.
    if char_length(p_package) > 5700000 then
        raise exception 'too_big';
    end if;
    file := decode(p_package, 'base64');
    if octet_length(file) > 4194304 then
        raise exception 'too_big';
    end if;
    if octet_length(file) < 100 or substr(file, 1, 4) <> '\x504b0304'::bytea then
        raise exception 'bad_request';
    end if;

    perform public.catalog_visit('publish', 30, 500);

    select id into own from public.catalog where id = p_id and author_hash = me for update;
    if own is null and (select count(*) from public.catalog where author_hash = me) >= 100 then
        raise exception 'too_many';
    end if;
    -- На бесплатном тарифе в базу помещается 500 МБ.
    if (select coalesce(sum(size_bytes), 0) from public.catalog where id is distinct from own)
        + octet_length(file) > 350000000 then
        raise exception 'full';
    end if;

    if own is null then
        insert into public.catalog (
            author_hash, title, author, note, based_on, engine, steam_id, fingerprint,
            lines, reviewed, ugt_version, size_bytes, sha256
        ) values (
            me, p_title, p_author, p_note, p_based_on, p_engine, p_steam_id, p_fingerprint,
            p_lines, p_reviewed, p_ugt_version, octet_length(file), encode(sha256(file), 'hex')
        ) returning id into own;
        insert into public.catalog_files (id, package) values (own, file);
    else
        update public.catalog set
            title = p_title, author = p_author, note = p_note, based_on = p_based_on,
            engine = p_engine, steam_id = p_steam_id, fingerprint = p_fingerprint,
            lines = p_lines, reviewed = p_reviewed, ugt_version = p_ugt_version,
            size_bytes = octet_length(file), sha256 = encode(sha256(file), 'hex'),
            updated_at = now()
        where id = own;
        update public.catalog_files set package = file where id = own;
    end if;
    return json_build_object('id', own);
end $$;

-- Убирает свой перевод.
create or replace function public.catalog_remove(p_key text, p_id uuid) returns json
language plpgsql security definer set search_path = '' as $$
begin
    delete from public.catalog
    where id = p_id and author_hash = public.catalog_hash(p_key);
    if not found then
        raise exception 'not_found';
    end if;
    return json_build_object('id', p_id);
end $$;

-- Принимает жалобу. p_pictures: до трёх картинок JPEG в base64.
create or replace function public.catalog_report(
    p_key text, p_title text, p_message text, p_engine text, p_engine_version text,
    p_steam_id bigint, p_fingerprint text, p_translation text, p_catalog_id uuid,
    p_ugt_version text, p_pictures text[]
) returns json
language plpgsql security definer set search_path = '' as $$
declare
    pictures text[] := coalesce(p_pictures, '{}');
    picture  bytea;
    total    integer := 0;
    report   uuid;
begin
    perform public.catalog_check_key(p_key);
    if public.catalog_has_unseen(concat(p_title, p_message, p_engine_version, p_fingerprint,
            p_translation))
        or strpos(concat(p_title, p_engine_version, p_fingerprint, p_translation), E'\n') > 0
        or cardinality(pictures) > 3 then
        raise exception 'bad_request';
    end if;
    perform public.catalog_visit('report', 10, 300);
    -- Старые жалобы удаляются сами: скриншоты занимают много места.
    delete from public.catalog_reports
    where greatest(created_at, answered_at) < now() - interval '90 days';
    if (select coalesce(sum(size_bytes), 0) from public.catalog_reports) > 60000000 then
        raise exception 'full';
    end if;

    insert into public.catalog_reports (
        reporter_hash, title, message, engine, engine_version, steam_id, fingerprint,
        translation, catalog_id, ugt_version
    ) values (
        public.catalog_hash(p_key), p_title, p_message, p_engine, p_engine_version, p_steam_id, p_fingerprint, p_translation,
        -- Перевод могли уже убрать.
        (select id from public.catalog where id = p_catalog_id), p_ugt_version
    ) returning id into report;
    for i in 1 .. cardinality(pictures) loop
        if char_length(pictures[i]) > 1400000 then
            raise exception 'too_big';
        end if;
        picture := decode(pictures[i], 'base64');
        if picture is null or substr(picture, 1, 3) <> '\xffd8ff'::bytea then
            raise exception 'bad_request';
        end if;
        insert into public.catalog_report_pictures values (report, i - 1, picture);
        total := total + octet_length(picture);
    end loop;
    update public.catalog_reports set size_bytes = total where id = report;
    return json_build_object('id', report);
end $$;

-- Ответы на жалобы этого игрока, которые он ещё не прочитал.
create or replace function public.catalog_answers(p_key text) returns json
language plpgsql stable security definer set search_path = '' as $$
begin
    perform public.catalog_check_key(p_key);
    return coalesce((
        select json_agg(json_build_object(
            'id', report.id, 'title', report.title, 'message', report.message,
            'answer', report.answer, 'answeredAt', report.answered_at
        ) order by report.answered_at, report.id)
        from public.catalog_reports as report
        where report.reporter_hash = public.catalog_hash(p_key)
            and report.answer is not null and report.seen_at is null
    ), '[]'::json);
end $$;

-- Игрок прочитал ответ. p_answered_at: какой именно, его могли успеть изменить.
create or replace function public.catalog_answer_seen(
    p_key text, p_id uuid, p_answered_at timestamptz
) returns json
language plpgsql security definer set search_path = '' as $$
begin
    perform public.catalog_check_key(p_key);
    update public.catalog_reports set seen_at = now()
    where id = p_id and reporter_hash = public.catalog_hash(p_key)
        and answered_at = p_answered_at;
    -- Хозяин её уже убрал, а теперь и ответ больше не нужен.
    delete from public.catalog_reports
    where id = p_id and reporter_hash = public.catalog_hash(p_key)
        and closed and seen_at is not null;
    return json_build_object('id', p_id);
end $$;

-- Дальше функции только для хозяина каталога.

-- Отвечает на жалобу или меняет ответ: тогда игрок увидит его снова.
create or replace function public.catalog_inbox_answer(p_key text, p_id uuid, p_answer text)
returns json
language plpgsql security definer set search_path = '' as $$
begin
    perform public.catalog_check_owner(p_key);
    if coalesce(char_length(p_answer), 0) not between 1 and 1000
        or public.catalog_has_unseen(p_answer) then
        raise exception 'bad_request';
    end if;
    update public.catalog_reports
    set answer = p_answer, answered_at = now(), seen_at = null
    where id = p_id and reporter_hash is not null and not closed;
    if not found then
        raise exception 'not_found';
    end if;
    return json_build_object('id', p_id);
end $$;

-- Жалобы: сначала те, на которые ещё нет ответа.
create or replace function public.catalog_inbox(p_key text, p_offset integer) returns json
language plpgsql stable security definer set search_path = '' as $$
begin
    perform public.catalog_check_owner(p_key);
    return json_build_object(
        'total', (select count(*) from public.catalog_reports where not closed),
        'rows', coalesce((
            select json_agg(json_build_object(
                'id', page.id, 'title', page.title, 'message', page.message,
                'engine', page.engine, 'engineVersion', page.engine_version,
                'steamId', page.steam_id, 'fingerprint', page.fingerprint,
                'translation', page.translation, 'ugtVersion', page.ugt_version,
                'createdAt', page.created_at,
                'entry', page.catalog_id,
                'hidden', coalesce(entry.hidden, false),
                'pictures', (select count(*) from public.catalog_report_pictures
                    where report_id = page.id),
                'canAnswer', page.reporter_hash is not null,
                'answer', page.answer, 'seen', page.seen_at is not null
            ) order by page.answer is not null, page.created_at desc, page.id)
            from (
                select * from public.catalog_reports where not closed
                order by answer is not null, created_at desc, id
                offset greatest(coalesce(p_offset, 0), 0) limit 20
            ) as page left join public.catalog as entry on entry.id = page.catalog_id
        ), '[]'::json)
    );
end $$;

create or replace function public.catalog_inbox_picture(p_key text, p_id uuid, p_number integer)
returns json
language plpgsql stable security definer set search_path = '' as $$
declare
    found_picture bytea;
begin
    perform public.catalog_check_owner(p_key);
    select picture into found_picture from public.catalog_report_pictures
        where report_id = p_id and number = p_number;
    if found_picture is null then
        raise exception 'not_found';
    end if;
    return json_build_object(
        'picture', translate(encode(found_picture, 'base64'), E'\n', ''));
end $$;

-- Жалоба разобрана: удаляет её вместе с картинками. Если игрок ещё не прочитал
-- ответ, она только исчезает из списка.
create or replace function public.catalog_inbox_close(p_key text, p_id uuid) returns json
language plpgsql security definer set search_path = '' as $$
begin
    perform public.catalog_check_owner(p_key);
    update public.catalog_reports set closed = true, size_bytes = 0
    where id = p_id and answer is not null and seen_at is null;
    if found then
        delete from public.catalog_report_pictures where report_id = p_id;
    else
        delete from public.catalog_reports where id = p_id;
    end if;
    return json_build_object('id', p_id);
end $$;

-- Прячет перевод из каталога или показывает снова.
create or replace function public.catalog_hide(p_key text, p_id uuid, p_hidden boolean) returns json
language plpgsql security definer set search_path = '' as $$
begin
    perform public.catalog_check_owner(p_key);
    update public.catalog set hidden = coalesce(p_hidden, true) where id = p_id;
    if not found then
        raise exception 'not_found';
    end if;
    return json_build_object('id', p_id);
end $$;

-- Supabase сам разрешает всем каждую новую функцию, поэтому сначала запрещаем все.
do $$
declare
    name regprocedure;
begin
    for name in
        select oid::regprocedure from pg_proc
        where pronamespace = 'public'::regnamespace and starts_with(proname, 'catalog_')
    loop
        execute format('revoke all on function %s from public, anon, authenticated', name);
    end loop;
end $$;
grant execute on function
    public.catalog_search(text, text, integer, integer),
    public.catalog_entry(text, uuid),
    public.catalog_download(uuid),
    public.catalog_publish(text, uuid, text, text, text, text, text, bigint, text, integer,
                           integer, text, text),
    public.catalog_remove(text, uuid),
    public.catalog_rate(text, uuid, integer),
    public.catalog_report(text, text, text, text, text, bigint, text, text, uuid, text, text[]),
    public.catalog_answers(text),
    public.catalog_answer_seen(text, uuid, timestamptz),
    public.catalog_inbox(text, integer),
    public.catalog_inbox_answer(text, uuid, text),
    public.catalog_inbox_picture(text, uuid, integer),
    public.catalog_inbox_close(text, uuid),
    public.catalog_hide(text, uuid, boolean)
    to anon, authenticated;

-- Место для обновлений программы. Скачать может каждый, а положить файл можно
-- только здесь, в панели Supabase: Storage, хранилище updates.
insert into storage.buckets (id, name, public) values ('updates', 'updates', true)
on conflict (id) do update set public = true;

-- Хозяин каталога: тот, кто выложил этот перевод Touhou Mystia Izakaya. Если база
-- программы на его компьютере удалена, нужно выложить любой перевод заново и
-- выполнить эту команду с его номером.
insert into public.catalog_owners
select author_hash from public.catalog where id = '74899f00-9ec1-4d8c-9c49-f3ac3d85f2ca'
on conflict do nothing;

commit;

-- Чтобы новые функции заработали сразу.
notify pgrst, 'reload schema';
