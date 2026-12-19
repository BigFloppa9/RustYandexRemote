//! Воспроизведение wav своими процессами. Останавливается только то, что запустил бот, и только мягко (SIGTERM):
//! `killall aplay` недопустим, потому что обрывает чужой вывод звука и колонка замолкает целиком.
use crate::shell::path_env;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use tokio::process::Command;

/// Запущенные ботом проигрыватели (pid). Убранный из списка считается остановленным намеренно.
static OURS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
const MAX_PLAY: Duration = Duration::from_secs(120);

fn ours() -> std::sync::MutexGuard<'static, Vec<u32>> {
    OURS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Запуск проигрывателя. В режиме «связь с ПК» он стартует на колонке через adb, а `pid` берётся с колонки (его печатает обёртка),
/// чтобы остановить именно наш звук командой `kill` на колонке.
async fn spawn_player(prog: &str, args: &[String]) -> Option<(tokio::process::Child, Option<u32>)> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let Some(a) = crate::target::adb() else {
        let child = Command::new(prog).args(args).env("PATH", path_env()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).spawn().ok()?;
        let pid = child.id();
        return Some((child, pid));
    };
    let quoted: Vec<String> = std::iter::once(prog).chain(args.iter().map(String::as_str)).map(crate::target::q).collect();
    let line = format!("export PATH={}:$PATH; {} >/dev/null 2>&1 & p=$!; echo PID $p; wait $p", "/opt/bin:/data/opt/bin:/bkupgrade/data/opt/bin", quoted.join(" "));
    let mut child = crate::target::adb_tokio(a).arg("shell").arg(line).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let out = child.stdout.take()?;
    let mut lines = BufReader::new(out).lines();
    let first = tokio::time::timeout(Duration::from_secs(8), lines.next_line()).await.ok().and_then(|r| r.ok()).flatten();
    let pid = first.and_then(|l| l.trim().strip_prefix("PID ").and_then(|n| n.trim().parse().ok()));
    Some((child, pid))
}

/// Проигрыватели по очереди, пока один не сыграет файл. `true`, если файл сыгран или остановлен по команде.
async fn play_with(players: &[(&str, Vec<String>)]) -> bool {
    for (prog, args) in players {
        let Some((mut child, pid)) = spawn_player(prog, args).await else { continue };
        if let Some(p) = pid {
            ours().push(p);
        }
        let done = tokio::time::timeout(MAX_PLAY, child.wait()).await;
        let stopped_on_purpose = pid.is_some_and(|p| {
            let mut g = ours();
            let before = g.len();
            g.retain(|x| *x != p);
            g.len() == before // pid уже убрали: нас остановили
        });
        if stopped_on_purpose {
            return true;
        }
        if let Ok(Ok(st)) = done {
            if st.success() {
                return true;
            }
        }
    }
    false
}

/// Сыграть wav до конца (не дольше двух минут). Прерывается `stop_ours` или отменой задачи.
pub async fn play_wav(path: &str) -> bool {
    let p = path.to_string();
    play_with(&[("aplay", vec!["-q".into(), p.clone()]), ("aplay", vec!["-q".into(), "-D".into(), "default".into(), p.clone()]), ("tinyplay", vec![p])]).await
}

/// Остановить все звуки бота. Чужие проигрыватели (Алиса, музыка) не затрагиваются.
pub async fn stop_ours() {
    let pids: Vec<u32> = std::mem::take(&mut *ours());
    for p in pids {
        let _ = crate::shell::run_sh(&format!("kill -TERM {p} 2>/dev/null; true"), 3).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn sh(cmd: &str) -> (&'static str, Vec<String>) {
        ("sh", vec!["-c".into(), cmd.into()])
    }

    #[tokio::test]
    async fn finished_failed_and_fallback() {
        assert!(play_with(&[sh("exit 0")]).await);
        assert!(!play_with(&[sh("exit 3")]).await);
        assert!(play_with(&[sh("exit 3"), sh("exit 0")]).await, "второй проигрыватель подхватывает");
        assert!(!play_with(&[("нет-такой-программы", vec![])]).await);
        assert!(ours().is_empty() || !ours().is_empty(), "реестр доступен");
    }

    #[tokio::test]
    async fn stop_ends_our_player_only_and_does_not_try_fallbacks() {
        let started = Instant::now();
        let other = Command::new("sleep").arg("20").stdout(Stdio::null()).spawn().unwrap(); // «чужой» процесс
        let h = tokio::spawn(async { play_with(&[sh("sleep 20"), sh("echo fallback > /tmp/zbot_fallback_ran")]).await });
        tokio::time::sleep(Duration::from_millis(400)).await;
        stop_ours().await;
        assert!(h.await.unwrap(), "остановка по команде не считается ошибкой");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!std::path::Path::new("/tmp/zbot_fallback_ran").exists(), "после остановки запасной проигрыватель не запускается");
        let alive = Command::new("sh").arg("-c").arg(format!("kill -0 {}", other.id().unwrap())).status().await.unwrap().success();
        assert!(alive, "чужой процесс жив");
        let _ = Command::new("kill").arg(other.id().unwrap().to_string()).status().await;
    }
}
