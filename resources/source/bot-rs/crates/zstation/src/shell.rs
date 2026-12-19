//! Запуск команд sh на колонке с лимитами по времени и размеру вывода.
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Лимит вывода команды (защита от `cat /dev/zero`).
pub(crate) const MAX_OUT_BYTES: u64 = 512 * 1024;
const PATH_PREFIX: &str = "/opt/bin:/opt/sbin:/data/opt/bin:/bkupgrade/data/opt/bin";

/// PATH для запускаемых программ: каталоги Entware и данных колонки впереди системных.
pub(crate) fn path_env() -> String {
    match std::env::var("PATH") {
        Ok(p) if !p.is_empty() => format!("{PATH_PREFIX}:{p}"),
        _ => format!("{PATH_PREFIX}:/usr/bin:/bin:/usr/sbin:/sbin"),
    }
}

pub struct RunResult {
    pub ok: bool,
    pub out: String,
}

/// Убирает ANSI-последовательности вида ESC [ цифры/; буква.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' && it.peek() == Some(&'[') {
            let mut look = it.clone();
            look.next();
            let mut n = 0usize;
            while let Some(&d) = look.peek() {
                if d.is_ascii_digit() || d == ';' {
                    look.next();
                    n += 1;
                } else {
                    break;
                }
            }
            if let Some(&l) = look.peek() {
                if l.is_ascii_alphabetic() {
                    look.next();
                    it = look;
                    let _ = n;
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

async fn read_limited<R: AsyncRead + Unpin>(r: Option<R>) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(r) = r {
        let _ = r.take(MAX_OUT_BYTES).read_to_end(&mut buf).await;
    }
    buf
}

static CMD_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Режим «связь с ПК»: команда выполняется на колонке через `adb shell`. Многострочные и длинные команды уходят файлом-скриптом,
/// чтобы не зависеть от разбора аргументов на Windows.
async fn run_adb(a: &crate::target::Adb, cmd: &str, timeout_s: u64) -> RunResult {
    use std::process::Stdio;
    let path = format!("export PATH={PATH_PREFIX}:$PATH; exec 2>&1; ");
    let (line, script) = if cmd.contains('\n') || cmd.len() > 2500 {
        let n = CMD_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let remote = format!("/tmp/zbot_cmd_{}_{n}.sh", std::process::id());
        let local = std::env::temp_dir().join(format!("zbot_cmd_{}_{n}.sh", std::process::id()));
        let ok = std::fs::write(&local, format!("{path}{cmd}\n").replace("\r\n", "\n")).is_ok() && crate::target::push(&local, &remote);
        let _ = std::fs::remove_file(&local);
        if !ok {
            return RunResult { ok: false, out: "не удалось передать команду на колонку через adb".into() };
        }
        (format!("sh {remote}; r=$?; rm -f {remote}; exit $r"), true)
    } else {
        (format!("{path}{cmd}"), false)
    };
    let _ = script;
    let child = crate::target::adb_tokio(a).arg("shell").arg(line).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return RunResult { ok: false, out: format!("не удалось запустить adb: {e}") },
    };
    let stdout = child.stdout.take();
    let work = async {
        let (buf, status) = tokio::join!(read_limited(stdout), child.wait());
        (buf, status)
    };
    match tokio::time::timeout(Duration::from_secs(timeout_s), work).await {
        Ok((buf, status)) => RunResult { ok: status.map(|s| s.success()).unwrap_or(false), out: String::from_utf8_lossy(&buf).replace("\r\n", "\n") },
        Err(_) => RunResult { ok: false, out: format!("(таймаут {timeout_s} с, команда остановлена)") },
    }
}

/// Выполняет команду через `sh`; stderr объединяется со stdout; по таймауту процесс убивается.
pub async fn run_sh(cmd: &str, timeout_s: u64) -> RunResult {
    use std::process::Stdio;
    use tokio::process::Command;
    if let Some(a) = crate::target::adb() {
        return run_adb(a, cmd, timeout_s).await;
    }
    let path = match std::env::var("PATH") {
        Ok(p) if !p.is_empty() => format!("{PATH_PREFIX}:{p}"),
        _ => format!("{PATH_PREFIX}:/usr/bin:/bin:/usr/sbin:/sbin"),
    };
    let child = Command::new("sh")
        .arg("-c")
        .arg("exec 2>&1; eval \"$1\"")
        .arg("zbot-sh")
        .arg(cmd)
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return RunResult { ok: false, out: format!("не удалось запустить sh: {e}") },
    };
    let stdout = child.stdout.take();
    let work = async {
        let (buf, status) = tokio::join!(read_limited(stdout), child.wait());
        (buf, status)
    };
    match tokio::time::timeout(Duration::from_secs(timeout_s), work).await {
        Ok((buf, status)) => RunResult {
            ok: status.map(|s| s.success()).unwrap_or(false),
            out: String::from_utf8_lossy(&buf).into_owned(),
        },
        Err(_) => RunResult { ok: false, out: format!("(таймаут {timeout_s} с, команда остановлена)") },
    }
}

