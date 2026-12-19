//! Настройки из config.ini: разбор файла, пути в Telegram, прокси.
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Разобранный ini: секция -> (ключ в нижнем регистре -> значение).
pub type Ini = BTreeMap<String, BTreeMap<String, String>>;

/// Разбор в духе configparser: разделители `=` и `:`, комментарии `#` и `;` только отдельной строкой,
/// ключи без учёта регистра, строки с отступом продолжают предыдущее значение.
/// Строки без разделителя пропускаются (configparser в этом случае роняет весь разбор, здесь мягче).
pub fn parse_ini(text: &str) -> Ini {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut ini = Ini::new();
    let mut section: Option<String> = None;
    let mut last_key: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            if let (Some(s), Some(k)) = (&section, &last_key) {
                if let Some(v) = ini.get_mut(s).and_then(|m| m.get_mut(k)) {
                    v.push('\n');
                    v.push_str(trimmed);
                }
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('[') {
            if let Some(end) = rest.rfind(']') {
                let name = rest[..end].trim().to_string();
                ini.entry(name.clone()).or_default();
                section = Some(name);
                last_key = None;
            }
            continue;
        }
        let Some(sec) = &section else { continue };
        let Some(pos) = trimmed.find(['=', ':']) else { continue };
        let key = trimmed[..pos].trim().to_lowercase();
        let val = trimmed[pos + 1..].trim().to_string();
        if key.is_empty() {
            continue;
        }
        ini.entry(sec.clone()).or_default().insert(key.clone(), val);
        last_key = Some(key);
    }
    ini
}

fn get<'a>(ini: &'a Ini, sec: &str, key: &str) -> Option<&'a str> {
    ini.get(sec).and_then(|m| m.get(key)).map(String::as_str)
}

fn get_bool(v: &str) -> Option<bool> {
    match v.trim().to_lowercase().as_str() {
        "1" | "yes" | "true" | "on" => Some(true),
        "0" | "no" | "false" | "off" => Some(false),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyCfg {
    pub kind: String,
    pub addr: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub station_ip: String,
    pub station_port: String,
    /// `[Station] mode = adb` (или `pc`): бот работает на компьютере и управляет колонкой через adb.
    pub pc_mode: bool,
    /// `[Station] adb_path`: путь к adb; пусто = искать рядом с программой и в PATH.
    pub adb_path: String,
    pub token: String,
    pub admin_id: i64,
    /// Владелец указан как @username (`admin_id = @name`): пока числового ID нет, владельцем считается тот, кто пишет с этим именем,
    /// и бот при первом сообщении записывает его ID в config.ini.
    pub admin_username: String,
    pub api_id: i32,
    pub api_hash: String,
    /// Только если в `[Proxy]` стоит `enabled = true`.
    pub proxy: Option<ProxyCfg>,
    /// Порядок путей в Telegram (`[Telegram] route_order`).
    pub route_order: Vec<String>,
    /// Необязательный Cloudflare Worker (`[Telegram] worker_url`), Legacy WebSocket `/apiws?dst=`.
    pub worker_url: Option<String>,
    /// Часовой пояс владельца в минутах от UTC (`[Station] utc_offset_min`); ставит установщик по часам ПК.
    pub utc_offset_min: Option<i32>,
    /// `[Telegram] dpi_split`: рассекать первое TLS-сообщение (по умолчанию да).
    pub dpi_split: bool,
}

/// Пути в Telegram: proxy = [Proxy] из config.ini, cf = Cloudflare-домены,
/// worker = свой Cloudflare Worker, ws = прямой WebSocket к web.telegram.org, tcp = прямое TCP.
pub const ROUTES: [&str; 5] = ["proxy", "cf", "worker", "ws", "tcp"];

pub fn default_route_order() -> Vec<String> {
    ROUTES.iter().map(|s| s.to_string()).collect()
}

/// Разбор `route_order`: запятые или пробелы, привычные синонимы, повторы и неизвестное отбрасываются.
/// Пути, которых нет в списке, не используются. Пустой результат = порядок по умолчанию.
pub fn parse_route_order(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tok in s.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|t| !t.is_empty()) {
        let canon = match tok.to_lowercase().replace('-', "_").as_str() {
            "proxy" | "user_proxy" => "proxy",
            "cf" | "cf_proxy" | "cf_proxy_ws" | "cfproxy" | "cloudflare" => "cf",
            "worker" | "cf_worker" | "cf_worker_ws" => "worker",
            "ws" | "direct" | "direct_ws" => "ws",
            "tcp" | "tcp_fallback" => "tcp",
            _ => continue,
        };
        if !out.iter().any(|x| x == canon) {
            out.push(canon.to_string());
        }
    }
    if out.is_empty() {
        default_route_order()
    } else {
        out
    }
}

/// `@Name`, `name`, `https://t.me/name` в нижний регистр без `@`; не похожее на имя Telegram (5-32 знака: буквы, цифры, `_`) даёт пустую строку.
pub fn clean_username(s: &str) -> String {
    let t = s.trim().trim_start_matches("https://t.me/").trim_start_matches('@').to_lowercase();
    if (5..=32).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        t
    } else {
        String::new()
    }
}

/// Записать числовой ID владельца в `[TelegramBot] admin_id` (строка заменяется или добавляется), остальное в файле не трогается.
pub fn set_admin_id(path: &Path, id: i64) -> bool {
    let Ok(text) = fs::read_to_string(path) else { return false };
    let mut out = Vec::new();
    let (mut sec, mut done) = (String::new(), false);
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            if sec == "telegrambot" && !done {
                out.push(format!("admin_id = {id}"));
                done = true;
            }
            sec = t[1..t.len() - 1].trim().to_lowercase();
        } else if sec == "telegrambot" && !done && t.split('=').next().is_some_and(|k| t.contains('=') && k.trim().eq_ignore_ascii_case("admin_id")) {
            out.push(format!("admin_id = {id}"));
            done = true;
            continue;
        }
        out.push(line.to_string());
    }
    if !done {
        if sec == "telegrambot" {
            out.push(format!("admin_id = {id}"));
        } else {
            out.extend(["".to_string(), "[TelegramBot]".to_string(), format!("admin_id = {id}")]);
        }
    }
    fs::write(path, out.join("\n") + "\n").is_ok()
}

impl Default for Config {
    fn default() -> Self {
        Config {
            station_ip: "192.168.0.100".into(),
            station_port: "5555".into(),
            pc_mode: false,
            adb_path: String::new(),
            token: String::new(),
            admin_id: 0,
            admin_username: String::new(),
            api_id: 37391973,
            api_hash: "19b41be2db006b1be52d7f0fefa1f8ae".into(),
            proxy: None,
            route_order: default_route_order(),
            worker_url: None,
            utc_offset_min: None,
            dpi_split: true,
        }
    }
}

impl Config {
    pub fn from_ini(ini: &Ini) -> Config {
        let mut c = Config::default();
        if let Some(v) = get(ini, "Station", "ip") {
            c.station_ip = v.to_string();
        }
        if let Some(v) = get(ini, "Station", "port") {
            c.station_port = v.to_string();
        }
        if let Some(v) = get(ini, "Station", "mode") {
            c.pc_mode = matches!(v.trim().to_lowercase().as_str(), "adb" | "pc");
        }
        if let Some(v) = get(ini, "Station", "adb_path") {
            c.adb_path = v.trim().to_string();
        }
        if let Some(v) = get(ini, "TelegramBot", "token") {
            c.token = v.to_string();
        }
        if let Some(v) = get(ini, "TelegramBot", "admin_id") {
            match v.trim().parse() {
                Ok(id) => c.admin_id = id,
                Err(_) => c.admin_username = clean_username(v),
            }
        }
        if let Some(v) = get(ini, "TelegramBot", "admin_username") {
            c.admin_username = clean_username(v);
        }
        if let Some(v) = get(ini, "TelegramBot", "api_id").and_then(|v| v.trim().parse().ok()) {
            c.api_id = v;
        }
        if let Some(v) = get(ini, "TelegramBot", "api_hash") {
            c.api_hash = v.to_string();
        }
        if get(ini, "Proxy", "enabled").and_then(get_bool) == Some(true) {
            let kind = get(ini, "Proxy", "proxy_type").unwrap_or("socks5");
            c.proxy = Some(ProxyCfg {
                kind: kind.split_whitespace().next().unwrap_or("socks5").to_lowercase(),
                addr: get(ini, "Proxy", "addr").unwrap_or("127.0.0.1").to_string(),
                port: get(ini, "Proxy", "port").and_then(|v| v.trim().parse().ok()).unwrap_or(1080),
                username: get(ini, "Proxy", "username").unwrap_or("").to_string(),
                password: get(ini, "Proxy", "password").unwrap_or("").to_string(),
            });
        }
        if let Some(v) = get(ini, "Telegram", "route_order") {
            c.route_order = parse_route_order(v);
        }
        if let Some(v) = get(ini, "Station", "utc_offset_min").and_then(|v| v.trim().parse::<i32>().ok()).filter(|m| (-720..=840).contains(m)) {
            c.utc_offset_min = Some(v);
        }
        if let Some(v) = get(ini, "Telegram", "dpi_split") {
            c.dpi_split = !matches!(v.trim().to_lowercase().as_str(), "0" | "no" | "false" | "off" | "нет");
        }
        if let Some(v) = get(ini, "Telegram", "worker_url") {
            let v = v.trim();
            if !v.is_empty() {
                c.worker_url = Some(v.to_string());
            }
        }
        c
    }

    /// Нет файла или он нечитаем: значения по умолчанию.
    pub fn load(path: &Path) -> Config {
        match fs::read(path) {
            Ok(b) => Config::from_ini(&parse_ini(&String::from_utf8_lossy(&b))),
            Err(_) => Config::default(),
        }
    }

    /// Токен без пробелов; пусто или заглушка из примера = не задан.
    pub fn clean_token(&self) -> Option<&str> {
        let t = self.token.trim();
        if t.is_empty() || t.contains("YOUR_BOT_TOKEN") {
            None
        } else {
            Some(t)
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_by_username_and_id_writeback() {
        let c = Config::from_ini(&parse_ini("[TelegramBot]\ntoken = x\nadmin_id = @Some_Owner\n"));
        assert_eq!((c.admin_id, c.admin_username.as_str()), (0, "some_owner"));
        let c = Config::from_ini(&parse_ini("[TelegramBot]\nadmin_id = 123\n"));
        assert_eq!((c.admin_id, c.admin_username.as_str()), (123, ""));
        assert_eq!(clean_username("https://t.me/Abc_de"), "abc_de");
        assert_eq!(clean_username("ab"), "", "слишком короткое имя");
        assert_eq!(clean_username("плохое имя"), "");
        let p = std::env::temp_dir().join(format!("zcfg-{}.ini", std::process::id()));
        fs::write(&p, "[Station]\nip = 1\n\n[TelegramBot]\ntoken = t\nadmin_id = @owner_name\napi_id = 7\n\n[Telegram]\nroute_order = ws\n").unwrap();
        assert!(set_admin_id(&p, 555));
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.contains("admin_id = 555") && !t.contains("@owner_name") && t.contains("api_id = 7") && t.contains("route_order = ws") && t.contains("ip = 1"), "{t}");
        fs::write(&p, "[TelegramBot]\ntoken = t\n[Telegram]\nx = 1\n").unwrap();
        assert!(set_admin_id(&p, 9));
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.find("admin_id = 9").unwrap() < t.find("[Telegram]").unwrap(), "{t}");
        let _ = fs::remove_file(&p);
    }
}
