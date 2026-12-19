//! Собственный DNS-клиент (A-записи по UDP) с кэшем. На колонке системный резолвер ненадёжен:
//! `/etc/resolv.conf` может отсутствовать или указывать на мёртвый сервер. Поэтому имя спрашивается параллельно
//! у системы и у нескольких публичных серверов, побеждает первый ответ; удачные ответы запоминаются на 10 минут,
//! а при полной неудаче берётся устаревший кэш.
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

/// Публичные серверы про запас: Cloudflare, Google, Яндекс.
pub const FALLBACK_SERVERS: [&str; 3] = ["1.1.1.1:53", "8.8.8.8:53", "77.88.8.8:53"];
const TTL: Duration = Duration::from_secs(600);

type Cache = Mutex<HashMap<String, (Instant, Vec<Ipv4Addr>)>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

pub fn build_query(id: u16, host: &str) -> Option<Vec<u8>> {
    let mut q = Vec::with_capacity(32 + host.len());
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in host.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&[0, 1, 0, 1]); // A, IN
    Some(q)
}

fn skip_name(p: &[u8], mut i: usize) -> Option<usize> {
    loop {
        let l = *p.get(i)? as usize;
        if l == 0 {
            return Some(i + 1);
        }
        if l & 0xC0 == 0xC0 {
            return Some(i + 2);
        }
        i += 1 + l;
    }
}

/// Разбор ответа: адреса из A-записей. `None`, если ответ не наш или ошибочный.
pub fn parse_response(id: u16, p: &[u8]) -> Option<Vec<Ipv4Addr>> {
    if p.len() < 12 || u16::from_be_bytes([p[0], p[1]]) != id || p[2] & 0x80 == 0 || p[3] & 0x0F != 0 {
        return None;
    }
    let (qd, an) = (u16::from_be_bytes([p[4], p[5]]) as usize, u16::from_be_bytes([p[6], p[7]]) as usize);
    let mut i = 12;
    for _ in 0..qd {
        i = skip_name(p, i)? + 4;
    }
    let mut out = Vec::new();
    for _ in 0..an {
        i = skip_name(p, i)?;
        let h = p.get(i..i + 10)?;
        let (ty, rdlen) = (u16::from_be_bytes([h[0], h[1]]), u16::from_be_bytes([h[8], h[9]]) as usize);
        let rd = p.get(i + 10..i + 10 + rdlen)?;
        if ty == 1 && rdlen == 4 {
            out.push(Ipv4Addr::new(rd[0], rd[1], rd[2], rd[3]));
        }
        i += 10 + rdlen;
    }
    (!out.is_empty()).then_some(out)
}

async fn ask(server: &str, host: &str) -> io::Result<Vec<Ipv4Addr>> {
    let mut idb = [0u8; 2];
    let _ = getrandom::fill(&mut idb);
    let id = u16::from_be_bytes(idb);
    let q = build_query(id, host).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "плохое имя"))?;
    let addr: SocketAddr = server.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "плохой адрес DNS"))?;
    let s = UdpSocket::bind("0.0.0.0:0").await?;
    s.connect(addr).await?;
    let mut buf = [0u8; 1500];
    // одна повторная отправка: UDP может потеряться
    for _ in 0..2 {
        s.send(&q).await?;
        if let Ok(r) = tokio::time::timeout(Duration::from_millis(1200), s.recv(&mut buf)).await {
            let n = r?;
            return parse_response(id, &buf[..n]).ok_or_else(|| io::Error::other(format!("пустой ответ {server}")));
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, format!("DNS {server} молчит")))
}

/// Серверы из /etc/resolv.conf (если файл есть).
fn system_servers() -> Vec<String> {
    let Ok(t) = std::fs::read_to_string("/etc/resolv.conf") else { return Vec::new() };
    t.lines()
        .filter_map(|l| l.trim().strip_prefix("nameserver"))
        .filter_map(|r| r.trim().parse::<Ipv4Addr>().ok())
        .map(|ip| format!("{ip}:53"))
        .collect()
}

/// Параллельный опрос: первый удачный ответ побеждает. `sys`: ещё и системный резолвер (getaddrinfo).
pub async fn lookup(host: &str, servers: &[String], sys: bool, timeout: Duration) -> io::Result<Vec<Ipv4Addr>> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<io::Result<Vec<Ipv4Addr>>>();
    let mut n = 0;
    for s in servers {
        let (s, h, tx) = (s.clone(), host.to_string(), tx.clone());
        n += 1;
        tokio::spawn(async move {
            let _ = tx.send(ask(&s, &h).await);
        });
    }
    if sys {
        let (h, tx) = (host.to_string(), tx.clone());
        n += 1;
        tokio::spawn(async move {
            let r = tokio::net::lookup_host((h.as_str(), 0)).await.map(|it| it.filter_map(|a| if let IpAddr::V4(v) = a.ip() { Some(v) } else { None }).collect::<Vec<_>>());
            let _ = tx.send(r.and_then(|v| if v.is_empty() { Err(io::Error::other("система не вернула IPv4")) } else { Ok(v) }));
        });
    }
    drop(tx);
    let mut last = io::Error::other("нет DNS-серверов");
    let work = async {
        for _ in 0..n {
            match rx.recv().await {
                Some(Ok(v)) => return Ok(v),
                Some(Err(e)) => last = e,
                None => break,
            }
        }
        Err(last)
    };
    tokio::time::timeout(timeout, work).await.unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, "таймаут DNS")))
}

/// Имя в адреса: литерал IP возвращается как есть, затем кэш, затем параллельный опрос.
pub async fn resolve(host: &str, timeout: Duration) -> io::Result<Vec<Ipv4Addr>> {
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Ok(vec![ip]);
    }
    let key = host.to_lowercase();
    if let Some((t, v)) = cache().lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        if t.elapsed() < TTL {
            return Ok(v.clone());
        }
    }
    let mut servers = system_servers();
    for f in FALLBACK_SERVERS {
        if !servers.iter().any(|s| s == f) {
            servers.push(f.to_string());
        }
    }
    match lookup(&key, &servers, true, timeout).await {
        Ok(v) => {
            cache().lock().unwrap_or_else(|e| e.into_inner()).insert(key, (Instant::now(), v.clone()));
            Ok(v)
        }
        Err(e) => match cache().lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            Some((_, v)) => Ok(v.clone()), // устаревшее лучше, чем ничего
            None => Err(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ DNS: один A-запись с указателем на имя из вопроса.
    fn reply(q: &[u8], ip: [u8; 4]) -> Vec<u8> {
        let mut r = q.to_vec();
        r[2] = 0x81;
        r[3] = 0x80;
        r[7] = 1;
        r.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 1, 0x2C, 0, 4]);
        r.extend_from_slice(&ip);
        r
    }

    #[test]
    fn query_and_response_roundtrip() {
        let q = build_query(0x1234, "kws2.example.co.uk").unwrap();
        assert_eq!(&q[..2], &[0x12, 0x34]);
        assert_eq!(parse_response(0x1234, &reply(&q, [1, 2, 3, 4])), Some(vec![Ipv4Addr::new(1, 2, 3, 4)]));
        assert_eq!(parse_response(0x9999, &reply(&q, [1, 2, 3, 4])), None, "чужой id");
        let mut bad = reply(&q, [1, 2, 3, 4]);
        bad[3] = 0x83; // NXDOMAIN
        assert_eq!(parse_response(0x1234, &bad), None);
        assert!(build_query(1, "a..b").is_none());
    }

    async fn mock_dns(ip: [u8; 4], answer: bool) -> String {
        let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = s.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let mut b = [0u8; 512];
            while let Ok((n, from)) = s.recv_from(&mut b).await {
                if answer {
                    let _ = s.send_to(&reply(&b[..n], ip), from).await;
                }
            }
        });
        addr
    }

    #[tokio::test]
    async fn first_live_server_wins_and_dead_ones_do_not_block() {
        let dead = mock_dns([0; 4], false).await;
        let live = mock_dns([9, 8, 7, 6], true).await;
        let v = lookup("x.example.co.uk", &[dead, live], false, Duration::from_secs(4)).await.unwrap();
        assert_eq!(v, vec![Ipv4Addr::new(9, 8, 7, 6)]);
    }

    #[tokio::test]
    async fn all_dead_gives_error_within_timeout() {
        let dead = mock_dns([0; 4], false).await;
        let t0 = Instant::now();
        assert!(lookup("x.example.co.uk", &[dead], false, Duration::from_millis(500)).await.is_err());
        assert!(t0.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn ip_literal_needs_no_dns() {
        assert_eq!(resolve("149.154.167.220", Duration::from_millis(10)).await.unwrap(), vec![Ipv4Addr::new(149, 154, 167, 220)]);
    }
}
