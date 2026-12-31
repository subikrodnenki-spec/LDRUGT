//! Разговор с сервером: что уходит и как понимаются ответы.

use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};
use tiny_http::{Response, Server};
use ugt_catalog::{Catalog, CatalogError, Deed, Event, Facts, Period, Step};
use ugt_core::Engine;
use ugt_sharing::Manifest;

/// Сервер, который отвечает одно и то же и запоминает вопросы.
fn server(status: u16, answer: String) -> (Catalog, Receiver<(String, Value)>) {
    let server = Server::http("127.0.0.1:0").expect("порт свободен");
    let address = server.server_addr().to_ip().expect("адрес есть");
    let (sender, asked) = channel();
    std::thread::spawn(move || {
        for mut request in server.incoming_requests() {
            let is_signed = request
                .headers()
                .iter()
                .any(|header| header.field.equiv("apikey"));
            assert!(is_signed, "без ключа сервер не ответит");
            let body: Value =
                serde_json::from_reader(request.as_reader()).expect("запрос разбирается");
            let _ = sender.send((request.url().to_owned(), body));
            let _ = request.respond(Response::from_string(&answer).with_status_code(status));
        }
    });
    (Catalog::at(&format!("http://{address}/")), asked)
}

fn entry() -> Value {
    json!({
        "id": "1", "title": "Игра", "author": null, "note": null, "basedOn": null,
        "engine": "движок из будущего", "steamId": 480, "lines": 3, "reviewed": 1,
        "sizeBytes": 500, "sha256": "0", "downloads": 7,
        "updatedAt": "2026-12-23T10:00:00+00:00", "mine": true
    })
}

#[test]
fn list_is_read_and_unknown_engine_does_not_break_it() {
    let answer = json!({"total": 1, "rows": [entry()]}).to_string();
    let (catalog, asked) = server(200, answer);
    let found = catalog.search("ключ", "игра", 20, 10).expect("ответ понят");
    assert_eq!(found.total, 1);
    assert_eq!(found.rows[0].engine, Engine::Unknown);
    assert_eq!(found.rows[0].steam_id, Some(480));
    assert!(found.rows[0].mine);
    // Сервер, который ещё не знает об оценках, тоже подходит.
    assert_eq!((found.rows[0].votes, found.rows[0].rating), (0, None));
    assert_eq!(found.reports, None);
    let (url, body) = asked.recv().expect("вопрос был");
    assert_eq!(url, "/rest/v1/rpc/catalog_search");
    assert_eq!(
        body,
        json!({"p_key": "ключ", "p_search": "игра", "p_offset": 20, "p_limit": 10})
    );
}

#[test]
fn damaged_download_is_noticed() {
    let good = json!({"sha256": ugt_sharing::checksum(b"abc"), "package": "YWJj"}).to_string();
    let (catalog, _asked) = server(200, good);
    assert_eq!(catalog.download("1").expect("файл цел"), b"abc");
    for answer in [
        json!({"sha256": "0", "package": "YWJj"}),
        json!({"sha256": "0", "package": "не base64"}),
    ] {
        let (catalog, _asked) = server(200, answer.to_string());
        assert!(matches!(catalog.download("1"), Err(CatalogError::Damaged)));
    }
    let (catalog, _asked) = server(200, "x".repeat(7 * 1024 * 1024));
    assert!(matches!(catalog.download("1"), Err(CatalogError::Damaged)));
}

#[test]
fn refusals_are_explained() {
    let reason = |status, code: &str, message: &str| {
        let (catalog, _asked) = server(
            status,
            json!({"code": code, "message": message}).to_string(),
        );
        catalog.remove("ключ", "1").expect_err("сервер отказал")
    };
    assert!(matches!(
        reason(400, "P0001", "not_found"),
        CatalogError::NotFound
    ));
    assert!(matches!(
        reason(400, "P0001", "too_often"),
        CatalogError::TooOften
    ));
    assert!(matches!(
        reason(404, "PGRST202", "Could not find the function"),
        CatalogError::NotSetUp
    ));
    assert!(matches!(
        reason(400, "23514", "violates check constraint"),
        CatalogError::Refused
    ));
    assert!(matches!(reason(540, "", ""), CatalogError::Offline));
    assert!(matches!(reason(401, "", ""), CatalogError::Server(401)));
}

#[test]
fn sleeping_server_is_offline_and_too_big_file_is_not_sent() {
    let catalog = Catalog::at("http://127.0.0.1:9");
    assert!(matches!(
        catalog.search("", "", 0, 1),
        Err(CatalogError::Offline)
    ));
    let manifest = Manifest::new("Игра".to_owned(), Engine::Unity, "1".to_owned());
    let huge = vec![0; 5 * 1024 * 1024];
    assert!(matches!(
        catalog.publish("ключ", None, &manifest, &huge),
        Err(CatalogError::TooBig)
    ));
}

#[test]
fn rating_is_sent_and_read() {
    let mut rated = entry();
    rated["votes"] = json!(3);
    rated["rating"] = json!(4.3);
    rated["myStars"] = json!(5);
    let (catalog, asked) = server(200, rated.to_string());
    let entry = catalog.rate("ключ", "1", 5).expect("оценка принята");
    assert_eq!((entry.votes, entry.my_stars), (3, Some(5)));
    assert_eq!(entry.rating, Some(4.3));
    let (url, body) = asked.recv().expect("вопрос был");
    assert_eq!(url, "/rest/v1/rpc/catalog_rate");
    assert_eq!(body, json!({"p_key": "ключ", "p_id": "1", "p_stars": 5}));
}

#[test]
fn report_carries_only_what_was_shown() {
    let facts = Facts {
        title: "Игра".to_owned(),
        engine: Engine::Unity,
        engine_version: Some("2021.3".to_owned()),
        steam_id: Some(480),
        fingerprint: Some("abc".to_owned()),
        translation: "сделан на этом компьютере".to_owned(),
        catalog_id: None,
        ugt_version: "0.1.0".to_owned(),
    };
    let (catalog, asked) = server(200, json!({"id": "1"}).to_string());
    catalog
        .report("ключ", &facts, "Буквы наезжают", &[b"abc"])
        .expect("жалоба принята");
    let (url, body) = asked.recv().expect("вопрос был");
    assert_eq!(url, "/rest/v1/rpc/catalog_report");
    assert_eq!(
        body,
        json!({
            "p_key": "ключ", "p_title": "Игра", "p_message": "Буквы наезжают",
            "p_engine": "unity", "p_engine_version": "2021.3", "p_steam_id": 480,
            "p_fingerprint": "abc", "p_translation": "сделан на этом компьютере",
            "p_catalog_id": null, "p_ugt_version": "0.1.0", "p_pictures": ["YWJj"]
        })
    );

    let refusal = json!({"code": "P0001", "message": "full"}).to_string();
    let (catalog, _asked) = server(400, refusal);
    let error = catalog.report("ключ", &facts, "Буквы наезжают", &[] as &[&[u8]]);
    assert!(matches!(error, Err(CatalogError::TooManyReports)));
}

#[test]
fn inbox_is_only_for_the_owner() {
    let refusal = json!({"code": "P0001", "message": "not_owner"}).to_string();
    let (catalog, _asked) = server(400, refusal);
    assert!(matches!(
        catalog.inbox("ключ", 0),
        Err(CatalogError::NotOwner)
    ));
}

#[test]
fn answer_goes_to_the_player_and_back() {
    let (catalog, asked) = server(200, json!({"id": "7"}).to_string());
    catalog.answer("ключ", "7", "Исправили").expect("принят");
    catalog
        .answer_seen("ключ", "7", "сегодня")
        .expect("принято");
    assert_eq!(
        asked.recv().expect("вопрос был"),
        (
            "/rest/v1/rpc/catalog_inbox_answer".to_owned(),
            json!({"p_key": "ключ", "p_id": "7", "p_answer": "Исправили"})
        )
    );
    assert_eq!(
        asked.recv().expect("вопрос был"),
        (
            "/rest/v1/rpc/catalog_answer_seen".to_owned(),
            json!({"p_key": "ключ", "p_id": "7", "p_answered_at": "сегодня"})
        )
    );

    let answers = json!([{
        "id": "7", "title": "Игра", "message": "Не ставится", "answer": "Исправили",
        "answeredAt": "2026-12-28T10:00:00+00:00"
    }]);
    let (catalog, _asked) = server(200, answers.to_string());
    let answers = catalog.answers("ключ").expect("ответ понят");
    assert_eq!(answers[0].answer, "Исправили");
}

#[test]
fn inbox_of_the_server_without_answers_is_read() {
    let rows = json!({"total": 1, "rows": [{
        "id": "7", "title": "Игра", "message": "Не ставится", "engine": "unity",
        "engineVersion": null, "steamId": null, "fingerprint": null, "translation": "нет",
        "ugtVersion": "0.1.6", "createdAt": "2026-12-28T10:00:00+00:00", "entry": null,
        "hidden": false, "pictures": 0
    }]});
    let (catalog, _asked) = server(200, rows.to_string());
    let inbox = catalog.inbox("ключ", 0).expect("ответ понят");
    assert!(!inbox.rows[0].can_answer && inbox.rows[0].answer.is_none());
}

#[test]
fn event_goes_without_a_folder_name_and_with_a_steam_name() {
    let (catalog, asked) = server(200, "{}".to_owned());
    let mut event = Event {
        deed: Deed::Translated,
        engine: Engine::Unity,
        steam: None,
        lines: 12,
    };
    catalog.tell("номер", &event).expect("ответ понят");
    let (url, body) = asked.recv().expect("вопрос был");
    assert_eq!(url, "/rest/v1/rpc/stats_event");
    assert_eq!(
        body,
        json!({
            "p_person": "номер", "p_kind": "translated", "p_engine": "unity",
            "p_steam_id": null, "p_title": null, "p_lines": 12
        })
    );
    event.steam = Some((480, "Игра".to_owned()));
    catalog.tell("номер", &event).expect("ответ понят");
    let (_, body) = asked.recv().expect("вопрос был");
    assert_eq!(
        (&body["p_steam_id"], &body["p_title"]),
        (&json!(480), &json!("Игра"))
    );

    catalog.ping("номер", "0.1.8").expect("ответ понят");
    let (url, body) = asked.recv().expect("вопрос был");
    assert_eq!(url, "/rest/v1/rpc/stats_ping");
    assert_eq!(body, json!({"p_person": "номер", "p_version": "0.1.8"}));
}

#[test]
fn statistics_and_feed_are_read() {
    let period = Period {
        from: None,
        to: "2026-12-31T21:00:00Z".to_owned(),
    };
    let (catalog, asked) = server(
        200,
        json!({
            "since": null, "online": 2, "peopleEver": 9, "people": 5, "newcomers": 1,
            "peak": {"people": 3, "at": "2026-12-31T10:00:00+00:00"}, "translated": 4,
            "taken": 1, "bars": [{"at": "2026-12-31T00:00", "people": 5, "peak": 3, "games": 5}],
            "versions": [{"version": "0.1.8", "people": 5}]
        })
        .to_string(),
    );
    let shown = catalog
        .statistics("ключ", &period, Step::Day, "Europe/Moscow")
        .expect("ответ понят");
    assert_eq!((shown.online, shown.people, shown.bars[0].games), (2, 5, 5));
    assert_eq!(
        asked.recv().expect("вопрос был").1,
        json!({
            "p_key": "ключ", "p_from": null, "p_to": "2026-12-31T21:00:00Z",
            "p_step": "day", "p_zone": "Europe/Moscow"
        })
    );
    let (catalog, _asked) = server(
        200,
        json!({"total": 2, "rows": [
            {"at": "2026-12-31T10:00:00+00:00", "kind": "joined", "engine": null,
             "steamId": null, "title": null, "lines": null},
            {"at": "2026-12-31T09:00:00+00:00", "kind": "translated", "engine": "unity",
             "steamId": 480, "title": "Игра", "lines": 10}
        ]})
        .to_string(),
    );
    let feed = catalog
        .feed("ключ", &period, Some("games"), 0)
        .expect("ответ понят");
    assert_eq!(
        (feed.rows[0].engine, feed.rows[1].engine),
        (None, Some(Engine::Unity))
    );
}
