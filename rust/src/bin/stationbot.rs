//! Yandex Station Telegram Control Bot, Rust runtime. Commands: run (default), doctor.
use serde_json::{json, Map, Value};
use stationbot_luna::{
    bot::Bot, config::Config, errors::BotError, instance::InstanceLock, service::Service,
    telegram_api::TelegramClient, Luna,
};
use std::{path::PathBuf, process::ExitCode, sync::Arc};
use tokio_util::sync::CancellationToken;

const CONTRACT_COMMIT: &str = "b6ddd7f4e70f985256d01343899697a076f6ce05";

fn on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        [program.to_owned(), format!("{program}.exe")]
            .iter()
            .any(|name| dir.join(name).is_file())
    })
}

async fn doctor(config: &Config) -> ExitCode {
    let mut stations = Map::new();
    let mut failed = false;
    for station in &config.stations {
        let token = if station.token_env.is_empty() {
            None
        } else {
            std::env::var(&station.token_env).ok()
        };
        let outcome = async {
            let client = Luna::new(&station.url, &station.expected_model, token)?;
            client.device().await
        }
        .await;
        stations.insert(
            station.id.clone(),
            match outcome {
                Ok(device) => {
                    let mut features: Vec<_> = device.features.into_iter().collect();
                    features.sort();
                    json!({"model": device.model, "online": true, "features": features})
                }
                Err(error) => {
                    failed = true;
                    json!({"online": false, "error": BotError::from(error).to_string()})
                }
            },
        );
    }
    let report = json!({
        "runtime": "rust",
        "version": env!("CARGO_PKG_VERSION"),
        "contract_commit": CONTRACT_COMMIT,
        "stations": Value::Object(stations),
        "host_dependencies": {
            "ffmpeg": {"available": on_path("ffmpeg"), "needed_for": "конвертация аудио и голосовых файлов"},
            "espeak-ng": {"available": on_path("espeak-ng"), "needed_for": "синтез речи TTS"},
        },
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    ExitCode::from(u8::from(failed))
}

async fn shutdown_signal(token: CancellationToken) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            token.cancel();
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
    token.cancel();
}

async fn serve(config: Config) -> Result<(), String> {
    let state = config.bot.state_dir.clone();
    std::fs::create_dir_all(&state).map_err(|_| "Не удалось создать state_dir".to_owned())?;
    let _lock = InstanceLock::acquire(&state.join("instance.lock"))
        .map_err(|_| "Этот state_dir уже используется другим процессом бота".to_owned())?;
    let token = config
        .telegram_token()
        .map_err(|_| "Не задан корректный токен Telegram в окружении".to_owned())?;
    let proxy = config
        .telegram_proxy()
        .map_err(|_| "Некорректный адрес Telegram proxy".to_owned())?;
    let telegram = Arc::new(
        TelegramClient::new(token, proxy.as_deref(), "https://api.telegram.org")
            .map_err(|_| "Не удалось настроить Telegram-клиент".to_owned())?,
    );
    let service = Arc::new(Service::new(config).map_err(|e| e.to_string())?);
    let bot = Bot::new(service, telegram);
    let shutdown = CancellationToken::new();
    tokio::spawn(shutdown_signal(shutdown.clone()));
    stationbot_luna::logging::info("bot_started");
    let outcome = bot.run(shutdown).await.map_err(|e| e.to_string());
    stationbot_luna::logging::info("bot_stopped");
    outcome
}

fn main() -> ExitCode {
    // Unoptimised async state machines are large; give worker threads a generous stack.
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(16 * 1024 * 1024)
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            eprintln!("Не удалось запустить асинхронный рантайм");
            return ExitCode::from(1);
        }
    };
    runtime.block_on(entry())
}

async fn entry() -> ExitCode {
    let mut config_path = PathBuf::from("config.toml");
    let mut command = "run".to_owned();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => match args.next() {
                Some(path) => config_path = PathBuf::from(path),
                None => {
                    eprintln!("--config требует путь");
                    return ExitCode::from(2);
                }
            },
            "run" | "doctor" => command = arg,
            _ => {
                eprintln!("Использование: stationbot [--config config.toml] [run|doctor]");
                return ExitCode::from(2);
            }
        }
    }
    let path = std::fs::canonicalize(&config_path).unwrap_or(config_path);
    let Ok(config) = Config::load(&path) else {
        eprintln!("Некорректная конфигурация");
        return ExitCode::from(2);
    };
    if command == "doctor" {
        return doctor(&config).await;
    }
    match serve(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}
