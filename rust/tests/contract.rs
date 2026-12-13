use stationbot_luna::{Error, Luna};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

async fn server(responses: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut input = vec![0u8; 8192];
            let n = socket.read(&mut input).await.unwrap();
            requests.push(String::from_utf8_lossy(&input[..n]).to_string());
            socket.write_all(response.as_bytes()).await.unwrap();
        }
        requests
    });
    (format!("http://{address}/api"), task)
}

fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn rejects_unsafe_configuration() {
    for url in [
        "http://192.168.1.1/api",
        "https://example.com/api",
        "http://user:pass@127.0.0.1/api",
        "http://127.0.0.1/api?x=1",
        "http://127.0.0.1/other",
        "file:///api",
    ] {
        assert!(Luna::new(url, "model", None).is_err(), "{url}");
    }
    assert!(Luna::new("https://example.com/api", "model", Some("token".into())).is_ok());
}

#[tokio::test]
async fn reads_volume_after_device_and_capability_check() {
    let (url, task) = server(vec![
        ok(r#"{"model":"station","architecture":"aarch64","features":["audio.volume.alsa"],"led":{"ring_count":89}}"#),
        ok(r#"{"percent":31}"#),
    ]).await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert_eq!(client.volume().await.unwrap(), 31);
    let requests = task.await.unwrap();
    assert!(requests[0].starts_with("GET /api/device "));
    assert!(requests[1].starts_with("GET /api/volume "));
}

#[tokio::test]
async fn rejects_model_mismatch_before_volume_request() {
    let (url, task) = server(vec![ok(
        r#"{"model":"other","architecture":"aarch64","features":["audio.volume.alsa"]}"#,
    )])
    .await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert!(matches!(client.volume().await, Err(Error::Model)));
    assert_eq!(task.await.unwrap().len(), 1);
}

#[tokio::test]
async fn rejects_oversized_and_redirect_responses() {
    let (url, task) = server(vec![
        "HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\nConnection: close\r\n\r\n".into(),
    ])
    .await;
    assert!(matches!(
        Luna::new(&url, "station", None).unwrap().device().await,
        Err(Error::TooLarge)
    ));
    task.await.unwrap();
    let (url, task) = server(vec!["HTTP/1.1 302 Found\r\nLocation: http://example.com/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()]).await;
    assert!(matches!(
        Luna::new(&url, "station", None).unwrap().device().await,
        Err(Error::Status(302))
    ));
    task.await.unwrap();
}

#[tokio::test]
async fn volume_mutation_checks_capability_and_does_not_retry_failure() {
    let device =
        ok(r#"{"model":"station","architecture":"aarch64","features":["audio.volume.alsa"]}"#);
    let (url, task) = server(vec![
        device,
        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
    ])
    .await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert!(matches!(
        client.set_volume(40).await,
        Err(Error::Status(503))
    ));
    let requests = task.await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].starts_with("POST /api/volume "));
}

#[tokio::test]
async fn led_requires_advertised_topology() {
    let (url, task) = server(vec![ok(r##"{"model":"station","architecture":"aarch64","features":["led.ring.rgb"],"led":{"ring_count":0}}"##)]).await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert!(matches!(
        client.led("ring", Some("#ff0000")).await,
        Err(Error::Capability)
    ));
    assert_eq!(task.await.unwrap().len(), 1);
}

#[tokio::test]
async fn clock_mutation_checks_live_availability_and_valid_time() {
    let (url, task) = server(vec![
        ok(r#"{"model":"station","architecture":"aarch64","features":[]}"#),
        ok(r#"{"available":false}"#),
    ])
    .await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert!(matches!(
        client.set_clock(Some("25:10")).await,
        Err(Error::Input)
    ));
    assert!(matches!(
        client.set_clock(Some("12:30")).await,
        Err(Error::Capability)
    ));
    assert_eq!(task.await.unwrap().len(), 2);
}
