-- Статистика LDRUGT для Supabase: сколько людей открывают программу и что они
-- переводят. Видит её только хозяин каталога, в самой программе.
--
-- Как поставить: сначала `catalog.sql`, потом так же этот файл: SQL Editor,
-- вставить целиком, Run. Запускать повторно можно: данные не пропадут.
--
-- Что хранится о человеке: отпечаток случайного номера, который программа
-- придумала сама, когда её открывали и какой она версии. Имени, адреса и списка
-- игр этого человека нет: события записываются отдельно, без номера.

begin;

create table if not exists public.stats_people (
    person   bytea primary key,
    first_at timestamptz not null default now(),
    last_at  timestamptz not null default now(),
    version  text not null check (version ~ '^[0-9A-Za-z.+-]{1,40}$')
);
create index if not exists stats_people_by_last on public.stats_people (last_at);
create index if not exists stats_people_by_first on public.stats_people (first_at);

-- В какие часы человек открывал программу.
create table if not exists public.stats_hours (
    hour   timestamptz not null,
    person bytea not null references public.stats_people (person) on delete cascade,
    primary key (hour, person)
);

-- Сколько людей было в программе одновременно: самое большое число за час.
create table if not exists public.stats_online (
    hour timestamptz primary key,
    peak integer not null,
    at   timestamptz not null
);

-- translated: перевели сами, taken: поставили готовый перевод другого игрока,
-- updated: поставили перевод ещё раз, restored: вернули оригинал.
create table if not exists public.stats_events (
    id       bigint generated always as identity primary key,
    at       timestamptz not null default now(),
    kind     text not null check (kind in ('translated', 'taken', 'updated', 'restored')),
    engine   text not null check (engine ~ '^[a-z0-9_]{1,40}$'),
    -- Название есть только у игр из Steam. У остальных это имя папки, а в нём
    -- может оказаться что угодно.
    steam_id bigint check (steam_id > 0),
    title    text check (char_length(title) between 1 and 200),
    lines    integer not null check (lines between 0 and 5000000),
    check (title is null or steam_id is not null)
);
create index if not exists stats_events_by_time on public.stats_events (at desc);

alter table public.stats_people enable row level security;
alter table public.stats_hours enable row level security;
alter table public.stats_online enable row level security;
alter table public.stats_events enable row level security;
revoke all on public.stats_people, public.stats_hours, public.stats_online, public.stats_events
    from public, anon, authenticated;

-- Дальше сначала то, что программа вызвать не может.

create or replace function public.stats_person(p_person text) returns bytea
language plpgsql immutable set search_path = '' as $$
begin
    perform public.catalog_check_key(p_person);
    return public.catalog_hash('stats:' || p_person);
end $$;

-- Программа сообщает о себе раз в две минуты. Кто молчит дольше пяти, тот вышел.
create or replace function public.stats_now() returns integer
language sql stable set search_path = '' as $$
    select count(*)::integer from public.stats_people where last_at > now() - interval '5 minutes'
$$;

-- Всё, что показывает журнал. Переводы и жалобы берутся из самого каталога.
create or replace function public.stats_journal(p_from timestamptz, p_to timestamptz)
returns table (at timestamptz, kind text, engine text, steam_id bigint, title text, lines integer)
language sql stable set search_path = '' as $$
    select at, kind, engine, steam_id, title, lines from public.stats_events
        where at >= p_from and at < p_to
    union all
    select first_at, 'joined', null, null, null, null from public.stats_people
        where first_at >= p_from and first_at < p_to
    union all
    select created_at, 'published', engine, steam_id, title, lines from public.catalog
        where created_at >= p_from and created_at < p_to
    union all
    select created_at, 'reported', engine, steam_id, title, null from public.catalog_reports
        where created_at >= p_from and created_at < p_to
$$;

-- Программа открыта.
create or replace function public.stats_ping(p_person text, p_version text) returns json
language plpgsql security definer set search_path = '' as $$
declare
    me     bytea := public.stats_person(p_person);
    online integer;
begin
    update public.stats_people set last_at = now(), version = p_version where person = me;
    if not found then
        -- Через один VPN выходит много людей, поэтому с одного адреса их может быть немало.
        perform public.catalog_visit('person', 200, 20000);
        insert into public.stats_people (person, version) values (me, p_version)
        on conflict (person) do update set last_at = now(), version = excluded.version;
    end if;
    insert into public.stats_hours values (date_trunc('hour', now()), me) on conflict do nothing;
    online := public.stats_now();
    insert into public.stats_online values (date_trunc('hour', now()), online, now())
    on conflict (hour) do update set peak = excluded.peak, at = excluded.at
        where stats_online.peak < excluded.peak;
    -- Чтобы база не росла вечно. Общее число людей при этом не теряется.
    if random() < 0.001 then
        delete from public.stats_hours where hour < now() - interval '400 days';
    end if;
    return json_build_object('ok', true);
end $$;

-- С игрой что-то сделали. Кто именно, не записывается.
create or replace function public.stats_event(
    p_person text, p_kind text, p_engine text, p_steam_id bigint, p_title text, p_lines integer
) returns json
language plpgsql security definer set search_path = '' as $$
begin
    if not exists (
        select from public.stats_people where person = public.stats_person(p_person)
    ) or public.catalog_has_unseen(p_title) then
        raise exception 'bad_request';
    end if;
    perform public.catalog_visit('event', 200, 20000);
    insert into public.stats_events (kind, engine, steam_id, title, lines)
    values (p_kind, p_engine, p_steam_id, p_title, p_lines);
    return json_build_object('ok', true);
end $$;

-- Дальше функции только для хозяина каталога.

-- Числа за время от p_from до p_to; без p_from за всё время. p_step: чему равен
-- один столбик графика, p_zone: часовой пояс, в котором считаются сутки.
create or replace function public.stats_show(
    p_key text, p_from timestamptz, p_to timestamptz, p_step text, p_zone text
) returns json
language plpgsql stable security definer set search_path = '' as $$
declare
    since   timestamptz := (select min(first_at) from public.stats_people);
    start   timestamptz := coalesce(p_from, since, p_to);
    -- Человека за час записывают один раз, поэтому часы берутся целиком.
    first_h timestamptz := date_trunc('hour', start);
    step    interval;
    first_b timestamp;
begin
    perform public.catalog_check_owner(p_key);
    if p_to is null or p_to < start or coalesce(p_step, '') not in ('hour', 'day', 'week', 'month') then
        raise exception 'bad_request';
    end if;
    step := ('1 ' || p_step)::interval;
    first_b := date_trunc(p_step, start at time zone p_zone);
    if (p_to at time zone p_zone) - first_b > step * 800 then
        raise exception 'bad_request';
    end if;
    return (
        with buckets as (
            select generate_series(first_b, (p_to - interval '1 microsecond') at time zone p_zone, step) as at
        ), seen as (
            select date_trunc(p_step, hour at time zone p_zone) as at, count(distinct person) as people
            from public.stats_hours where hour >= first_h and hour < p_to group by 1
        ), online as (
            select date_trunc(p_step, hour at time zone p_zone) as at, max(peak) as peak
            from public.stats_online where hour >= first_h and hour < p_to group by 1
        ), done as (
            select date_trunc(p_step, events.at at time zone p_zone) as at,
                count(*) filter (where kind = 'translated') as translated,
                count(*) filter (where kind = 'taken') as taken
            from public.stats_events as events
            where events.at >= start and events.at < p_to group by 1
        )
        select json_build_object(
            'since', since,
            'online', public.stats_now(),
            'peopleEver', (select count(*) from public.stats_people),
            'people', (select count(distinct person) from public.stats_hours
                where hour >= first_h and hour < p_to),
            'newcomers', (select count(*) from public.stats_people
                where first_at >= start and first_at < p_to),
            'peak', (select json_build_object('people', peak, 'at', at) from public.stats_online
                where hour >= first_h and hour < p_to order by peak desc, hour desc limit 1),
            'translated', (select coalesce(sum(translated), 0) from done),
            'taken', (select coalesce(sum(taken), 0) from done),
            'bars', (select coalesce(json_agg(json_build_object(
                    'at', to_char(buckets.at, 'YYYY-MM-DD"T"HH24:MI'),
                    'people', coalesce(seen.people, 0),
                    'peak', coalesce(online.peak, 0),
                    'games', coalesce(done.translated + done.taken, 0)
                ) order by buckets.at), '[]'::json)
                from buckets left join seen using (at) left join online using (at)
                    left join done using (at)),
            'versions', (select coalesce(json_agg(json_build_object(
                    'version', version, 'people', people) order by people desc, version desc), '[]'::json)
                from (
                    select version, count(*) as people from public.stats_people
                    where person in (select person from public.stats_hours
                        where hour >= first_h and hour < p_to)
                    group by version order by 2 desc, 1 desc limit 8
                ) as used)
        )
    );
end $$;

-- Что и когда делали, новое сверху. p_group: games, people, catalog или всё.
create or replace function public.stats_feed(
    p_key text, p_from timestamptz, p_to timestamptz, p_group text, p_offset integer
) returns json
language plpgsql stable security definer set search_path = '' as $$
declare
    kinds text[] := case p_group
        when 'games' then array['translated', 'taken', 'updated', 'restored']
        when 'people' then array['joined']
        when 'catalog' then array['published', 'reported'] end;
begin
    perform public.catalog_check_owner(p_key);
    return (
        with found as (
            select * from public.stats_journal(coalesce(p_from, '-infinity'), p_to)
            where kinds is null or kind = any (kinds)
        ), page as (
            select * from found order by at desc, kind, title
            offset greatest(coalesce(p_offset, 0), 0) limit 30
        )
        select json_build_object(
            'total', (select count(*) from found),
            'rows', coalesce((select json_agg(json_build_object(
                'at', at, 'kind', kind, 'engine', engine, 'steamId', steam_id,
                'title', title, 'lines', lines) order by at desc, kind, title) from page), '[]'::json)
        )
    );
end $$;

-- Supabase сам разрешает всем каждую новую функцию, поэтому сначала запрещаем все.
do $$
declare
    name regprocedure;
begin
    for name in
        select oid::regprocedure from pg_proc
        where pronamespace = 'public'::regnamespace and starts_with(proname, 'stats_')
    loop
        execute format('revoke all on function %s from public, anon, authenticated', name);
    end loop;
end $$;
grant execute on function
    public.stats_ping(text, text),
    public.stats_event(text, text, text, bigint, text, integer),
    public.stats_show(text, timestamptz, timestamptz, text, text),
    public.stats_feed(text, timestamptz, timestamptz, text, integer)
    to anon, authenticated;

commit;

-- Чтобы новые функции заработали сразу.
notify pgrst, 'reload schema';
