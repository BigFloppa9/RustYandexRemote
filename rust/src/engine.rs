//! Experimental pure command slice. No polling, network delivery, or production switch.
use crate::{
    gate::Gate,
    store::{Role, Store, StoreError},
    ui_intent::{Intent, Intents},
    Error, Luna,
};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Debug)]
pub enum EngineError {
    Forbidden,
    Invalid,
    Duplicate,
    Busy,
    Unknown,
    Device(Error),
}

pub struct Station {
    pub label: String,
    pub client: Luna,
    operation: Mutex<()>,
}

impl Station {
    pub fn new(label: String, client: Luna) -> Self {
        Self {
            label,
            client,
            operation: Mutex::new(()),
        }
    }
}

pub struct Engine {
    store: Mutex<Store>,
    stations: HashMap<String, Arc<Station>>,
    default_station: String,
    started_at: i64,
    intents: Mutex<Intents>,
    gate: Gate,
    rate: Duration,
}

pub struct Message<'a> {
    pub user: i64,
    pub chat: i64,
    pub chat_type: &'a str,
    pub date: i64,
    pub request_id: &'a str,
    pub text: &'a str,
    pub now: f64,
}

pub struct Callback<'a> {
    pub user: i64,
    pub chat: i64,
    pub chat_type: &'a str,
    pub data: &'a str,
    pub request_id: &'a str,
    pub now: Instant,
    pub wall_now: f64,
}

pub struct Button {
    pub text: String,
    pub callback: String,
}

pub struct View {
    pub text: String,
    pub buttons: Vec<Vec<Button>>,
}

impl Engine {
    fn selected_station(&self, store: &Store, user: i64) -> Result<String, EngineError> {
        let id = store
            .selected(user, &self.default_station)
            .map_err(map_store)?;
        Ok(if self.stations.contains_key(&id) {
            id
        } else {
            self.default_station.clone()
        })
    }
    pub fn started_at(&self) -> i64 {
        self.started_at
    }
    pub fn new(
        store: Store,
        stations: HashMap<String, Arc<Station>>,
        default_station: String,
        started_at: i64,
    ) -> Result<Self, EngineError> {
        if !stations.contains_key(&default_station) {
            return Err(EngineError::Invalid);
        }
        Ok(Self {
            store: Mutex::new(store),
            stations,
            default_station,
            started_at,
            intents: Mutex::new(Intents::default()),
            gate: Gate::default(),
            rate: Duration::from_secs(1),
        })
    }

    pub fn with_rate(mut self, rate: Duration) -> Result<Self, EngineError> {
        if !(Duration::from_millis(100)..=Duration::from_secs(60)).contains(&rate) {
            return Err(EngineError::Invalid);
        }
        self.rate = rate;
        Ok(self)
    }

    pub async fn menu(
        &self,
        user: i64,
        chat: i64,
        chat_type: &str,
        now: Instant,
    ) -> Result<View, EngineError> {
        if chat_type != "private" || user != chat {
            return Err(EngineError::Forbidden);
        }
        let (role, station_id, label) = {
            let store = self.store.lock().await;
            let role = store
                .role(user)
                .map_err(map_store)?
                .ok_or(EngineError::Forbidden)?;
            let station_id = self.selected_station(&store, user)?;
            let label = self
                .stations
                .get(&station_id)
                .ok_or(EngineError::Invalid)?
                .label
                .clone();
            (role, station_id, label)
        };
        let mut intents = self.intents.lock().await;
        let mut make = |text: &str, action: &str, args: Vec<String>, once: bool| Button {
            text: text.into(),
            callback: intents.button(
                Intent {
                    user,
                    station: station_id.clone(),
                    mode: "do".into(),
                    action: action.into(),
                    args,
                    once,
                },
                now,
            ),
        };
        let mut buttons = vec![vec![
            make("🔄 Статус", "status", vec![], false),
            make("🔉 Громкость", "volume", vec![], false),
        ]];
        if role >= Role::Operator {
            buttons.push(
                [0, 25, 50, 75]
                    .into_iter()
                    .map(|n| make(&format!("{n}%"), "volume", vec![n.to_string()], true))
                    .collect(),
            );
        }
        if self.stations.len() > 1 {
            let mut stations: Vec<_> = self.stations.iter().collect();
            stations.sort_by(|a, b| a.0.cmp(b.0));
            buttons.extend(stations.into_iter().map(|(id, station)| {
                vec![make(
                    &format!("📍 {}", station.label),
                    "select",
                    vec![id.clone()],
                    true,
                )]
            }));
        }
        Ok(View {
            text: format!("🏠 <b>Управление станцией</b>\n📍 {}", escape_html(&label)),
            buttons,
        })
    }

    pub async fn callback(&self, event: Callback<'_>) -> Result<String, EngineError> {
        let Callback {
            user,
            chat,
            chat_type,
            data,
            request_id,
            now,
            wall_now,
        } = event;
        if chat_type != "private" || user != chat {
            return Err(EngineError::Forbidden);
        }
        let station = {
            let store = self.store.lock().await;
            store.require(user, Role::Viewer).map_err(map_store)?;
            self.selected_station(&store, user)?
        };
        let intent = self
            .intents
            .lock()
            .await
            .resolve(data, user, &station, now)
            .map_err(|_| EngineError::Invalid)?;
        if intent.action == "select" {
            if intent.args.len() != 1 {
                return Err(EngineError::Invalid);
            }
            let target = self
                .stations
                .get(&intent.args[0])
                .ok_or(EngineError::Invalid)?;
            let store = self.store.lock().await;
            store.require(user, Role::Viewer).map_err(map_store)?;
            if self.selected_station(&store, user)? != station {
                return Err(EngineError::Invalid);
            }
            store.select(user, &intent.args[0]).map_err(map_store)?;
            return Ok(format!(
                "📍 Выбрана станция: {}",
                escape_html(&target.label)
            ));
        }
        let mut text = format!("/{}", intent.action);
        for arg in intent.args {
            text.push(' ');
            text.push_str(&arg);
        }
        self.handle(Message {
            user,
            chat,
            chat_type,
            date: self.started_at,
            request_id,
            text: &text,
            now: wall_now,
        })
        .await
    }

    pub async fn handle(&self, message: Message<'_>) -> Result<String, EngineError> {
        if message.chat_type != "private"
            || message.user != message.chat
            || message.date < self.started_at
        {
            return Err(EngineError::Forbidden);
        }
        let mut words = message.text.split_whitespace();
        let command = words.next().unwrap_or("").split('@').next().unwrap_or("");
        let args: Vec<_> = words.collect();
        let minimum = match command {
            "/start" | "/menu" | "/status" => Role::Viewer,
            "/volume" if args.is_empty() => Role::Viewer,
            "/volume" => Role::Operator,
            "/clock" if args.is_empty() => Role::Viewer,
            "/clock" | "/led" => Role::Operator,
            _ => return Err(EngineError::Invalid),
        };
        let (station_id, station) = {
            let store = self.store.lock().await;
            store.require(message.user, minimum).map_err(map_store)?;
            let id = self.selected_station(&store, message.user)?;
            let station = self.stations.get(&id).ok_or(EngineError::Invalid)?.clone();
            (id, station)
        };
        if matches!(command, "/start" | "/menu") {
            return Ok(format!(
                "🏠 Управление станцией\n📍 {}\n\n/status — связь\n/volume — громкость",
                escape_html(&station.label)
            ));
        }
        let percent = if command == "/volume" && !args.is_empty() {
            if args.len() != 1 || !args[0].bytes().all(|c| c.is_ascii_digit()) {
                return Err(EngineError::Invalid);
            }
            let value: u8 = args[0].parse().map_err(|_| EngineError::Invalid)?;
            if value > 100 {
                return Err(EngineError::Invalid);
            }
            Some(value)
        } else {
            None
        };
        if command == "/clock" && args.len() > 1 {
            return Err(EngineError::Invalid);
        }
        if command == "/led" && args.len() != 2 {
            return Err(EngineError::Invalid);
        }
        let is_mutation =
            percent.is_some() || command == "/led" || (command == "/clock" && !args.is_empty());
        let _permit = self
            .gate
            .acquire(message.user, is_mutation, self.rate, Instant::now())
            .ok_or(EngineError::Busy)?;
        let _station_guard = station.operation.lock().await;
        {
            let store = self.store.lock().await;
            store.require(message.user, minimum).map_err(map_store)?;
            if !store
                .begin_action(
                    message.request_id,
                    message.user,
                    &station_id,
                    command,
                    message.now,
                )
                .map_err(map_store)?
            {
                return Err(EngineError::Duplicate);
            }
        }
        let result = match command {
            "/status" => station
                .client
                .device()
                .await
                .map(|_| format!("🟢 {}: на связи", escape_html(&station.label))),
            "/volume" => match percent {
                Some(percent) => station.client.set_volume(percent).await,
                None => station.client.volume().await,
            }
            .map(|v| format!("🔉 Громкость: {v}%")),
            "/clock" if args.is_empty() => station
                .client
                .clock()
                .await
                .map(|_| "🕒 Часы доступны".to_owned()),
            "/clock" => station
                .client
                .set_clock(if args[0] == "off" {
                    None
                } else {
                    Some(args[0])
                })
                .await
                .map(|_| "🕒 Команда часов выполнена".to_owned()),
            "/led" => station
                .client
                .led(
                    args[0],
                    if args[1] == "off" {
                        None
                    } else {
                        Some(args[1])
                    },
                )
                .await
                .map(|_| "🌈 Команда подсветки выполнена".to_owned()),
            _ => unreachable!(),
        };
        let status = match &result {
            Ok(_) => "ok",
            Err(Error::Unknown | Error::Transport | Error::Response | Error::TooLarge)
                if is_mutation =>
            {
                "unknown"
            }
            Err(_) => "failed",
        };
        self.store
            .lock()
            .await
            .finish_action(message.request_id, status)
            .map_err(map_store)?;
        result.map_err(EngineError::Device)
    }
}

fn map_store(error: StoreError) -> EngineError {
    match error {
        StoreError::Forbidden => EngineError::Forbidden,
        StoreError::Invalid => EngineError::Invalid,
        _ => EngineError::Unknown,
    }
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
