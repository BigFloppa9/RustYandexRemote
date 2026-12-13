use stationbot_luna::config::Config;

const VALID: &str = r#"
[bot]
owner_id = 123456
timezone = "Europe/Moscow"
[[stations]]
id = "mini"
label = "Мини"
url = "http://127.0.0.1:18146/api"
expected_model = "yandexmini_3_pro"
"#;

#[test]
fn repository_config_example_is_accepted() {
    let config: Config = toml::from_str(include_str!("../../config.example.toml")).unwrap();
    config.validate().unwrap();
}

#[test]
fn supports_integer_rate_in_existing_python_config() {
    let data = VALID.replace("owner_id = 123456", "owner_id = 123456\nrate_seconds = 1");
    let config: Config = toml::from_str(&data).unwrap();
    config.validate().unwrap();
    assert_eq!(config.bot.rate_seconds, 1.0);
}

#[test]
fn loads_existing_example_and_resolves_state_directory() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("config.toml");
    std::fs::write(&file, VALID).unwrap();
    let config = Config::load(&file).unwrap();
    assert_eq!(config.bot.owner_id, 123456);
    assert_eq!(config.bot.state_dir, temp.path().join("state"));
    assert_eq!(config.stations[0].expected_model, "yandexmini_3_pro");
}

#[test]
fn rejects_duplicate_ids_unknown_station_fields_and_unsafe_luna_url() {
    for data in [
        format!("{VALID}\n[[stations]]\nid='mini'\nlabel='duplicate'\nurl='http://127.0.0.1/api'\nexpected_model='mini'\n"),
        format!("{VALID}\nunknown_key = true\n"),
        VALID.replace("http://127.0.0.1:18146/api", "http://192.168.1.5/api"),
        VALID.replace("Europe/Moscow", "invalid/no-such-zone"),
    ] {
        let config: Result<Config, _> = toml::from_str(&data);
        assert!(config.is_err() || config.unwrap().validate().is_err());
    }
}
