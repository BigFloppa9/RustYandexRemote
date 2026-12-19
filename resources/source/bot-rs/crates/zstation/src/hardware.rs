//! Диагностика железа: разбор телеметрии и текст отчёта.
use crate::terminal::bar;

/// Один запуск собирает всё; вывод разбирает `parse_hw`.
pub const HW_SCRIPT: &str = "D=/data; [ -d /bkupgrade/data ] && D=/bkupgrade/data
echo \"datadir=$D\"
echo \"temp=$(cat /sys/class/thermal/thermal_zone0/temp 2>/dev/null)\"
echo \"freq=$(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq 2>/dev/null)\"
echo \"gov=$(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null)\"
echo \"load=$(cat /proc/loadavg 2>/dev/null)\"
echo \"mem=$(free -m 2>/dev/null | grep '^Mem:')\"
echo \"flash=$(df -m $D 2>/dev/null | tail -n 1)\"
wpa_cli status 2>/dev/null | grep -E '^(ssid|freq)=' | sed 's/^/w_/'
echo \"rssi=$(wpa_cli signal_poll 2>/dev/null | grep RSSI | cut -d= -f2)\"
echo \"uptime=$(cat /proc/uptime 2>/dev/null)\"";

#[derive(Debug, Default, PartialEq)]
pub struct Hw {
    pub data_dir: String,
    pub temp_c: Option<f64>,
    pub freq_ghz: Option<f64>,
    pub governor: Option<String>,
    pub load: Option<(String, String, String)>,
    /// всего, занято, свободно (МБ)
    pub ram: Option<(u64, u64, u64)>,
    /// всего, занято (МБ)
    pub flash: Option<(u64, u64)>,
    pub ssid: Option<String>,
    pub wifi_ghz: Option<&'static str>,
    pub rssi: Option<i32>,
    pub uptime: Option<u64>,
}

pub fn parse_hw(out: &str) -> Hw {
    let mut hw = Hw { data_dir: "/data".into(), ..Default::default() };
    for line in out.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        match k {
            "datadir" => hw.data_dir = v.to_string(),
            "temp" => hw.temp_c = v.parse::<f64>().ok().map(|t| t / 1000.0),
            "freq" => hw.freq_ghz = v.parse::<f64>().ok().map(|f| f / 1_000_000.0),
            "gov" => hw.governor = Some(v.to_string()),
            "load" => {
                let p: Vec<&str> = v.split_whitespace().collect();
                if p.len() >= 3 {
                    hw.load = Some((p[0].into(), p[1].into(), p[2].into()));
                }
            }
            "mem" => {
                let p: Vec<&str> = v.split_whitespace().collect();
                if p.len() >= 4 {
                    if let (Ok(t), Ok(u), Ok(f)) = (p[1].parse(), p[2].parse(), p[3].parse()) {
                        hw.ram = Some((t, u, f));
                    }
                }
            }
            "flash" => {
                let p: Vec<&str> = v.split_whitespace().collect();
                if p.len() >= 4 {
                    if let (Ok(t), Ok(u)) = (p[1].parse(), p[2].parse()) {
                        hw.flash = Some((t, u));
                    }
                }
            }
            "w_ssid" => hw.ssid = Some(v.to_string()),
            "w_freq" => hw.wifi_ghz = v.parse::<u32>().ok().map(|f| if f > 3000 { "5 GHz" } else { "2.4 GHz" }),
            "rssi" => hw.rssi = v.parse().ok(),
            "uptime" => hw.uptime = v.split_whitespace().next().and_then(|x| x.split('.').next()).and_then(|x| x.parse().ok()),
            _ => {}
        }
    }
    hw
}

fn pct(used: u64, total: u64) -> u32 {
    (used * 100).checked_div(total).unwrap_or(0) as u32
}

/// Оценка сигнала Wi-Fi. В Python-версии текст «Отличный сигнал» был зашит, здесь считается по RSSI.
pub(crate) fn signal_label(rssi: i32) -> &'static str {
    match rssi {
        r if r >= -60 => "Отличный сигнал 🟢",
        r if r >= -70 => "Хороший сигнал 🟡",
        r if r >= -80 => "Слабый сигнал 🟠",
        _ => "Очень слабый сигнал 🔴",
    }
}

/// Текст как у Python-версии; чего не удалось прочитать, там `н/д` (без выдуманных значений).
pub fn hw_text(hw: &Hw) -> String {
    let na = "н/д";
    let temp = match hw.temp_c {
        Some(t) => {
            let (icon, st) = if t < 50.0 { ("🟢", "Холодный (Норма)") } else if t < 68.0 { ("🟡", "Теплый (Умеренно)") } else { ("🔴", "Горячий (Внимание!)") };
            format!("`{t:.1}°C` {icon} *({st})*")
        }
        None => format!("`{na}`"),
    };
    let freq = match (hw.freq_ghz, &hw.governor) {
        (Some(f), Some(g)) => format!("`{f:.2} GHz` `[{g}]`"),
        (Some(f), None) => format!("`{f:.2} GHz`"),
        _ => format!("`{na}`"),
    };
    let load = hw.load.as_ref().map(|(a, b, c)| format!("`{a}, {b}, {c}`")).unwrap_or_else(|| format!("`{na}`"));
    let ram = match hw.ram {
        Some((t, u, _)) => format!("`[{}]` **{}%** ({u} / {t} МБ)", bar(pct(u, t)), pct(u, t)),
        None => format!("`{na}`"),
    };
    let flash = match hw.flash {
        Some((t, u)) => format!("`[{}]` **{}%** ({u} / {t} МБ)", bar(pct(u, t)), pct(u, t)),
        None => format!("`{na}`"),
    };
    let wifi = match (&hw.ssid, hw.wifi_ghz) {
        (Some(s), Some(g)) => format!("`{s}` ({g})"),
        (Some(s), None) => format!("`{s}`"),
        _ => format!("`{na}`"),
    };
    let rssi = hw.rssi.map(|r| format!("`{r} dBm` ({})", signal_label(r))).unwrap_or_else(|| format!("`{na}`"));
    let up = hw.uptime.map(|s| {
        let (d, h, m) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
        if d > 0 { format!("{d}д {h}ч {m}м") } else { format!("{h}ч {m}м") }
    });
    format!(
        "🩺 **Диагностика железа Яндекс Станции (Hardware Health)**\n\n\
         🌡️ **Температура CPU:** {temp}\n\
         ⚡ **Частота CPU:** {freq}\n\
         📈 **Загрузка CPU (Load Avg):** {load}\n\n\
         🧠 **Оперативная память (RAM):**\n{ram}\n\n\
         💾 **Флэш-диск ({}):**\n{flash}\n\n\
         📶 **Сеть Wi-Fi:** {wifi}\n\
         📊 **Сигнал RSSI:** {rssi}\n\
         ⏱️ **Аптайм системы:** `{}`",
        hw.data_dir,
        up.unwrap_or_else(|| na.to_string())
    )
}

// ---------- экран и подсветка (скрипты колонки rgb_effects.sh и led_helper.sh) ----------

