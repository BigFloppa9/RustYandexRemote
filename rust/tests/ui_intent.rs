use stationbot_luna::ui_intent::{Intent, IntentError, Intents};
use std::time::{Duration, Instant};

fn intent() -> Intent {
    Intent {
        user: 1,
        station: "mini".into(),
        mode: "do".into(),
        action: "volume".into(),
        args: vec!["25".into()],
        once: true,
    }
}

#[test]
fn callback_is_bound_to_user_station_and_single_use() {
    let mut intents = Intents::default();
    let now = Instant::now();
    let token = intents.button(intent(), now);
    assert!(token.len() <= 64);
    assert!(matches!(
        intents.resolve(&token, 2, "mini", now),
        Err(IntentError::Mismatch)
    ));
    assert!(matches!(
        intents.resolve(&token, 1, "other", now),
        Err(IntentError::Mismatch)
    ));
    assert_eq!(
        intents.resolve(&token, 1, "mini", now).unwrap().action,
        "volume"
    );
    assert!(matches!(
        intents.resolve(&token, 1, "mini", now),
        Err(IntentError::Expired)
    ));
}

#[test]
fn expired_buttons_and_prompts_cannot_be_replayed() {
    let mut intents = Intents::default();
    let now = Instant::now();
    let token = intents.button(intent(), now);
    assert!(matches!(
        intents.resolve(&token, 1, "mini", now + Duration::from_secs(1800)),
        Err(IntentError::Expired)
    ));
    intents.prompt(intent(), now);
    assert!(matches!(
        intents.take_input(1, "other", now),
        Err(IntentError::Mismatch)
    ));
    assert!(intents.take_input(1, "mini", now).unwrap().is_none());
    intents.prompt(intent(), now);
    assert!(matches!(
        intents.take_input(1, "mini", now + Duration::from_secs(600)),
        Err(IntentError::Expired)
    ));
}
