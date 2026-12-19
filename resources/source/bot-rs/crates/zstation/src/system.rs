//! Сведения о колонке и боте: модель, память, время работы, пути.

pub(crate) fn parse_vmrss_kb(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|n| n.parse().ok())
}

pub fn rss_kb() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|s| parse_vmrss_kb(&s))
}

pub fn uptime_secs() -> Option<u64> {
    crate::target::read_to_string("/proc/uptime")
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.split('.').next()).and_then(|v| v.parse().ok()))
}

pub fn fmt_duration(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs % 86400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d} д {h} ч {m} мин")
    } else if h > 0 {
        format!("{h} ч {m} мин")
    } else {
        format!("{m} мин {} с", secs % 60)
    }
}

/// Название модели по имени хоста (полное определение будет в Фазе 2).
pub(crate) fn model_name(hostname: &str) -> &'static str {
    let h = hostname.trim().to_lowercase();
    if h.contains("mini2") || h.contains("mini-2") {
        "Яндекс Станция Мини 2"
    } else if h.contains("lite") || h.contains("plum") {
        "Яндекс Станция Лайт"
    } else {
        "Яндекс Станция (Универсальная)"
    }
}

pub fn station_model() -> &'static str {
    model_name(&crate::target::read_to_string("/etc/hostname").unwrap_or_default())
}

/// Каталог со скриптами и звуками колонки.
pub fn opt_dir() -> &'static str {
    static DIR: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    DIR.get_or_init(|| if crate::target::is_dir("/bkupgrade/data/opt") { "/bkupgrade/data/opt" } else { "/data/opt" })
}

/// Есть ли у модели экран-часы (у Мини 1 и Лайт 1 нет).
pub fn has_screen(model: &str) -> bool {
    !(model.contains("Мини 1") || model.ends_with("Лайт"))
}

/// Проверка, можно ли запустить на колонке настоящий zapret (nfqws): нужны очередь пакетов в ядре и iptables или nft.
pub const ZAPRET_PROBE: &str = "if [ -e /proc/net/netfilter/nfnetlink_queue ]; then echo nfq=yes; else echo nfq=no; fi; echo ipt=$(command -v iptables 2>/dev/null); echo nft=$(command -v nft 2>/dev/null); if [ -r /proc/config.gz ]; then zcat /proc/config.gz 2>/dev/null | grep -q '^CONFIG_NETFILTER_NETLINK_QUEUE=[ym]' && echo cfg=yes || echo cfg=no; else echo cfg=unknown; fi";

/// Краткий вывод по `ZAPRET_PROBE`.
pub fn zapret_summary(out: &str) -> String {
    let get = |k: &str| out.lines().find_map(|l| l.trim().strip_prefix(k)).unwrap_or("").trim().to_string();
    let queue = match (get("nfq=").as_str(), get("cfg=").as_str()) {
        ("yes", _) | (_, "yes") => "есть",
        ("no", "no") => "нет",
        _ => "не определена",
    };
    let tool = |v: String| if v.is_empty() { "нет".to_string() } else { v };
    format!("очередь пакетов в ядре: {queue}; iptables: {}; nft: {}", tool(get("ipt=")), tool(get("nft=")))
}


/// Имена светодиодов часов в системе колонки (у Мини 2 с часами они называются иначе, чем у Лайт 2).
pub const CLOCK_LEDS_PROBE: &str = "ls /sys/class/leds 2>/dev/null | grep -i clock | head -n 8 | tr '\\n' ' '";

/// Справка по встроенному CLI Алисы (`maind`): по ней видно, как отправить колонке текстовую команду без озвучки.
pub const ALICE_CLI_PROBE: &str = "M=$(command -v maind 2>/dev/null); [ -z \"$M\" ] && M=$(ls /system/vendor/quasar/maind /system/bin/maind /usr/bin/maind 2>/dev/null | head -n 1); echo \"путь=$M\"";
