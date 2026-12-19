//! Per-station custom modules (My functions).
use crate::{
    assets::{AssetError, Assets},
    errors::BotError,
    modmeta::{bool_val, parse, parse_words, CfgField, CfgKind},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub const REBOOT_ID: &str = "act_reboot";
pub const CUSTOM_SCRIPT_ROOT: &str = "/bkupgrade/data/opt/custom_scripts";

pub fn module_example() -> &'static str {
    concat!(
        "#!/bin/sh\n",
        "# meta name: Example module\n",
        "# meta version: 1.0.0\n",
        "# meta description: Template\n",
        "# meta words: test module\n",
        "# cfg TEST | bool | no | Dry run\n",
        "echo done\n"
    )
}

fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\''"))
}

fn reboot_action() -> Action {
    Action {
        id: REBOOT_ID.to_owned(),
        title: "Reboot".into(),
        cmd: "sync; reboot -f 2>/dev/null || reboot".into(),
        desc: "Перезагрузка колонки".into(),
        voice: vec!["ребут".into(), "reboot".into()],
        silence: true,
        confirm: true,
        enabled: false,
        file: String::new(),
        version: String::new(),
        author: String::new(),
        cfg: Vec::new(),
        allow_viewer: true,
        allow_operator: true,
        run_viewer: false,
        run_operator: false,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub title: String,
    pub cmd: String,
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub voice: Vec<String>,
    #[serde(default)]
    pub silence: bool,
    #[serde(default)]
    pub confirm: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub cfg: Vec<CfgField>,
    #[serde(default = "default_true")]
    pub allow_viewer: bool,
    #[serde(default = "default_true")]
    pub allow_operator: bool,
    #[serde(default)]
    pub run_viewer: bool,
    #[serde(default)]
    pub run_operator: bool,
}

fn default_true() -> bool {
    true
}

impl Action {
    pub fn command(&self) -> String {
        if self.cfg.is_empty() {
            return self.cmd.clone();
        }
        let exports = self
            .cfg
            .iter()
            .map(|field| format!("CFG_{}={}", field.key, sh_quote(&field.effective())))
            .collect::<Vec<_>>()
            .join(" ");
        format!("export {exports}; {}", self.cmd)
    }

    pub fn to_public(&self) -> Value {
        let cfg: Vec<Value> = self
            .cfg
            .iter()
            .map(|field| {
                json!({
                    "key": field.key,
                    "kind": field.kind.as_str(),
                    "default": field.default,
                    "doc": field.doc,
                    "shown": field.shown(),
                })
            })
            .collect();
        json!({
            "id": self.id,
            "title": self.title,
            "desc": self.desc,
            "version": self.version,
            "author": self.author,
            "voice": self.voice,
            "silence": self.silence,
            "confirm": self.confirm,
            "enabled": self.enabled,
            "file": self.file,
            "cmd": self.cmd,
            "run_viewer": self.run_viewer,
            "run_operator": self.run_operator,
            "cfg": cfg,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Installed {
    pub id: String,
    pub updated_from: Option<String>,
}

pub struct Modules {
    assets: Arc<Assets>,
}

impl Modules {
    pub fn new(assets: Arc<Assets>) -> Self {
        Self { assets }
    }

    fn path(&self, station_id: &str) -> String {
        format!("custom_actions-{station_id}.json")
    }

    fn voice_trigger_path(&self, station_id: &str) -> String {
        format!("voice_triggers-{station_id}.json")
    }

    fn cfg_from_json(raw: &Value) -> Option<CfgField> {
        let key = raw.get("key")?.as_str()?;
        let kind = CfgKind::from_key(raw.get("kind").and_then(Value::as_str).unwrap_or(""));
        let default = raw
            .get("default")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let doc = raw
            .get("doc")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let value = raw
            .get("value")
            .and_then(Value::as_str)
            .map(str::to_owned);
        Some(CfgField {
            key: key.to_owned(),
            kind,
            default,
            doc,
            value,
        })
    }

    pub fn load(&self, station_id: &str) -> Result<Vec<Action>, BotError> {
        let raw = match self.assets.get("settings", &self.path(station_id)) {
            Ok(data) => data,
            Err(AssetError::Invalid(_)) => {
                let items = vec![reboot_action()];
                self.save(station_id, &items)?;
                return Ok(items);
            }
            Err(e) => return Err(e.into()),
        };
        let parsed: Value = serde_json::from_slice(&raw).map_err(|_| BotError::invalid("Некорректный список модулей"))?;
        let Some(items) = parsed.as_array() else {
            return Ok(vec![reboot_action()]);
        };
        let mut out = Vec::new();
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let mut cfg = Vec::new();
            if let Some(raw_cfg) = obj.get("cfg").and_then(Value::as_array) {
                for row in raw_cfg {
                    if let Some(field) = Self::cfg_from_json(row) {
                        cfg.push(field);
                    }
                }
            }
            let voice = match obj.get("voice") {
                Some(Value::String(words)) => parse_words(words),
                Some(Value::Array(list)) => list
                    .iter()
                    .filter_map(Value::as_str)
                    .flat_map(parse_words)
                    .collect(),
                _ => Vec::new(),
            };
            out.push(Action {
                id: obj.get("id").and_then(Value::as_str).unwrap_or("").to_owned(),
                title: obj.get("title").and_then(Value::as_str).unwrap_or("").to_owned(),
                cmd: obj.get("cmd").and_then(Value::as_str).unwrap_or("").to_owned(),
                desc: obj.get("desc").and_then(Value::as_str).unwrap_or("").to_owned(),
                voice,
                silence: obj.get("silence").and_then(Value::as_bool).unwrap_or(false),
                confirm: obj.get("confirm").and_then(Value::as_bool).unwrap_or(false),
                enabled: obj.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                file: obj.get("file").and_then(Value::as_str).unwrap_or("").to_owned(),
                version: obj.get("version").and_then(Value::as_str).unwrap_or("").to_owned(),
                author: obj.get("author").and_then(Value::as_str).unwrap_or("").to_owned(),
                cfg,
                allow_viewer: obj.get("allow_viewer").and_then(Value::as_bool).unwrap_or(true),
                allow_operator: obj
                    .get("allow_operator")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                run_viewer: obj.get("run_viewer").and_then(Value::as_bool).unwrap_or(false),
                run_operator: obj.get("run_operator").and_then(Value::as_bool).unwrap_or(false),
            });
        }
        if !out.iter().any(|a| a.id == REBOOT_ID) {
            out.insert(0, reboot_action());
        }
        Ok(out)
    }

    pub fn save(&self, station_id: &str, items: &[Action]) -> Result<(), BotError> {
        let mut payload = Vec::new();
        for item in items {
            let mut row = json!({
                "id": item.id,
                "title": item.title,
                "cmd": item.cmd,
                "desc": item.desc,
                "enabled": item.enabled,
                "allow_viewer": item.allow_viewer,
                "allow_operator": item.allow_operator,
                "run_viewer": item.run_viewer,
                "run_operator": item.run_operator,
            });
            if !item.voice.is_empty() {
                row["voice"] = json!(item.voice);
            }
            if item.silence {
                row["silence"] = json!(true);
            }
            if item.confirm {
                row["confirm"] = json!(true);
            }
            if !item.file.is_empty() {
                row["file"] = json!(item.file);
            }
            if !item.version.is_empty() {
                row["version"] = json!(item.version);
            }
            if !item.author.is_empty() {
                row["author"] = json!(item.author);
            }
            if !item.cfg.is_empty() {
                let cfg: Vec<Value> = item
                    .cfg
                    .iter()
                    .map(|field| {
                        json!({
                            "key": field.key,
                            "kind": field.kind.as_str(),
                            "default": field.default,
                            "doc": field.doc,
                            "value": field.value,
                        })
                    })
                    .collect();
                row["cfg"] = Value::Array(cfg);
            }
            payload.push(row);
        }
        let body = serde_json::to_vec_pretty(&payload).map_err(|_| BotError::Internal)?;
        self.assets
            .put("settings", &self.path(station_id), &body, true)?;
        Ok(())
    }

    pub fn get(&self, station_id: &str, action_id: &str) -> Result<Option<Action>, BotError> {
        Ok(self
            .load(station_id)?
            .into_iter()
            .find(|a| a.id == action_id))
    }

    pub fn voice_enabled(&self, station_id: &str) -> Result<bool, BotError> {
        let raw = match self
            .assets
            .get("settings", &self.voice_trigger_path(station_id))
        {
            Ok(data) => data,
            Err(AssetError::Invalid(_)) => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        let value: Value = serde_json::from_slice(&raw).unwrap_or(Value::Null);
        Ok(value
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    pub fn set_voice_enabled(&self, station_id: &str, enabled: bool) -> Result<(), BotError> {
        let body = serde_json::to_vec(&json!({ "enabled": enabled })).map_err(|_| BotError::Internal)?;
        self.assets
            .put("settings", &self.voice_trigger_path(station_id), &body, true)?;
        Ok(())
    }

    pub fn list_public(&self, station_id: &str) -> Result<Vec<Value>, BotError> {
        Ok(self
            .load(station_id)?
            .iter()
            .map(Action::to_public)
            .collect())
    }

    pub fn install_from_upload(
        &self,
        station_id: &str,
        name: &str,
        source: &str,
        remote_path: Option<&str>,
    ) -> Result<Installed, BotError> {
        let mut meta = parse(source);
        if meta.heroku {
            meta.desc = format!("{} Heroku-модуль: на колонке не запускается.", meta.desc)
                .trim()
                .to_owned();
        }
        let path = remote_path
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{CUSTOM_SCRIPT_ROOT}/{name}"));
        let cmd = format!("sh {}", sh_quote(&path));
        let mut items = self.load(station_id)?;
        let existing_idx = items.iter().position(|a| {
            a.file == path || a.file.ends_with(&format!("/{name}")) || a.file.ends_with(name)
        });
        let mut updated_from = None;
        let mut preserved_enabled = None;
        let mut preserved_voice: Vec<String> = vec![];
        let mut preserved_silence = None;
        let mut preserved_confirm = None;
        let mut preserved_allow_viewer = true;
        let mut preserved_allow_operator = true;
        let mut preserved_run_viewer = false;
        let mut preserved_run_operator = false;
        let mut preserved_cfg: HashMap<String, Option<String>> = HashMap::new();
        let existing_cfg_kinds: HashMap<String, CfgKind>;
        let mut action;
        if let Some(idx) = existing_idx {
            let existing = &items[idx];
            updated_from = if existing.version.is_empty() {
                None
            } else {
                Some(existing.version.clone())
            };
            preserved_enabled = Some(existing.enabled);
            preserved_voice = existing.voice.clone();
            preserved_silence = Some(existing.silence);
            preserved_confirm = Some(existing.confirm);
            preserved_allow_viewer = existing.allow_viewer;
            preserved_allow_operator = existing.allow_operator;
            preserved_run_viewer = existing.run_viewer;
            preserved_run_operator = existing.run_operator;
            for field in &existing.cfg {
                preserved_cfg.insert(field.key.clone(), field.value.clone());
            }
            existing_cfg_kinds = existing
                .cfg
                .iter()
                .map(|f| (f.key.clone(), f.kind))
                .collect();
            action = existing.clone();
        } else {
            existing_cfg_kinds = HashMap::new();
            action = Action {
                id: format!("act_{}", Uuid::new_v4().simple()),
                title: name.to_owned(),
                cmd: cmd.clone(),
                desc: String::new(),
                voice: vec![],
                silence: false,
                confirm: false,
                enabled: !meta.heroku,
                file: path.clone(),
                version: String::new(),
                author: String::new(),
                cfg: vec![],
                allow_viewer: true,
                allow_operator: true,
                run_viewer: false,
                run_operator: false,
            };
        }
        action.title = if meta.name.is_empty() {
            name.to_owned()
        } else {
            meta.name.clone()
        };
        action.version = meta.version.clone();
        action.author = meta.author.clone();
        if !meta.desc.is_empty() {
            action.desc = meta.desc.clone();
        } else if let Some(idx) = existing_idx {
            action.desc = items[idx].desc.clone();
        }
        action.cmd = cmd;
        action.file = path;
        if let Some(enabled) = preserved_enabled {
            action.enabled = enabled;
        }
        action.allow_viewer = preserved_allow_viewer;
        action.allow_operator = preserved_allow_operator;
        action.run_viewer = preserved_run_viewer;
        action.run_operator = preserved_run_operator;
        if !meta.words.is_empty() && preserved_voice.is_empty() {
            action.voice = meta.words.clone();
        } else if !preserved_voice.is_empty() {
            action.voice = preserved_voice;
        }
        if let Some(value) = meta.silence {
            action.silence = preserved_silence.unwrap_or(value);
        }
        if let Some(value) = meta.confirm {
            action.confirm = preserved_confirm.unwrap_or(value);
        }
        let mut merged = Vec::new();
        for mut field in meta.cfg.clone() {
            if let Some(value) = preserved_cfg.get(&field.key).cloned().flatten() {
                if existing_cfg_kinds
                    .get(&field.key)
                    .is_none_or(|kind| *kind == field.kind)
                {
                    field.value = Some(value);
                }
            }
            merged.push(field);
        }
        action.cfg = merged;
        if let Some(idx) = existing_idx {
            items[idx] = action.clone();
        } else {
            items.push(action.clone());
        }
        self.save(station_id, &items)?;
        Ok(Installed {
            id: action.id.clone(),
            updated_from,
        })
    }

    fn with_action<F>(&self, station_id: &str, action_id: &str, mutator: F) -> Result<Action, BotError>
    where
        F: FnOnce(&mut Action) -> Result<(), BotError>,
    {
        let mut items = self.load(station_id)?;
        let idx = items
            .iter()
            .position(|a| a.id == action_id)
            .ok_or_else(|| BotError::invalid("Модуль не найден"))?;
        mutator(&mut items[idx])?;
        let updated = items[idx].clone();
        self.save(station_id, &items)?;
        Ok(updated)
    }

    pub fn run_source(&self, station_id: &str, script_name: &str) -> Result<String, BotError> {
        let action = self.load(station_id)?.into_iter().find(|a| {
            a.file.ends_with(&format!("/{script_name}")) || a.file.ends_with(script_name)
        });
        if let Some(action) = action {
            return Ok(action.command());
        }
        let source = self.assets.get("scripts", script_name)?;
        String::from_utf8(source).map_err(|_| BotError::invalid("Скрипт должен быть в UTF-8"))
    }

    pub fn set_enabled(&self, station_id: &str, action_id: &str, enabled: bool) -> Result<Action, BotError> {
        self.with_action(station_id, action_id, |action| {
            action.enabled = enabled;
            Ok(())
        })
    }

    pub fn delete(&self, station_id: &str, action_id: &str) -> Result<(), BotError> {
        let items: Vec<_> = self
            .load(station_id)?
            .into_iter()
            .filter(|a| a.id != action_id)
            .collect();
        self.save(station_id, &items)
    }

    pub fn cfg_set(
        &self,
        station_id: &str,
        action_id: &str,
        index: usize,
        text: &str,
    ) -> Result<Action, BotError> {
        self.with_action(station_id, action_id, |action| {
            let field = action
                .cfg
                .get_mut(index)
                .ok_or_else(|| BotError::invalid("Неизвестный параметр конфига"))?;
            field.value = field
                .parse_input(text)
                .map_err(|e| BotError::invalid(&e))?;
            Ok(())
        })
    }

    pub fn cfg_toggle(&self, station_id: &str, action_id: &str, index: usize) -> Result<Action, BotError> {
        self.with_action(station_id, action_id, |action| {
            let field = action
                .cfg
                .get_mut(index)
                .ok_or_else(|| BotError::invalid("Неизвестный параметр конфига"))?;
            if field.kind != CfgKind::Bool {
                return Err(BotError::invalid("Переключается только bool"));
            }
            field.value = Some(bool_val(field.effective() != "1"));
            Ok(())
        })
    }

    pub fn cfg_reset(&self, station_id: &str, action_id: &str) -> Result<Action, BotError> {
        self.with_action(station_id, action_id, |action| {
            for field in &mut action.cfg {
                field.value = None;
            }
            Ok(())
        })
    }

    pub fn match_voice(&self, station_id: &str, phrase: &str) -> Result<Option<Action>, BotError> {
        if !self.voice_enabled(station_id)? {
            return Ok(None);
        }
        let text = phrase.to_lowercase();
        Ok(self.load(station_id)?.into_iter().find(|action| {
            action.enabled && action.voice.iter().any(|word| word == &text)
        }))
    }

    pub fn set_voice(&self, station_id: &str, action_id: &str, words: &str) -> Result<Action, BotError> {
        let parsed = parse_words(words);
        self.with_action(station_id, action_id, |action| {
            action.voice = parsed;
            Ok(())
        })
    }

    pub fn set_cmd(&self, station_id: &str, action_id: &str, cmd: &str) -> Result<Action, BotError> {
        let text = cmd.trim();
        if text.is_empty() || text.chars().count() > 500 {
            return Err(BotError::invalid("Команда должна быть от 1 до 500 символов"));
        }
        self.with_action(station_id, action_id, |action| {
            action.cmd = text.to_owned();
            Ok(())
        })
    }

    pub fn toggle_silence(&self, station_id: &str, action_id: &str) -> Result<Action, BotError> {
        self.with_action(station_id, action_id, |action| {
            action.silence = !action.silence;
            Ok(())
        })
    }

    pub fn toggle_run(&self, station_id: &str, action_id: &str, role: &str) -> Result<Action, BotError> {
        if role != "viewer" && role != "operator" {
            return Err(BotError::invalid("Роль: viewer или operator"));
        }
        self.with_action(station_id, action_id, |action| {
            if role == "viewer" {
                action.run_viewer = !action.run_viewer;
            } else {
                action.run_operator = !action.run_operator;
            }
            Ok(())
        })
    }

    pub fn toggle_confirm(&self, station_id: &str, action_id: &str) -> Result<Action, BotError> {
        self.with_action(station_id, action_id, |action| {
            action.confirm = !action.confirm;
            Ok(())
        })
    }

    pub fn delete_by_file(&self, station_id: &str, script_name: &str) -> Result<(), BotError> {
        let name = script_name.rsplit('/').next().unwrap_or(script_name);
        let removed: Vec<_> = self
            .load(station_id)?
            .into_iter()
            .filter(|action| {
                !(action.file.ends_with(&format!("/{name}")) || action.file.ends_with(name))
            })
            .collect();
        self.save(station_id, &removed)
    }
}
