use stationbot_luna::{
    engine::{Callback, Engine, EngineError, Message, Station},
    store::Store,
    Luna,
};
use std::time::Instant;
use std::{collections::HashMap, sync::Arc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

fn message<'a>(user: i64, text: &'a str, id: &'a str) -> Message<'a> {
    Message {
        user,
        chat: user,
        chat_type: "private",
        date: 200,
        request_id: id,
        text,
        now: 200.0,
    }
}

#[tokio::test]
async fn unauthorized_and_stale_messages_do_not_touch_station() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("db"), 1).unwrap();
    let client = Luna::new("http://127.0.0.1:1/api", "model", None).unwrap();
    let mut stations = HashMap::new();
    stations.insert("mini".into(), Arc::new(Station::new("Мини".into(), client)));
    let engine = Engine::new(store, stations, "mini".into(), 100).unwrap();
    assert!(matches!(
        engine.handle(message(2, "/volume 40", "a")).await,
        Err(EngineError::Forbidden)
    ));
    let mut old = message(1, "/volume 40", "b");
    old.date = 99;
    assert!(matches!(
        engine.handle(old).await,
        Err(EngineError::Forbidden)
    ));
    let mut group = message(1, "/status", "c");
    group.chat_type = "group";
    assert!(matches!(
        engine.handle(group).await,
        Err(EngineError::Forbidden)
    ));
    assert!(engine
        .handle(message(1, "/menu", "d"))
        .await
        .unwrap()
        .contains("Мини"));
}

#[tokio::test]
async fn viewer_cannot_change_volume_or_led() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("db");
    drop(Store::open(&path, 1).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("INSERT INTO members VALUES (2,'viewer')", [])
        .unwrap();
    drop(db);
    let store = Store::open(&path, 1).unwrap();
    let client = Luna::new("http://127.0.0.1:1/api", "model", None).unwrap();
    let mut stations = HashMap::new();
    stations.insert("mini".into(), Arc::new(Station::new("Мини".into(), client)));
    let engine = Engine::new(store, stations, "mini".into(), 100).unwrap();
    assert!(matches!(
        engine.handle(message(2, "/volume 25", "a")).await,
        Err(EngineError::Forbidden)
    ));
    assert!(matches!(
        engine.handle(message(2, "/led ring #ff0000", "b")).await,
        Err(EngineError::Forbidden)
    ));
    assert!(matches!(
        engine.handle(message(2, "/clock 12:00", "c")).await,
        Err(EngineError::Forbidden)
    ));
    let owner = engine.menu(1, 1, "private", Instant::now()).await.unwrap();
    let viewer = engine.menu(2, 2, "private", Instant::now()).await.unwrap();
    assert_eq!(owner.buttons.len(), 2);
    assert_eq!(viewer.buttons.len(), 1);
    assert!(matches!(
        engine
            .callback(Callback {
                user: 2,
                chat: 2,
                chat_type: "private",
                data: &owner.buttons[1][0].callback,
                request_id: "d",
                now: Instant::now(),
                wall_now: 200.0
            })
            .await,
        Err(EngineError::Invalid)
    ));
}

#[tokio::test]
async fn repeated_telegram_update_does_not_repeat_device_request() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = [0; 2048];
        assert!(socket.read(&mut bytes).await.unwrap() > 0);
        let body = r#"{"model":"model","architecture":"aarch64","features":[]}"#;
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    });
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("db"), 1).unwrap();
    let client = Luna::new(&format!("http://{addr}/api"), "model", None).unwrap();
    let mut stations = HashMap::new();
    stations.insert("mini".into(), Arc::new(Station::new("Мини".into(), client)));
    let engine = Engine::new(store, stations, "mini".into(), 100).unwrap();
    assert!(engine
        .handle(message(1, "/status", "update:1"))
        .await
        .unwrap()
        .contains("на связи"));
    assert!(matches!(
        engine.handle(message(1, "/status", "update:1")).await,
        Err(EngineError::Duplicate)
    ));
    task.await.unwrap();
}

#[tokio::test]
async fn station_selection_is_user_bound_and_invalidates_old_station_buttons() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("db"), 1).unwrap();
    let mut stations = HashMap::new();
    for (id, label) in [("mini", "Мини"), ("station2", "Станция 2")] {
        let client = Luna::new("http://127.0.0.1:1/api", "model", None).unwrap();
        stations.insert(id.into(), Arc::new(Station::new(label.into(), client)));
    }
    let engine = Engine::new(store, stations, "mini".into(), 100).unwrap();
    let menu = engine.menu(1, 1, "private", Instant::now()).await.unwrap();
    let select = menu
        .buttons
        .iter()
        .flatten()
        .find(|b| b.text.contains("Станция 2"))
        .unwrap();
    let result = engine
        .callback(Callback {
            user: 1,
            chat: 1,
            chat_type: "private",
            data: &select.callback,
            request_id: "click",
            now: Instant::now(),
            wall_now: 200.0,
        })
        .await
        .unwrap();
    assert!(result.contains("Станция 2"));
    assert!(matches!(
        engine
            .callback(Callback {
                user: 1,
                chat: 1,
                chat_type: "private",
                data: &menu.buttons[0][0].callback,
                request_id: "old",
                now: Instant::now(),
                wall_now: 200.0
            })
            .await,
        Err(EngineError::Invalid)
    ));
    assert!(engine
        .menu(1, 1, "private", Instant::now())
        .await
        .unwrap()
        .text
        .contains("Станция 2"));
}

#[tokio::test]
async fn removed_station_selection_falls_back_to_configured_default() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("db"), 1).unwrap();
    store.select(1, "removed").unwrap();
    let client = Luna::new("http://127.0.0.1:1/api", "model", None).unwrap();
    let mut stations = HashMap::new();
    stations.insert("mini".into(), Arc::new(Station::new("Мини".into(), client)));
    let engine = Engine::new(store, stations, "mini".into(), 100).unwrap();
    assert!(engine
        .menu(1, 1, "private", Instant::now())
        .await
        .unwrap()
        .text
        .contains("Мини"));
}
