//! Минимальный WebSocket-клиент (RFC 6455) под Telegram: бинарные сообщения, маскирование, ping/pong, фрагменты.
use std::io;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_MESSAGE: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum WsErr {
    Io(io::Error),
    Timeout,
    /// Сервер ответил не 101 (например, 302 с редиректом).
    Status(u16, String),
    Proto(&'static str),
}

impl std::fmt::Display for WsErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WsErr::Io(e) => write!(f, "{e}"),
            WsErr::Timeout => write!(f, "таймаут"),
            WsErr::Status(c, l) => write!(f, "HTTP {c} ({l})"),
            WsErr::Proto(s) => write!(f, "{s}"),
        }
    }
}

impl From<io::Error> for WsErr {
    fn from(e: io::Error) -> Self {
        WsErr::Io(e)
    }
}

/// Рукопожатие. Возвращает байты, которые сервер успел прислать сразу после заголовков.
pub async fn handshake<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S, host: &str, path: &str, timeout: Duration) -> Result<Vec<u8>, WsErr> {
    let mut key_raw = [0u8; 16];
    getrandom::fill(&mut key_raw).map_err(|_| WsErr::Proto("нет случайных байт"))?;
    let key = b64(&key_raw);
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: binary\r\n\r\n"
    );
    let work = async {
        s.write_all(req.as_bytes()).await?;
        s.flush().await?;
        let mut buf = Vec::with_capacity(512);
        let mut tmp = [0u8; 512];
        loop {
            if let Some(pos) = find_end(&buf) {
                let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                let first = head.lines().next().unwrap_or("").to_string();
                let code: u16 = first.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
                if code != 101 {
                    return Err(WsErr::Status(code, first));
                }
                return Ok(buf[pos + 4..].to_vec());
            }
            if buf.len() > 16 * 1024 {
                return Err(WsErr::Proto("слишком длинный ответ рукопожатия"));
            }
            let n = s.read(&mut tmp).await?;
            if n == 0 {
                return Err(WsErr::Proto("соединение закрыто при рукопожатии"));
            }
            buf.extend_from_slice(&tmp[..n]);
        }
    };
    tokio::time::timeout(timeout, work).await.map_err(|_| WsErr::Timeout)?
}

fn find_end(b: &[u8]) -> Option<usize> {
    b.windows(4).position(|w| w == b"\r\n\r\n")
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for ch in data.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

pub const OP_CONT: u8 = 0;
pub const OP_BIN: u8 = 2;
pub const OP_CLOSE: u8 = 8;
pub const OP_PING: u8 = 9;
pub const OP_PONG: u8 = 10;

/// Кадр клиента (всегда с маской, как требует RFC).
pub fn encode_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut f = Vec::with_capacity(payload.len() + 14);
    f.push(0x80 | opcode);
    match payload.len() {
        n if n < 126 => f.push(0x80 | n as u8),
        n if n < 65536 => {
            f.push(0x80 | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(0x80 | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i & 3]));
    f
}

pub async fn send<W: AsyncWrite + Unpin>(w: &mut W, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut mask = [0u8; 4];
    let _ = getrandom::fill(&mut mask);
    w.write_all(&encode_frame(opcode, payload, mask)).await?;
    w.flush().await
}

#[derive(Debug, PartialEq, Eq)]
pub enum Msg {
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close,
}

/// Читатель кадров. Не отменяемо по select: вызывать из отдельной задачи.
pub struct Reader<R> {
    r: R,
    buf: Vec<u8>,
    frag: Vec<u8>,
}

impl<R: AsyncRead + Unpin> Reader<R> {
    pub fn new(r: R, leftover: Vec<u8>) -> Self {
        Reader { r, buf: leftover, frag: Vec::new() }
    }

    async fn need(&mut self, n: usize) -> io::Result<()> {
        while self.buf.len() < n {
            let mut tmp = [0u8; 16384];
            let k = self.r.read(&mut tmp).await?;
            if k == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "соединение закрыто"));
            }
            self.buf.extend_from_slice(&tmp[..k]);
        }
        Ok(())
    }

    pub async fn next(&mut self) -> io::Result<Msg> {
        loop {
            self.need(2).await?;
            let (b0, b1) = (self.buf[0], self.buf[1]);
            let fin = b0 & 0x80 != 0;
            let op = b0 & 0x0f;
            let masked = b1 & 0x80 != 0;
            let (mut len, mut off) = ((b1 & 0x7f) as usize, 2usize);
            if len == 126 {
                self.need(4).await?;
                len = u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize;
                off = 4;
            } else if len == 127 {
                self.need(10).await?;
                let mut b = [0u8; 8];
                b.copy_from_slice(&self.buf[2..10]);
                len = u64::from_be_bytes(b) as usize;
                off = 10;
            }
            if len > MAX_MESSAGE {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "слишком большое сообщение"));
            }
            let mask_len = if masked { 4 } else { 0 };
            self.need(off + mask_len + len).await?;
            let mut payload = self.buf[off + mask_len..off + mask_len + len].to_vec();
            if masked {
                let m = [self.buf[off], self.buf[off + 1], self.buf[off + 2], self.buf[off + 3]];
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= m[i & 3];
                }
            }
            self.buf.drain(..off + mask_len + len);
            match op {
                OP_BIN | 1 | OP_CONT => {
                    self.frag.extend_from_slice(&payload);
                    if self.frag.len() > MAX_MESSAGE {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "слишком большое сообщение"));
                    }
                    if fin {
                        return Ok(Msg::Binary(std::mem::take(&mut self.frag)));
                    }
                }
                OP_PING => return Ok(Msg::Ping(payload)),
                OP_PONG => return Ok(Msg::Pong),
                OP_CLOSE => return Ok(Msg::Close),
                _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "неизвестный код кадра")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc_examples() {
        assert_eq!(b64(b"Man"), "TWFu");
        assert_eq!(b64(b"Ma"), "TWE=");
        assert_eq!(b64(b"M"), "TQ==");
        assert_eq!(b64(&[0u8; 16]), "AAAAAAAAAAAAAAAAAAAAAA==");
    }

    #[test]
    fn frame_has_mask_and_roundtrips() {
        let f = encode_frame(OP_BIN, b"hello", [1, 2, 3, 4]);
        assert_eq!(&f[..2], &[0x82, 0x85]);
        assert_eq!(&f[2..6], &[1, 2, 3, 4]);
        let plain: Vec<u8> = f[6..].iter().enumerate().map(|(i, b)| b ^ [1, 2, 3, 4][i & 3]).collect();
        assert_eq!(plain, b"hello");
        // длинные длины
        assert_eq!(encode_frame(OP_BIN, &[0u8; 300], [0; 4])[1], 0x80 | 126);
        assert_eq!(encode_frame(OP_BIN, &vec![0u8; 70000], [0; 4])[1], 0x80 | 127);
    }

    #[tokio::test]
    async fn reader_handles_fragments_ping_and_partial_reads() {
        // сервер шлёт без маски: ping, затем сообщение из двух фрагментов, затем close
        let mut wire = vec![0x89, 2, 9, 9];
        wire.extend_from_slice(&[0x02, 3, b'a', b'b', b'c']); // не fin, бинарный
        wire.extend_from_slice(&[0x80, 2, b'd', b'e']); // продолжение, fin
        wire.extend_from_slice(&[0x88, 0]);
        let (mut a, b) = tokio::io::duplex(64);
        tokio::spawn(async move {
            for ch in wire.chunks(3) {
                a.write_all(ch).await.unwrap();
                tokio::task::yield_now().await;
            }
        });
        let mut r = Reader::new(b, vec![]);
        assert_eq!(r.next().await.unwrap(), Msg::Ping(vec![9, 9]));
        assert_eq!(r.next().await.unwrap(), Msg::Binary(b"abcde".to_vec()));
        assert_eq!(r.next().await.unwrap(), Msg::Close);
    }

    #[tokio::test]
    async fn handshake_ok_returns_leftover_and_rejects_redirect() {
        let (mut c, mut s) = tokio::io::duplex(4096);
        tokio::spawn(async move {
            let mut b = [0u8; 1024];
            let n = s.read(&mut b).await.unwrap();
            let req = String::from_utf8_lossy(&b[..n]).to_string();
            assert!(req.starts_with("GET /apiws HTTP/1.1\r\nHost: kws2.web.telegram.org\r\n"));
            assert!(req.contains("Sec-WebSocket-Protocol: binary"));
            s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n\x82\x01x").await.unwrap();
        });
        let left = handshake(&mut c, "kws2.web.telegram.org", "/apiws", Duration::from_secs(2)).await.unwrap();
        assert_eq!(left, vec![0x82, 1, b'x']);
        let (mut c, mut s) = tokio::io::duplex(4096);
        tokio::spawn(async move {
            let mut b = [0u8; 1024];
            let _ = s.read(&mut b).await;
            s.write_all(b"HTTP/1.1 302 Found\r\nLocation: x\r\n\r\n").await.unwrap();
        });
        match handshake(&mut c, "h", "/apiws", Duration::from_secs(2)).await {
            Err(WsErr::Status(302, _)) => {}
            other => panic!("{other:?}"),
        }
    }
}
