//! Скрипты колонки (подсветка, экран, будильник) встроены в бинарник и раскладываются при старте,
//! если их нет или они отличаются: так чистая колонка работает без Python-бота.
use std::path::Path;

pub const FILES: [(&str, &str); 4] = [
    ("rgb_effects.sh", include_str!("../scripts/rgb_effects.sh")),
    ("led_helper.sh", include_str!("../scripts/led_helper.sh")),
    ("alarm_helper.sh", include_str!("../scripts/alarm_helper.sh")),
    ("record_helper.sh", include_str!("../scripts/record_helper.sh")),
];

/// Записывает недостающие или изменившиеся файлы. Возвращает имена записанных.
pub fn deploy(dir: &Path) -> Vec<String> {
    use zstation::target;
    let mut done = Vec::new();
    let d = dir.to_string_lossy().replace('\\', "/");
    if !target::mkdir_p(&d) {
        return done;
    }
    for (name, body) in FILES {
        let p = format!("{d}/{name}");
        if target::read_to_string(&p).map(|c| c.replace("\r\n", "\n")).as_deref() == Some(body) {
            continue;
        }
        if target::write_script(&p, body) {
            done.push(name.to_string());
        }
    }
    done
}

pub fn ensure(log: &dyn Fn(&str)) {
    let dir = zstation::system::opt_dir();
    let done = deploy(Path::new(dir));
    if !done.is_empty() {
        log(&format!("Скрипты колонки обновлены в {dir}: {}", done.join(", ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn deploys_missing_and_changed_files_once() {
        let d = std::env::temp_dir().join(format!("zscripts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        assert_eq!(deploy(&d).len(), 4);
        assert!(deploy(&d).is_empty(), "второй раз ничего не пишет");
        fs::write(d.join("led_helper.sh"), "# старая версия\n").unwrap();
        assert_eq!(deploy(&d), vec!["led_helper.sh"]);
        let mode = fs::metadata(d.join("rgb_effects.sh")).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "исполняемые");
        assert!(fs::read_to_string(d.join("rgb_effects.sh")).unwrap().starts_with("#!/bin/sh"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn scripts_parse_and_never_kill_system_players() {
        for (n, b) in FILES {
            let out = std::process::Command::new("sh").arg("-n").arg("-c").arg(b).output().unwrap();
            assert!(out.status.success(), "{n}: {}", String::from_utf8_lossy(&out.stderr));
            for line in b.lines().filter(|l| !l.trim_start().starts_with('#')) {
                assert!(!(line.contains("killall") && (line.contains("aplay") || line.contains("tinyplay"))), "{n}: общий killall проигрывателей оборвёт весь звук колонки: {line}");
            }
        }
    }

    #[test]
    fn scripts_have_unix_line_endings() {
        for (n, b) in FILES {
            assert!(!b.contains('\r'), "{n}");
        }
    }
}
