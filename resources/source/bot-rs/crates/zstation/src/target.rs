//! Куда направлены команды и файлы колонки. По умолчанию бот работает на самой колонке и ходит в её файловую систему напрямую.
//! В режиме «связь с ПК» бот работает на компьютере, а всё, что относится к колонке, идёт через `adb -s <ip:порт>`.
//! Файлы самого бота (настройки, доступы, журнал) в обоих режимах лежат там, где работает бот.
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct Adb {
    pub exe: String,
    pub serial: String,
}

static ADB: OnceLock<Adb> = OnceLock::new();

/// Включить режим «связь с ПК».
pub fn use_adb(exe: &str, serial: &str) {
    let _ = ADB.set(Adb { exe: exe.to_string(), serial: serial.to_string() });
}

pub fn adb() -> Option<&'static Adb> {
    ADB.get()
}

pub fn is_adb() -> bool {
    ADB.get().is_some()
}

/// `adb connect <ip:порт>`: `true`, если колонка подключена (или режим не adb).
pub fn connect() -> bool {
    let Some(a) = adb() else { return true };
    let mut c = Command::new(&a.exe);
    c.arg("connect").arg(&a.serial).stdin(Stdio::null());
    hide(&mut c);
    output_t(c, 15).is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("connected"))
}

/// Колонка отвечает на команду через adb (в локальном режиме всегда).
pub fn alive() -> bool {
    !is_adb() || sh_out("echo zbot_ok").is_some_and(|(_, o)| String::from_utf8_lossy(&o).contains("zbot_ok"))
}

/// Где искать adb: указанный путь, рядом с программой, `resources/adb` пакета, затем PATH.
pub fn find_adb(configured: &str) -> String {
    let name = if cfg!(windows) { "adb.exe" } else { "adb" };
    if !configured.is_empty() && Path::new(configured).is_file() {
        return configured.to_string();
    }
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let mut cands = Vec::new();
    if let Some(d) = &dir {
        cands.extend([d.join(name), d.join("adb").join(name), d.join("resources").join("adb").join(name), d.join("platform-tools").join(name), d.join("..").join("adb").join(name)]);
    }
    cands.into_iter().find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string())
}

/// Строка в одинарных кавычках для sh.
pub fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(windows)]
fn hide(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
fn hide(_: &mut Command) {}

/// Запустить команду с ограничением по времени (adb без связи может висеть очень долго). `None`: не запустилась или не уложилась.
fn output_t(mut c: Command, secs: u64) -> Option<std::process::Output> {
    use std::io::Read;
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().ok()?;
    let (mut out, mut err) = (child.stdout.take()?, child.stderr.take()?);
    let t_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let t_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err.read_to_end(&mut b);
        b
    });
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    Some(std::process::Output { status, stdout: t_out.join().unwrap_or_default(), stderr: t_err.join().unwrap_or_default() })
}

/// Готовая команда `adb -s <колонка> ...` (без окна консоли на Windows).
pub fn adb_command(a: &Adb) -> Command {
    let mut c = Command::new(&a.exe);
    c.arg("-s").arg(&a.serial).stdin(Stdio::null());
    hide(&mut c);
    c
}

/// То же для tokio.
pub fn adb_tokio(a: &Adb) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(&a.exe);
    c.arg("-s").arg(&a.serial).stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    c
}

/// Выполнить команду на колонке и вернуть stdout (stderr склеен). `None`: не удалось запустить adb.
pub fn sh_out(cmd: &str) -> Option<(bool, Vec<u8>)> {
    let a = adb()?;
    let mut c = adb_command(a);
    c.arg("shell").arg(format!("exec 2>&1; {cmd}"));
    let o = output_t(c, 20)?;
    Some((o.status.success(), o.stdout))
}

fn sh_ok(cmd: &str) -> bool {
    sh_out(cmd).is_some_and(|(ok, _)| ok)
}

/// Прочитать файл колонки.
pub fn read(path: &str) -> Option<Vec<u8>> {
    match adb() {
        None => std::fs::read(path).ok(),
        Some(a) => {
            let mut c = adb_command(a);
            c.arg("exec-out").arg(format!("cat {}", q(path)));
            let o = output_t(c, 30)?;
            o.status.success().then_some(o.stdout)
        }
    }
}

pub fn read_to_string(path: &str) -> Option<String> {
    read(path).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Передать локальный файл на колонку (в локальном режиме: копия).
pub fn push(local: &Path, remote: &str) -> bool {
    match adb() {
        None => std::fs::copy(local, remote).is_ok(),
        Some(a) => {
            let mut c = adb_command(a);
            c.arg("push").arg(local).arg(remote);
            output_t(c, 120).is_some_and(|o| o.status.success())
        }
    }
}

/// Забрать файл с колонки в локальный.
pub fn pull(remote: &str, local: &Path) -> bool {
    match adb() {
        None => std::fs::copy(remote, local).is_ok(),
        Some(a) => {
            let mut c = adb_command(a);
            c.arg("pull").arg(remote).arg(local);
            output_t(c, 120).is_some_and(|o| o.status.success())
        }
    }
}

/// Записать байты в файл колонки.
pub fn write(path: &str, data: &[u8]) -> bool {
    match adb() {
        None => std::fs::write(path, data).is_ok(),
        Some(_) => {
            let tmp = std::env::temp_dir().join(format!("zbot_push_{}_{}", std::process::id(), path.rsplit('/').next().unwrap_or("f")));
            let ok = std::fs::write(&tmp, data).is_ok() && push(&tmp, path);
            let _ = std::fs::remove_file(&tmp);
            ok
        }
    }
}

pub fn is_file(path: &str) -> bool {
    match adb() {
        None => Path::new(path).is_file(),
        Some(_) => sh_ok(&format!("[ -f {} ]", q(path))),
    }
}

pub fn is_dir(path: &str) -> bool {
    match adb() {
        None => Path::new(path).is_dir(),
        Some(_) => sh_ok(&format!("[ -d {} ]", q(path))),
    }
}

/// Размер файла в байтах.
pub fn size(path: &str) -> Option<u64> {
    match adb() {
        None => std::fs::metadata(path).ok().map(|m| m.len()),
        Some(_) => sh_out(&format!("wc -c < {}", q(path))).filter(|(ok, _)| *ok).and_then(|(_, o)| String::from_utf8_lossy(&o).trim().parse().ok()),
    }
}

/// Имена файлов каталога колонки.
pub fn list(dir: &str) -> Vec<String> {
    match adb() {
        None => std::fs::read_dir(dir).map(|d| d.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default(),
        Some(_) => sh_out(&format!("ls -1 {} 2>/dev/null", q(dir))).map(|(_, o)| String::from_utf8_lossy(&o).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()).unwrap_or_default(),
    }
}

pub fn remove(path: &str) -> bool {
    match adb() {
        None => std::fs::remove_file(path).is_ok() || !Path::new(path).exists(),
        Some(_) => sh_ok(&format!("rm -f {}", q(path))),
    }
}

pub fn mkdir_p(path: &str) -> bool {
    match adb() {
        None => std::fs::create_dir_all(path).is_ok(),
        Some(_) => sh_ok(&format!("mkdir -p {}", q(path))),
    }
}

/// Записать скрипт и сделать его исполняемым.
pub fn write_script(path: &str, body: &str) -> bool {
    if !write(path, body.as_bytes()) {
        return false;
    }
    match adb() {
        None => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
            }
            true
        }
        Some(_) => sh_ok(&format!("chmod 755 {}", q(path))),
    }
}

/// Ffmpeg на ПК: рядом с программой или в PATH (на колонке в режиме ПК перекодировать нечем).
pub fn local_ffmpeg() -> Option<String> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name)));
    let in_path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join(name)).collect::<Vec<_>>()).unwrap_or_default();
    beside.into_iter().chain(in_path).find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_survives_apostrophes() {
        assert_eq!(q("a b"), "'a b'");
        assert_eq!(q("it's"), "'it'\\''s'");
    }

    #[test]
    fn local_mode_roundtrip() {
        assert!(!is_adb());
        let d = std::env::temp_dir().join(format!("ztarget-{}", std::process::id()));
        let ds = d.to_string_lossy().into_owned();
        assert!(mkdir_p(&ds) && is_dir(&ds));
        let f = format!("{ds}/a.txt");
        assert!(write(&f, b"abc") && is_file(&f) && size(&f) == Some(3) && read_to_string(&f).as_deref() == Some("abc"));
        assert_eq!(list(&ds), vec!["a.txt".to_string()]);
        assert!(remove(&f) && !is_file(&f));
        let _ = std::fs::remove_dir_all(&d);
    }
}
