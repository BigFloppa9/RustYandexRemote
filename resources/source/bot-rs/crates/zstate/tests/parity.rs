use std::fs;
use std::path::PathBuf;
use zstate::access::{Access, Users};
use zstate::config::Config;

fn fx(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn render(c: &Config) -> String {
    let hash = if c.api_hash == Config::default().api_hash { "<default>" } else { c.api_hash.as_str() };
    let mut s = format!(
        "station_ip={}\nstation_port={}\ntoken={}\nadmin_id={}\napi_id={}\napi_hash={}\nproxy_enabled={}\n",
        c.station_ip, c.station_port, c.token, c.admin_id, c.api_id, hash,
        if c.proxy.is_some() { "True" } else { "False" }
    );
    if let Some(p) = &c.proxy {
        s += &format!(
            "proxy_type={}\nproxy_addr={}\nproxy_port={}\nproxy_user={}\nproxy_pass={}\n",
            p.kind, p.addr, p.port, p.username, p.password
        );
    }
    s
}

#[test]
fn config_matches_python_configparser() {
    for n in ["config_a", "config_b"] {
        let c = Config::load(&fx(&format!("{n}.ini")));
        let want = fs::read_to_string(fx(&format!("{n}.expected"))).unwrap();
        assert_eq!(render(&c), want, "фикстура {n}");
    }
}

#[test]
fn missing_config_gives_defaults() {
    let c = Config::load(&fx("нет-такого.ini"));
    assert_eq!(c, Config::default());
    assert!(c.clean_token().is_none());
}

#[test]
fn placeholder_token_is_not_a_token() {
    let c = Config::load(&fx("config_b.ini"));
    assert!(c.clean_token().is_none());
    let a = Config::load(&fx("config_a.ini"));
    assert_eq!(a.clean_token(), Some("123456:ABC-def_GHI"));
}

#[test]
fn users_json_is_byte_identical_to_python() {
    let dir = std::env::temp_dir().join(format!("zstate-t-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let acc = Access::new(dir.join("u.json"), 0);
    acc.save(&Users { ids: vec![424242, 7], usernames: vec!["alice".into(), "bob_the_builder".into()] }).unwrap();
    assert_eq!(fs::read(dir.join("u.json")).unwrap(), fs::read(fx("users_py.json")).unwrap());
    acc.save(&Users::default()).unwrap();
    assert_eq!(fs::read(dir.join("u.json")).unwrap(), fs::read(fx("users_empty_py.json")).unwrap());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reads_python_written_users_and_adds_admin() {
    let acc = Access::new(fx("users_py.json"), 99);
    let u = acc.load();
    assert_eq!(u.ids, vec![424242, 7, 99]);
    assert_eq!(u.usernames, vec!["alice", "bob_the_builder"]);
}

#[test]
fn access_rules_like_python() {
    let dir = std::env::temp_dir().join(format!("zstate-a-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::copy(fx("users_py.json"), dir.join("u.json")).unwrap();
    let acc = Access::new(dir.join("u.json"), 99);
    assert!(acc.is_allowed(99, ""), "владелец");
    assert!(acc.is_allowed(7, ""), "по id");
    assert!(!acc.is_allowed(555, "stranger"), "чужой");
    assert!(!acc.is_allowed(0, ""), "пустой");
    // доступ по @username (регистр и @ не важны) запоминает id в файле
    assert!(acc.is_allowed(555, "@Alice"));
    assert!(acc.load().ids.contains(&555));
    assert!(acc.is_allowed(555, ""), "теперь пускает уже по id");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ini_edge_cases() {
    let ini = zstate::config::parse_ini("\u{feff}[A]\nKey = v1\n  cont\nbad line without delimiter\n; c\nother: x\n");
    assert_eq!(ini["A"]["key"], "v1\ncont");
    assert_eq!(ini["A"]["other"], "x");
}

#[test]
fn add_and_remove_like_python() {
    let dir = std::env::temp_dir().join(format!("zstate-m-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let acc = Access::new(dir.join("u.json"), 99);
    assert!(!acc.add_username("  @ "), "пустое имя не добавляется");
    assert!(acc.add_username("@Alex "));
    assert!(acc.add_username("alex"), "повтор не дублирует");
    acc.add_id(7);
    acc.add_id(7);
    let u = acc.load();
    assert_eq!(u.usernames, vec!["alex"]);
    assert_eq!(u.ids, vec![99, 7], "владелец добавляется при загрузке, как в Python");
    assert!(!acc.remove("99"), "владельца удалить нельзя");
    assert!(acc.load().ids.contains(&99));
    assert!(acc.remove("@ALEX"), "имя без учёта регистра и @");
    assert!(acc.remove("7"));
    assert!(!acc.remove("nobody"));
    assert!(!acc.remove("7"), "второй раз ничего не меняется");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn route_order_parsing() {
    use zstate::config::{default_route_order, parse_route_order};
    assert_eq!(default_route_order(), ["proxy", "cf", "worker", "ws", "tcp"]);
    assert_eq!(parse_route_order("cf, warp, worker, direct, tcp"), ["cf", "worker", "ws", "tcp"], "WARP удалён: старое имя пути молча отбрасывается");
    assert_eq!(parse_route_order("TCP;cf cf  worker"), ["tcp", "cf", "worker"], "повторы убираются, регистр не важен");
    assert_eq!(parse_route_order("warp"), default_route_order(), "один только warp: порядок по умолчанию");
    assert_eq!(parse_route_order("cf_proxy_ws, awg_warp, cf_worker_ws, direct_ws, tcp_fallback"), ["cf", "worker", "ws", "tcp"]);
    assert_eq!(parse_route_order("мусор, ???"), default_route_order());
    assert_eq!(parse_route_order(""), default_route_order());
}

#[test]
fn telegram_section_is_read() {
    let dir = std::env::temp_dir().join(format!("zstate-tg-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join("c.ini");
    fs::write(&p, "[TelegramBot]\ntoken = 1:a\n[Telegram]\nroute_order = tcp, cf\nworker_url = https://x.y.workers.dev\n").unwrap();
    let c = Config::load(&p);
    assert_eq!(c.route_order, ["tcp", "cf"]);
    assert_eq!(c.worker_url.as_deref(), Some("https://x.y.workers.dev"));
    fs::write(&p, "[Telegram]\nworker_url =\n").unwrap();
    let c = Config::load(&p);
    assert_eq!(c.worker_url, None);
    assert_eq!(c.route_order, zstate::config::default_route_order());
    let _ = fs::remove_dir_all(&dir);
}
