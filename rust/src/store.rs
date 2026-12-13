//! SQLite-compatible state primitives. Use only a copy until migration is qualified.
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::{path::Path, time::Duration};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error")]
    Database(#[from] rusqlite::Error),
    #[error("database version is newer than supported")]
    Version,
    #[error("not authorized")]
    Forbidden,
    #[error("invalid request")]
    Invalid,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Viewer,
    Operator,
    Owner,
}

pub struct Store {
    db: Connection,
    owner_id: i64,
}

#[derive(Debug)]
pub struct Timer {
    pub id: String,
    pub user_id: i64,
    pub chat_id: i64,
    pub station: String,
    pub due: f64,
}

impl Store {
    pub fn open(path: &Path, owner_id: i64) -> Result<Self, StoreError> {
        if owner_id <= 0 {
            return Err(StoreError::Invalid);
        }
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", "ON")?;
        let version: u32 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > 1 {
            return Err(StoreError::Version);
        }
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.execute_batch(r#"
            CREATE TABLE IF NOT EXISTS members (user_id INTEGER PRIMARY KEY, role TEXT NOT NULL CHECK(role IN ('viewer','operator')));
            CREATE TABLE IF NOT EXISTS invites (username TEXT PRIMARY KEY, role TEXT NOT NULL, expires REAL NOT NULL);
            CREATE TABLE IF NOT EXISTS claims (user_id INTEGER PRIMARY KEY, username TEXT NOT NULL, role TEXT NOT NULL, created REAL NOT NULL);
            CREATE TABLE IF NOT EXISTS selection (user_id INTEGER PRIMARY KEY, station TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS suggestions (user_id INTEGER NOT NULL, text TEXT NOT NULL, created REAL NOT NULL);
            CREATE TABLE IF NOT EXISTS dialogs (station TEXT NOT NULL, question TEXT NOT NULL, answer TEXT NOT NULL, created REAL NOT NULL);
            CREATE TABLE IF NOT EXISTS actions (request_id TEXT PRIMARY KEY, user_id INTEGER NOT NULL, station TEXT NOT NULL, action TEXT NOT NULL, status TEXT NOT NULL, created REAL NOT NULL);
            CREATE TABLE IF NOT EXISTS timers (id TEXT PRIMARY KEY, user_id INTEGER NOT NULL, chat_id INTEGER NOT NULL, station TEXT NOT NULL, due REAL NOT NULL, status TEXT NOT NULL);
            PRAGMA user_version=1;
            UPDATE actions SET status='unknown' WHERE status='running';
            UPDATE timers SET status='unknown' WHERE status='dispatching';
        "#)?;
        Ok(Self { db, owner_id })
    }

    pub fn role(&self, user: i64) -> Result<Option<Role>, StoreError> {
        if user == self.owner_id {
            return Ok(Some(Role::Owner));
        }
        let role: Option<String> = self
            .db
            .query_row("SELECT role FROM members WHERE user_id=?", [user], |r| {
                r.get(0)
            })
            .optional()?;
        match role.as_deref() {
            None => Ok(None),
            Some("viewer") => Ok(Some(Role::Viewer)),
            Some("operator") => Ok(Some(Role::Operator)),
            _ => Err(StoreError::Invalid),
        }
    }

    pub fn require(&self, user: i64, minimum: Role) -> Result<(), StoreError> {
        match self.role(user)? {
            Some(role) if role >= minimum => Ok(()),
            _ => Err(StoreError::Forbidden),
        }
    }

    pub fn invite(
        &self,
        owner: i64,
        username: &str,
        role: Role,
        now: f64,
    ) -> Result<(), StoreError> {
        self.require(owner, Role::Owner)?;
        let username = username.trim_start_matches('@').to_ascii_lowercase();
        let mut chars = username.bytes();
        if !(5..=32).contains(&username.len())
            || !chars.next().is_some_and(|c| c.is_ascii_lowercase())
            || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
            || !now.is_finite()
        {
            return Err(StoreError::Invalid);
        }
        let role = match role {
            Role::Viewer => "viewer",
            Role::Operator => "operator",
            Role::Owner => return Err(StoreError::Invalid),
        };
        self.db.execute(
            "INSERT OR REPLACE INTO invites VALUES (?,?,?)",
            params![username, role, now + 86400.0],
        )?;
        Ok(())
    }

    pub fn claim(&self, user: i64, username: &str, now: f64) -> Result<bool, StoreError> {
        if !now.is_finite() {
            return Err(StoreError::Invalid);
        }
        let username = username.to_ascii_lowercase();
        let role: Option<String> = self
            .db
            .query_row(
                "SELECT role FROM invites WHERE username=? AND expires>?",
                params![username, now],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(role) = role {
            self.db.execute(
                "INSERT OR REPLACE INTO claims VALUES (?,?,?,?)",
                params![user, username, role, now],
            )?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn approve(&mut self, owner: i64, user: i64, now: f64) -> Result<(), StoreError> {
        self.require(owner, Role::Owner)?;
        if user == self.owner_id || !now.is_finite() {
            return Err(StoreError::Invalid);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row: Option<(String, String)> = tx.query_row("SELECT c.username,c.role FROM claims c JOIN invites i ON c.username=i.username AND c.role=i.role WHERE c.user_id=? AND i.expires>?",
            params![user, now], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let (username, role) = row.ok_or(StoreError::Invalid)?;
        if !matches!(role.as_str(), "viewer" | "operator") {
            return Err(StoreError::Invalid);
        }
        tx.execute(
            "INSERT OR REPLACE INTO members VALUES (?,?)",
            params![user, role],
        )?;
        tx.execute("DELETE FROM invites WHERE username=?", [&username])?;
        tx.execute("DELETE FROM claims WHERE username=?", [&username])?;
        tx.commit()?;
        Ok(())
    }

    pub fn begin_action(
        &self,
        request: &str,
        user: i64,
        station: &str,
        action: &str,
        now: f64,
    ) -> Result<bool, StoreError> {
        Ok(self.db.execute(
            "INSERT OR IGNORE INTO actions VALUES (?,?,?,?,?,?)",
            params![request, user, station, action, "running", now],
        )? == 1)
    }

    pub fn finish_action(&self, request: &str, status: &str) -> Result<(), StoreError> {
        if !matches!(status, "ok" | "failed" | "accepted" | "unknown") {
            return Err(StoreError::Invalid);
        }
        self.db.execute(
            "UPDATE actions SET status=? WHERE request_id=?",
            params![status, request],
        )?;
        Ok(())
    }

    pub fn select(&self, user: i64, station: &str) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT OR REPLACE INTO selection VALUES (?,?)",
            params![user, station],
        )?;
        Ok(())
    }

    pub fn selected(&self, user: i64, default: &str) -> Result<String, StoreError> {
        Ok(self
            .db
            .query_row(
                "SELECT station FROM selection WHERE user_id=?",
                [user],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_else(|| default.to_owned()))
    }

    pub fn revoke(&mut self, owner: i64, target: i64) -> Result<(), StoreError> {
        self.require(owner, Role::Owner)?;
        if target == self.owner_id {
            return Err(StoreError::Invalid);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM members WHERE user_id=?", [target])?;
        tx.execute(
            "UPDATE timers SET status='cancelled' WHERE user_id=? AND status='pending'",
            [target],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn timer(
        &mut self,
        user: i64,
        chat: i64,
        station: &str,
        seconds: u32,
        now: f64,
    ) -> Result<String, StoreError> {
        if !(1..=86400).contains(&seconds) || !now.is_finite() {
            return Err(StoreError::Invalid);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let count: u32 = tx.query_row(
            "SELECT count(*) FROM timers WHERE user_id=? AND status='pending'",
            [user],
            |r| r.get(0),
        )?;
        if count >= 10 {
            return Err(StoreError::Invalid);
        }
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_owned();
        tx.execute(
            "INSERT INTO timers VALUES (?,?,?,?,?,?)",
            params![id, user, chat, station, now + f64::from(seconds), "pending"],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn due_timers(&mut self, now: f64) -> Result<Vec<Timer>, StoreError> {
        if !now.is_finite() {
            return Err(StoreError::Invalid);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let timers = {
            let mut statement = tx.prepare("SELECT id,user_id,chat_id,station,due FROM timers WHERE due<=? AND status='pending'")?;
            let rows = statement.query_map([now], |r| {
                Ok(Timer {
                    id: r.get(0)?,
                    user_id: r.get(1)?,
                    chat_id: r.get(2)?,
                    station: r.get(3)?,
                    due: r.get(4)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        tx.execute(
            "UPDATE timers SET status='dispatching' WHERE due<=? AND status='pending'",
            [now],
        )?;
        tx.commit()?;
        Ok(timers)
    }

    pub fn finish_timer(&self, id: &str, status: &str) -> Result<(), StoreError> {
        if !matches!(status, "sent" | "failed" | "unknown" | "cancelled") {
            return Err(StoreError::Invalid);
        }
        self.db
            .execute("UPDATE timers SET status=? WHERE id=?", params![status, id])?;
        Ok(())
    }

    pub fn owner_id(&self) -> i64 {
        self.owner_id
    }

    fn rows(
        &self,
        sql: &str,
        args: impl rusqlite::Params,
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        use rusqlite::types::ValueRef;
        let mut statement = self.db.prepare(sql)?;
        let names: Vec<String> = statement
            .column_names()
            .iter()
            .map(|n| (*n).to_owned())
            .collect();
        let rows = statement.query_map(args, |row| {
            let mut object = serde_json::Map::new();
            for (index, name) in names.iter().enumerate() {
                let value = match row.get_ref(index)? {
                    ValueRef::Integer(n) => serde_json::json!(n),
                    ValueRef::Real(n) => serde_json::json!(n),
                    ValueRef::Text(t) => serde_json::json!(String::from_utf8_lossy(t)),
                    _ => serde_json::Value::Null,
                };
                object.insert(name.clone(), value);
            }
            Ok(serde_json::Value::Object(object))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn members(&self) -> Result<Vec<serde_json::Value>, StoreError> {
        self.rows("SELECT user_id,role FROM members ORDER BY user_id", [])
    }

    pub fn claims(&self) -> Result<Vec<serde_json::Value>, StoreError> {
        self.rows(
            "SELECT user_id,username,role FROM claims ORDER BY created",
            [],
        )
    }

    pub fn history(&self, user: i64) -> Result<Vec<serde_json::Value>, StoreError> {
        self.rows(
            "SELECT station,action,status,created FROM actions WHERE user_id=? ORDER BY created DESC LIMIT 20",
            [user],
        )
    }

    pub fn dialogs(&self, station: &str) -> Result<Vec<serde_json::Value>, StoreError> {
        self.rows(
            "SELECT question,answer,created FROM dialogs WHERE station=? ORDER BY created DESC LIMIT 10",
            [station],
        )
    }

    pub fn add_dialog(
        &self,
        station: &str,
        question: &str,
        answer: &str,
        now: f64,
    ) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT INTO dialogs VALUES (?,?,?,?)",
            params![station, question, answer, now],
        )?;
        Ok(())
    }

    pub fn suggestions(&self) -> Result<Vec<serde_json::Value>, StoreError> {
        self.rows(
            "SELECT user_id,text,created FROM suggestions ORDER BY created DESC LIMIT 20",
            [],
        )
    }

    pub fn add_suggestion(&self, user: i64, text: &str, now: f64) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT INTO suggestions VALUES (?,?,?)",
            params![user, text, now],
        )?;
        Ok(())
    }

    pub fn timers_for(&self, user: i64) -> Result<Vec<serde_json::Value>, StoreError> {
        self.rows(
            "SELECT id,station,due,status FROM timers WHERE user_id=? AND status IN ('pending','unknown')",
            [user],
        )
    }

    pub fn cancel_timer(&self, id: &str, user: i64) -> Result<(), StoreError> {
        self.db.execute(
            "UPDATE timers SET status='cancelled' WHERE id=? AND user_id=? AND status='pending'",
            params![id, user],
        )?;
        Ok(())
    }

    pub fn prune(&self, days: u16, now: f64) -> Result<(), StoreError> {
        let cutoff = now - f64::from(days) * 86400.0;
        self.db
            .execute("DELETE FROM actions WHERE created<?", [cutoff])?;
        self.db.execute(
            "DELETE FROM timers WHERE due<? AND status!='pending'",
            [cutoff],
        )?;
        self.db
            .execute("DELETE FROM claims WHERE created<?", [now - 86400.0])?;
        self.db
            .execute("DELETE FROM invites WHERE expires<?", [now])?;
        Ok(())
    }

    /// Rows exported into backups (dialogs and suggestions), newest first, bounded.
    pub fn export_history(
        &self,
    ) -> Result<(Vec<serde_json::Value>, Vec<serde_json::Value>), StoreError> {
        Ok((
            self.rows("SELECT station,question,answer,created FROM dialogs ORDER BY created DESC LIMIT 5000", [])?,
            self.rows("SELECT user_id,text,created FROM suggestions ORDER BY created DESC LIMIT 5000", [])?,
        ))
    }

    /// Insert imported history rows that are not already present.
    pub fn import_dialog(&self, row: &[rusqlite::types::Value; 4]) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT INTO dialogs (station,question,answer,created) SELECT ?1,?2,?3,?4 WHERE NOT EXISTS (SELECT 1 FROM dialogs WHERE station=?1 AND question=?2 AND answer=?3 AND created=?4)",
            rusqlite::params_from_iter(row.iter()),
        )?;
        Ok(())
    }

    pub fn import_suggestion(&self, row: &[rusqlite::types::Value; 3]) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT INTO suggestions (user_id,text,created) SELECT ?1,?2,?3 WHERE NOT EXISTS (SELECT 1 FROM suggestions WHERE user_id=?1 AND text=?2 AND created=?3)",
            rusqlite::params_from_iter(row.iter()),
        )?;
        Ok(())
    }
}
