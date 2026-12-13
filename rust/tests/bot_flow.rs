mod common;
#[path = "bot_flow/features.rs"]
mod features;
use common::{run, serve, wait_for, wav, Mock, Reply, Req};
use serde_json::{json, Value};
use stationbot_luna::{
    bot::Bot, config::Config, service::Service, store::Role, telegram_api::TelegramClient,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;

const TOKEN: &str = "123456:abcdefghijklmnopqrstuv";
const MODEL: &str = "teststation";

fn device() -> String {
    json!({"model": MODEL, "architecture": "aarch64",
        "features": ["audio.volume.alsa", "led.ring.rgb", "microphone.capture", "audio.jobs.v1"],
        "led": {"ring_count": 3, "logo_count": 0}})
    .to_string()
}

async fn luna() -> Mock {
    let volume = Arc::new(Mutex::new(31u64));
    serve(move |r: &Req| match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/device") => Reply::json(&device()),
        ("GET", "/api/volume") => {
            Reply::json(&json!({"percent": *volume.lock().unwrap()}).to_string())
        }
        ("POST", "/api/volume") => {
            let value: Value = serde_json::from_slice(&r.body).unwrap();
            *volume.lock().unwrap() = value["percent"].as_u64().unwrap();
            Reply::json(&value.to_string())
        }
        ("GET", "/api/clock") => Reply::json(r#"{"available":false}"#),
        ("GET", "/api/media") => Reply::json(r#"{"state":"stopped"}"#),
        ("GET", "/api/sensors") => Reply::json(
            r#"[{"id":"temperature:z0","kind":"temperature","unit":"celsius","value":36.0}]"#,
        ),
        ("GET", "/api/plugins") => Reply::json("[]"),
        ("GET", "/api/microphone/devices") => Reply::json(r#"[{"id":"mic0"}]"#),
        ("POST", "/api/microphone/record") => Reply::bytes(wav(5)),
        ("POST", p) if p.starts_with("/api/led/") => Reply::json("{}"),
        ("POST", "/api/audio/jobs") => Reply::json(JOB_QUEUED),
        ("GET", "/api/audio/jobs") => Reply::json("[]"),
        ("GET", p) if p.starts_with("/api/audio/jobs/") => Reply::json(JOB_DONE),
        _ => Reply::status(404),
    })
    .await
}

const JOB_QUEUED: &str =
    r#"{"id":"11111111-2222-3333-4444-555555555555","state":"queued","cleanup":"pending"}"#;
const JOB_DONE: &str =
    r#"{"id":"11111111-2222-3333-4444-555555555555","state":"succeeded","cleanup":"complete"}"#;

struct Fixture {
    telegram: Mock,
    luna: Mock,
    queue: Arc<Mutex<VecDeque<Value>>>,
    service: Arc<Service>,
    shutdown: CancellationToken,
    task: tokio::task::JoinHandle<()>,
    _temp: tempfile::TempDir,
}

fn future() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600
}

fn message(update: u64, from: i64, id: u64, text: &str) -> Value {
    json!({"update_id": update, "message": {"message_id": id, "date": future(),
        "from": {"id": from, "username": format!("user{from}")},
        "chat": {"id": from, "type": "private"}, "text": text}})
}

fn callback(update: u64, from: i64, id: &str, data: &str) -> Value {
    json!({"update_id": update, "callback_query": {"id": id, "from": {"id": from},
        "data": data, "message": {"message_id": 77, "date": future(),
        "chat": {"id": from, "type": "private"}}}})
}

impl Fixture {
    async fn start() -> Self {
        Self::start_with(Vec::new()).await
    }

    async fn start_with(download: Vec<u8>) -> Self {
        Self::launch(download, None).await
    }

    /// Same bot, but pointed at a real LUNA endpoint: (base url ending in /api, expected model).
    async fn launch(download: Vec<u8>, live: Option<(String, String)>) -> Self {
        let luna = luna().await;
        let queue: Arc<Mutex<VecDeque<Value>>> = Arc::default();
        let feed = queue.clone();
        let telegram = serve(move |r: &Req| {
            if r.path.ends_with("/getUpdates") {
                let batch: Vec<Value> = feed.lock().unwrap().drain(..).collect();
                let delay = if batch.is_empty() { 40 } else { 0 };
                return Reply::json(&json!({"ok": true, "result": batch}).to_string()).after(delay);
            }
            if r.path.ends_with("/getFile") {
                return Reply::json(
                    &json!({"ok": true, "result": {"file_id": "f", "file_path": "docs/upload.bin",
                        "file_size": download.len()}})
                    .to_string(),
                );
            }
            if r.path.contains("/file/bot") {
                return Reply::bytes(download.clone());
            }
            Reply::json(r#"{"ok":true,"result":{"message_id":9}}"#)
        })
        .await;
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("config.toml");
        std::fs::write(
            &config,
            format!(
                "[bot]\nowner_id = 1\nrate_seconds = 0.1\ntimezone = \"Europe/Moscow\"\n\n[[stations]]\nid = \"test\"\nlabel = \"Тест\"\nurl = \"{}\"\nexpected_model = \"{}\"\nallow_owner_tools = true\n",
                live.as_ref()
                    .map_or_else(|| format!("http://{}/api", luna.address), |l| l.0.clone()),
                live.as_ref().map_or(MODEL, |l| l.1.as_str())
            ),
        )
        .unwrap();
        let service = Arc::new(Service::new(Config::load(&config).unwrap()).unwrap());
        let client =
            TelegramClient::new(TOKEN.into(), None, &format!("http://{}/", telegram.address))
                .unwrap();
        let bot = Bot::new(service.clone(), Arc::new(client));
        let shutdown = CancellationToken::new();
        let task = {
            let shutdown = shutdown.clone();
            tokio::spawn(async move {
                bot.run(shutdown).await.unwrap();
            })
        };
        Self {
            telegram,
            luna,
            queue,
            service,
            shutdown,
            task,
            _temp: temp,
        }
    }

    fn push(&self, update: Value) {
        self.queue.lock().unwrap().push_back(update);
    }

    fn sent(&self) -> Vec<String> {
        self.telegram
            .requests()
            .into_iter()
            .filter(|r| {
                r.path.ends_with("/sendMessage")
                    || r.path.ends_with("/editMessageText")
                    || r.path.ends_with("/sendDocument")
            })
            .map(|r| r.text())
            .collect()
    }

    async fn saw(&self, needle: &str) -> bool {
        wait_for(|| self.sent().iter().any(|m| m.contains(needle))).await
    }

    async fn stop(self) {
        self.shutdown.cancel();
        self.task.await.unwrap();
    }
}

#[test]
fn owner_gets_menu_with_live_station_state() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 10, "/start"));
        assert!(f.saw("Управление станцией").await, "{:?}", f.sent());
        let menu = f.sent().join("\n");
        assert!(menu.contains("На связи"));
        assert!(menu.contains("act:test:volume_get"));
        assert!(menu.contains("guide:test:led"));
        assert!(
            !menu.contains("guide:test:clock"),
            "clock must stay hidden when LUNA reports it unavailable"
        );
        assert!(menu.contains("access"));
        f.stop().await;
    });
}

#[test]
fn button_edits_message_in_place_with_formatted_card() {
    run(async {
        let f = Fixture::start().await;
        f.push(callback(1, 1, "cb1", "act:test:volume_get"));
        assert!(wait_for(|| !f.telegram.matching("/editMessageText").is_empty()).await);
        let edit = f.telegram.matching("/editMessageText")[0].text();
        assert!(edit.contains("Громкость"), "{edit}");
        assert!(edit.contains("31"), "{edit}");
        assert!(edit.contains("callback_data"));
        assert!(
            !edit.contains("\"percent\""),
            "raw JSON must never reach the chat: {edit}"
        );
        f.stop().await;
    });
}

#[test]
fn volume_command_reaches_station_once_even_if_telegram_redelivers() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 11, "/volume 45"));
        assert!(
            wait_for(|| f
                .luna
                .requests()
                .iter()
                .any(|r| r.method == "POST" && r.path == "/api/volume"))
            .await
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        f.push(message(2, 1, 11, "/volume 45"));
        assert!(f.saw("уже обработана").await, "{:?}", f.sent());
        let posts: Vec<_> = f
            .luna
            .requests()
            .into_iter()
            .filter(|r| r.method == "POST" && r.path == "/api/volume")
            .collect();
        assert_eq!(posts.len(), 1);
        assert_eq!(
            serde_json::from_slice::<Value>(&posts[0].body).unwrap(),
            json!({"percent": 45})
        );
        f.stop().await;
    });
}

#[test]
fn invalid_input_is_reported_as_a_card_with_home_button() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 12, "/volume abc"));
        assert!(f.saw("Не удалось выполнить действие").await);
        let card = f.sent().join("\n");
        assert!(card.contains("/volume 0–100"));
        assert!(card.contains("Главное меню"));
        assert!(f.luna.requests().iter().all(|r| r.method != "POST"));
        f.stop().await;
    });
}

#[test]
fn strangers_get_no_control_and_viewers_cannot_mutate() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 99, 20, "/menu"));
        f.push(message(2, 99, 21, "/start"));
        assert!(f.saw("Доступ не предоставлен").await);
        assert!(!f.sent().iter().any(|m| m.contains("Управление станцией")));
        f.service
            .db(|s| {
                s.invite(1, "user5", Role::Viewer, stationbot_luna::service::now())?;
                s.claim(5, "user5", stationbot_luna::service::now())?;
                s.approve(1, 5, stationbot_luna::service::now())
            })
            .unwrap();
        f.push(message(3, 5, 30, "/volume 10"));
        assert!(f.saw("Недостаточно прав").await, "{:?}", f.sent());
        assert!(f.luna.requests().iter().all(|r| r.method != "POST"));
        f.push(message(4, 5, 31, "/volume"));
        assert!(f.saw("31").await);
        f.stop().await;
    });
}

#[test]
fn recording_is_delivered_as_a_document_with_duration() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 40, "/record 5"));
        assert!(
            wait_for(|| !f.telegram.matching("/sendDocument").is_empty()).await,
            "{:?}",
            f.sent()
        );
        let upload = f.telegram.matching("/sendDocument")[0].text();
        assert!(upload.contains("recording.wav"));
        assert!(upload.contains("5.00"));
        f.stop().await;
    });
}

#[test]
fn text_prompt_flow_collects_the_next_message() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 50, "/volume"));
        assert!(f.saw("🔉").await);
        // The volume panel offers a prompt button; resolve its token from the posted keyboard.
        let panel = f.sent().join("\n");
        let marker = "Другая громкость";
        let at = panel.find(marker).unwrap();
        // JSON keys are sorted: callback_data precedes the label of the same button.
        let token = panel[..at]
            .rsplit("u:")
            .next()
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned();
        f.push(callback(2, 1, "cb2", &format!("u:{token}")));
        assert!(f.saw("Жду ваше сообщение").await);
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(message(3, 1, 51, "20"));
        assert!(
            wait_for(|| f
                .luna
                .requests()
                .iter()
                .any(|r| r.method == "POST" && r.path == "/api/volume"))
            .await
        );
        f.stop().await;
    });
}
