use stationbot_luna::telegram_api::{TelegramClient, TelegramError};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const TOKEN: &str = "123456:abcdefghijklmnopqrstuv";

async fn server(response: &str) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let response = response.to_owned();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        loop {
            let n = socket.read(&mut chunk).await.unwrap();
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..end]);
                let length = headers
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
                if bytes.len() >= end + 4 + length {
                    break;
                }
            }
        }
        socket.write_all(response.as_bytes()).await.unwrap();
        String::from_utf8_lossy(&bytes).to_string()
    });
    (url, task)
}

fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn rejects_remote_nontelegram_endpoint_and_malformed_token() {
    assert!(TelegramClient::new(TOKEN.into(), None, "http://192.168.1.1/").is_err());
    assert!(TelegramClient::new(TOKEN.into(), None, "https://example.com/").is_err());
    assert!(TelegramClient::new("bad".into(), None, "https://api.telegram.org/").is_err());
}

#[tokio::test]
async fn polls_updates_from_loopback_fixture() {
    let (url, task) = server(&ok(r#"{"ok":true,"result":[{"update_id":123}]}"#)).await;
    let client = TelegramClient::new(TOKEN.into(), None, &url).unwrap();
    assert_eq!(client.updates(123).await.unwrap()[0]["update_id"], 123);
    let request = task.await.unwrap();
    assert!(request.starts_with("POST /bot"));
    assert!(request.contains("/getUpdates "));
}

#[tokio::test]
async fn does_not_follow_redirect_or_expose_token_in_error() {
    let (url, task) = server("HTTP/1.1 302 Found\r\nLocation: https://example.com/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
    let client = TelegramClient::new(TOKEN.into(), None, &url).unwrap();
    let error = client.send_message(123, "test", None).await.unwrap_err();
    assert!(matches!(error, TelegramError::Api));
    assert!(!format!("{error:?} {error}").contains(TOKEN));
    task.await.unwrap();
}

#[tokio::test]
async fn refuses_file_path_traversal_from_telegram_response() {
    let (url, task) = server(&ok(r#"{"ok":true,"result":{"file_path":"../private"}}"#)).await;
    let client = TelegramClient::new(TOKEN.into(), None, &url).unwrap();
    assert!(matches!(
        client.download_file("file_id").await,
        Err(TelegramError::Response)
    ));
    let request = task.await.unwrap();
    assert!(request.contains("/getFile "));
}

#[tokio::test]
async fn refuses_unsafe_document_filename_without_network() {
    let client = TelegramClient::new(TOKEN.into(), None, "http://127.0.0.1:1/").unwrap();
    assert!(matches!(
        client.send_document(1, vec![1], "../private", "").await,
        Err(TelegramError::Config)
    ));
}

#[tokio::test]
async fn downloads_file_only_from_validated_telegram_path() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for body in [
            r#"{"ok":true,"result":{"file_path":"voice/file_1.ogg","file_size":4}}"#,
            "data",
        ] {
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
            socket.write_all(ok(body).as_bytes()).await.unwrap();
        }
        requests
    });
    let client = TelegramClient::new(TOKEN.into(), None, &url).unwrap();
    assert_eq!(client.download_file("file_id").await.unwrap(), b"data");
    let requests = task.await.unwrap();
    assert!(requests[1].starts_with("GET /file/bot"));
    assert!(requests[1].contains("/voice/file_1.ogg "));
}
