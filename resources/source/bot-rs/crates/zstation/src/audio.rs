//! Громкость и звуки: команды amixer и aplay, каталог звуков, загрузка своих файлов.
use crate::system::opt_dir;

/// Значение из `[NN%]` в выводе `amixer get`.
pub fn parse_volume(out: &str) -> Option<u8> {
    let i = out.find('[')?;
    let rest = &out[i + 1..];
    let end = rest.find("%]")?;
    rest[..end].parse::<u8>().ok().filter(|v| *v <= 100)
}

pub const GET_VOLUME_CMD: &str = "amixer get Master 2>/dev/null || amixer get Playback 2>/dev/null || amixer get 'Line Out' 2>/dev/null || amixer get Speaker 2>/dev/null";

/// Команда установки громкости (цепочка запасных вариантов, как у Python-версии).
pub fn volume_cmd(pct: u8) -> String {
    let pct = pct.min(100);
    let raw = (pct as f64 * 2.55) as u32;
    format!(
        "amixer -q set Master {pct}% 2>/dev/null || amixer -q set Master {raw} 2>/dev/null || amixer -q set Playback {pct}% 2>/dev/null || amixer -q set 'Line Out' {pct}% 2>/dev/null || amixer -q set Speaker {pct}% 2>/dev/null"
    )
}

pub const NATIVE_GET_CMD: &str = "amixer cget name='Master Playback Volume' 2>/dev/null";

/// Шаг штатной шкалы колонки (0..=20, по 5%) для процентов.
pub fn level_step(pct: u8) -> u32 {
    (pct.min(100) as f64 / 5.0).round() as u32
}

/// Значение `Master Playback Volume` (0..=255) для шага: 0 — тишина, шаг 1 — 49, шаг 20 — 255.
pub fn step_raw(step: u32) -> u32 {
    if step == 0 {
        0
    } else {
        (49.0 + (step.min(20) - 1) as f64 * 206.0 / 19.0).round() as u32
    }
}

pub fn raw_step(raw: u32) -> u32 {
    if raw == 0 {
        0
    } else {
        ((raw.max(49) - 49) as f64 * 19.0 / 206.0).round() as u32 + 1
    }
}

/// Уровень 0..=100 из вывода `amixer cget name='Master Playback Volume'`.
pub fn parse_native_volume(out: &str) -> Option<u8> {
    let i = out.find(": values=")? + ": values=".len();
    let n: String = out[i..].chars().take_while(|c| c.is_ascii_digit()).collect();
    Some((raw_step(n.parse().ok()?) * 5).min(100) as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeVolume {
    /// Регулятор встал на значение шкалы колонки.
    Native,
    /// Не встал или не читается: громкость поставлена тихо обычной командой.
    Fallback,
}

pub fn native_result(out: &str) -> NativeVolume {
    match out.lines().rev().map(str::trim).find(|l| !l.is_empty()) {
        Some("native") => NativeVolume::Native,
        _ => NativeVolume::Fallback,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundCheck {
    /// При смене громкости колонка проиграла сигнал.
    Sound,
    /// Громкость меняется молча.
    Silent,
    /// Сейчас что-то играет или регулятор не читается: проверку не сделать.
    Unknown,
}

pub fn sound_check_result(out: &str) -> SoundCheck {
    match out.lines().rev().map(str::trim).find(|l| !l.is_empty()) {
        Some("yes") => SoundCheck::Sound,
        Some("no") => SoundCheck::Silent,
        _ => SoundCheck::Unknown,
    }
}

/// Звучит ли смена громкости в шкале колонки: громкость сдвигается на один шаг, полторы секунды ищется воспроизведение в ALSA,
/// затем прежнее значение возвращается. Идёт музыка или значение не читается: `busy`. Последняя строка вывода: `yes`, `no` или `busy`.
pub fn sound_check_cmd() -> String {
    sound_check_script("/proc/asound")
}

pub(crate) fn sound_check_script(asound: &str) -> String {
    r#"RAW() { amixer cget name='Master Playback Volume' 2>/dev/null | grep -o ': values=[0-9]*' | head -n 1 | tr -dc 0-9; }
PL() { cat {ASOUND}/card*/pcm*p/sub*/status 2>/dev/null | grep -c RUNNING; }
r=$(RAW)
[ -n "$r" ] || { echo busy; exit 0; }
[ "$(PL)" -gt 0 ] && { echo busy; exit 0; }
o=$r
if [ "$r" -le 0 ]; then s=0; else [ "$r" -lt 49 ] && r=49; s=$(( ((r-49)*19+103)/206+1 )); fi
if [ "$s" -ge 20 ]; then t=$((s-1)); else t=$((s+1)); fi
if [ "$t" -le 0 ]; then v=0; else v=$(( (931+(t-1)*206+9)/19 )); fi
amixer -q cset name='Master Playback Volume' "$v,$v" 2>/dev/null
i=0; heard=0
while [ "$i" -lt 30 ]; do
    [ "$(PL)" -gt 0 ] && heard=1
    usleep 50000
    i=$((i + 1))
done
amixer -q cset name='Master Playback Volume' "$(RAW_ORIG)" 2>/dev/null
if [ "$heard" = 1 ]; then echo yes; else echo no; fi"#
        .replace("$(RAW_ORIG)", "$o,$o")
        .replace("{ASOUND}", asound)
}

/// Громкость в шкале самой колонки: регулятор `Master Playback Volume` ставится в значение шага (по 5%, от 49 до 255),
/// как это делает веб-панель. Результат проверяется чтением; не совпало, громкость ставится тихо обычной командой.
/// Последняя строка вывода: `native` или `fallback`.
pub fn volume_native_cmd(pct: u8) -> String {
    r#"T={T}
RAW() { amixer cget name='Master Playback Volume' 2>/dev/null | grep -o ': values=[0-9]*' | head -n 1 | tr -dc 0-9; }
STEP() { r=$(RAW); [ -z "$r" ] && return 1; if [ "$r" -le 0 ]; then echo 0; else [ "$r" -lt 49 ] && r=49; echo $(( ((r-49)*19+103)/206+1 )); fi; }
if [ "$T" -le 0 ]; then v=0; else v=$(( (931+(T-1)*206+9)/19 )); fi
amixer -q cset name='Master Playback Volume' "$v,$v" 2>/dev/null
N=$(STEP)
if [ "$N" = "$T" ]; then echo native; else {QUIET}; echo fallback; fi"#
        .replace("{T}", &level_step(pct).to_string())
        .replace("{QUIET}", &volume_cmd(pct))
}

/// Мгновенно заглушить колонку (голосовая команда: ответ Алисы не должен прозвучать). Прежняя громкость
/// запоминается в файл-метку (если метка уже есть, сохраняется самая первая), затем ставится 0%.
pub fn silence_cmd(marker: &str) -> String {
    format!(
        "V=$( ( {GET_VOLUME_CMD} ) | grep -o '\\[[0-9]*%\\]' | head -n 1 | tr -d '[]%'); [ -n \"$V\" ] && [ ! -f '{marker}' ] && echo \"$V\" > '{marker}'; {}; true",
        volume_cmd(0)
    )
}

/// Вернуть громкость, запомненную `silence_cmd` (если метка есть), и убрать метку.
pub fn restore_volume_cmd(marker: &str) -> String {
    format!(
        "if [ -f '{marker}' ]; then V=$(cat '{marker}'); rm -f '{marker}'; case \"$V\" in ''|*[!0-9]*) ;; *) amixer -q set Master \"${{V}}%\" 2>/dev/null || amixer -q set Playback \"${{V}}%\" 2>/dev/null || amixer -q set 'Line Out' \"${{V}}%\" 2>/dev/null || amixer -q set Speaker \"${{V}}%\" 2>/dev/null;; esac; fi; true"
    )
}


// ---------- очистка кэша ----------

/// Звук таймера и будильника по умолчанию (файл `call_ring.wav` в каталоге звуков).
pub const DEFAULT_ALARM_SOUND: &str = "call_ring";

/// Полный путь к звуку: имя из каталога `sounds` или готовый абсолютный путь к wav. Путь подставляется в команду
/// shell в одинарных кавычках, поэтому кавычки, управляющие символы и `..` не допускаются.
pub fn sound_path(name: &str) -> Option<String> {
    let name = if name.trim().is_empty() { DEFAULT_ALARM_SOUND } else { name.trim() };
    if name.chars().any(|c| c == '\'' || c.is_control()) || name.contains("..") {
        return None;
    }
    if name.starts_with('/') {
        return name.to_lowercase().ends_with(".wav").then(|| name.to_string());
    }
    if name.contains('/') {
        return None;
    }
    Some(format!("{}/{name}.wav", sounds_dir()))
}

/// Где может лежать ffmpeg: Entware ставит его в `/opt/bin`, остальное на случай переноса.
pub const FFMPEG_CANDIDATES: [&str; 3] = ["/opt/bin/ffmpeg", "/data/opt/bin/ffmpeg", "/bkupgrade/data/opt/bin/ffmpeg"];

/// Путь к ffmpeg на колонке или `None`: сначала известные места, затем каталоги из `PATH`.
pub fn ffmpeg_path() -> Option<String> {
    if crate::target::is_adb() {
        return crate::target::local_ffmpeg(); // в режиме ПК звуки перекодируются на компьютере
    }
    let known = FFMPEG_CANDIDATES.iter().map(|s| s.to_string());
    let in_path = std::env::var("PATH").unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(|d| format!("{d}/ffmpeg")).collect::<Vec<_>>();
    known.chain(in_path).find(|p| std::path::Path::new(p).is_file())
}

/// Команда перекодирования любого входа в wav (`rate` Гц, стерео, 16 бит). В выводе `converted`, если получилось.
pub fn ffmpeg_to_wav_cmd(ffmpeg: &str, input: &str, output: &str, rate: u32) -> String {
    format!("'{ffmpeg}' -y -nostdin -loglevel error -i '{input}' -ar {rate} -ac 2 -c:a pcm_s16le '{output}' && echo converted")
}

/// Перекодировать файл в wav на ПК или на колонке (где есть ffmpeg): `true`, если получилось.
pub async fn convert_to_wav(input: &std::path::Path, output: &std::path::Path, rate: u32) -> bool {
    let Some(ff) = ffmpeg_path() else { return false };
    if crate::target::is_adb() {
        let mut c = tokio::process::Command::new(&ff);
        c.args(["-y", "-nostdin", "-loglevel", "error", "-i"]).arg(input).args(["-ar", &rate.to_string(), "-ac", "2", "-c:a", "pcm_s16le"]).arg(output);
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        c.creation_flags(0x0800_0000);
        return matches!(tokio::time::timeout(std::time::Duration::from_secs(60), c.status()).await, Ok(Ok(s)) if s.success());
    }
    crate::shell::run_sh(&ffmpeg_to_wav_cmd(&ff, &input.to_string_lossy(), &output.to_string_lossy(), rate), 60).await.out.contains("converted")
}

pub fn sounds_dir() -> String {
    format!("{}/sounds", opt_dir())
}

/// Имена wav-файлов каталога звуков (без `.wav`), по алфавиту.
pub fn list_sounds() -> Vec<String> {
    let mut v: Vec<String> = crate::target::list(&sounds_dir())
        .into_iter()
        .filter(|n| !n.starts_with('.'))
        .filter_map(|n| n.strip_suffix(".wav").or_else(|| n.strip_suffix(".WAV")).map(str::to_string))
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// Безопасное имя файла звука из названия, присланного пользователем.
pub fn safe_sound_name(raw: &str) -> String {
    let stem = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = stem.rsplit_once('.').map(|(a, _)| a).unwrap_or(stem);
    let cleaned: String = stem.chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | ' ') { c } else { '_' }).collect();
    let cleaned: String = cleaned.trim().chars().take(40).collect();
    if cleaned.chars().all(|c| c == '_' || c == ' ') {
        "sound".to_string()
    } else {
        cleaned
    }
}

/// Отпечаток содержимого (размер и FNV-1a), чтобы узнать уже загруженный звук.
pub fn fingerprint(path: &std::path::Path) -> Option<(u64, u64)> {
    fingerprint_bytes(&std::fs::read(path).ok()?)
}

fn fingerprint_bytes(data: &[u8]) -> Option<(u64, u64)> {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Some((data.len() as u64, h))
}

/// Есть ли в каталоге звуков файл с тем же содержимым: возвращает его имя.
pub fn find_duplicate(fp: (u64, u64)) -> Option<String> {
    list_sounds().into_iter().find(|n| crate::target::read(&format!("{}/{n}.wav", sounds_dir())).and_then(|d| fingerprint_bytes(&d)) == Some(fp))
}




// ---------- саундборд ----------

/// Звуки, которых нет в саундборде по умолчанию: это не мемы, они нужны другим кнопкам или режимам.
pub const BOARD_HIDDEN: [&str; 5] = ["alarm", "call_connected", "call_ended", "fake_ban", "speech"];

/// Звук нужен не только саундборду: сирена, фейковый бан, озвучка, звуковые темы, звонок таймера. Такой файл
/// из саундборда только убирается, с колонки не удаляется и предупреждения об удалении не показывается.
pub fn used_elsewhere(name: &str) -> bool {
    matches!(name, "alarm" | "alarm_loud" | "police_warning" | "siren" | "speech" | "fake_ban" | "call_ring" | "call_connected" | "call_ended")
}

/// Первый список саундборда из имеющихся файлов: все, кроме `BOARD_HIDDEN`, по алфавиту.
pub fn default_board(files: &[String]) -> Vec<String> {
    files.iter().filter(|n| !BOARD_HIDDEN.contains(&n.as_str())).cloned().collect()
}

/// Удалить файл звука из каталога `sounds`. `true`, если файла больше нет.
pub fn delete_sound(name: &str) -> bool {
    match sound_path(name) {
        Some(p) if !name.contains('/') && p.to_lowercase().ends_with(".wav") => {
            let _ = crate::target::remove(&p);
            !crate::target::is_file(&p)
        }
        _ => false,
    }
}

#[cfg(test)]
mod board_tests {
    use super::*;

    #[test]
    fn default_board_drops_the_five_and_shifts_ids() {
        let all: Vec<String> = ["airhorn", "alarm", "alarm_loud", "bruh", "call_connected", "call_ended", "call_ring", "fake_ban", "speech", "winxp"].iter().map(|s| s.to_string()).collect();
        let b = default_board(&all);
        assert_eq!(&b[..3], &["airhorn".to_string(), "alarm_loud".to_string(), "bruh".to_string()], "id 0 airhorn, 1 alarm_loud, 2 bruh");
        for gone in BOARD_HIDDEN {
            assert!(!b.iter().any(|n| n == gone), "{gone}");
        }
    }

    #[test]
    fn shared_sounds_are_protected() {
        for n in ["siren", "alarm_loud", "police_warning", "fake_ban", "call_ring"] {
            assert!(used_elsewhere(n), "{n}");
        }
        for n in ["fart", "bruh", "airhorn", "my_sound"] {
            assert!(!used_elsewhere(n), "{n}");
        }
        assert!(!delete_sound("../x") && !delete_sound("a/b"), "путь наружу не принимается");
    }

    mod native {
        use super::super::*;
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicUsize, Ordering};

        static N: AtomicUsize = AtomicUsize::new(0);

        const AMIXER: &str = r#"#!/bin/sh
D=$FAKE_DIR
case "$1" in
cget)
    [ "$FAKE_BROKEN" = 1 ] && exit 1
    echo "numid=1,iface=MIXER,name='Master Playback Volume'"
    echo "  ; type=INTEGER,access=rw---R--,values=1,min=0,max=255,step=0"
    echo "  : values=$(cat "$D/raw")"
    ;;
-q)
    case "$2" in
    cset) for a; do last=$a; done; v=${last%%,*}; echo "$v" >> "$D/sets"; [ "$FAKE_STUCK" = 1 ] || echo "$v" > "$D/raw" ;;
    set) echo "$*" >> "$D/quiet" ;;
    esac
    ;;
esac
"#;

        struct Run {
            out: String,
            sets: Vec<u32>,
            quiet: usize,
        }

        fn run(pct: u8, start_step: u32, broken: bool, stuck: bool) -> Run {
            let d = std::env::temp_dir().join(format!("zvol-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("bin")).unwrap();
            let p = d.join("bin/amixer");
            std::fs::write(&p, AMIXER).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::write(d.join("raw"), step_raw(start_step).to_string()).unwrap();
            let path = format!("{}:{}", d.join("bin").display(), std::env::var("PATH").unwrap_or_default());
            let o = std::process::Command::new("sh")
                .arg("-c")
                .arg(volume_native_cmd(pct))
                .env("PATH", path)
                .env("FAKE_DIR", &d)
                .env("FAKE_BROKEN", if broken { "1" } else { "0" })
                .env("FAKE_STUCK", if stuck { "1" } else { "0" })
                .output()
                .unwrap();
            let r = Run {
                out: String::from_utf8_lossy(&o.stdout).to_string(),
                sets: std::fs::read_to_string(d.join("sets")).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).collect(),
                quiet: std::fs::read_to_string(d.join("quiet")).map(|t| t.lines().count()).unwrap_or(0),
            };
            let _ = std::fs::remove_dir_all(&d);
            r
        }

        #[test]
        fn scale_matches_the_speaker_steps() {
            assert_eq!((step_raw(0), step_raw(1), step_raw(8), step_raw(20)), (0, 49, 125, 255));
            for p in 0..=20 {
                assert_eq!(raw_step(step_raw(p)), p, "шаг {p}");
            }
            assert_eq!((level_step(65), level_step(67), level_step(3), level_step(100), level_step(0)), (13, 13, 1, 20, 0));
            assert_eq!(parse_native_volume("numid=1,iface=MIXER,name='Master Playback Volume'\n  ; type=INTEGER,access=rw---R--,values=1,min=0,max=255,step=0\n  : values=168\n"), Some(60));
            assert_eq!(parse_native_volume("  : values=0"), Some(0));
            assert_eq!(parse_native_volume("нет"), None);
        }

        #[test]
        fn every_step_lands_on_the_panel_value() {
            for pct in (0..=100).step_by(5) {
                let r = run(pct, 3, false, false);
                assert_eq!(native_result(&r.out), NativeVolume::Native, "{pct}%: {}", r.out);
                assert_eq!(r.sets, vec![step_raw(level_step(pct))], "{pct}%");
                assert_eq!(r.quiet, 0);
            }
            assert_eq!(run(40, 3, false, false).sets, vec![125], "40% как на сайте: шаг 8, значение 125");
        }

        #[test]
        fn off_grid_percent_is_rounded_to_a_step() {
            let r = run(67, 3, false, false);
            assert_eq!((native_result(&r.out), r.sets), (NativeVolume::Native, vec![step_raw(13)]));
        }

        #[test]
        fn unreadable_or_stuck_mixer_falls_back_quietly() {
            let r = run(60, 3, true, false);
            assert_eq!((native_result(&r.out), r.quiet >= 1), (NativeVolume::Fallback, true), "{}", r.out);
            let r = run(60, 3, false, true);
            assert_eq!((native_result(&r.out), r.quiet >= 1), (NativeVolume::Fallback, true), "регулятор не встал: ставим обычной командой");
        }

        fn run_check(start_raw: u32, broken: bool, tick: bool, playing: bool) -> (SoundCheck, Vec<u32>) {
            let d = std::env::temp_dir().join(format!("zvol-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("bin")).unwrap();
            std::fs::create_dir_all(d.join("asound/card0/pcm0p/sub0")).unwrap();
            std::fs::write(d.join("asound/card0/pcm0p/sub0/status"), if playing { "state: RUNNING\n" } else { "closed\n" }).unwrap();
            for (name, body) in [("amixer", AMIXER_TICK), ("usleep", "#!/bin/sh\nexit 0\n")] {
                let p = d.join("bin").join(name);
                std::fs::write(&p, body).unwrap();
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            std::fs::write(d.join("raw"), start_raw.to_string()).unwrap();
            let path = format!("{}:{}", d.join("bin").display(), std::env::var("PATH").unwrap_or_default());
            let o = std::process::Command::new("sh")
                .arg("-c")
                .arg(sound_check_script(d.join("asound").to_str().unwrap()))
                .env("PATH", path)
                .env("FAKE_DIR", &d)
                .env("FAKE_BROKEN", if broken { "1" } else { "0" })
                .env("FAKE_TICK", if tick { "1" } else { "0" })
                .output()
                .unwrap();
            let sets = std::fs::read_to_string(d.join("sets")).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).collect();
            let res = sound_check_result(&String::from_utf8_lossy(&o.stdout));
            let _ = std::fs::remove_dir_all(&d);
            (res, sets)
        }

        const AMIXER_TICK: &str = r#"#!/bin/sh
D=$FAKE_DIR
case "$1" in
cget)
    [ "$FAKE_BROKEN" = 1 ] && exit 1
    echo "  ; type=INTEGER,values=1,min=0,max=255,step=0"
    echo "  : values=$(cat "$D/raw")"
    ;;
-q)
    for a; do last=$a; done
    v=${last%%,*}
    n=$(wc -l < "$D/sets" 2>/dev/null || echo 0)
    echo "$v" >> "$D/sets"
    echo "$v" > "$D/raw"
    if [ "$n" = 0 ] && [ "$FAKE_TICK" = 1 ]; then echo "state: RUNNING" > "$D/asound/card0/pcm0p/sub0/status"; fi
    if [ "$n" != 0 ]; then echo closed > "$D/asound/card0/pcm0p/sub0/status"; fi
    ;;
esac
"#;

        #[test]
        fn sound_check_tells_loud_from_silent() {
            let (res, sets) = run_check(step_raw(8), false, true, false);
            assert_eq!(res, SoundCheck::Sound);
            assert_eq!(sets, vec![step_raw(9), step_raw(8)], "на шаг вверх и обратно на прежнее значение");
            let (res, sets) = run_check(step_raw(8), false, false, false);
            assert_eq!((res, sets), (SoundCheck::Silent, vec![step_raw(9), step_raw(8)]), "значение вернулось и когда звука нет");
        }

        #[test]
        fn sound_check_steps_down_at_the_top_and_restores_odd_values() {
            let (_, sets) = run_check(step_raw(20), false, true, false);
            assert_eq!(sets, vec![step_raw(19), step_raw(20)]);
            let (_, sets) = run_check(102, false, true, false);
            assert_eq!(sets.last(), Some(&102), "вне шкалы колонки: возвращается ровно то, что было");
        }

        #[test]
        fn sound_check_is_unknown_when_busy_or_unreadable() {
            let (res, sets) = run_check(step_raw(8), false, true, true);
            assert_eq!((res, sets.is_empty()), (SoundCheck::Unknown, true), "играет музыка: громкость не трогаем");
            let (res, sets) = run_check(step_raw(8), true, true, false);
            assert_eq!((res, sets.is_empty()), (SoundCheck::Unknown, true));
            assert_eq!(sound_check_result(""), SoundCheck::Unknown);
        }

        #[test]
        fn result_parsing_uses_last_line() {
            assert_eq!(native_result("шум\nnative\n"), NativeVolume::Native);
            assert_eq!(native_result(""), NativeVolume::Fallback);
        }
    }
}
