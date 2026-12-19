//! SOCKS5: клиент (для прокси из config.ini) и серверная часть для локального моста.
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocksErr {
    /// Порт прокси не отвечает.
    Closed(String),
    /// Прокси требует логин и пароль.
    Auth,
    BadAuth,
    /// Прокси жив, но наружу соединение не открывается (например, завис туннель прокси).
    Tunnel(String),
    Proto(String),
}

impl std::fmt::Display for SocksErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SocksErr::Closed(e) => write!(f, "порт не отвечает ({e})"),
            SocksErr::Auth => write!(f, "нужен логин и пароль"),
            SocksErr::BadAuth => write!(f, "логин или пароль не приняты"),
            SocksErr::Tunnel(e) => write!(f, "туннель не открывает соединение ({e})"),
            SocksErr::Proto(e) => write!(f, "{e}"),
        }
    }
}

fn io_kind(e: &io::Error) -> String {
    format!("{}", e.kind())
}

/// CONNECT через SOCKS5-прокси. Возвращает готовое соединение с целью.
pub async fn connect(proxy: &str, auth: Option<(&str, &str)>, target: SocketAddrV4, timeout: Duration) -> Result<TcpStream, SocksErr> {
    let mut s = tokio::time::timeout(timeout, TcpStream::connect(proxy))
        .await
        .map_err(|_| SocksErr::Closed("таймаут".into()))?
        .map_err(|e| SocksErr::Closed(io_kind(&e)))?;
    let _ = s.set_nodelay(true);
    let work = async {
        let methods: &[u8] = if auth.is_some() { &[0, 2] } else { &[0] };
        let mut hello = vec![5, methods.len() as u8];
        hello.extend_from_slice(methods);
        s.write_all(&hello).await.map_err(|e| SocksErr::Proto(io_kind(&e)))?;
        let mut rep = [0u8; 2];
        s.read_exact(&mut rep).await.map_err(|e| SocksErr::Proto(io_kind(&e)))?;
        if rep[0] != 5 {
            return Err(SocksErr::Proto("это не SOCKS5".into()));
        }
        match rep[1] {
            0xff => return Err(SocksErr::Auth),
            2 => {
                let Some((u, p)) = auth else { return Err(SocksErr::Auth) };
                if u.len() > 255 || p.len() > 255 {
                    return Err(SocksErr::BadAuth);
                }
                let mut req = vec![1, u.len() as u8];
                req.extend_from_slice(u.as_bytes());
                req.push(p.len() as u8);
                req.extend_from_slice(p.as_bytes());
                s.write_all(&req).await.map_err(|e| SocksErr::Proto(io_kind(&e)))?;
                s.read_exact(&mut rep).await.map_err(|e| SocksErr::Proto(io_kind(&e)))?;
                if rep[1] != 0 {
                    return Err(SocksErr::BadAuth);
                }
            }
            0 => {}
            m => return Err(SocksErr::Proto(format!("метод {m} не поддерживается"))),
        }
        let mut req = vec![5, 1, 0, 1];
        req.extend_from_slice(&target.ip().octets());
        req.extend_from_slice(&target.port().to_be_bytes());
        s.write_all(&req).await.map_err(|e| SocksErr::Proto(io_kind(&e)))?;
        let mut head = [0u8; 4];
        s.read_exact(&mut head).await.map_err(|e| SocksErr::Tunnel(io_kind(&e)))?;
        if head[1] != 0 {
            return Err(SocksErr::Tunnel(format!("код ответа {}", head[1])));
        }
        let rest = match head[3] {
            1 => 6,
            4 => 18,
            3 => {
                let mut l = [0u8; 1];
                s.read_exact(&mut l).await.map_err(|e| SocksErr::Proto(io_kind(&e)))?;
                l[0] as usize + 2
            }
            _ => return Err(SocksErr::Proto("странный адрес в ответе".into())),
        };
        let mut skip = vec![0u8; rest];
        s.read_exact(&mut skip).await.map_err(|e| SocksErr::Proto(io_kind(&e)))?;
        Ok(())
    };
    match tokio::time::timeout(timeout, work).await {
        Ok(Ok(())) => Ok(s),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(SocksErr::Tunnel("таймаут".into())),
    }
}

/// Серверная часть: принимает приветствие и CONNECT к IPv4, отвечает успехом. Имена хостов не поддерживаются.
pub async fn accept_request(s: &mut TcpStream) -> io::Result<SocketAddrV4> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let mut h = [0u8; 2];
    s.read_exact(&mut h).await?;
    if h[0] != 5 {
        return Err(bad("не SOCKS5"));
    }
    let mut methods = vec![0u8; h[1] as usize];
    s.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        s.write_all(&[5, 0xff]).await?;
        return Err(bad("нужна анонимная авторизация"));
    }
    s.write_all(&[5, 0]).await?;
    let mut r = [0u8; 4];
    s.read_exact(&mut r).await?;
    if r[0] != 5 || r[1] != 1 {
        s.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(bad("только CONNECT"));
    }
    if r[3] != 1 {
        s.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(bad("только IPv4"));
    }
    let mut a = [0u8; 6];
    s.read_exact(&mut a).await?;
    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    Ok(SocketAddrV4::new(Ipv4Addr::new(a[0], a[1], a[2], a[3]), u16::from_be_bytes([a[4], a[5]])))
}

pub async fn bind_local() -> io::Result<(TcpListener, SocketAddr)> {
    let l = TcpListener::bind("127.0.0.1:0").await?;
    let a = l.local_addr()?;
    Ok((l, a))
}

#[cfg(test)]
pub mod testutil {
    use super::*;

    /// Подставной SOCKS5-сервер: `reply` = код ответа на CONNECT; `auth` = ожидаемые логин и пароль; `hang` = молчать после приветствия.
    /// Полученные цели складываются в канал.
    pub async fn mock(reply: u8, auth: Option<(&'static str, &'static str)>, hang: bool) -> (String, tokio::sync::mpsc::UnboundedReceiver<SocketAddrV4>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut h = [0u8; 2];
                    if s.read_exact(&mut h).await.is_err() {
                        return;
                    }
                    let mut m = vec![0u8; h[1] as usize];
                    let _ = s.read_exact(&mut m).await;
                    if let Some((u, p)) = auth {
                        let _ = s.write_all(&[5, 2]).await;
                        let mut b = [0u8; 2];
                        let _ = s.read_exact(&mut b).await;
                        let mut ub = vec![0u8; b[1] as usize];
                        let _ = s.read_exact(&mut ub).await;
                        let mut pl = [0u8; 1];
                        let _ = s.read_exact(&mut pl).await;
                        let mut pb = vec![0u8; pl[0] as usize];
                        let _ = s.read_exact(&mut pb).await;
                        let ok = ub == u.as_bytes() && pb == p.as_bytes();
                        let _ = s.write_all(&[1, if ok { 0 } else { 1 }]).await;
                        if !ok {
                            return;
                        }
                    } else {
                        let _ = s.write_all(&[5, 0]).await;
                    }
                    let mut req = [0u8; 10];
                    if s.read_exact(&mut req).await.is_err() {
                        return;
                    }
                    let _ = tx.send(SocketAddrV4::new(Ipv4Addr::new(req[4], req[5], req[6], req[7]), u16::from_be_bytes([req[8], req[9]])));
                    if hang {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        return;
                    }
                    let _ = s.write_all(&[5, reply, 0, 1, 0, 0, 0, 0, 0, 0]).await;
                    if reply == 0 {
                        // эхо-сервер за прокси
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = s.read(&mut buf).await {
                            if n == 0 || s.write_all(&buf[..n]).await.is_err() {
                                break;
                            }
                        }
                    }
                });
            }
        });
        (addr, rx)
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::mock;
    use super::*;

    const DC2: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(149, 154, 167, 51), 443);
    const T: Duration = Duration::from_millis(800);

    #[tokio::test]
    async fn client_classifies_like_python() {
        assert!(connect(&mock(0, None, false).await.0, None, DC2, T).await.is_ok());
        assert!(matches!(connect(&mock(5, None, false).await.0, None, DC2, T).await, Err(SocksErr::Tunnel(_))));
        assert!(matches!(connect(&mock(0, None, true).await.0, None, DC2, T).await, Err(SocksErr::Tunnel(_))));
        let dead = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string();
        assert!(matches!(connect(&dead, None, DC2, T).await, Err(SocksErr::Closed(_))));
        assert_eq!(connect(&mock(0, Some(("u", "p")), false).await.0, None, DC2, T).await.err(), Some(SocksErr::Auth));
        assert!(connect(&mock(0, Some(("u", "p")), false).await.0, Some(("u", "p")), DC2, T).await.is_ok());
        assert_eq!(connect(&mock(0, Some(("u", "p")), false).await.0, Some(("u", "bad")), DC2, T).await.err(), Some(SocksErr::BadAuth));
    }

    #[tokio::test]
    async fn client_sends_target_and_data_flows() {
        let (addr, mut rx) = mock(0, None, false).await;
        let mut s = connect(&addr, None, DC2, T).await.unwrap();
        assert_eq!(rx.recv().await.unwrap(), DC2);
        s.write_all(b"ping").await.unwrap();
        let mut b = [0u8; 4];
        s.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"ping");
    }

    #[tokio::test]
    async fn server_accepts_connect_ipv4_only() {
        let (l, addr) = bind_local().await.unwrap();
        let srv = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            accept_request(&mut s).await
        });
        let mut c = TcpStream::connect(addr).await.unwrap();
        c.write_all(&[5, 1, 0, 5, 1, 0, 1, 149, 154, 167, 51, 1, 187]).await.unwrap();
        let mut r = [0u8; 12];
        c.read_exact(&mut r).await.unwrap();
        assert_eq!(&r[..2], &[5, 0]);
        assert_eq!(srv.await.unwrap().unwrap(), DC2);
        // домен вместо IP: отказ
        let (l, addr) = bind_local().await.unwrap();
        let srv = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            accept_request(&mut s).await
        });
        let mut c = TcpStream::connect(addr).await.unwrap();
        c.write_all(&[5, 1, 0, 5, 1, 0, 3, 1, b'x', 0, 80]).await.unwrap();
        assert!(srv.await.unwrap().is_err());
    }
}
