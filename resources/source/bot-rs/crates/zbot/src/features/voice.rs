//! Голос через журнал колонки. После «Алиса, …» колонка пишет распознанную фразу в `maind.log` строкой
//! `recognizedPhrase='...'`; бот читает хвост файла каждые 150 мс и реагирует на две вещи:
//!  1. слово-триггер скрипта из «Мои функции» (если голосовые триггеры включены): скрипт запускается сразу, а если у него
//!     включено глушение, колонка до этого мгновенно замолкает (громкость 0%, остановка нашего звука), чтобы ответ Алисы не прозвучал;
//!  2. слово «стоп», «хватит» и подобные, пока играет звук самого бота (таймер, будильник, саундборд): звук останавливается.
//!
//! Защита: при включении слежения старые строки журнала запоминаются и не исполняются; после загрузки колонки первые
//! 2 минуты триггеры скриптов игнорируются; один и тот же скрипт не чаще раза в минуту.
use crate::log::log;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use zstate::actions::ActionsFile;
use zstate::history::{stamp_from_unix, Event, HistoryFile, Tracker};
use zstate::settings::{norm_word, phrase_matches, SettingsFile};
use zstation::clock::unix_now;

const MIN_UPTIME_SECS: u64 = 120;
const STOP_WORDS: [&str; 9] = ["стоп", "хватит", "замолчи", "тихо", "выключи", "выключи звук", "отмена", "достаточно", "хорош"];

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// Ждущий ответа Алисы на вопрос из бота: следующий законченный ответ из журнала уходит сюда.
static ASK: std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<String>>> = std::sync::Mutex::new(None);

/// Начать ждать ответ Алисы (прежнее ожидание отменяется). Приходят куски речи Алисы по мере появления в журнале.
pub fn expect_answer() -> tokio::sync::mpsc::UnboundedReceiver<String> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    *ASK.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    rx
}

/// Ответ получен (или ждать надоело): журнал больше не разбирается ради вопроса из бота.
pub fn stop_expecting() {
    *ASK.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Речь Алисы из строки `onAliceStateChanged: SPEAKING, outputSpeech='…'`.
fn output_speech(line: &str) -> Option<String> {
    let rest = &line[line.find("outputSpeech='")? + "outputSpeech='".len()..];
    let t = rest[..rest.rfind('\'')?].trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn asking() -> bool {
    ASK.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}
static STOP: AtomicBool = AtomicBool::new(false);

/// Пока жив этот охранник, бот считает, что на колонке играет его звук (и слушает «стоп»).
pub struct Playing(());

impl Playing {
    pub fn new() -> Playing {
        STOP.store(false, Ordering::SeqCst);
        ACTIVE.fetch_add(1, Ordering::SeqCst);
        Playing(())
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Голосом попросили остановить звук. Проигрыватели проверяют это между повторами.
pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

pub fn log_path() -> Option<PathBuf> {
    let data = if zstation::target::is_dir("/bkupgrade/data") { "/bkupgrade/data" } else { "/data" };
    [format!("{data}/quasar/daemons_logs/maind.log"), "/data/quasar/daemons_logs/maind.log".to_string(), "/bkupgrade/data/quasar/daemons_logs/maind.log".to_string()]
        .into_iter()
        .find(|p| zstation::target::is_file(p))
        .map(PathBuf::from)
}

/// Фраза из строки журнала: `recognizedPhrase='...'`.
fn phrase_of(line: &str) -> Option<String> {
    let rest = line.split("recognizedPhrase='").nth(1)?;
    let phrase = rest.split('\'').next()?.trim();
    (!phrase.is_empty() && phrase != "null").then(|| phrase.to_string())
}


/// «Алиса, стоп» и просто «стоп».
fn is_stop_phrase(phrase: &str) -> bool {
    let p = norm_word(phrase);
    let p = p.strip_prefix("алиса ").unwrap_or(&p);
    STOP_WORDS.contains(&p)
}

/// Дочитывает файл с запомненного места: возвращает только новые целые строки.
/// В режиме «связь с ПК» журнал колонки читается потоком: `adb shell tail -F`, строки приходят по мере появления.
struct Follower {
    pos: u64,
    rest: String,
    stream: Option<Stream>,
}

struct Stream {
    rx: std::sync::mpsc::Receiver<String>,
    child: std::process::Child,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn open_stream(path: &Path) -> Option<Stream> {
    let a = zstation::target::adb()?;
    let p = zstation::target::q(&path.to_string_lossy());
    let mut c = zstation::target::adb_command(a);
    c.arg("shell").arg(format!("exec tail -n 0 -F {p} 2>/dev/null || exec tail -n 0 -f {p}")).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = c.spawn().ok()?;
    let out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(line.trim().to_string()).is_err() {
                break;
            }
        }
    });
    Some(Stream { rx, child })
}

impl Follower {
    fn at_end(path: &Path) -> Follower {
        if zstation::target::is_adb() {
            return Follower { pos: 0, rest: String::new(), stream: open_stream(path) };
        }
        Follower { pos: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0), rest: String::new(), stream: None }
    }

    fn poll(&mut self, path: &Path) -> Vec<String> {
        if zstation::target::is_adb() {
            let Some(st) = self.stream.as_ref() else {
                self.stream = open_stream(path); // adb пропал: пробуем снова при следующем опросе
                return Vec::new();
            };
            let mut out = Vec::new();
            loop {
                match st.rx.try_recv() {
                    Ok(l) => out.push(l),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.stream = None;
                        break;
                    }
                }
            }
            return out;
        }
        let Ok(mut f) = std::fs::File::open(path) else { return Vec::new() };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.pos {
            self.pos = 0; // файл обновили с начала
            self.rest.clear();
        }
        if len == self.pos || f.seek(SeekFrom::Start(self.pos)).is_err() {
            return Vec::new();
        }
        let mut buf = Vec::new();
        if f.take(len - self.pos).read_to_end(&mut buf).is_err() {
            return Vec::new();
        }
        self.pos = len;
        self.rest.push_str(&String::from_utf8_lossy(&buf));
        let mut out: Vec<String> = Vec::new();
        while let Some(i) = self.rest.find('\n') {
            let line: String = self.rest.drain(..=i).collect();
            out.push(line.trim().to_string());
        }
        out
    }
}

/// Где хранится «громкость до глушения» (восстанавливается при запуске бота и после скрипта).
pub fn marker(base: &Path) -> String {
    base.join(".vol_restore").to_string_lossy().into_owned()
}

static LAST_RUN: std::sync::LazyLock<std::sync::Mutex<HashMap<String, Instant>>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Запускает включённые модули, у которых среди слов есть эта фраза (одно и то же для распознанной облаком и услышанной без сети).
pub(crate) fn fire(actions: &ActionsFile, phrase: &str, marker: &str) {
    for a in actions.load().into_iter().filter(|a| a.enabled && phrase_matches(phrase, &a.voice)) {
        if zstation::system::uptime_secs().unwrap_or(u64::MAX) < MIN_UPTIME_SECS {
            log("[Голос] модуль пропущен: колонка только что загрузилась");
            continue;
        }
        {
            let mut last = LAST_RUN.lock().unwrap_or_else(|e| e.into_inner());
            if last.get(&a.id).is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
                continue;
            }
            last.insert(a.id.clone(), Instant::now());
        }
        log(&format!("[Голос] запуск «{}» по слову «{phrase}»", a.title));
        let marker = marker.to_string();
        tokio::spawn(async move {
            if a.silence {
                let _ = zstation::shell::run_sh(&zstation::audio::silence_cmd(&marker), 5).await;
                zstation::playback::stop_ours().await;
            }
            let _ = zstation::shell::run_sh(&a.command(), 60).await;
            let _ = zstation::shell::run_sh(&zstation::audio::restore_volume_cmd(&marker), 5).await;
        });
    }
}

pub fn spawn(settings: SettingsFile, actions: ActionsFile, history: HistoryFile, base: PathBuf, events: UnboundedSender<Event>) {
    tokio::spawn(async move {
        let marker = marker(&base);
        let mut follower: Option<Follower> = None;
        let mut tracker = Tracker::default();
        loop {
            let st = settings.load();
            let (triggers, record) = (st.voice_enabled, !st.history_off);
            let reacts = st.theme_ask || st.theme_reply || st.fake_ban_auto || asking();
            let busy = ACTIVE.load(Ordering::SeqCst) > 0;
            if !triggers && !busy && !record && !reacts {
                follower = None;
                tracker = Tracker::default();
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            let Some(path) = log_path() else {
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            };
            // при включении слежения старое содержимое журнала запоминается и не исполняется
            let Some(fol) = follower.as_mut() else {
                follower = Some(Follower::at_end(&path));
                continue;
            };
            // быстрые реакции (голос, стоп) требуют частого опроса; для одной только истории хватает полусекунды
            tokio::time::sleep(Duration::from_millis(if triggers || busy || reacts { 150 } else { 500 })).await;
            let tz = st.tz_min.unwrap_or(0);
            for line in fol.poll(&path) {
                let spotted = line.contains("onPhraseSpotted:");
                if spotted || line.contains("recognizedPhrase=") {
                    super::alice::on_wake(&st, spotted, &events);
                }
                if let Some(sp) = output_speech(&line) {
                    if let Some(tx) = ASK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                        let _ = tx.send(sp);
                    }
                }
                if record || asking() {
                    let fallback = || stamp_from_unix(unix_now(), tz);
                    if let Some(ev) = tracker.feed(&line, Instant::now(), tz, fallback) {
                        log(&format!("[История] «{}» -> «{}»", ev.user, ev.alice));
                        if record {
                            history.add(&ev);
                        }
                        if let Some(tx) = ASK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                            let _ = tx.send(ev.alice.clone());
                        }
                        super::alice::on_answer(&st);
                        if record {
                            let _ = events.send(ev);
                        }
                    }
                }
                let Some(phrase) = phrase_of(&line) else { continue };
                log(&format!("[Голос] распознано: «{phrase}»"));
                if busy && is_stop_phrase(&phrase) {
                    STOP.store(true, Ordering::SeqCst);
                    zstation::playback::stop_ours().await;
                    log("[Голос] звук остановлен по команде");
                    continue;
                }
                if !triggers {
                    continue;
                }
                fire(&actions, &phrase, &marker);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn speech_is_taken_between_quotes() {
        use super::output_speech;
        assert_eq!(output_speech("onAliceStateChanged: SPEAKING, outputSpeech='Сейчас в Москве +5'").as_deref(), Some("Сейчас в Москве +5"));
        assert_eq!(output_speech("x outputSpeech='Ответ с 'кавычкой' внутри'").as_deref(), Some("Ответ с 'кавычкой' внутри"));
        assert_eq!(output_speech("onAliceStateChanged: SPEAKING, outputSpeech=''"), None);
        assert_eq!(output_speech("onAliceStateChanged: LISTENING"), None);
    }

    use super::*;

    #[test]
    fn phrase_extraction() {
        let l = "[2040:2073] [2026-10-27 05:16:34.788] onRecognized recognizedPhrase='Ребут' isFinal=1";
        assert_eq!(phrase_of(l).as_deref(), Some("Ребут"));
        assert_eq!(phrase_of("recognizedPhrase='null'"), None);
        assert_eq!(phrase_of("recognizedPhrase=''"), None);
        assert_eq!(phrase_of("ничего интересного"), None);
    }

    #[test]
    fn stop_phrases() {
        for p in ["Стоп", "стоп!", "Алиса, стоп", "ХВАТИТ", "выключи звук", "Замолчи."] {
            assert!(is_stop_phrase(p), "{p}");
        }
        for p in ["включи музыку", "стоп кран", "", "поставь таймер"] {
            assert!(!is_stop_phrase(p), "{p}");
        }
    }

    #[test]
    fn follower_returns_only_new_whole_lines() {
        use std::io::Write;
        let p = std::env::temp_dir().join(format!("zfollow-{}.log", std::process::id()));
        std::fs::write(&p, "старое 1\nстарое 2\n").unwrap();
        let mut f = Follower::at_end(&p);
        assert!(f.poll(&p).is_empty(), "старое не отдаётся");
        let mut h = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        h.write_all("новое 1\nнов".as_bytes()).unwrap();
        assert_eq!(f.poll(&p), vec!["новое 1"]);
        h.write_all("ое 2\n".as_bytes()).unwrap();
        assert_eq!(f.poll(&p), vec!["новое 2"], "недописанная строка склеивается");
        std::fs::write(&p, "после ротации\n").unwrap();
        assert_eq!(f.poll(&p), vec!["после ротации"]);
    }

    #[test]
    fn playing_guard_counts_and_resets_stop() {
        STOP.store(true, Ordering::SeqCst);
        let before = ACTIVE.load(Ordering::SeqCst);
        {
            let _g = Playing::new();
            assert_eq!(ACTIVE.load(Ordering::SeqCst), before + 1);
            assert!(!stop_requested(), "новый звук сбрасывает старую просьбу остановки");
        }
        assert_eq!(ACTIVE.load(Ordering::SeqCst), before);
    }
}
