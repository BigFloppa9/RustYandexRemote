//! TLS-клиент (rustls + ring, корневые сертификаты webpki-roots) и соединения с таймаутами.
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}
pub type BoxStream = Box<dyn Stream>;

fn config() -> Arc<ClientConfig> {
    static CFG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let cfg = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("версии протокола")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

fn timeout_err(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, format!("таймаут ({what})"))
}

pub async fn tcp(addr: SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    let s = tokio::time::timeout(timeout, TcpStream::connect(addr)).await.map_err(|_| timeout_err("TCP"))??;
    let _ = s.set_nodelay(true);
    Ok(s)
}

/// Время этапов соединения, мс (для понятной диагностики: где именно теряется время).
#[derive(Debug, Clone, Copy, Default)]
pub struct Stages {
    pub dns: u64,
    pub tcp: u64,
    pub tls: u64,
    pub ws: u64,
}

impl Stages {
    pub fn text(&self, tls_on: bool) -> String {
        if tls_on {
            format!("DNS {} мс, TCP {} мс, TLS {} мс, WS {} мс", self.dns, self.tcp, self.tls, self.ws)
        } else {
            format!("DNS {} мс, TCP {} мс, WS {} мс (без TLS)", self.dns, self.tcp, self.ws)
        }
    }
}

/// TCP к имени: собственный DNS (с запасными серверами и кэшем), затем подключение к первому ответившему адресу.
/// `timeout` на всё вместе. Возвращает соединение и время DNS в мс.
pub async fn tcp_host(host: &str, port: u16, timeout: Duration) -> io::Result<(TcpStream, u64)> {
    let t0 = std::time::Instant::now();
    let work = async {
        let ips = crate::dns::resolve(host, timeout).await.map_err(|e| io::Error::new(e.kind(), format!("DNS {host}: {e}")))?;
        let dns_ms = t0.elapsed().as_millis() as u64;
        let mut last = io::Error::other("нет адресов");
        for ip in ips.into_iter().take(3) {
            match TcpStream::connect(SocketAddr::from((ip, port))).await {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    return Ok((s, dns_ms));
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    };
    tokio::time::timeout(timeout, work).await.map_err(|_| timeout_err("DNS/TCP"))?
}

/// TLS поверх готового TCP; имя в сертификате проверяется по `sni`.
/// TLS поверх TCP. `split`: первое сообщение рассекается по имени сервера (см. `crate::split`).
pub async fn wrap(s: TcpStream, sni: &str, timeout: Duration, split: bool) -> io::Result<BoxStream> {
    let name = ServerName::try_from(sni.to_string()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
    let t = TlsConnector::from(config());
    if split {
        let tls = tokio::time::timeout(timeout, t.connect(name, crate::split::SplitHello::new(s, sni))).await.map_err(|_| timeout_err("TLS"))??;
        return Ok(Box::new(tls));
    }
    let tls = tokio::time::timeout(timeout, t.connect(name, s)).await.map_err(|_| timeout_err("TLS"))??;
    Ok(Box::new(tls))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_builds_with_roots() {
        let c = config();
        assert!(Arc::strong_count(&c) >= 1);
    }

    #[tokio::test]
    async fn rejects_garbage_server_quickly() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let _ = tokio::io::AsyncWriteExt::write_all(&mut s, b"HTTP/1.1 200 OK\r\n\r\nnot tls").await;
            tokio::time::sleep(Duration::from_secs(2)).await;
        });
        let s = tcp(addr, Duration::from_secs(1)).await.unwrap();
        assert!(wrap(s, "kws2.web.telegram.org", Duration::from_secs(2), true).await.is_err());
    }
}
