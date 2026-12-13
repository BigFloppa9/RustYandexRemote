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

#[tokio::test]
async fn plum_audio_fails_closed_at_zero_volume() {
    let device = ok(
        r#"{"model":"yandexplum","architecture":"aarch64","features":["audio.jobs.v1","audio.volume.alsa"]}"#,
    );
    let (url, task) = server(vec![device.clone(), device, ok(r#"{"percent":0}"#)]).await;
    let client = Luna::new(&url, "yandexplum", None).unwrap();
    assert!(matches!(
        client.play(vec![0; 44], "key").await,
        Err(Error::Capability)
    ));
    assert_eq!(task.await.unwrap().len(), 3);
}

#[tokio::test]
async fn max_android_volume_and_zero_playback_gate() {
    let device = ok(
        r#"{"model":"yandexstation_max","architecture":"aarch64","features":["audio.jobs.v1","audio.volume.android"]}"#,
    );
    let (url, task) = server(vec![device.clone(), device, ok(r#"{"percent":0}"#)]).await;
    let client = Luna::new(&url, "yandexstation_max", None).unwrap();
    assert!(matches!(
        client.play(vec![0; 44], "key").await,
        Err(Error::Capability)
    ));
    assert_eq!(task.await.unwrap().len(), 3);
}

#[tokio::test]
async fn shell_requires_owner_opt_in_and_capability() {
    let client = Luna::new("http://127.0.0.1:1/api", "station", None).unwrap();
    assert!(matches!(client.shell("id").await, Err(Error::Capability)));
    let (url, task) = server(vec![ok(
        r#"{"model":"station","architecture":"aarch64","features":[]}"#,
    )])
    .await;
    let client = Luna::new(&url, "station", None)
        .unwrap()
        .with_owner_tools(true);
    assert!(matches!(client.shell("id").await, Err(Error::Capability)));
    assert_eq!(task.await.unwrap().len(), 1);
}

#[tokio::test]
async fn owner_file_operations_validate_input_gate_and_methods() {
    let device =
        ok(r#"{"model":"station","architecture":"aarch64","features":["owner.tools.v1"]}"#);
    let client = Luna::new("http://127.0.0.1:1/api", "station", None).unwrap();
    assert!(matches!(
        client.owner_upload("scripts", "a.sh", vec![1]).await,
        Err(Error::Capability)
    ));
    let client = client.with_owner_tools(true);
    for (kind, name) in [("sounds", "a.wav"), ("scripts", "../a.sh"), ("scripts", "")] {
        assert!(
            matches!(
                client.owner_upload(kind, name, vec![1]).await,
                Err(Error::Input)
            ),
            "{kind}/{name}"
        );
    }
    assert!(matches!(
        client.owner_upload("scripts", "a.sh", vec![]).await,
        Err(Error::Input)
    ));
    let (url, task) = server(vec![
        device.clone(),
        ok(r#"{"ok":true}"#),
        device.clone(),
        ok("[]"),
        device.clone(),
        ok("null"),
        device,
        ok("{}"),
    ])
    .await;
    let client = Luna::new(&url, "station", None)
        .unwrap()
        .with_owner_tools(true);
    client
        .owner_upload("scripts", "a.sh", b"echo".to_vec())
        .await
        .unwrap();
    assert!(client.owner_files().await.unwrap().is_empty());
    client.owner_delete("firmware", "x.bin").await.unwrap();
    client.run_script("a.sh", "echo").await.unwrap();
    let requests = task.await.unwrap();
    assert!(requests[1].starts_with("POST /api/owner/files/scripts/a.sh "));
    assert!(requests[1].ends_with("echo"));
    assert!(requests[3].starts_with("GET /api/owner/files "));
    assert!(requests[5].starts_with("DELETE /api/owner/files/firmware/x.bin "));
    assert!(requests[7].starts_with("POST /api/owner/scripts/run "));
}

#[tokio::test]
async fn package_invocation_requires_opt_in_enabled_compatible_manifest() {
    let client = Luna::new("http://127.0.0.1:1/api", "station", None).unwrap();
    assert!(matches!(
        client.invoke_plugin("tool").await,
        Err(Error::Capability)
    ));
    let device = ok(r#"{"model":"station","architecture":"aarch64","features":[]}"#);
    let off = ok(r#"[{"manifest":{"id":"tool"},"enabled":false,"compatible":true}]"#);
    let on = ok(r#"[{"manifest":{"id":"tool"},"enabled":true,"compatible":true}]"#);
    let (url, task) = server(vec![device.clone(), off, device.clone(), on, ok("{}")]).await;
    let client = Luna::new(&url, "station", None)
        .unwrap()
        .with_packages(true);
    assert!(matches!(
        client.invoke_plugin("../x").await,
        Err(Error::Input)
    ));
    assert!(matches!(
        client.invoke_plugin("tool").await,
        Err(Error::Capability)
    ));
    assert_eq!(
        client.invoke_plugin("tool").await.unwrap()["plugin"],
        "tool"
    );
    let requests = task.await.unwrap();
    assert!(requests[4].starts_with("POST /api/plugins/tool/invoke "));
}

#[tokio::test]
async fn speech_phase_requires_both_owner_and_phase_capabilities() {
    let (url, task) = server(vec![ok(
        r#"{"model":"station","architecture":"aarch64","features":["owner.tools.v1"]}"#,
    )])
    .await;
    let client = Luna::new(&url, "station", None)
        .unwrap()
        .with_owner_tools(true);
    assert!(matches!(
        client.owner_status(true).await,
        Err(Error::Capability)
    ));
    assert_eq!(task.await.unwrap().len(), 1);
}

#[tokio::test]
async fn accepted_audio_requires_valid_job_and_cleanup() {
    let device = ok(r#"{"model":"station","architecture":"aarch64","features":["audio.jobs.v1"]}"#);
    let job =
        ok(r#"{"id":"f4699352-dc59-4760-8c82-bf53e2bfcf0f","state":"queued","cleanup":"pending"}"#);
    let (url, task) = server(vec![device, job]).await;
    let client = Luna::new(&url, "station", None).unwrap();
    let result = client.play(vec![0; 44], "test-key").await.unwrap();
    assert_eq!(result.state, "queued");
    let requests = task.await.unwrap();
    assert!(requests[1].starts_with("POST /api/audio/jobs "));
    assert!(requests[1]
        .to_lowercase()
        .contains("idempotency-key: test-key"));
}

#[tokio::test]
async fn audio_status_and_cancel_validate_job_state() {
    let id = "f4699352-dc59-4760-8c82-bf53e2bfcf0f";
    let status = ok(
        r#"{"id":"f4699352-dc59-4760-8c82-bf53e2bfcf0f","state":"succeeded","cleanup":"complete"}"#,
    );
    let cancelled = ok(
        r#"{"id":"f4699352-dc59-4760-8c82-bf53e2bfcf0f","state":"cancelled","cleanup":"pending"}"#,
    );
    let (url, task) = server(vec![status, cancelled]).await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert!(matches!(
        client.audio_status("../device").await,
        Err(Error::Input)
    ));
    assert_eq!(client.audio_status(id).await.unwrap().cleanup, "complete");
    assert_eq!(client.cancel_audio(id).await.unwrap().state, "cancelled");
    let requests = task.await.unwrap();
    assert!(requests[1].starts_with(&format!("POST /api/audio/jobs/{id}/cancel ")));
}

#[tokio::test]
async fn recording_rejects_bad_wav_and_checks_microphone_before_start() {
    let device =
        ok(r#"{"model":"station","architecture":"aarch64","features":["microphone.capture"]}"#);
    let microphones = ok(r#"[{"id":"mic0"}]"#);
    let (url, task) = server(vec![device, microphones, ok("not a wav")]).await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert!(matches!(
        client.record(1, Some("mic0")).await,
        Err(Error::Response)
    ));
    let requests = task.await.unwrap();
    assert!(requests[2].starts_with("POST /api/microphone/record "));
}

#[tokio::test]
async fn recording_rejects_unknown_microphone_without_recording() {
    let (url, task) = server(vec![
        ok(r#"{"model":"station","architecture":"aarch64","features":["microphone.capture"]}"#),
        ok(r#"[{"id":"mic0"}]"#),
    ])
    .await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert!(matches!(
        client.record(1, Some("unknown")).await,
        Err(Error::Capability)
    ));
    assert_eq!(task.await.unwrap().len(), 2);
}

#[tokio::test]
async fn recording_accepts_complete_pcm_and_preserves_bytes() {
    let wav = concat!(
        "RIFF",
        "\x26\x00\x00\x00",
        "WAVE",
        "fmt ",
        "\x10\x00\x00\x00",
        "\x01\x00",
        "\x01\x00",
        "\x40\x1f\x00\x00",
        "\x00\x3e\x00\x00",
        "\x02\x00",
        "\x10\x00",
        "data",
        "\x02\x00\x00\x00",
        "\x00\x00"
    );
    let (url, task) = server(vec![
        ok(r#"{"model":"station","architecture":"aarch64","features":["microphone.capture"]}"#),
        ok(r#"[{"id":"mic0"}]"#),
        ok(wav),
    ])
    .await;
    let client = Luna::new(&url, "station", None).unwrap();
    assert_eq!(client.record(1, None).await.unwrap(), wav.as_bytes());
    task.await.unwrap();
}
