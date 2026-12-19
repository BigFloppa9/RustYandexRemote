//! Локальный SOCKS5-мост: клиент (grammers) подключается сюда, мост сам выбирает путь до дата-центра Telegram.
//! Порядок путей задаётся в config.ini; упавший путь пропускается с нарастающей паузой; при сбое мост восстанавливается сам.
use crate::health::{label, Health};
use crate::obf::{self, Splitter};
use crate::tls::{self, BoxStream};
use crate::{cf, dc, socks, ws};
use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Notify};

pub type LogFn = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct UserProxy {
    pub addr: String,
    pub auth: Option<(String, String)>,
}

/// Cloudflare Worker «Legacy WebSocket»: `wss://хост/apiws?dst=<IP DC>`, дальше байты как есть.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerCfg {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

impl WorkerCfg {
    pub fn parse(s: &str) -> Option<WorkerCfg> {
        let s = s.trim();
        let (tls_on, rest) = match s.split_once("://") {
            Some((sch, r)) => match sch.to_lowercase().as_str() {
                "https" | "wss" => (true, r),
                "http" | "ws" => (false, r),
                _ => return None,
            },
            None => (true, s),
        };
        let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (h, p.parse::<u16>().ok()?),
            None => (hostport, if tls_on { 443 } else { 80 }),
        };
        let ok = !host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
        ok.then(|| WorkerCfg { host: host.to_lowercase(), port, tls: tls_on })
    }

    /// Имя для статуса и журнала: адрес владельца не раскрывается (`proksa.***.workers.dev`).
    pub fn label(&self) -> String {
        censor_host(&self.host)
    }

    /// Адрес для показа и сохранения: `https://хост` (порт, если не стандартный).
    pub fn url(&self) -> String {
        format!("{}://{}", if self.tls { "https" } else { "http" }, self.host_header())
    }

    fn host_header(&self) -> String {
        let default = if self.tls { 443 } else { 80 };
        if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

/// Имя пути из конфигурации в каноническую статическую строку.
pub fn static_name(s: &str) -> Option<&'static str> {
    ["proxy", "cf", "worker", "ws", "tcp"].into_iter().find(|n| *n == s)
}

#[derive(Clone)]
pub struct BridgeCfg {
    pub order: Vec<&'static str>,
    pub user_proxy: Option<UserProxy>,
    /// Список Cloudflare Worker: меняется на ходу (кнопка «Управление Worker»), пробуются по порядку.
    pub workers: Arc<Mutex<Vec<WorkerCfg>>>,
    /// Рассекать первое TLS-сообщение по имени сервера (обход DPI, `[Telegram] dpi_split`).
    pub dpi_split: bool,
    /// Только для тестов: вместо DNS подключаться к Worker сюда.
    pub worker_override: Option<SocketAddr>,
    pub ws_redirects: Vec<(i16, SocketAddr)>,
    pub ws_tls: bool,
    pub cf_domains: Vec<String>,
    /// Только для тестов: вместо DNS подключаться сюда.
    pub cf_override: Option<SocketAddr>,
    pub tcp: bool,
    pub connect_timeout: Duration,
    /// Как часто посылать ping по WebSocket, чтобы соединение не гасло в простое.
    pub keepalive: Duration,
    /// Если по WebSocket ничего не пришло столько времени, сессия закрывается (клиент переподключится).
    pub idle_limit: Duration,
    /// Куда проверять «живость» SOCKS-путей.
    pub probe_target: SocketAddrV4,
}

impl BridgeCfg {
    pub fn workers(&self) -> Vec<WorkerCfg> {
        self.workers.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_workers(&self, v: Vec<WorkerCfg>) {
        *self.workers.lock().unwrap_or_else(|e| e.into_inner()) = v;
    }

    pub fn production(user_proxy: Option<UserProxy>, workers: Vec<WorkerCfg>, order: &[String]) -> BridgeCfg {
        let redirects = [2i16, 4]
            .iter()
            .filter_map(|d| dc::ws_redirect(*d).map(|ip| (*d, SocketAddr::from((ip, 443)))))
            .collect();
        BridgeCfg {
            order: order.iter().filter_map(|n| static_name(n)).collect(),
            user_proxy,
            workers: Arc::new(Mutex::new(workers)),
            dpi_split: true,
            worker_override: None,
            ws_redirects: redirects,
            ws_tls: true,
            cf_domains: cf::default_domains(),
            cf_override: None,
            tcp: true,
            connect_timeout: Duration::from_secs(6),
            keepalive: Duration::from_secs(25),
            idle_limit: Duration::from_secs(120),
            probe_target: SocketAddrV4::new(Ipv4Addr::new(149, 154, 167, 51), 443),
        }
    }
}

pub enum Upstream {
    /// WebSocket к Telegram: поток надо перешифровать и разрезать на пакеты.
    Ws { r: ws::Reader<ReadHalf<BoxStream>>, w: WriteHalf<BoxStream> },
    /// WebSocket к Worker: байты как есть.
    WsRaw { r: ws::Reader<ReadHalf<BoxStream>>, w: WriteHalf<BoxStream> },
    Raw(BoxStream),
}

type R<T> = Result<T, String>;

fn split_ws(stream: BoxStream, left: Vec<u8>) -> (ws::Reader<ReadHalf<BoxStream>>, WriteHalf<BoxStream>) {
    let (r, w) = tokio::io::split(stream);
    (ws::Reader::new(r, left), w)
}

async fn ws_over(tcp: TcpStream, host: &str, path: &str, tls_on: bool, split: bool, t: Duration, st: &mut tls::Stages) -> R<(ws::Reader<ReadHalf<BoxStream>>, WriteHalf<BoxStream>)> {
    let t0 = Instant::now();
    let mut stream: BoxStream = if tls_on { tls::wrap(tcp, host, t, split).await.map_err(|e| format!("TLS {host}: {e} (после {} мс)", t0.elapsed().as_millis()))? } else { Box::new(tcp) };
    st.tls = t0.elapsed().as_millis() as u64;
    let t1 = Instant::now();
    let left = ws::handshake(&mut stream, host, path, t).await.map_err(|e| format!("WS {host}: {e} (после {} мс)", t1.elapsed().as_millis()))?;
    st.ws = t1.elapsed().as_millis() as u64;
    Ok(split_ws(stream, left))
}

async fn try_ws(cfg: &BridgeCfg, dc_id: i16, media: bool) -> R<Upstream> {
    let Some((_, addr)) = cfg.ws_redirects.iter().find(|(d, _)| *d == dc_id) else { return Err("для этого DC нет адреса WebSocket".into()) };
    let t = cfg.connect_timeout;
    let work = async {
        let mut last = String::new();
        for host in dc::ws_domains(dc_id, media) {
            let tcp = match tls::tcp(*addr, t).await {
                Ok(s) => s,
                Err(e) => return Err(format!("TCP {addr}: {e}")),
            };
            match ws_over(tcp, &host, "/apiws", cfg.ws_tls, cfg.dpi_split, t, &mut tls::Stages::default()).await {
                Ok((r, w)) => return Ok(Upstream::Ws { r, w }),
                Err(e) => last = e,
            }
        }
        Err(last)
    };
    tokio::time::timeout(t * 3, work).await.map_err(|_| "таймаут".to_string())?
}

async fn cf_once(cfg: &BridgeCfg, host: &str, tls_on: bool) -> R<(Upstream, tls::Stages)> {
    let t = Duration::from_secs(4);
    let mut st = tls::Stages::default();
    let t0 = Instant::now();
    let tcp = match cfg.cf_override {
        Some(o) => tls::tcp(o, t).await.map(|s| (s, 0)),
        None => tls::tcp_host(host, if tls_on { 443 } else { 80 }, t).await,
    }
    .map_err(|e| format!("TCP: {e} (после {} мс)", t0.elapsed().as_millis()))?;
    st.dns = tcp.1;
    st.tcp = (t0.elapsed().as_millis() as u64).saturating_sub(st.dns);
    let (r, w) = ws_over(tcp.0, host, "/apiws", tls_on, cfg.dpi_split, t, &mut st).await?;
    Ok((Upstream::Ws { r, w }, st))
}

/// Оба режима (TLS на 443 и обычный WebSocket на 80) пробуются почти одновременно: сначала любимый,
/// второй стартует через 350 мс. Побеждает первый удачный, поэтому сломанный режим не стоит лишних секунд.
async fn cf_race(cfg: &BridgeCfg, host: &str, modes: &[bool]) -> (Option<bool>, Result<(Upstream, tls::Stages), String>) {
    match modes {
        [only] => match cf_once(cfg, host, *only).await {
            Ok(u) => (Some(*only), Ok(u)),
            Err(e) => (None, Err(e)),
        },
        [a, b] => {
            let fa = cf_once(cfg, host, *a);
            let fb = async {
                tokio::time::sleep(Duration::from_millis(350)).await;
                cf_once(cfg, host, *b).await
            };
            tokio::pin!(fa, fb);
            let mut errs: Vec<String> = Vec::new();
            let (mut a_done, mut b_done) = (false, false);
            loop {
                tokio::select! {
                    r = &mut fa, if !a_done => match r {
                        Ok(u) => return (Some(*a), Ok(u)),
                        Err(e) => { a_done = true; errs.push(format!("tls={a}: {e}")); }
                    },
                    r = &mut fb, if !b_done => match r {
                        Ok(u) => return (Some(*b), Ok(u)),
                        Err(e) => { b_done = true; errs.push(format!("tls={b}: {e}")); }
                    },
                    else => break,
                }
            }
            (None, Err(errs.join("; ")))
        }
        _ => (None, Err("нет режимов".into())),
    }
}

async fn try_cf(cfg: &BridgeCfg, h: &Health, dc_id: i16) -> R<Upstream> {
    if cfg.cf_domains.is_empty() {
        return Err("список доменов пуст".into());
    }
    let mut bases = cfg.cf_domains.clone();
    let mut rnd = [0u8; 1];
    let _ = getrandom::fill(&mut rnd);
    let n = bases.len();
    bases.rotate_left(rnd[0] as usize % n);
    if let Some(s) = h.cf_domain(dc_id) {
        bases.retain(|b| *b != s);
        bases.insert(0, s);
    }
    // домены в паузе после неудач идут в самый конец (но пробуются, если больше нечего)
    let (mut ready, cooling): (Vec<String>, Vec<String>) = bases.into_iter().partition(|b| !h.cf_cooling(dc_id, b));
    ready.extend(cooling);
    let modes: Vec<bool> = if !cfg.ws_tls {
        vec![false]
    } else if h.cf_tls_first() {
        vec![true, false]
    } else {
        vec![false, true]
    };
    let work = async {
        let mut last = String::new();
        for base in ready.iter().take(3) {
            let host = format!("kws{dc_id}.{base}");
            let t0 = Instant::now();
            let (won, res) = cf_race(cfg, &host, &modes).await;
            let domain_err = match res {
                Ok((u, st)) => {
                    h.cf_domain_ok(dc_id, base);
                    h.set_cf_domain(dc_id, base);
                    let tls_on = won.unwrap_or(false);
                    if cfg.ws_tls {
                        h.set_cf_tls_first(tls_on);
                    }
                    h.set_note("cf", format!("{host}: {}", st.text(tls_on)));
                    return Ok(u);
                }
                Err(e) => format!("{host}: {e} (всего {} мс)", t0.elapsed().as_millis()),
            };
            h.cf_domain_fail(dc_id, base);
            last = domain_err;
        }
        Err(last)
    };
    tokio::time::timeout(Duration::from_secs(20), work).await.map_err(|_| "таймаут 20 с".to_string())?
}

/// Скрывает чужие части имени Worker. `имя.аккаунт.workers.dev` показывается как `имя.***.workers.dev`;
/// без аккаунта (`имя.workers.dev`) остаются три первых символа: `имя***.workers.dev`. Прочие домены: первая и последняя метки.
pub fn censor_host(host: &str) -> String {
    let h = host.to_lowercase();
    let (sub, tail) = match h.strip_suffix(".workers.dev") {
        Some(sub) => (sub.to_string(), ".workers.dev".to_string()),
        None => match h.rsplit_once('.') {
            Some((sub, tld)) if sub.contains('.') => (sub.to_string(), format!(".{tld}")),
            _ => (h.clone(), String::new()),
        },
    };
    match sub.split_once('.') {
        Some((first, _)) => format!("{first}.***{tail}"),
        None => format!("{}***{tail}", sub.chars().take(3).collect::<String>()),
    }
}

async fn worker_once(cfg: &BridgeCfg, w: &WorkerCfg, d: Option<(i16, bool)>, target: SocketAddrV4) -> R<Upstream> {
    let t = cfg.connect_timeout;
    let mut sid = [0u8; 4];
    let _ = getrandom::fill(&mut sid);
    let sid: String = sid.iter().map(|b| format!("{b:02x}")).collect();
    let (dc_id, media) = d.unwrap_or((0, false));
    let path = format!("/apiws?dst={}&sid={sid}&dc={dc_id}&media={}", target.ip(), media as u8);
    let work = async {
        let tcp = match cfg.worker_override {
            Some(o) => tls::tcp(o, t).await,
            None => tls::tcp_host(&w.host, w.port, t).await.map(|x| x.0),
        }
        .map_err(|e| format!("TCP {}: {e}", w.label()))?;
        let mut st: BoxStream = if w.tls { tls::wrap(tcp, &w.host, t, cfg.dpi_split).await.map_err(|e| format!("TLS {}: {e}", w.label()))? } else { Box::new(tcp) };
        let left = ws::handshake(&mut st, &w.host_header(), &path, t).await.map_err(|e| format!("WS {}: {e}", w.label()))?;
        let (r, wr) = split_ws(st, left);
        Ok(Upstream::WsRaw { r, w: wr })
    };
    let r: R<Upstream> = tokio::time::timeout(t * 3, work).await.map_err(|_| "таймаут".to_string())?;
    // в тексте ошибки (он попадает в статус и журнал) настоящее имя Worker не показывается
    r.map_err(|e| e.replace(&w.host, &w.label()))
}

async fn try_worker(cfg: &BridgeCfg, d: Option<(i16, bool)>, target: SocketAddrV4) -> R<Upstream> {
    let list = cfg.workers();
    if list.is_empty() {
        return Err("не задан".into());
    }
    let mut errs = Vec::new();
    for w in &list {
        match worker_once(cfg, w, d, target).await {
            Ok(u) => return Ok(u),
            Err(e) => errs.push(e),
        }
    }
    Err(errs.join("; "))
}

async fn try_socks(addr: &str, auth: Option<(&str, &str)>, target: SocketAddrV4, t: Duration) -> R<Upstream> {
    socks::connect(addr, auth, target, t).await.map(|s| Upstream::Raw(Box::new(s))).map_err(|e| e.to_string())
}

async fn try_one(cfg: &BridgeCfg, h: &Health, name: &'static str, d: Option<(i16, bool)>, target: SocketAddrV4) -> R<Upstream> {
    let t = cfg.connect_timeout;
    match name {
        "proxy" => {
            let p = cfg.user_proxy.as_ref().ok_or("не задан")?;
            try_socks(&p.addr, p.auth.as_ref().map(|(u, w)| (u.as_str(), w.as_str())), target, t).await
        }
        "ws" => {
            let (dc_id, media) = d.ok_or("DC не определён")?;
            try_ws(cfg, dc_id, media).await
        }
        "cf" => {
            let (dc_id, _) = d.ok_or("DC не определён")?;
            try_cf(cfg, h, if dc_id == 203 { 2 } else { dc_id }).await
        }
        "worker" => try_worker(cfg, d, target).await,
        "tcp" => tls::tcp(SocketAddr::V4(target), t).await.map(|s| Upstream::Raw(Box::new(s))).map_err(|e| e.to_string()),
        _ => Err("неизвестный путь".into()),
    }
}

fn enabled(cfg: &BridgeCfg, name: &str, d: Option<(i16, bool)>) -> bool {
    match name {
        "proxy" => cfg.user_proxy.is_some(),
        "ws" => d.is_some_and(|(x, _)| cfg.ws_redirects.iter().any(|(k, _)| *k == x)),
        "cf" => d.is_some() && !cfg.cf_domains.is_empty(),
        "worker" => !cfg.workers.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
        "tcp" => cfg.tcp,
        _ => false,
    }
}

/// Перебор путей в заданном порядке. Недавно упавшие пропускаются; если ничего не вышло, они пробуются во втором проходе.
pub async fn connect_upstream(cfg: &BridgeCfg, h: &Health, log: &LogFn, d: Option<(i16, bool)>, target: SocketAddrV4) -> Option<(Upstream, &'static str)> {
    let mut tried: HashSet<&str> = HashSet::new();
    for pass in 0..2 {
        for &name in &cfg.order {
            if !enabled(cfg, name, d) || tried.contains(name) || (pass == 0 && h.skipped(name)) {
                continue;
            }
            tried.insert(name);
            let t0 = Instant::now();
            match try_one(cfg, h, name, d, target).await {
                Ok(u) => {
                    if h.ok(name, t0.elapsed().as_millis() as u64) {
                        log(&format!("Путь «{}» снова работает", label(name)));
                    }
                    return Some((u, name));
                }
                Err(e) => {
                    if h.fail(name, &e) {
                        log(&format!("Путь «{}» не работает: {e}", label(name)));
                    }
                }
            }
        }
    }
    None
}

#[derive(Clone, Copy)]
enum WsMode {
    /// Перешифровка для Telegram (DC с минусом для медиа).
    Reencrypt(i16),
    /// Worker: байты как есть.
    Raw,
}

async fn relay_ws(client: TcpStream, r: ws::Reader<ReadHalf<BoxStream>>, w: WriteHalf<BoxStream>, init: [u8; 64], mode: WsMode, keepalive: Duration, idle: Duration) -> std::io::Result<()> {
    let (link, first, proto) = match mode {
        WsMode::Reencrypt(idx) => {
            let l = obf::link(&init, idx).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{e:?}")))?;
            let (first, proto) = (l.relay_init, l.proto);
            (Some(Arc::new(Mutex::new(l))), first, proto)
        }
        WsMode::Raw => (None, init, 0),
    };
    let w = Arc::new(tokio::sync::Mutex::new(w));
    ws::send(&mut *w.lock().await, ws::OP_BIN, &first).await?;
    let t0 = Instant::now();
    let last_rx = Arc::new(AtomicU64::new(0));
    let (mut cr, mut cw) = client.into_split();
    let (lu, wu) = (link.clone(), w.clone());
    let up = async move {
        let mut sp = Splitter::new(proto);
        let mut buf = vec![0u8; 65536];
        loop {
            let n = cr.read(&mut buf).await?;
            if n == 0 {
                if lu.is_some() {
                    let tail = sp.flush();
                    if !tail.is_empty() {
                        ws::send(&mut *wu.lock().await, ws::OP_BIN, &tail).await?;
                    }
                }
                return Ok::<(), std::io::Error>(());
            }
            let mut chunk = buf[..n].to_vec();
            let parts = match &lu {
                Some(l) => l.lock().unwrap_or_else(|e| e.into_inner()).up(&mut chunk, &mut sp),
                None => vec![chunk],
            };
            for p in parts {
                ws::send(&mut *wu.lock().await, ws::OP_BIN, &p).await?;
            }
        }
    };
    let (ld, wd, rx) = (link.clone(), w.clone(), last_rx.clone());
    let down = async move {
        let mut r = r;
        loop {
            let m = r.next().await?;
            rx.store(t0.elapsed().as_millis() as u64, Ordering::Relaxed);
            match m {
                ws::Msg::Binary(mut b) => {
                    if let Some(l) = &ld {
                        l.lock().unwrap_or_else(|e| e.into_inner()).down(&mut b);
                    }
                    cw.write_all(&b).await?;
                }
                ws::Msg::Ping(p) => ws::send(&mut *wd.lock().await, ws::OP_PONG, &p).await?,
                ws::Msg::Pong => {}
                ws::Msg::Close => return Ok::<(), std::io::Error>(()),
            }
        }
    };
    // присмотр: ping по расписанию и закрытие сессии, если сервер замолчал (иначе клиент ждал бы вечно)
    let (wk, rk) = (w.clone(), last_rx.clone());
    let keep = async move {
        let mut iv = tokio::time::interval(keepalive);
        iv.tick().await;
        loop {
            iv.tick().await;
            let silent = (t0.elapsed().as_millis() as u64).saturating_sub(rk.load(Ordering::Relaxed));
            if silent > idle.as_millis() as u64 {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, format!("нет данных по WebSocket {} с", silent / 1000)));
            }
            ws::send(&mut *wk.lock().await, ws::OP_PING, b"").await?;
        }
    };
    tokio::select! {
        r = up => r,
        r = down => r,
        r = keep => r,
    }
}

async fn session(mut client: TcpStream, cfg: Arc<BridgeCfg>, h: Arc<Health>, log: LogFn, mut gen_rx: watch::Receiver<u64>) -> std::io::Result<()> {
    let _ = client.set_nodelay(true);
    let target = socks::accept_request(&mut client).await?;
    let mut init = [0u8; 64];
    tokio::time::timeout(Duration::from_secs(15), client.read_exact(&mut init)).await.map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "нет начала обфускации"))??;
    let d = dc::dc_for_ip(*target.ip());
    let work = async {
        let Some((up, _name)) = connect_upstream(&cfg, &h, &log, d, target).await else {
            log(&format!("Ни один путь не открыл {target}"));
            return Ok(());
        };
        match up {
            Upstream::Raw(mut s) => {
                s.write_all(&init).await?;
                tokio::io::copy_bidirectional(&mut client, &mut s).await.map(|_| ())
            }
            Upstream::Ws { r, w } => {
                let (dc_id, media) = d.unwrap_or((2, false));
                relay_ws(client, r, w, init, WsMode::Reencrypt(if media { -dc_id } else { dc_id }), cfg.keepalive, cfg.idle_limit).await
            }
            Upstream::WsRaw { r, w } => relay_ws(client, r, w, init, WsMode::Raw, cfg.keepalive, cfg.idle_limit).await,
        }
    };
    tokio::select! {
        r = work => r,
        _ = gen_rx.changed() => Ok(()), // мост восстановился: клиент переподключится по свежему пути
    }
}

#[derive(Debug, Clone)]
pub struct ProbeResult {
    pub name: &'static str,
    pub ok: bool,
    pub ms: u64,
    pub detail: String,
}

#[derive(Clone)]
pub struct Bridge {
    pub addr: SocketAddr,
    pub(crate) health: Arc<Health>,
    pub(crate) cfg: Arc<BridgeCfg>,
    log: LogFn,
    gen_tx: Arc<watch::Sender<u64>>,
    restart: Arc<Notify>,
    born: Instant,
    last_recover: Arc<AtomicU64>,
}

async fn accept_loop(mut l: TcpListener, addr: SocketAddr, cfg: Arc<BridgeCfg>, health: Arc<Health>, log: LogFn, gen_tx: Arc<watch::Sender<u64>>, restart: Arc<Notify>) {
    loop {
        let mut errs = 0u32;
        loop {
            tokio::select! {
                _ = restart.notified() => {
                    log("Слушатель моста перезапускается");
                    break;
                }
                r = l.accept() => match r {
                    Ok((s, _)) => {
                        errs = 0;
                        let (c, h, lg, rx) = (cfg.clone(), health.clone(), log.clone(), gen_tx.subscribe());
                        tokio::spawn(async move {
                            if let Err(e) = session(s, c, h, lg.clone(), rx).await {
                                use std::io::ErrorKind::{BrokenPipe, ConnectionReset, UnexpectedEof};
                                if !matches!(e.kind(), UnexpectedEof | ConnectionReset | BrokenPipe) {
                                    lg(&format!("Соединение закрыто: {e}"));
                                }
                            }
                        });
                    }
                    Err(e) => {
                        errs += 1;
                        log(&format!("Ошибка приёма соединения ({errs}): {e}"));
                        if errs >= 5 {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                }
            }
        }
        drop(l);
        // тот же адрес: клиент знает порт
        l = loop {
            match TcpListener::bind(addr).await {
                Ok(n) => break n,
                Err(e) => {
                    log(&format!("Не удалось занять {addr} снова: {e}"));
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        };
    }
}

impl Bridge {
    pub async fn start(cfg: BridgeCfg, log: LogFn) -> std::io::Result<Bridge> {
        let (l, addr) = socks::bind_local().await?;
        let cfg = Arc::new(cfg);
        let health = Arc::new(Health::new());
        let gen_tx = Arc::new(watch::channel(0u64).0);
        let restart = Arc::new(Notify::new());
        tokio::spawn(accept_loop(l, addr, cfg.clone(), health.clone(), log.clone(), gen_tx.clone(), restart.clone()));
        Ok(Bridge { addr, health, cfg, log, gen_tx, restart, born: Instant::now(), last_recover: Arc::new(AtomicU64::new(0)) })
    }

    pub fn proxy_url(&self) -> String {
        format!("socks5://{}", self.addr)
    }

    /// Порядок путей для показа: «cf → worker → ws».
    pub fn order_label(&self) -> String {
        self.cfg.order.iter().map(|n| label(n)).collect::<Vec<_>>().join(" → ")
    }

    /// Проверка, что сам слушатель отвечает (приветствие SOCKS5).
    pub async fn selfcheck(&self) -> bool {
        let work = async {
            let mut s = TcpStream::connect(self.addr).await.ok()?;
            s.write_all(&[5, 1, 0]).await.ok()?;
            let mut r = [0u8; 2];
            s.read_exact(&mut r).await.ok()?;
            (r == [5, 0]).then_some(())
        };
        matches!(tokio::time::timeout(Duration::from_secs(3), work).await, Ok(Some(())))
    }

    /// Список Cloudflare Worker (копия).
    pub fn workers(&self) -> Vec<WorkerCfg> {
        self.cfg.workers()
    }

    /// Новый список Worker: действует сразу, перезапуск не нужен.
    pub fn set_workers(&self, v: Vec<WorkerCfg>) {
        self.cfg.set_workers(v);
    }

    /// Состояние путей одним текстом для статуса и журнала.
    pub fn status_summary(&self) -> String {
        self.health.summary()
    }

    /// Проверка одного Worker: открывается WebSocket `/apiws?dst=…`. Возвращает время в мс или причину отказа.
    /// Это проверяет, что Worker жив и принимает соединения; дойдёт ли он дальше до Telegram, скажет только работа бота.
    pub async fn test_worker(&self, w: &WorkerCfg) -> Result<u64, String> {
        let t0 = Instant::now();
        let d = dc::dc_for_ip(*self.cfg.probe_target.ip());
        worker_once(&self.cfg, w, d, self.cfg.probe_target).await.map(|_| t0.elapsed().as_millis() as u64)
    }

    pub fn restart_listener(&self) {
        self.restart.notify_one();
    }

    /// Восстановление после сбоя: снять паузы со всех путей, оборвать текущие сессии (клиент переподключится
    /// по свежему пути) и сразу перепроверить пути. Не чаще раза в 20 с. Возвращает, выполнено ли.
    pub fn recover(&self, reason: &str) -> bool {
        let now = self.born.elapsed().as_secs() + 1;
        let last = self.last_recover.load(Ordering::Relaxed);
        if last != 0 && now.saturating_sub(last) < 20 {
            return false;
        }
        self.last_recover.store(now, Ordering::Relaxed);
        (self.log)(&format!("Восстановление моста: {reason}"));
        self.health.reset_backoff();
        self.gen_tx.send_modify(|g| *g += 1);
        let b = self.clone();
        tokio::spawn(async move {
            b.probe_all().await;
        });
        true
    }

    /// Проверка одного пути: соединение до WS-сообщения/SOCKS-ответа, затем закрытие.
    pub async fn probe(&self, name: &'static str) -> ProbeResult {
        let t0 = Instant::now();
        let target = self.cfg.probe_target;
        let d = dc::dc_for_ip(*target.ip());
        let r = if enabled(&self.cfg, name, d) { Some(try_one(&self.cfg, &self.health, name, d, target).await) } else { None };
        let ms = t0.elapsed().as_millis() as u64;
        match r {
            None => ProbeResult { name, ok: false, ms, detail: "не используется".into() },
            Some(Ok(_)) => {
                if self.health.ok(name, ms) {
                    (self.log)(&format!("Путь «{}» снова работает ({ms} мс)", label(name)));
                }
                {
                    let note = self.health.get(name).note;
                    ProbeResult { name, ok: true, ms, detail: if note.is_empty() { "соединение открыто".into() } else { note } }
                }
            }
            Some(Err(e)) => {
                if self.health.fail(name, &e) {
                    (self.log)(&format!("Путь «{}» не работает: {e}", label(name)));
                }
                ProbeResult { name, ok: false, ms, detail: e }
            }
        }
    }

    /// Проверка всех используемых путей параллельно (долгий таймаут одного не задерживает остальные).
    pub async fn probe_all(&self) -> Vec<ProbeResult> {
        self.probe_due(0).await
    }

    /// Как `probe_all`, но пути, не работающие уже 3+ раза подряд, проверяются только на каждом 8-м круге
    /// (`round` = 0 проверяет всё): мёртвый путь не нужно дёргать каждые 45 секунд.
    pub async fn probe_due(&self, round: u64) -> Vec<ProbeResult> {
        let d = dc::dc_for_ip(*self.cfg.probe_target.ip());
        let mut tasks = Vec::new();
        for &n in &self.cfg.order {
            let sleepy = round != 0 && self.health.get(n).fails >= 3 && !round.is_multiple_of(8);
            if enabled(&self.cfg, n, d) && !sleepy {
                let b = self.clone();
                tasks.push(tokio::spawn(async move { b.probe(n).await }));
            }
        }
        let mut v = Vec::new();
        for t in tasks {
            if let Ok(r) = t.await {
                v.push(r);
            }
        }
        v
    }

    /// Фон: проверка слушателя и всех путей; ожившему пути возвращается работа сразу.
    pub fn spawn_monitor(&self, every: Duration) {
        let b = self.clone();
        tokio::spawn(async move {
            let mut round = 0u64;
            loop {
                tokio::time::sleep(every).await;
                round += 1;
                if !b.selfcheck().await {
                    (b.log)("Слушатель моста не отвечает, перезапускаю");
                    b.restart_listener();
                }
                b.probe_due(round).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_names_are_censored() {
        assert_eq!(censor_host("proksa.myaccount.workers.dev"), "proksa.***.workers.dev");
        assert_eq!(censor_host("proksa-2.myaccount.workers.dev"), "proksa-2.***.workers.dev");
        assert_eq!(censor_host("proksa-abc.workers.dev"), "pro***.workers.dev");
        assert_eq!(censor_host("ab.workers.dev"), "ab***.workers.dev");
        assert_eq!(censor_host("tg.example.com"), "tg.***.com");
        assert_eq!(censor_host("Proksa.Acc.Workers.Dev"), "proksa.***.workers.dev");
        let w = WorkerCfg::parse("https://proksa.secretacc.workers.dev").unwrap();
        assert!(!w.label().contains("secretacc"));
    }
    use crate::socks::testutil::mock;
    use grammers_crypto::ObfuscatedCipher;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    fn quiet() -> LogFn {
        Arc::new(|_| {})
    }

    fn client_init(tag: [u8; 4]) -> ([u8; 64], ObfuscatedCipher) {
        let mut init = [0u8; 64];
        loop {
            getrandom::fill(&mut init).unwrap();
            if init[0] != 0xef && init[4..8] != [0; 4] && init[..4] != *b"HEAD" && init[..4] != *b"POST" && init[..4] != *b"GET " && init[..4] != [0xee; 4] && init[..4] != [0xdd; 4] {
                break;
            }
        }
        init[56..60].copy_from_slice(&tag);
        let mut c = ObfuscatedCipher::new(&init);
        let mut e = init;
        c.encrypt(&mut e);
        init[56..64].copy_from_slice(&e[56..64]);
        (init, c)
    }

    fn pkt(payload: &[u8]) -> Vec<u8> {
        let mut v = (payload.len() as u32).to_le_bytes().to_vec();
        v.extend_from_slice(payload);
        v
    }

    fn server_frame(payload: &[u8]) -> Vec<u8> {
        assert!(payload.len() < 126);
        let mut f = vec![0x82, payload.len() as u8];
        f.extend_from_slice(payload);
        f
    }

    /// Подставной «Telegram» по WebSocket без TLS. Сообщает: заголовок, DC из init, расшифрованные пакеты клиента.
    async fn mock_ws_telegram() -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<(String, i16, Vec<Vec<u8>>)>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut b = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if s.read(&mut b).await.unwrap_or(0) == 0 {
                            return;
                        }
                        head.push(b[0]);
                    }
                    s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n").await.unwrap();
                    let (r, mut w) = s.into_split();
                    let mut rd = ws::Reader::new(r, vec![]);
                    let ws::Msg::Binary(init) = rd.next().await.unwrap() else { return };
                    let init: [u8; 64] = init.try_into().unwrap();
                    let mut srv = ObfuscatedCipher::new(&init);
                    let mut p = init;
                    srv.encrypt(&mut p);
                    assert_eq!(&p[56..60], &[0xee; 4]);
                    let dc = i16::from_le_bytes([p[60], p[61]]);
                    let mut pkts = Vec::new();
                    while pkts.len() < 2 {
                        let ws::Msg::Binary(mut m) = rd.next().await.unwrap() else { return };
                        srv.encrypt(&mut m);
                        pkts.push(m);
                    }
                    let _ = tx.send((String::from_utf8_lossy(&head).to_string(), dc, pkts));
                    let mut reply = pkt(b"pong from telegram");
                    srv.decrypt(&mut reply);
                    w.write_all(&server_frame(&reply)).await.unwrap();
                    tokio::time::sleep(Duration::from_millis(300)).await;
                });
            }
        });
        (addr, rx)
    }

    async fn socks_client(bridge: &Bridge, target: [u8; 4]) -> TcpStream {
        let mut c = TcpStream::connect(bridge.addr).await.unwrap();
        c.write_all(&[5, 1, 0]).await.unwrap();
        let mut r = [0u8; 2];
        c.read_exact(&mut r).await.unwrap();
        let mut req = vec![5, 1, 0, 1];
        req.extend_from_slice(&target);
        req.extend_from_slice(&443u16.to_be_bytes());
        c.write_all(&req).await.unwrap();
        let mut rep = [0u8; 10];
        c.read_exact(&mut rep).await.unwrap();
        assert_eq!(rep[1], 0);
        c
    }

    fn base_cfg() -> BridgeCfg {
        BridgeCfg {
            order: vec!["ws", "cf", "proxy", "worker", "tcp"],
            user_proxy: None,
            workers: Arc::new(Mutex::new(Vec::new())),
            dpi_split: false,
            worker_override: None,
            ws_redirects: vec![],
            ws_tls: false,
            cf_domains: vec![],
            cf_override: None,
            tcp: false,
            keepalive: Duration::from_secs(25),
            idle_limit: Duration::from_secs(120),
            connect_timeout: Duration::from_millis(700),
            probe_target: SocketAddrV4::new(Ipv4Addr::new(149, 154, 167, 51), 443),
        }
    }

    #[tokio::test]
    async fn websocket_path_end_to_end() {
        let (ws_addr, mut rx) = mock_ws_telegram().await;
        let mut cfg = base_cfg();
        cfg.ws_redirects = vec![(2, ws_addr)];
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 167, 51]).await;
        let (init, mut cc) = client_init([0xee; 4]);
        c.write_all(&init).await.unwrap();
        let (m1, m2) = (pkt(b"first packet"), pkt(&[9u8; 50]));
        let mut wire = m1.clone();
        wire.extend(&m2);
        cc.encrypt(&mut wire);
        c.write_all(&wire).await.unwrap();
        let (head, dc, pkts) = tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap().unwrap();
        assert!(head.starts_with("GET /apiws HTTP/1.1\r\nHost: kws2.web.telegram.org\r\n"), "{head}");
        assert_eq!(dc, 2);
        assert_eq!(pkts, vec![m1, m2], "по одному пакету на WS-сообщение, содержимое не изменено");
        // ответ Telegram доходит до клиента расшифрованным
        let mut got = vec![0u8; pkt(b"pong from telegram").len()];
        tokio::time::timeout(Duration::from_secs(3), c.read_exact(&mut got)).await.unwrap().unwrap();
        cc.decrypt(&mut got);
        assert_eq!(got, pkt(b"pong from telegram"));
        assert_eq!(bridge.health.get("ws").ok, Some(true));
    }

    #[tokio::test]
    async fn media_dc_gets_negative_index() {
        let (ws_addr, mut rx) = mock_ws_telegram().await;
        let mut cfg = base_cfg();
        cfg.ws_redirects = vec![(2, ws_addr)];
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 167, 151]).await;
        let (init, mut cc) = client_init([0xee; 4]);
        c.write_all(&init).await.unwrap();
        let mut wire = pkt(b"a");
        wire.extend(pkt(b"b"));
        cc.encrypt(&mut wire);
        c.write_all(&wire).await.unwrap();
        let (head, dc, _) = tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap().unwrap();
        assert_eq!(dc, -2);
        assert!(head.contains("Host: kws2-1.web.telegram.org"), "{head}");
    }

    #[tokio::test]
    async fn falls_back_to_proxy_and_remembers_dead_ws() {
        let dead = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
        let (warp, mut targets) = mock(0, None, false).await;
        let mut cfg = base_cfg();
        cfg.ws_redirects = vec![(2, dead)];
        cfg.user_proxy = Some(UserProxy { addr: warp, auth: None });
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let (init, _) = client_init([0xee; 4]);
        let mut c = socks_client(&bridge, [149, 154, 167, 51]).await;
        c.write_all(&init).await.unwrap();
        // SOCKS5-эхо возвращает всё, что получил: сначала init без изменений
        let mut echo = [0u8; 64];
        tokio::time::timeout(Duration::from_secs(3), c.read_exact(&mut echo)).await.unwrap().unwrap();
        assert_eq!(echo, init);
        assert_eq!(targets.recv().await.unwrap(), SocketAddrV4::new(Ipv4Addr::new(149, 154, 167, 51), 443));
        assert_eq!(bridge.health.get("ws").ok, Some(false));
        assert!(bridge.health.skipped("ws"), "мёртвый путь пропускается");
        assert_eq!(bridge.health.get("proxy").ok, Some(true));
        // второе соединение не тратит время на мёртвый WS
        let t = Instant::now();
        let mut c2 = socks_client(&bridge, [149, 154, 167, 51]).await;
        c2.write_all(&init).await.unwrap();
        c2.read_exact(&mut echo).await.unwrap();
        assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    }

    #[tokio::test]
    async fn unknown_address_uses_raw_path() {
        let (warp, mut targets) = mock(0, None, false).await;
        let mut cfg = base_cfg();
        cfg.user_proxy = Some(UserProxy { addr: warp, auth: None });
        cfg.ws_redirects = vec![(2, "127.0.0.1:1".parse().unwrap())];
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [8, 8, 8, 8]).await;
        c.write_all(&[7u8; 64]).await.unwrap();
        assert_eq!(targets.recv().await.unwrap().ip(), &Ipv4Addr::new(8, 8, 8, 8));
        assert_eq!(bridge.health.get("ws").ok, None, "WS для неизвестного адреса не пробуется");
    }

    #[tokio::test]
    async fn cloudflare_path_for_dc_without_redirect() {
        let (ws_addr, mut rx) = mock_ws_telegram().await;
        let mut cfg = base_cfg();
        cfg.cf_domains = vec!["example.co.uk".into()];
        cfg.cf_override = Some(ws_addr);
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 175, 53]).await; // DC1
        let (init, mut cc) = client_init([0xee; 4]);
        c.write_all(&init).await.unwrap();
        let mut wire = pkt(b"x");
        wire.extend(pkt(b"y"));
        cc.encrypt(&mut wire);
        c.write_all(&wire).await.unwrap();
        let (head, dc, _) = tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap().unwrap();
        assert_eq!(dc, 1);
        assert!(head.contains("Host: kws1.example.co.uk"), "{head}");
        assert_eq!(bridge.health.cf_domain(1).as_deref(), Some("example.co.uk"));
    }

    #[tokio::test]
    async fn everything_down_closes_client_cleanly() {
        let mut cfg = base_cfg();
        cfg.user_proxy = Some(UserProxy { addr: TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string(), auth: None });
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 167, 51]).await;
        c.write_all(&[1u8; 64]).await.unwrap();
        let mut b = [0u8; 1];
        let n = tokio::time::timeout(Duration::from_secs(5), c.read(&mut b)).await.unwrap().unwrap_or(0);
        assert_eq!(n, 0, "клиент получает закрытие и переподключится сам");
        assert_eq!(bridge.health.get("proxy").ok, Some(false));
    }

    #[tokio::test]
    async fn probe_reports_each_path() {
        let (ws_addr, _rx) = mock_ws_telegram().await;
        let (warp, _t) = mock(5, None, false).await; // туннель завис
        let mut cfg = base_cfg();
        cfg.ws_redirects = vec![(2, ws_addr)];
        cfg.user_proxy = Some(UserProxy { addr: warp, auth: None });
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let res = bridge.probe_all().await;
        let by = |n: &str| res.iter().find(|r| r.name == n).unwrap().clone();
        assert!(by("ws").ok);
        assert!(!by("proxy").ok && by("proxy").detail.contains("туннель"), "{:?}", by("proxy"));
        assert!(res.iter().all(|r| r.name != "cf" && r.name != "tcp"), "выключенные пути не проверяются");
    }

    fn srv_frame(op: u8, payload: &[u8]) -> Vec<u8> {
        let mut f = vec![0x80 | op];
        match payload.len() {
            n if n < 126 => f.push(n as u8),
            n => {
                f.push(126);
                f.extend_from_slice(&(n as u16).to_be_bytes());
            }
        }
        f.extend_from_slice(payload);
        f
    }

    /// Подставной Legacy Worker без TLS. `echo`: возвращает полученные байты; иначе молчит. Сообщает путь запроса и число ping.
    async fn mock_worker(echo: bool) -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<String>, Arc<std::sync::atomic::AtomicUsize>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let pings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let pc = pings.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                let (tx, pc) = (tx.clone(), pc.clone());
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut b = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if s.read(&mut b).await.unwrap_or(0) == 0 {
                            return;
                        }
                        head.push(b[0]);
                    }
                    let head = String::from_utf8_lossy(&head).to_string();
                    let _ = tx.send(head.lines().next().unwrap_or("").to_string() + " | " + head.lines().find(|l| l.starts_with("Host:")).unwrap_or(""));
                    s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n").await.unwrap();
                    let (r, mut w) = s.into_split();
                    let mut rd = ws::Reader::new(r, vec![]);
                    while let Ok(m) = rd.next().await {
                        match m {
                            ws::Msg::Binary(b) if echo => {
                                if w.write_all(&srv_frame(2, &b)).await.is_err() {
                                    return;
                                }
                            }
                            ws::Msg::Ping(p) => {
                                pc.fetch_add(1, Ordering::Relaxed);
                                if echo {
                                    let _ = w.write_all(&srv_frame(10, &p)).await;
                                }
                            }
                            ws::Msg::Close => return,
                            _ => {}
                        }
                    }
                });
            }
        });
        (addr, rx, pings)
    }

    #[test]
    fn worker_url_parsing() {
        let w = |s: &str| WorkerCfg::parse(s);
        assert_eq!(w("https://tg.me-x.workers.dev"), Some(WorkerCfg { host: "tg.me-x.workers.dev".into(), port: 443, tls: true }));
        assert_eq!(w("tg.x.workers.dev/apiws?x=1"), Some(WorkerCfg { host: "tg.x.workers.dev".into(), port: 443, tls: true }));
        assert_eq!(w("wss://A.B:8443/"), Some(WorkerCfg { host: "a.b".into(), port: 8443, tls: true }));
        assert_eq!(w("http://h"), Some(WorkerCfg { host: "h".into(), port: 80, tls: false }));
        for bad in ["", "ftp://x", "https://", "https://a b", "https://u@h", "https://h:99999", "https://h:x"] {
            assert_eq!(w(bad), None, "{bad:?}");
        }
        assert_eq!(w("https://h").unwrap().host_header(), "h");
        assert_eq!(w("https://h:8443").unwrap().host_header(), "h:8443");
    }

    #[tokio::test]
    async fn worker_route_relays_raw_bytes() {
        let (waddr, mut reqs, _) = mock_worker(true).await;
        let mut cfg = base_cfg();
        cfg.order = vec!["worker"];
        cfg.set_workers(WorkerCfg::parse("http://my-worker.example").into_iter().collect());
        cfg.worker_override = Some(waddr);
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 167, 51]).await;
        let init = [0x5au8; 64];
        c.write_all(&init).await.unwrap();
        c.write_all(b"more bytes from client").await.unwrap();
        let mut got = vec![0u8; 64 + 22];
        tokio::time::timeout(Duration::from_secs(3), c.read_exact(&mut got)).await.unwrap().unwrap();
        assert_eq!(&got[..64], &init, "Worker получает init без изменений");
        assert_eq!(&got[64..], b"more bytes from client");
        let req = reqs.recv().await.unwrap();
        assert!(req.starts_with("GET /apiws?dst=149.154.167.51&sid="), "{req}");
        assert!(req.contains("&dc=2&media=0 HTTP/1.1") && req.ends_with("Host: my-worker.example"), "{req}");
        assert_eq!(bridge.health.get("worker").ok, Some(true));
    }

    #[tokio::test]
    async fn configured_order_decides_the_path() {
        let (waddr, _r, _) = mock_worker(true).await;
        let (warp, mut targets) = mock(0, None, false).await;
        let mut cfg = base_cfg();
        cfg.order = vec!["proxy", "worker"]; // прокси раньше Worker
        cfg.user_proxy = Some(UserProxy { addr: warp, auth: None });
        cfg.set_workers(WorkerCfg::parse("http://w.example").into_iter().collect());
        cfg.worker_override = Some(waddr);
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 167, 51]).await;
        c.write_all(&[1u8; 64]).await.unwrap();
        assert_eq!(targets.recv().await.unwrap().port(), 443, "соединение пошло через прокси");
        assert_eq!(bridge.health.get("worker").ok, None, "Worker не пробовался");
        // путь, которого нет в списке, не используется вообще
        let mut cfg2 = base_cfg();
        cfg2.order = vec!["worker"];
        cfg2.user_proxy = Some(UserProxy { addr: "127.0.0.1:1".into(), auth: None });
        let b2 = Bridge::start(cfg2, quiet()).await.unwrap();
        let res = b2.probe_all().await;
        assert!(res.is_empty() || res.iter().all(|r| r.name == "worker"));
    }

    #[tokio::test]
    async fn keepalive_pings_and_silent_server_is_dropped() {
        let (waddr, _r, pings) = mock_worker(false).await; // молчит
        let mut cfg = base_cfg();
        cfg.order = vec!["worker"];
        cfg.set_workers(WorkerCfg::parse("http://w.example").into_iter().collect());
        cfg.worker_override = Some(waddr);
        cfg.keepalive = Duration::from_millis(100);
        cfg.idle_limit = Duration::from_millis(450);
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 167, 51]).await;
        c.write_all(&[7u8; 64]).await.unwrap();
        let mut b = [0u8; 1];
        let n = tokio::time::timeout(Duration::from_secs(3), c.read(&mut b)).await.expect("сессия должна закрыться сама").unwrap_or(0);
        assert_eq!(n, 0, "молчащий сервер: клиенту закрывают соединение, он переподключится");
        assert!(pings.load(Ordering::Relaxed) >= 3, "ping уходили регулярно: {}", pings.load(Ordering::Relaxed));
    }

    #[tokio::test]
    async fn answering_server_keeps_session_alive() {
        let (waddr, _r, pings) = mock_worker(true).await; // отвечает pong
        let mut cfg = base_cfg();
        cfg.order = vec!["worker"];
        cfg.set_workers(WorkerCfg::parse("http://w.example").into_iter().collect());
        cfg.worker_override = Some(waddr);
        cfg.keepalive = Duration::from_millis(100);
        cfg.idle_limit = Duration::from_millis(450);
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 167, 51]).await;
        c.write_all(&[7u8; 64]).await.unwrap();
        let mut got = [0u8; 64];
        c.read_exact(&mut got).await.unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await; // вдвое дольше лимита простоя
        c.write_all(b"still here").await.unwrap();
        let mut more = [0u8; 10];
        tokio::time::timeout(Duration::from_secs(2), c.read_exact(&mut more)).await.expect("сессия жива").unwrap();
        assert_eq!(&more, b"still here");
        assert!(pings.load(Ordering::Relaxed) >= 5);
    }

    #[tokio::test]
    async fn recover_clears_backoff_and_drops_sessions() {
        let (warp, _t) = mock(0, None, false).await;
        let dead = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
        let mut cfg = base_cfg();
        cfg.ws_redirects = vec![(2, dead)];
        cfg.user_proxy = Some(UserProxy { addr: warp, auth: None });
        let bridge = Bridge::start(cfg, quiet()).await.unwrap();
        let mut c = socks_client(&bridge, [149, 154, 167, 51]).await;
        c.write_all(&[3u8; 64]).await.unwrap();
        let mut echo = [0u8; 64];
        c.read_exact(&mut echo).await.unwrap();
        assert!(bridge.health.skipped("ws"));
        assert!(bridge.recover("тест"), "первый вызов выполняется");
        assert!(!bridge.recover("тест"), "частые вызовы отсекаются");
        let mut b = [0u8; 1];
        let n = tokio::time::timeout(Duration::from_secs(2), c.read(&mut b)).await.expect("сессия оборвана").unwrap_or(0);
        assert_eq!(n, 0, "клиент должен переподключиться");
        tokio::time::sleep(Duration::from_millis(900)).await; // перепроверка путей после восстановления
        let c2 = socks_client(&bridge, [149, 154, 167, 51]).await; // новые соединения принимаются
        drop(c2);
    }

    #[tokio::test]
    async fn listener_restarts_on_the_same_port() {
        let bridge = Bridge::start(base_cfg(), quiet()).await.unwrap();
        assert!(bridge.selfcheck().await);
        let before = bridge.addr;
        bridge.restart_listener();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(bridge.selfcheck().await, "слушатель снова отвечает");
        assert_eq!(bridge.addr, before);
        assert!(bridge.order_label().contains("WebSocket"));
    }

    #[tokio::test]
    async fn cf_domains_in_cooldown_are_tried_last() {
        let (ws_addr, _rx) = mock_ws_telegram().await;
        let mut cfg = base_cfg();
        cfg.cf_domains = vec!["bad.co.uk".into(), "good.co.uk".into()];
        cfg.cf_override = Some(ws_addr);
        let h = Health::new();
        h.cf_domain_fail(1, "bad.co.uk");
        for _ in 0..8 {
            let up = try_cf(&cfg, &h, 1).await;
            assert!(up.is_ok());
            assert_eq!(h.cf_domain(1).as_deref(), Some("good.co.uk"), "домен без паузы выбирается первым");
        }
    }
}
