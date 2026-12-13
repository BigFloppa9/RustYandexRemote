use serde_json::json;
use stationbot_luna::{
    engine::{Engine, Station},
    poll_slice::poll_once,
    store::Store,
    telegram_api::TelegramClient,
    Luna,
};
use std::{collections::HashMap, sync::Arc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[tokio::test]
async fn mock_telegram_update_produces_menu_without_running_a_poller() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        let bodies = [
            json!({"ok":true,"result":[{"update_id":42,"message":{"message_id":1,"date":200,"from":{"id":1},"chat":{"id":1,"type":"private"},"text":"/menu"}}]}).to_string(),
            json!({"ok":true,"result":{"message_id":2}}).to_string(),
        ];
        for body in bodies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut input = Vec::new();
            let mut chunk = [0; 4096];
            loop {
                let n = socket.read(&mut chunk).await.unwrap();
                if n == 0 {
                    break;
                }
                input.extend_from_slice(&chunk[..n]);
                if let Some(end) = input.windows(4).position(|w| w == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&input[..end]);
                    let length = header
                        .lines()
                        .find_map(|line| {
                            let (key, value) = line.split_once(':')?;
                            if key.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if input.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            requests.push(String::from_utf8_lossy(&input).to_string());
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
        }
        requests
    });
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(&temp.path().join("db"), 1).unwrap();
    let client = Luna::new("http://127.0.0.1:1/api", "model", None).unwrap();
    let mut stations = HashMap::new();
    stations.insert("mini".into(), Arc::new(Station::new("Мини".into(), client)));
    let engine = Engine::new(store, stations, "mini".into(), 100).unwrap();
    let telegram = TelegramClient::new("123456:abcdefghijklmnopqrstuv".into(), None, &url).unwrap();
    assert_eq!(poll_once(&engine, &telegram, 0, 200.0).await.unwrap(), 43);
    let requests = task.await.unwrap();
    assert!(requests[0].contains("/getUpdates "));
    assert!(requests[1].contains("/sendMessage "));
    assert!(requests[1].contains("inline_keyboard"));
}
