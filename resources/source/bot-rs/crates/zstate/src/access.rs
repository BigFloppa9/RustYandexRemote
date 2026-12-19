//! Кто допущен к боту: список пользователей `allowed_users.json` (формат Python-версии).
use std::fs;
use std::io;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Users {
    pub ids: Vec<i64>,
    pub usernames: Vec<String>,
}

pub(crate) fn norm_username(s: &str) -> String {
    s.trim().trim_start_matches('@').trim().to_lowercase()
}

/// Список доступа: файл allowed_users.json + владелец из config.ini.
pub struct Access {
    path: PathBuf,
    admin: i64,
}

impl Access {
    pub fn new(path: PathBuf, admin: i64) -> Access {
        Access { path, admin }
    }

    pub fn load(&self) -> Users {
        let mut u = Users::default();
        if let Ok(b) = fs::read(&self.path) {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) {
                if let Some(a) = v.get("ids").and_then(|x| x.as_array()) {
                    u.ids = a.iter().filter_map(|x| x.as_i64()).collect();
                }
                if let Some(a) = v.get("usernames").and_then(|x| x.as_array()) {
                    u.usernames = a
                        .iter()
                        .map(|x| match x {
                            serde_json::Value::String(s) => norm_username(s),
                            other => norm_username(&other.to_string()),
                        })
                        .collect();
                }
            }
        }
        if self.admin != 0 && !u.ids.contains(&self.admin) {
            u.ids.push(self.admin);
        }
        u
    }

    /// Формат как у Python `json.dump(indent=4, ensure_ascii=False)`.
    pub fn save(&self, u: &Users) -> io::Result<()> {
        use serde_json::ser::{PrettyFormatter, Serializer};
        use serde::Serialize;
        let v = serde_json::json!({ "ids": u.ids, "usernames": u.usernames });
        let mut buf = Vec::new();
        let mut ser = Serializer::with_formatter(&mut buf, PrettyFormatter::with_indent(b"    "));
        v.serialize(&mut ser).map_err(io::Error::other)?;
        fs::write(&self.path, buf)
    }

    /// Как `add_allowed_username` в Python: `false`, если после очистки имя пустое.
    pub fn add_username(&self, username: &str) -> bool {
        let clean = norm_username(username);
        if clean.is_empty() {
            return false;
        }
        let mut u = self.load();
        if !u.usernames.contains(&clean) {
            u.usernames.push(clean);
            let _ = self.save(&u);
        }
        true
    }

    pub fn add_id(&self, id: i64) {
        let mut u = self.load();
        if !u.ids.contains(&id) {
            u.ids.push(id);
            let _ = self.save(&u);
        }
    }

    /// Удаляет @username или числовой ID (владельца удалить нельзя). `true`, если что-то изменилось.
    pub fn remove(&self, target: &str) -> bool {
        let t = norm_username(target);
        let mut u = self.load();
        let mut changed = false;
        if let Some(pos) = u.usernames.iter().position(|x| *x == t) {
            u.usernames.remove(pos);
            changed = true;
        }
        if let Ok(id) = t.parse::<i64>() {
            if t.bytes().all(|b| b.is_ascii_digit()) && id != self.admin {
                if let Some(pos) = u.ids.iter().position(|x| *x == id) {
                    u.ids.remove(pos);
                    changed = true;
                }
            }
        }
        if changed {
            let _ = self.save(&u);
        }
        changed
    }

    pub fn is_allowed(&self, sender_id: i64, username: &str) -> bool {
        if self.admin != 0 && sender_id == self.admin {
            return true;
        }
        let mut users = self.load();
        if sender_id != 0 && users.ids.contains(&sender_id) {
            return true;
        }
        let clean = norm_username(username);
        if !clean.is_empty() && users.usernames.contains(&clean) {
            if sender_id != 0 && !users.ids.contains(&sender_id) {
                users.ids.push(sender_id);
                let _ = self.save(&users);
            }
            return true;
        }
        false
    }
}

