use crate::audio::*;
use crate::clock::*;
use crate::display::*;
use crate::hardware::*;
use crate::shell::*;
use crate::system::*;
use crate::terminal::*;



    #[test]
    fn ansi_is_stripped() {
        assert_eq!(strip_ansi("\x1b[31mred\x1b[0m ok \x1b[1;32mgreen\x1b[0m"), "red ok green");
        assert_eq!(strip_ansi("a\x1b[b"), "a");
        assert_eq!(strip_ansi("no esc"), "no esc");
        assert_eq!(strip_ansi("lone \x1b end"), "lone \x1b end");
    }

    #[test]
    fn short_output_not_truncated() {
        let r = terminal_reply("uptime", " 11:42 up 1 day\n");
        assert_eq!(r.text, "💻 `root@yandex-station:~# uptime`\n\n```text\n11:42 up 1 day\n```");
        assert!(r.full.is_none());
    }

    #[test]
    fn empty_output_message() {
        assert!(terminal_reply("true", "  \n").text.contains(EMPTY_OUT));
    }

    #[test]
    fn long_output_is_cut_like_python() {
        let big = "ы".repeat(5000);
        let r = terminal_reply("cat x", &big);
        assert_eq!(r.full.as_deref(), Some(big.as_str()));
        let body = r.text.split("\n... [").next().unwrap();
        assert_eq!(body.matches('ы').count(), 3500);
        assert!(r.text.chars().count() < 4096, "должно помещаться в сообщение Telegram");
        assert_eq!(terminal_reply("x", &"a".repeat(3800)).full, None);
        assert!(terminal_reply("x", &"a".repeat(3801)).full.is_some());
    }

    #[test]
    fn backticks_are_defused() {
        let r = terminal_reply("echo `id`", "```boom```");
        assert!(!r.text.contains("echo `id`"));
        assert_eq!(r.text.matches("```").count(), 2, "только открывающий и закрывающий блок");
    }

    #[test]
    fn rerun_data_fits_64_bytes() {
        assert_eq!(rerun_data("free -m"), "term_rerun:free -m");
        let d = rerun_data(&"я".repeat(40));
        assert!(d.len() <= 64, "{}", d.len());
        assert!(d.starts_with("term_rerun:я"));
    }

    #[test]
    fn vmrss_and_duration() {
        assert_eq!(parse_vmrss_kb("Name:\tx\nVmRSS:\t  4321 kB\n"), Some(4321));
        assert_eq!(parse_vmrss_kb("nothing"), None);
        assert_eq!(fmt_duration(90061), "1 д 1 ч 1 мин");
        assert_eq!(fmt_duration(61), "1 мин 1 с");
    }

    #[test]
    fn model_detection() {
        assert_eq!(model_name("yandex-mini2-HS0K\n"), "Яндекс Станция Мини 2");
        assert_eq!(model_name("whatever"), "Яндекс Станция (Универсальная)");
    }

    #[test]
    fn term_exec_map() {
        assert_eq!(term_exec_cmd("free"), "free -m");
        assert_eq!(term_exec_cmd("ls /tmp"), "ls /tmp");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn runs_shell_and_merges_stderr() {
        let r = run_sh("echo out; echo err 1>&2; exit 3", 5).await;
        assert!(!r.ok);
        assert_eq!(r.out, "out\nerr\n");
        let r = run_sh("echo привет", 5).await;
        assert!(r.ok);
        assert_eq!(r.out.trim(), "привет");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn syntax_error_is_reported_not_fatal() {
        let r = run_sh("if then fi (", 5).await;
        assert!(!r.ok);
        assert!(!r.out.is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn timeout_kills_and_reports() {
        let t = std::time::Instant::now();
        let r = run_sh("sleep 30", 1).await;
        assert!(t.elapsed().as_secs() < 5);
        assert!(!r.ok);
        assert!(r.out.contains("таймаут"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn output_is_capped() {
        let r = run_sh("head -c 2000000 /dev/zero | tr '\\0' 'a'", 10).await;
        assert!(r.out.len() as u64 <= MAX_OUT_BYTES);
    }

    #[test]
    fn volume_parsing_and_commands() {
        assert_eq!(parse_volume("Simple mixer control 'Master',0\n  Front Left: Playback 153 [60%] [on]"), Some(60));
        assert_eq!(parse_volume("[100%]"), Some(100));
        assert_eq!(parse_volume("[off]"), None);
        assert_eq!(parse_volume(""), None);
        assert!(volume_cmd(65).starts_with("amixer -q set Master 65% 2>/dev/null || amixer -q set Master 165 "));
        assert!(volume_cmd(250).contains("100%"), "выше 100 обрезается");
        assert_eq!(bar(60), "██████░░░░");
        assert_eq!(bar(0), "░░░░░░░░░░");
        assert_eq!(bar(100), "██████████");
    }

    #[test]
    fn clean_cache_keeps_runtime_files() {
        let c = clean_cache_cmd("/bkupgrade/data");
        assert!(!c.contains("rm -rf /tmp/*"));
        for keep in ["zbot*", "zb-*", "*.pid"] {
            assert!(c.contains(&format!("! -name '{keep}'")), "{keep}");
        }
        assert!(c.contains("/bkupgrade/data/quasar/daemons_logs/*.log.old"));
        assert!(c.contains("-exec rm -f {} \\;"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn clean_cache_command_really_spares_files() {
        let d = std::env::temp_dir().join(format!("zclean-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for f in ["junk.wav", "zbot.log", "x.pid", "zb-step.sh"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        let cmd = clean_cache_cmd("/nonexistent").replace("/tmp", d.to_str().unwrap());
        let _ = run_sh(&cmd, 20).await;
        assert!(!d.join("junk.wav").exists(), "мусор удалён");
        for f in ["zbot.log", "x.pid", "zb-step.sh"] {
            assert!(d.join(f).exists(), "{f} должен остаться");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    const HW_OUT: &str = "datadir=/bkupgrade/data\ntemp=52000\nfreq=1200000\ngov=interactive\nload=1.28 1.08 1.02 2/120 7000\nmem=Mem:            238         121          78           4          37         111\nflash=ubi1_0 89340 68856 15888 81% /bkupgrade\nw_ssid=Home\nw_freq=5180\nrssi=-48\nuptime=93784.12 5000.1\n";

    #[test]
    fn hardware_parsing() {
        let hw = parse_hw(HW_OUT);
        assert_eq!(hw.temp_c, Some(52.0));
        assert_eq!(hw.freq_ghz, Some(1.2));
        assert_eq!(hw.ram, Some((238, 121, 78)));
        assert_eq!(hw.flash, Some((89340, 68856)));
        assert_eq!(hw.wifi_ghz, Some("5 GHz"));
        assert_eq!(hw.rssi, Some(-48));
        assert_eq!(hw.uptime, Some(93784));
        let t = hw_text(&hw);
        assert!(t.contains("`52.0°C` 🟡 *(Теплый (Умеренно))*"), "{t}");
        assert!(t.contains("`1.20 GHz` `[interactive]`") && t.contains("`1.28, 1.08, 1.02`"));
        assert!(t.contains("**50%** (121 / 238 МБ)") && t.contains("**77%** (68856 / 89340 МБ)"));
        assert!(t.contains("`Home` (5 GHz)") && t.contains("`-48 dBm` (Отличный сигнал 🟢)"));
        assert!(t.contains("`1д 2ч 3м`") && t.contains("Флэш-диск (/bkupgrade/data)"));
    }

    #[test]
    fn hardware_missing_values_are_not_invented() {
        let t = hw_text(&parse_hw("temp=\nmem=\n"));
        assert_eq!(t.matches("`н/д`").count(), 8, "{t}");
        assert!(!t.contains("42.0") && !t.contains("1.20"));
        assert_eq!(signal_label(-85), "Очень слабый сигнал 🔴");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn hw_script_runs_here_and_parses() {
        let r = run_sh(HW_SCRIPT, 20).await;
        let hw = parse_hw(&r.out);
        assert!(hw.uptime.is_some(), "{}", r.out);
        assert!(hw.ram.is_some() || hw.load.is_some());
    }

    #[test]
    fn screen_segments_match_python_charmap() {
        // эталон посчитан CHAR_MAP из bot.py: «1337»
        let c = screen_text_cmd("1337");
        assert!(c.ends_with("led_helper.sh show B0 C0 A1 B1 C1 D1 G1 A2 B2 C2 D2 G2 A3 B3 C3"), "{c}");
        assert!(screen_text_cmd("   ").ends_with("led_helper.sh clear"));
        assert!(screen_text_cmd("ab").contains("led_helper.sh show A0 B0 C0 E0 F0 G0 C1 D1 E1 F1 G1"));
        assert_eq!(screen_text_cmd("toolong"), screen_text_cmd("tool"), "только 4 символа");
        assert!(screen_text_cmd("?").ends_with("clear"), "неизвестный символ пустой");
    }

    #[test]
    fn timer_args() {
        assert_eq!(parse_timer_arg("10m"), Some(600));
        assert_eq!(parse_timer_arg(" 30S "), Some(30));
        assert_eq!(parse_timer_arg("5"), Some(300));
        for bad in ["", "m", "xm", "-5m", "0", "0s", "1.5m", "99999999m", "10 m"] {
            assert_eq!(parse_timer_arg(bad), None, "{bad:?}");
        }
        assert_eq!(parse_timer_arg("360m"), Some(21600));
        assert_eq!(parse_timer_arg("361m"), None);
        assert_eq!(mmss(75), "0115");
        assert_eq!(mmss(1800), "3000");
        assert_eq!(mmss(0), "0000");
    }

    #[test]
    fn colors_and_models() {
        assert_eq!(rgb_color("purple"), Some("180 0 255"));
        assert_eq!(rgb_color("nope"), None);
        assert!(has_screen("Яндекс Станция Мини 2") && has_screen("Яндекс Станция (Универсальная)"));
        assert!(!has_screen("Яндекс Станция Мини 1") && !has_screen("Яндекс Станция Лайт"));
        assert!(rgb("static 1 2 3").ends_with("rgb_effects.sh static 1 2 3"));
    }

    #[test]
    fn silence_and_restore_commands_are_shaped_right() {
        let m = "/data/opt/bot/.vol_restore";
        let s = silence_cmd(m);
        assert!(s.contains("amixer get Master") && s.contains("[ ! -f '/data/opt/bot/.vol_restore' ]") && s.contains("amixer -q set Master 0%") && !s.contains("killall"));
        assert!(s.ends_with("true"));
        let r = restore_volume_cmd(m);
        assert!(r.contains("cat '/data/opt/bot/.vol_restore'") && r.contains("rm -f") && r.contains("*[!0-9]*) ;;"), "{r}");
        // оба вида команд исполняются настоящим sh без синтаксических ошибок (amixer в песочнице нет, это нормально)
        for cmd in [s, r] {
            let out = std::process::Command::new("sh").arg("-n").arg("-c").arg(&cmd).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
    }

    #[test]
    fn zapret_probe_summary() {
        assert_eq!(zapret_summary("nfq=no\nipt=\nnft=\ncfg=unknown\n"), "очередь пакетов в ядре: не определена; iptables: нет; nft: нет");
        assert_eq!(zapret_summary("nfq=yes\nipt=/usr/sbin/iptables\nnft=\ncfg=yes"), "очередь пакетов в ядре: есть; iptables: /usr/sbin/iptables; nft: нет");
        assert!(zapret_summary("nfq=no\ncfg=no").contains("нет;"));
        let out = std::process::Command::new("sh").arg("-n").arg("-c").arg(ZAPRET_PROBE).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn diagnostic_probes_are_valid_shell() {
        for cmd in [CLOCK_LEDS_PROBE, ALICE_CLI_PROBE] {
            let out = std::process::Command::new("sh").arg("-n").arg("-c").arg(cmd).output().unwrap();
            assert!(out.status.success(), "{cmd}: {}", String::from_utf8_lossy(&out.stderr));
        }
    }

    #[test]
    fn clock_parsing() {
        for (i, want) in [("7:30", (7, 30)), ("07:30", (7, 30)), ("0730", (7, 30)), ("730", (7, 30)), ("7.30", (7, 30)), ("7 30", (7, 30)), ("23:59", (23, 59)), ("0:00", (0, 0))] {
            assert_eq!(parse_clock(i), Some(want), "{i}");
        }
        for bad in ["", "24:00", "7:60", "7:5", "abc", "12345", "7::30", "7:30:00", "-1:00", "7"] {
            assert_eq!(parse_clock(bad), None, "{bad}");
        }
    }

    #[test]
    fn alarm_arithmetic() {
        // сейчас 06:17:22 по местному
        let now = 6 * 3600 + 17 * 60 + 22;
        assert_eq!(secs_until(7, 30, now), 3600 + 12 * 60 + 38);
        assert_eq!(secs_until(6, 17, now), 86400 - 22, "то же время = завтра");
        assert_eq!(secs_until(5, 0, now), 86400 - now + 5 * 3600, "уже прошло = завтра");
        assert_eq!(local_sod(1_800_000_000, 240), (1_800_000_000 + 240 * 60) % 86400);
        assert_eq!(local_sod(10, -60), 86400 - 3600 + 10, "минус через полночь");
        assert_eq!((fmt_tz(240), fmt_tz(-180), fmt_tz(330), fmt_tz(0)), ("GMT+4".into(), "GMT-3".into(), "GMT+5:30".into(), "GMT+0".into()));
        assert_eq!(fmt_clock(2 * 3600 + 17 * 60, 240), "06:17");
        assert_eq!((fmt_in(45), fmt_in(5 * 60), fmt_in(2 * 3600 + 5 * 60)), ("через 45 с".into(), "через 5 мин".into(), "через 2 ч 05 мин".into()));
    }

    #[test]
    fn sound_paths_are_safe() {
        assert!(sound_path("").unwrap().ends_with("/sounds/call_ring.wav"));
        assert!(sound_path("Мой звук").unwrap().ends_with("/sounds/Мой звук.wav"));
        assert_eq!(sound_path("/usr/share/x/alarm.wav").as_deref(), Some("/usr/share/x/alarm.wav"));
        for bad in ["/etc/passwd", "../x", "x'; reboot; '", "/a/../b.wav", "a/b", "line\nbreak", "'x'"] {
            assert_eq!(sound_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn upload_names_and_duplicates() {
        assert_eq!(safe_sound_name("Мем номер 1.MP3"), "Мем номер 1");
        assert_eq!(safe_sound_name("../../etc/pa'ss.wav"), "pa_ss");
        assert_eq!(safe_sound_name("..."), "sound");
        assert_eq!(safe_sound_name(&"я".repeat(100)).chars().count(), 40);
        let d = std::env::temp_dir().join(format!("zfp-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, c) = (d.join("a.wav"), d.join("b.wav"), d.join("c.wav"));
        std::fs::write(&a, b"RIFFsame").unwrap();
        std::fs::write(&b, b"RIFFsame").unwrap();
        std::fs::write(&c, b"RIFFdiff").unwrap();
        assert_eq!(fingerprint(&a), fingerprint(&b));
        assert_ne!(fingerprint(&a), fingerprint(&c));
        assert_eq!(fingerprint(&d.join("нет.wav")), None);
    }
