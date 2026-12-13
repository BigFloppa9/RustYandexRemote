//! Minimal structured log lines. Callers pass static event names only: never URLs, tokens or payloads.
fn line(level: &str, event: &str) {
    eprintln!(
        "{} {level} {event}",
        chrono::Utc::now().format("%Y-%m-%d %H:%M:%S%.3fZ")
    );
}

pub fn info(event: &str) {
    line("INFO", event);
}

pub fn warn(event: &str) {
    line("WARN", event);
}

pub fn error(event: &str) {
    line("ERROR", event);
}
