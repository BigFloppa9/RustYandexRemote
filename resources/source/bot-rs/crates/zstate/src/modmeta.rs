//! Шапка модуля: название, версия, автор, описание, слова-триггеры и поля конфига, прочитанные из первых строк файла.
//! Формат комментариев один для `.sh` и `.py`, имена совпадают с модулями Heroku:
//!
//! ```text
//! # meta name: Мой модуль
//! # meta version: 1.0.0
//! # meta developer: @автор
//! # meta description: Что делает модуль
//! # meta words: ребут, reboot
//! # cfg КЛЮЧ | bool/int/text/secret | значение по умолчанию | описание
//! ```
//!
//! У модуля Heroku (`class …(loader.Module)`) дополнительно читаются `__version__`, `strings["name"]` и docstring класса.
//! Запустить такой модуль на колонке нельзя: ему нужен рантайм Heroku, поэтому он помечается (`heroku`).
use crate::actions::ActionsFile;

const HEADER_LINES: usize = 80;
pub const MAX_CFG: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfgKind {
    Bool,
    Int,
    Text,
    /// Значение прячется в меню (как `Hidden` у Heroku).
    Secret,
}

impl CfgKind {
    pub fn key(self) -> &'static str {
        match self {
            CfgKind::Bool => "bool",
            CfgKind::Int => "int",
            CfgKind::Text => "text",
            CfgKind::Secret => "secret",
        }
    }

    pub fn from_key(s: &str) -> CfgKind {
        match s.trim().to_lowercase().as_str() {
            "bool" | "boolean" => CfgKind::Bool,
            "int" | "integer" | "number" => CfgKind::Int,
            "secret" | "hidden" | "password" => CfgKind::Secret,
            _ => CfgKind::Text,
        }
    }
}

/// Один параметр конфига модуля. Скрипт получает его переменной окружения `CFG_<КЛЮЧ>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfgField {
    pub key: String,
    pub kind: CfgKind,
    pub default: String,
    pub doc: String,
    /// Значение, заданное в меню; `None`: действует значение по умолчанию.
    pub value: Option<String>,
}

impl CfgField {
    /// Значение, которое получит скрипт.
    pub fn effective(&self) -> &str {
        self.value.as_deref().unwrap_or(&self.default)
    }

    /// Значение для показа в меню: секрет скрыт.
    pub fn shown(&self) -> String {
        let v = self.effective();
        match self.kind {
            CfgKind::Bool => (if v == "1" { "вкл" } else { "выкл" }).to_string(),
            CfgKind::Secret => (if v.is_empty() { "не задан" } else { "••••••" }).to_string(),
            _ if v.is_empty() => "пусто".to_string(),
            _ => v.to_string(),
        }
    }

    /// Проверка и приведение нового значения. `-` сбрасывает на значение по умолчанию (`Ok(None)`).
    pub fn parse_input(&self, text: &str) -> Result<Option<String>, String> {
        let t = text.trim();
        if t == "-" {
            return Ok(None);
        }
        match self.kind {
            CfgKind::Bool => parse_bool(t).map(|b| Some(bool_val(b))).ok_or_else(|| "нужно «да» или «нет»".to_string()),
            CfgKind::Int => t.parse::<i64>().map(|n| Some(n.to_string())).map_err(|_| "нужно целое число".to_string()),
            _ if t.chars().count() > 500 => Err("не длиннее 500 символов".to_string()),
            _ => Ok(Some(t.replace('\0', ""))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModMeta {
    pub name: String,
    pub version: String,
    pub author: String,
    pub desc: String,
    pub words: Vec<String>,
    pub silence: Option<bool>,
    pub confirm: Option<bool>,
    pub requires: String,
    pub cfg: Vec<CfgField>,
    pub heroku: bool,
}

impl ModMeta {
    /// В шапке есть хоть что-то, что бот понимает.
    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.version.is_empty() && self.author.is_empty() && self.desc.is_empty() && self.words.is_empty() && self.cfg.is_empty()
    }
}

pub fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "1" | "yes" | "y" | "true" | "on" | "да" | "вкл" => Some(true),
        "0" | "no" | "n" | "false" | "off" | "нет" | "выкл" => Some(false),
        _ => None,
    }
}

pub fn bool_val(b: bool) -> String {
    (if b { "1" } else { "0" }).to_string()
}

fn clip(s: &str, n: usize) -> String {
    let one: String = s.chars().filter(|c| !c.is_control() || *c == ' ').collect();
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(n).collect::<String>().trim().to_string()
}

fn cfg_line(s: &str) -> Option<CfgField> {
    let mut p = s.splitn(4, '|').map(str::trim);
    let key = p.next()?.to_uppercase();
    let ok = key.len() <= 32 && key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return None;
    }
    let kind = CfgKind::from_key(p.next().unwrap_or(""));
    let raw = p.next().unwrap_or("");
    let default = match kind {
        CfgKind::Bool => bool_val(parse_bool(raw).unwrap_or(false)),
        CfgKind::Int => raw.parse::<i64>().map(|n| n.to_string()).unwrap_or_else(|_| "0".to_string()),
        _ => raw.replace('\0', ""),
    };
    Some(CfgField { key, kind, default, doc: clip(p.next().unwrap_or(""), 200), value: None })
}

fn meta_line(m: &mut ModMeta, kv: &str) {
    let Some((k, v)) = kv.split_once(':') else { return };
    let v = v.trim();
    match k.trim().to_lowercase().as_str() {
        "name" => m.name = clip(v, 40),
        "version" => m.version = clip(v.trim_start_matches(['v', 'V']), 20),
        "developer" | "author" => m.author = clip(v, 60),
        "description" | "desc" => m.desc = clip(v, 400),
        "words" | "voice" | "triggers" => m.words = ActionsFile::parse_words(v),
        "silence" => m.silence = parse_bool(v),
        "confirm" => m.confirm = parse_bool(v),
        _ => {}
    }
}

/// Строка в кавычках после ключа: `"name": "YouTube-DLD",` → `YouTube-DLD`.
fn quoted_after(line: &str, key: &str) -> Option<String> {
    let rest = &line[line.find(key)? + key.len()..];
    let rest = &rest[rest.find(':')? + 1..];
    let start = rest.find('"')? + 1;
    let end = rest[start..].find('"')?;
    Some(rest[start..start + end].to_string())
}

fn python_bits(src: &str, m: &mut ModMeta) {
    let lines: Vec<&str> = src.lines().collect();
    let class_at = lines.iter().position(|l| l.trim_start().starts_with("class ") && l.contains("loader.Module"));
    m.heroku = class_at.is_some();
    if m.version.is_empty() {
        if let Some(l) = lines.iter().map(|l| l.trim()).find(|l| l.starts_with("__version__")) {
            let v = l.split_once('=').map(|x| x.1).unwrap_or("");
            let parts: Vec<String> = v.trim().trim_matches(|c| c == '(' || c == ')' || c == '"' || c == '\'').split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
            if !parts.is_empty() {
                m.version = clip(&parts.join("."), 20);
            }
        }
    }
    if !m.heroku {
        return;
    }
    if m.name.is_empty() {
        if let Some(i) = lines.iter().position(|l| l.trim_start().starts_with("strings") && l.contains('{')) {
            if let Some(n) = lines.iter().skip(i).take(6).find_map(|l| quoted_after(l, "\"name\"")) {
                m.name = clip(&n, 40);
            }
        }
    }
    if m.desc.is_empty() {
        if let Some(i) = class_at {
            let mut it = lines.iter().skip(i + 1).filter(|l| !l.trim().is_empty());
            if let Some(first) = it.next().map(|l| l.trim()).filter(|l| l.starts_with("\"\"\"") || l.starts_with("'''")) {
                let q = &first[..3];
                let mut doc = first[3..].to_string();
                if !doc.contains(q) {
                    for l in it.take(6) {
                        doc.push(' ');
                        doc.push_str(l.trim());
                        if l.contains(q) {
                            break;
                        }
                    }
                }
                m.desc = clip(doc.split(q).next().unwrap_or(""), 400);
            }
        }
    }
}

pub fn parse(src: &str) -> ModMeta {
    let mut m = ModMeta::default();
    for line in src.lines().take(HEADER_LINES) {
        let Some(rest) = line.trim().strip_prefix('#') else { continue };
        let rest = rest.trim();
        if let Some(kv) = rest.strip_prefix("meta ") {
            meta_line(&mut m, kv);
        } else if let Some(c) = rest.strip_prefix("cfg ") {
            if let Some(f) = cfg_line(c) {
                if m.cfg.len() < MAX_CFG && !m.cfg.iter().any(|x| x.key == f.key) {
                    m.cfg.push(f);
                }
            }
        } else if let Some(r) = rest.strip_prefix("requires:") {
            m.requires = clip(r, 120);
        }
    }
    python_bits(src, &mut m);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const SH: &str = "#!/bin/sh\n# meta name: Роутер: перезагрузка\n# meta version: v1.2.0\n# meta developer: @shlepa\n# meta description: Перезагружает   роутер\n# meta words: ребут роутера, router reboot\n# meta silence: да\n# meta confirm: no\n# cfg router_ip | text | 192.168.0.1 | IP роутера | с палкой\n# cfg ROUTER_PASS | hidden | | Пароль\n# cfg AUTO | bool | yes | Сразу перезагружать\n# cfg LIMIT | int | abc | Лимит\n# cfg 9bad | text | x | плохое имя\n# cfg AUTO | bool | no | дубль\necho hi\n";

    #[test]
    fn shell_header_is_read() {
        let m = parse(SH);
        assert_eq!((m.name.as_str(), m.version.as_str(), m.author.as_str()), ("Роутер: перезагрузка", "1.2.0", "@shlepa"));
        assert_eq!(m.desc, "Перезагружает роутер");
        assert_eq!(m.words, vec!["ребут роутера", "router reboot"]);
        assert_eq!((m.silence, m.confirm, m.heroku), (Some(true), Some(false), false));
        let keys: Vec<&str> = m.cfg.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, vec!["ROUTER_IP", "ROUTER_PASS", "AUTO", "LIMIT"], "плохое имя и дубль отброшены");
        assert_eq!(m.cfg[0].doc, "IP роутера | с палкой", "в описании можно ставить «|»");
        assert_eq!((m.cfg[1].kind, m.cfg[1].default.as_str()), (CfgKind::Secret, ""));
        assert_eq!((m.cfg[2].kind, m.cfg[2].default.as_str()), (CfgKind::Bool, "1"));
        assert_eq!(m.cfg[3].default, "0", "кривое число заменяется нулём");
    }

    #[test]
    fn plain_script_has_empty_meta() {
        let m = parse("#!/bin/sh\n# просто комментарий\necho 1\n");
        assert!(m.is_empty() && !m.heroku);
    }

    #[test]
    fn real_heroku_module_header() {
        let m = parse(include_str!("../tests/fixtures/heroku_module.py"));
        assert!(m.heroku);
        assert_eq!((m.name.as_str(), m.version.as_str(), m.author.as_str()), ("YouTube-DLD", "3.5.6", "@RUIS_VlP, @RoKrz"));
        assert!(m.desc.starts_with("Помогает скачивать видео"), "{}", m.desc);
        assert!(m.requires.starts_with("yt_dlp yt-dlp-ejs"));
    }

    #[test]
    fn python_version_without_heroku() {
        let m = parse("__version__ = \"2.0\"\nprint(1)\n");
        assert_eq!((m.version.as_str(), m.heroku), ("2.0", false));
    }

    #[test]
    fn cfg_values_follow_kind() {
        let f = |k, d: &str| CfgField { key: "K".into(), kind: k, default: d.into(), doc: String::new(), value: None };
        let (b, i, t, s) = (f(CfgKind::Bool, "1"), f(CfgKind::Int, "5"), f(CfgKind::Text, ""), f(CfgKind::Secret, ""));
        assert_eq!(b.parse_input("Нет"), Ok(Some("0".into())));
        assert!(b.parse_input("может").is_err());
        assert_eq!(i.parse_input(" 42 "), Ok(Some("42".into())));
        assert!(i.parse_input("4.2").is_err());
        assert_eq!(t.parse_input("-"), Ok(None), "дефис сбрасывает");
        assert_eq!(s.shown(), "не задан");
        let mut s2 = s.clone();
        s2.value = Some("пароль".into());
        assert_eq!((s2.shown().as_str(), s2.effective()), ("••••••", "пароль"));
        assert_eq!(b.shown(), "вкл");
    }
}
