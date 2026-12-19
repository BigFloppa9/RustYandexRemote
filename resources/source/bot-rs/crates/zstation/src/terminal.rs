//! Оформление вывода команд для чата и готовые команды терминала.
use crate::shell::strip_ansi;

/// Как у Python-версии: при выводе длиннее вырезается начало.
pub(crate) const SHORT_LIMIT: usize = 3800;
pub(crate) const SHORT_KEEP: usize = 3500;
pub(crate) const EMPTY_OUT: &str = "(Команда выполнена успешно, код 0, вывод пуст)";
/// Готовое оформление ответа терминала.
#[derive(Debug, PartialEq, Eq)]
pub struct TermReply {
    /// Текст сообщения в markdown.
    pub text: String,
    /// Полный вывод, если он был сокращён (для отправки файлом).
    pub full: Option<String>,
}

fn take_chars(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Заголовок и блок кода как у Python-версии. Тройные кавычки и обратные апострофы в данных обезвреживаются.
pub fn terminal_reply(cmd: &str, raw_out: &str) -> TermReply {
    let clean = strip_ansi(raw_out).trim().to_string();
    let clean = if clean.is_empty() { EMPTY_OUT.to_string() } else { clean };
    let shown_cmd = take_chars(cmd, 200).replace('`', "'");
    let header = format!("💻 `root@yandex-station:~# {shown_cmd}`\n\n");
    let safe = |s: &str| s.replace("```", "`\u{200b}``");
    if clean.chars().count() <= SHORT_LIMIT {
        TermReply { text: format!("{header}```text\n{}\n```", safe(&clean)), full: None }
    } else {
        let short = format!("{}\n... [Вывод сокращен, полный лог прикреплен файлом ниже]", take_chars(&clean, SHORT_KEEP));
        TermReply { text: format!("{header}```text\n{}\n```", safe(&short)), full: Some(clean) }
    }
}

/// Данные кнопки «Повторить»: лимит Telegram 64 байта на callback-данные.
pub fn rerun_data(cmd: &str) -> String {
    let mut s = String::from("term_rerun:");
    for c in cmd.chars().take(30) {
        if s.len() + c.len_utf8() > 64 {
            break;
        }
        s.push(c);
    }
    s
}

pub const PING_SCRIPT: &str = "echo '=== ШЛЮЗ РОУТЕРА ==='; \
ping -c 2 -W 2 192.168.0.1 2>/dev/null || ping -c 2 -W 2 192.168.1.1 2>/dev/null || echo 'Шлюз недоступен для ICMP'; \
echo '=== YANDEX DNS (77.88.8.8) ==='; \
ping -c 2 -W 2 77.88.8.8 2>/dev/null || echo 'DNS ping failed'; \
echo '=== TELEGRAM MTPROTO (149.154.167.50) ==='; \
ping -c 2 -W 2 149.154.167.50 2>/dev/null || echo 'Telegram DC ping failed'";

pub const FASTFETCH_CMD: &str = "/usr/bin/fastfetch 2>/dev/null || /bkupgrade/data/opt/fastfetch 2>/dev/null || uname -a; uptime; free -m";

/// Команды кнопок `term_exec_*` (как у Python-версии); неизвестное имя выполняется как есть.
pub fn term_exec_cmd(name: &str) -> &str {
    match name {
        "fastfetch" => FASTFETCH_CMD,
        "free" => "free -m",
        "df" => "df -h / /bkupgrade",
        "uptime" => "uptime",
        "ps" => "ps aux 2>/dev/null | head -n 30 || ps | head -n 30",
        "amixer" => "amixer",
        other => other,
    }
}

// ---------- громкость ----------

/// Чистит файлы в /tmp и /data/tmp, не трогает сокеты, каталоги, pid и журналы бота
/// (в Python-версии `rm -rf /tmp/*` стёр бы и их). `{data}` подставляется каталогом данных.
pub fn clean_cache_cmd(data_dir: &str) -> String {
    format!(
        "sync; echo 3 > /proc/sys/vm/drop_caches 2>/dev/null; \
         find /tmp -maxdepth 1 -type f ! -name 'zbot*' ! -name 'zb-*' ! -name '*.pid' -exec rm -f {{}} \\; 2>/dev/null; \
         rm -rf /data/tmp/* {data_dir}/quasar/daemons_logs/*.log.old 2>/dev/null; \
         free -m"
    )
}

// ---------- диагностика железа ----------


/// Полоска из 10 символов.
pub fn bar(pct: u32) -> String {
    let fill = (pct.min(100) / 10) as usize;
    format!("{}{}", "█".repeat(fill), "░".repeat(10 - fill))
}
