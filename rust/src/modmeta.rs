//! Module header parser for uploaded scripts.
use serde::{Deserialize, Serialize};

pub const HEADER_LINES: usize = 80;
pub const MAX_CFG: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CfgKind {
    Bool,
    Int,
    Text,
    Secret,
}

impl CfgKind {
    pub fn from_key(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "bool" | "boolean" => Self::Bool,
            "int" | "integer" | "number" => Self::Int,
            "secret" | "hidden" | "password" => Self::Secret,
            _ => Self::Text,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Text => "text",
            Self::Secret => "secret",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CfgField {
    pub key: String,
    pub kind: CfgKind,
    pub default: String,
    #[serde(default)]
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl CfgField {
    pub fn effective(&self) -> String {
        self.value.clone().unwrap_or_else(|| self.default.clone())
    }

    pub fn shown(&self) -> String {
        let value = self.effective();
        match self.kind {
            CfgKind::Bool => {
                if value == "1" {
                    "вкл".into()
                } else {
                    "выкл".into()
                }
            }
            CfgKind::Secret => {
                if value.is_empty() {
                    "не задан".into()
                } else {
                    "••••••".into()
                }
            }
            _ if value.is_empty() => "пусто".into(),
            _ => value,
        }
    }

    pub fn parse_input(&self, text: &str) -> Result<Option<String>, String> {
        let raw = text.trim();
        if raw == "-" {
            return Ok(None);
        }
        match self.kind {
            CfgKind::Bool => parse_bool(raw)
                .ok_or_else(|| "нужно «да» или «нет»".to_string())
                .map(|b| Some(bool_val(b))),
            CfgKind::Int => {
                let digits = raw.strip_prefix('-').unwrap_or(raw);
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("нужно целое число".into());
                }
                Ok(Some(raw.to_string()))
            }
            _ => {
                if raw.chars().count() > 500 {
                    return Err("не длиннее 500 символов".into());
                }
                Ok(Some(raw.to_string()))
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
    pub fn is_empty(&self) -> bool {
        self.name.is_empty()
            && self.version.is_empty()
            && self.author.is_empty()
            && self.desc.is_empty()
            && self.words.is_empty()
            && self.cfg.is_empty()
    }
}

pub fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "yes" | "y" | "true" | "on" | "да" | "вкл" => Some(true),
        "0" | "no" | "n" | "false" | "off" | "нет" | "выкл" => Some(false),
        _ => None,
    }
}

pub fn bool_val(value: bool) -> String {
    if value { "1".into() } else { "0".into() }
}

fn clip(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || *ch == ' ')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

fn norm_word(word: &str) -> String {
    word.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
}

pub fn parse_words(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(norm_word)
        .filter(|w| !w.is_empty())
        .collect()
}

fn cfg_line(line: &str) -> Option<CfgField> {
    let parts: Vec<_> = line.split('|').map(str::trim).collect();
    if parts.len() < 2 {
        return None;
    }
    let key = parts[0].to_ascii_uppercase();
    if key.is_empty()
        || key.len() > 32
        || !key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let kind = CfgKind::from_key(parts[1]);
    let raw_default = parts.get(2).copied().unwrap_or("");
    let default = match kind {
        CfgKind::Bool => bool_val(parse_bool(raw_default).unwrap_or(false)),
        CfgKind::Int => raw_default.parse::<i64>().map(|n| n.to_string()).unwrap_or_else(|_| "0".into()),
        _ => raw_default.to_string(),
    };
    let doc = parts.get(3).map(|d| clip(d, 200)).unwrap_or_default();
    Some(CfgField { key, kind, default, doc, value: None })
}

fn meta_line(meta: &mut ModMeta, key_value: &str) {
    let Some((key, value)) = key_value.split_once(':') else { return };
    let key = key.trim().to_ascii_lowercase();
    let value = value.trim();
    match key.as_str() {
        "name" => meta.name = clip(value, 40),
        "version" => meta.version = clip(value.trim_start_matches(['v', 'V']), 20),
        "developer" | "author" => meta.author = clip(value, 60),
        "description" | "desc" => meta.desc = clip(value, 400),
        "words" | "voice" | "triggers" => meta.words = parse_words(value),
        "silence" => meta.silence = parse_bool(value),
        "confirm" => meta.confirm = parse_bool(value),
        _ => {}
    }
}

fn python_bits(src: &str, meta: &mut ModMeta) {
    let class_at = src.lines().position(|line| {
        let t = line.trim();
        t.starts_with("class ") && line.contains("loader.Module")
    });
    meta.heroku = class_at.is_some();
    if meta.version.is_empty() {
        for line in src.lines() {
            let text = line.trim();
            if text.starts_with("__version__") {
                let rhs = text.split('=').nth(1).unwrap_or("").trim().trim_matches(|c| matches!(c, '"' | '(' | ')'));
                let rhs_owned = rhs.replace('.', ",");
                let parts: Vec<_> = rhs_owned
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if !parts.is_empty() {
                    meta.version = clip(&parts.join("."), 20);
                }
                break;
            }
        }
    }
    if !meta.heroku || !meta.name.is_empty() {
        return;
    }
    for line in src.lines() {
        if line.contains("\"name\"") {
            if let Some(start) = line.find("\"name\"") {
                let rest = &line[start + 6..];
                if let Some(a) = rest.find('"') {
                    if let Some(b) = rest[a + 1..].find('"') {
                        meta.name = clip(&rest[a + 1..a + 1 + b], 40);
                        break;
                    }
                }
            }
        }
    }
}

pub fn parse(src: &str) -> ModMeta {
    let mut meta = ModMeta::default();
    let mut seen_cfg = std::collections::HashSet::new();
    for line in src.lines().take(HEADER_LINES) {
        let text = line.trim();
        if !text.starts_with('#') {
            continue;
        }
        let body = text[1..].trim();
        if let Some(rest) = body.strip_prefix("meta ") {
            meta_line(&mut meta, rest);
        } else if let Some(rest) = body.strip_prefix("cfg ") {
            if let Some(field) = cfg_line(rest) {
                if meta.cfg.len() < MAX_CFG && seen_cfg.insert(field.key.clone()) {
                    meta.cfg.push(field);
                }
            }
        } else if let Some(rest) = body.strip_prefix("requires:") {
            meta.requires = clip(rest, 120);
        }
    }
    python_bits(src, &mut meta);
    meta
}
