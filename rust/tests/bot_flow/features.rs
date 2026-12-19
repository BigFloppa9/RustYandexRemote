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

/// Every page reachable from the main menu must be a valid Telegram payload: bounded text,
/// well-formed HTML, callback data within 64 bytes, no raw JSON leaking to the chat.
#[test]
fn every_menu_page_is_a_valid_telegram_payload() {
    run(async {
        let f = Fixture::start().await;
        f.push(message(1, 1, 300, "/start"));
        assert!(f.saw("Управление станцией").await);
        let menu = f.telegram.matching("/sendMessage")[0].text();
        let value: Value = serde_json::from_str(&menu).unwrap();
        let mut pages: Vec<String> = value["reply_markup"]["inline_keyboard"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|row| row.as_array().unwrap())
            .filter_map(|b| b["callback_data"].as_str().map(str::to_owned))
            .collect();
        for extra in ["stations", "access", "features", "help"] {
            if !pages.iter().any(|p| p == extra) {
                pages.push(extra.to_owned());
            }
        }
        assert!(pages.len() >= 15, "{pages:?}");
        for (n, data) in pages.iter().enumerate() {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            f.push(callback(10 + n as u64, 1, &format!("cb{n}"), data));
        }
        let expected = pages.len();
        assert!(
            wait_for(|| {
                f.telegram.matching("/editMessageText").len()
                    + f.telegram.matching("/sendMessage").len()
                    > expected
            })
            .await
        );
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let mut checked = 0;
        for request in f
            .telegram
            .matching("/editMessageText")
            .into_iter()
            .chain(f.telegram.matching("/sendMessage"))
        {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let text = body["text"].as_str().unwrap();
            assert!(text.chars().count() <= 4096);
            assert_eq!(body["parse_mode"], "HTML");
            assert!(!text.trim_start().starts_with('{'), "raw JSON: {text}");
            // A refusal because the mock station lacks a capability is a valid card; transport
            // or HTTP failures are not.
            assert!(
                !text.contains("HTTP") && !text.contains("Нет ответа LUNA"),
                "{text} {:?}",
                f.luna
                    .requests()
                    .iter()
                    .map(|r| format!("{} {}", r.method, r.path))
                    .collect::<Vec<_>>()
            );
            let mut stack: Vec<String> = Vec::new();
            let mut rest = text;
            while let Some(open) = rest.find('<') {
                let close = rest[open..].find('>').expect("unterminated tag") + open;
                let tag = &rest[open + 1..close];
                if let Some(name) = tag.strip_prefix('/') {
                    assert_eq!(stack.pop().as_deref(), Some(name), "{text}");
                } else {
                    let name = tag.split_whitespace().next().unwrap();
                    assert!(matches!(name, "b" | "i" | "code" | "pre" | "a"), "{tag}");
                    stack.push(name.to_owned());
                }
                rest = &rest[close + 1..];
            }
            assert!(stack.is_empty(), "{text}");
            assert!(!rest.contains('>') && !rest.contains('<'), "{text}");
            if let Some(rows) = body["reply_markup"]["inline_keyboard"].as_array() {
                for button in rows.iter().flat_map(|row| row.as_array().unwrap()) {
                    assert!(button["callback_data"].as_str().unwrap().len() <= 64);
                    assert!(!button["text"].as_str().unwrap().is_empty());
                }
            }
            checked += 1;
        }
        assert!(checked > pages.len());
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


#[test]
fn module_run_permission_is_enforced_per_role_end_to_end() {
    run(async {
        let f = Fixture::start().await;
        let src = "#!/bin/sh\n# meta name: Demo\necho ok\n";
        let id = f.service.modules.install_from_upload("test", "demo.sh", src, None).unwrap().id;
        // Invite user 7 as operator and approve.
        f.push(message(1, 1, 90, "/grant @user7 operator"));
        assert!(f.saw("Приглашение создано").await, "{:?}", f.sent());
        f.push(message(2, 7, 91, "/start"));
        assert!(f.saw("Заявк").await, "{:?}", f.sent());
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(message(3, 1, 92, "/approve 7"));
        assert!(wait_for(|| f.service.db(|s| s.role(7)).ok().flatten().is_some()).await);
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;

        // Denied by default.
        f.push(message(4, 7, 93, &format!("/module_run {id}")));
        assert!(f.saw("не разрешён").await, "{:?}", f.sent());
        assert!(f.luna.matching("scripts/run").is_empty());

        // A non-owner cannot grant themselves the permission.
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(message(5, 7, 94, &format!("/module_perm_toggle {id} operator")));
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert!(!f.service.modules.get("test", &id).unwrap().unwrap().run_operator);

        // Owner enables operator run; the operator can now run it.
        f.push(message(6, 1, 95, &format!("/module_perm_toggle {id} operator")));
        assert!(wait_for(|| f.service.modules.get("test", &id).unwrap().unwrap().run_operator).await);
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        f.push(message(7, 7, 96, &format!("/module_run {id}")));
        // The permission gate passes; the mock station has no owner tools, so execution stops there.
        assert!(f.saw("не объявляет нужную возможность").await, "{:?}", f.sent());
        let denied = f.sent().iter().filter(|m| m.contains("не разрешён")).count();
        assert_eq!(denied, 1, "{:?}", f.sent());
        f.stop().await;
    });
}

