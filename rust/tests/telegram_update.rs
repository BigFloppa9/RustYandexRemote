use serde_json::json;
use stationbot_luna::{
    engine::{Engine, Station},
    store::Store,
    telegram_update::dispatch,
    Luna,
};
use std::{collections::HashMap, sync::Arc, time::Instant};

#[tokio::test]
async fn private_menu_is_rendered_and_stale_or_other_users_are_ignored() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("db"), 1).unwrap();
    let client = Luna::new("http://127.0.0.1:1/api", "model", None).unwrap();
    let mut stations = HashMap::new();
    stations.insert(
        "mini".into(),
        Arc::new(Station::new("<Mini>".into(), client)),
    );
    let engine = Engine::new(store, stations, "mini".into(), 100).unwrap();
    let event = json!({"message":{"message_id":1,"date":200,"from":{"id":1},"chat":{"id":1,"type":"private"},"text":"/menu"}});
    let reply = dispatch(&engine, &event, Instant::now(), 200.0, 100)
        .await
        .unwrap();
    assert!(reply.text.contains("&lt;Mini&gt;"));
    assert!(reply.keyboard.unwrap()["inline_keyboard"].is_array());
    let mut stale = event.clone();
    stale["message"]["date"] = json!(99);
    assert!(dispatch(&engine, &stale, Instant::now(), 200.0, 100)
        .await
        .is_none());
    let mut other = event;
    other["message"]["from"]["id"] = json!(2);
    assert!(dispatch(&engine, &other, Instant::now(), 200.0, 100)
        .await
        .is_none());
}
