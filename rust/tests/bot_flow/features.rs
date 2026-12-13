//! Feature-level flows: timers, access, backup/restore and LED effects.
use super::*;

fn document(update: u64, from: i64, id: u64, name: &str, size: usize, caption: &str) -> Value {
    json!({"update_id": update, "message": {"message_id": id, "date": future(),
        "from": {"id": from, "username": format!("user{from}")},
        "chat": {"id": from, "type": "private"}, "caption": caption,
        "document": {"file_id": "f", "file_name": name, "file_size": size}}})
}

#[test]
fn timer_fires_notifies_and_plays_an_alarm_through_an_audio_job() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 60, "/timer 1"));
        assert!(f.saw("Напомню").await, "{:?}", f.sent());
        assert!(f.saw("Таймер завершён").await, "{:?}", f.sent());
        let jobs = f.luna.matching("/api/audio/jobs");
        assert!(jobs.iter().any(|r| r.method == "POST"), "{jobs:?}");
        f.stop().await;
    });
}

#[test]
fn access_flow_invites_claims_approves_and_hides_operator_controls() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 70, "/grant @user7 viewer"));
        assert!(f.saw("Приглашение создано").await, "{:?}", f.sent());
        f.push(message(2, 7, 71, "/start"));
        assert!(f.saw("Заявк").await, "{:?}", f.sent());
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(message(3, 1, 72, "/approve 7"));
        assert!(wait_for(|| f.service.db(|s| s.role(7)).ok().flatten().is_some()).await);
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let before = f.sent().len();
        f.push(message(4, 7, 73, "/start"));
        assert!(wait_for(|| f.sent().len() > before).await);
        let menu = f.sent()[before..].join("\n");
        assert!(menu.contains("Управление станцией"), "{menu}");
        assert!(!menu.contains("guide:test:record"), "{menu}");
        f.push(message(5, 1, 74, "/revoke 7"));
        assert!(wait_for(|| f.service.db(|s| s.role(7)).ok().flatten().is_none()).await);
        f.stop().await;
    });
}

#[test]
fn backup_is_sent_and_restore_returns_files_from_an_uploaded_archive() {
    run(async {
        let probe = Fixture::start().await;
        probe
            .service
            .assets
            .put("sounds", "bell.wav", &wav(1), false)
            .unwrap();
        let archive = probe.service.assets.backup().unwrap();
        probe.stop().await;

        let f = Fixture::start_with(archive.clone()).await;
        f.push(message(1, 1, 80, "/backup"));
        assert!(
            wait_for(|| !f.telegram.matching("/sendDocument").is_empty()).await,
            "{:?}",
            f.sent()
        );
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(document(2, 1, 81, "backup.zip", archive.len(), "/restore"));
        assert!(f.saw("Восстановлено").await, "{:?}", f.sent());
        assert!(f
            .service
            .assets
            .inventory(Some("sounds"))
            .unwrap()
            .iter()
            .any(|i| i.name == "bell.wav"));
        f.stop().await;
    });
}

#[test]
fn restore_is_owner_only_and_a_bad_archive_changes_nothing() {
    run(async {
        let f = Fixture::start_with(b"not a zip".to_vec()).await;
        f.service
            .db(|s| {
                s.invite(1, "user5", Role::Operator, stationbot_luna::service::now())?;
                s.claim(5, "user5", stationbot_luna::service::now())?;
                s.approve(1, 5, stationbot_luna::service::now())
            })
            .unwrap();
        f.push(document(1, 5, 90, "backup.zip", 9, "/restore"));
        assert!(f.saw("Недостаточно прав").await, "{:?}", f.sent());
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(document(2, 1, 91, "backup.zip", 9, "/restore"));
        assert!(
            f.saw("Не удалось выполнить действие").await,
            "{:?}",
            f.sent()
        );
        assert!(f.service.assets.inventory(None).unwrap().is_empty());
        f.stop().await;
    });
}

#[test]
fn intercom_rings_connects_streams_voice_and_hangs_up() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 110, "/call"));
        assert!(f.saw("ожидание ответа").await, "{:?}", f.sent());
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(message(2, 1, 111, "/answer"));
        assert!(f.saw("Интерком принят").await, "{:?}", f.sent());
        assert!(
            wait_for(|| !f.telegram.matching("/sendVoice").is_empty()
                || !f.telegram.matching("/sendAudio").is_empty())
            .await,
            "{:?}",
            f.telegram
                .requests()
                .iter()
                .map(|r| r.path.clone())
                .collect::<Vec<_>>()
        );
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(message(3, 1, 112, "/hangup"));
        assert!(f.saw("Интерком завершён").await, "{:?}", f.sent());
        f.stop().await;
    });
}

#[test]
fn led_effect_drives_the_ring_and_off_releases_it() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 100, "/led_effect rainbow"));
        assert!(
            wait_for(|| !f.luna.matching("/api/led/ring").is_empty()).await,
            "{:?}",
            f.sent()
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        f.push(message(2, 1, 101, "/led_effect off"));
        assert!(wait_for(|| !f.luna.matching("/api/led/off/ring").is_empty()).await);
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(message(3, 1, 102, "/led_effect disco"));
        assert!(f.saw("/led_effect rainbow|pulse|police|off").await);
        f.stop().await;
    });
}

/// Read-only smoke against real hardware. Needs STATIONBOT_LIVE_URL and STATIONBOT_LIVE_MODEL;
/// run with `cargo test --test bot_flow live -- --ignored`.
#[test]
#[ignore]
fn live_station_read_only_smoke() {
    run(async {
        let url = std::env::var("STATIONBOT_LIVE_URL").expect("STATIONBOT_LIVE_URL");
        let model = std::env::var("STATIONBOT_LIVE_MODEL").expect("STATIONBOT_LIVE_MODEL");
        let f = Fixture::launch(Vec::new(), Some((url, model))).await;
        let mut update = 0;
        for (n, (command, needle)) in [
            ("/start", "Управление станцией"),
            ("/status", "Статус"),
            ("/volume", "Громкость"),
            ("/health", "Диагностика"),
            ("/plugins", "Пакет"),
            ("/led_effect off", "Подсветка"),
        ]
        .into_iter()
        .chain(std::env::var_os("STATIONBOT_LIVE_RECORD").map(|_| ("/record 1", "recording")))
        .enumerate()
        {
            update += 1;
            f.push(message(update, 1, 200 + n as u64, command));
            let seen = wait_for(|| {
                f.sent().iter().any(|m| m.contains(needle))
                    || f.telegram
                        .requests()
                        .iter()
                        .any(|r| r.text().contains(needle))
            })
            .await;
            println!("{command}: {}", if seen { "ok" } else { "MISSING" });
            assert!(seen, "{command}: {:?}", f.sent());
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        let all = f.sent().join("\n");
        assert!(!all.contains("Не удалось выполнить действие"), "{all}");
        f.stop().await;
    });
}
