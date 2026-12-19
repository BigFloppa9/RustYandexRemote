//! Обфускация MTProto (obfuscated2): перешифровка потока клиента для сервера Telegram и разбор на пакеты.
//! Шифр берётся из grammers (`ObfuscatedCipher`), поэтому ключи заведомо совпадают с клиентом и сервером.
use grammers_crypto::ObfuscatedCipher;

pub const PROTO_ABRIDGED: u32 = 0xEFEF_EFEF;
pub const PROTO_INTERMEDIATE: u32 = 0xEEEE_EEEE;
pub const PROTO_PADDED: u32 = 0xDDDD_DDDD;

const FORBIDDEN: [[u8; 4]; 7] = [*b"HEAD", *b"POST", *b"GET ", *b"OPTI", [0x16, 0x03, 0x01, 0x02], [0xdd; 4], [0xee; 4]];

#[derive(Debug, PartialEq, Eq)]
pub enum ObfErr {
    BadTag,
    NoRandom,
}

pub struct Link {
    /// Шифр стороны клиента (grammers).
    pub cc: ObfuscatedCipher,
    /// Шифр стороны Telegram.
    pub rc: ObfuscatedCipher,
    /// Первое сообщение для Telegram.
    pub relay_init: [u8; 64],
    pub proto: u32,
}

fn proto_of(tag: [u8; 4]) -> Result<u32, ObfErr> {
    match u32::from_be_bytes(tag) {
        PROTO_ABRIDGED => Ok(PROTO_ABRIDGED),
        PROTO_INTERMEDIATE => Ok(PROTO_INTERMEDIATE),
        PROTO_PADDED => Ok(PROTO_PADDED),
        _ => Err(ObfErr::BadTag),
    }
}

/// `client_init`: 64 байта, которые прислал клиент. `dc_idx`: номер DC (для медиа отрицательный).
pub fn link(client_init: &[u8; 64], dc_idx: i16) -> Result<Link, ObfErr> {
    let mut cc = ObfuscatedCipher::new(client_init);
    let mut plain = *client_init;
    cc.encrypt(&mut plain); // расшифровка начала и сдвиг потока клиента на 64 байта
    let tag = [plain[56], plain[57], plain[58], plain[59]];
    let proto = proto_of(tag)?;
    let mut init = [0u8; 64];
    loop {
        getrandom::fill(&mut init).map_err(|_| ObfErr::NoRandom)?;
        if init[0] != 0xef && init[4..8] != [0; 4] && !FORBIDDEN.iter().any(|f| f == &init[..4]) {
            break;
        }
    }
    init[56..60].copy_from_slice(&tag);
    init[60..62].copy_from_slice(&dc_idx.to_le_bytes());
    let mut rc = ObfuscatedCipher::new(&init);
    let mut enc = init;
    rc.encrypt(&mut enc);
    init[56..64].copy_from_slice(&enc[56..64]);
    Ok(Link { cc, rc, relay_init: init, proto })
}

impl Link {
    /// Данные клиента -> Telegram. Возвращает открытый текст и зашифрованные части по границам пакетов MTProto.
    pub fn up(&mut self, chunk: &mut [u8], splitter: &mut Splitter) -> Vec<Vec<u8>> {
        self.cc.encrypt(chunk);
        let plain = chunk.to_vec();
        self.rc.encrypt(chunk);
        splitter.split(chunk, &plain)
    }

    /// Данные Telegram -> клиент.
    pub fn down(&mut self, chunk: &mut [u8]) {
        self.rc.decrypt(chunk);
        self.cc.decrypt(chunk);
    }
}

/// Делит поток на пакеты MTProto: каждый уходит отдельным WS-сообщением (как MsgSplitter в tg-ws-proxy).
pub struct Splitter {
    proto: u32,
    cipher: Vec<u8>,
    plain: Vec<u8>,
    disabled: bool,
}

impl Splitter {
    pub fn new(proto: u32) -> Self {
        Splitter { proto, cipher: Vec::new(), plain: Vec::new(), disabled: false }
    }

    pub fn split(&mut self, chunk: &[u8], plain: &[u8]) -> Vec<Vec<u8>> {
        if chunk.is_empty() {
            return vec![];
        }
        if self.disabled {
            return vec![chunk.to_vec()];
        }
        self.cipher.extend_from_slice(chunk);
        self.plain.extend_from_slice(plain);
        let mut parts = Vec::new();
        let mut off = 0;
        let total = self.cipher.len();
        while off < total {
            match self.next_len(off, total - off) {
                None => break,
                Some(0) => {
                    parts.push(self.cipher[off..].to_vec());
                    off = total;
                    self.disabled = true;
                    break;
                }
                Some(n) => {
                    parts.push(self.cipher[off..off + n].to_vec());
                    off += n;
                }
            }
        }
        if off > 0 {
            self.cipher.drain(..off);
            self.plain.drain(..off);
        }
        parts
    }

    pub fn flush(&mut self) -> Vec<u8> {
        self.plain.clear();
        std::mem::take(&mut self.cipher)
    }

    fn next_len(&self, off: usize, avail: usize) -> Option<usize> {
        match self.proto {
            PROTO_ABRIDGED => {
                let first = self.plain[off];
                let (header, payload) = if first == 0x7f || first == 0xff {
                    if avail < 4 {
                        return None;
                    }
                    (4, u32::from_le_bytes([self.plain[off + 1], self.plain[off + 2], self.plain[off + 3], 0]) as usize * 4)
                } else {
                    (1, (first & 0x7f) as usize * 4)
                };
                if payload == 0 {
                    return Some(0);
                }
                (avail >= header + payload).then_some(header + payload)
            }
            PROTO_INTERMEDIATE | PROTO_PADDED => {
                if avail < 4 {
                    return None;
                }
                let payload = (u32::from_le_bytes([self.plain[off], self.plain[off + 1], self.plain[off + 2], self.plain[off + 3]]) & 0x7fff_ffff) as usize;
                if payload == 0 {
                    return Some(0);
                }
                (avail >= 4 + payload).then_some(4 + payload)
            }
            _ => Some(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Клиент как в grammers: init + шифр.
    fn client(tag: [u8; 4]) -> ([u8; 64], ObfuscatedCipher) {
        let mut init = [0u8; 64];
        loop {
            getrandom::fill(&mut init).unwrap();
            if init[0] != 0xef && init[4..8] != [0; 4] && !FORBIDDEN.iter().any(|f| f == &init[..4]) {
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

    /// Сервер Telegram: разбирает relay_init так же, как настоящий.
    fn server(relay_init: &[u8; 64]) -> (ObfuscatedCipher, [u8; 4], i16) {
        let mut c = ObfuscatedCipher::new(relay_init);
        let mut p = *relay_init;
        c.encrypt(&mut p);
        (c, [p[56], p[57], p[58], p[59]], i16::from_le_bytes([p[60], p[61]]))
    }

    fn pkt(payload: &[u8]) -> Vec<u8> {
        let mut v = (payload.len() as u32).to_le_bytes().to_vec();
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn client_to_server_plaintext_matches() {
        let (cinit, mut cc) = client([0xee; 4]);
        let mut lk = link(&cinit, 2).unwrap();
        let (mut srv, _, _) = server(&lk.relay_init);
        let mut sp = Splitter::new(lk.proto);
        let mut wire = pkt(b"hello telegram");
        wire.extend(pkt(&[7u8; 100]));
        let expect = wire.clone();
        cc.encrypt(&mut wire);
        let parts = lk.up(&mut wire, &mut sp);
        let mut all = Vec::new();
        for mut p in parts {
            srv.encrypt(&mut p); // поток клиент->сервер шифруется tx-шифром, расшифровывается им же
            all.extend(p);
        }
        assert_eq!(all, expect);
    }

    #[test]
    fn server_to_client_plaintext_matches() {
        let (cinit, mut cc) = client([0xee; 4]);
        let mut lk = link(&cinit, 2).unwrap();
        let (mut srv, _, _) = server(&lk.relay_init);
        let msg = pkt(b"answer from telegram");
        let mut wire = msg.clone();
        srv.decrypt(&mut wire); // сервер шифрует ответ rx-потоком
        lk.down(&mut wire);
        cc.decrypt(&mut wire); // клиент расшифровывает своим rx
        assert_eq!(wire, msg);
    }

    #[test]
    fn rejects_unknown_tag_and_accepts_all_known() {
        let (cinit, _) = client([1, 2, 3, 4]);
        assert!(matches!(link(&cinit, 2), Err(ObfErr::BadTag)));
        for tag in [[0xef; 4], [0xee; 4], [0xdd; 4]] {
            let (cinit, _) = client(tag);
            assert!(link(&cinit, 2).is_ok());
        }
    }

    #[test]
    fn relay_init_obeys_forbidden_prefixes() {
        for _ in 0..200 {
            let (cinit, _) = client([0xee; 4]);
            let lk = link(&cinit, 2).unwrap();
            assert_ne!(lk.relay_init[0], 0xef);
            assert_ne!(&lk.relay_init[4..8], &[0u8; 4]);
            assert!(!FORBIDDEN.iter().any(|f| f == &lk.relay_init[..4]));
        }
    }

    #[test]
    fn splitter_intermediate_handles_partial_and_multiple() {
        let mut sp = Splitter::new(PROTO_INTERMEDIATE);
        let a = pkt(&[1u8; 20]);
        let b = pkt(&[2u8; 30]);
        let mut all = a.clone();
        all.extend(&b);
        // кусками по 7 байт: пакеты выходят только целыми
        let mut out = Vec::new();
        for ch in all.chunks(7) {
            out.extend(sp.split(ch, ch));
        }
        assert_eq!(out, vec![a, b]);
        assert!(sp.flush().is_empty());
    }

    #[test]
    fn splitter_abridged_and_garbage() {
        let mut sp = Splitter::new(PROTO_ABRIDGED);
        let mut p = vec![3u8]; // 3 слова = 12 байт
        p.extend([9u8; 12]);
        assert_eq!(sp.split(&p, &p), vec![p.clone()]);
        // нулевая длина: дальше не делим
        let mut sp = Splitter::new(PROTO_INTERMEDIATE);
        let zero = vec![0u8; 8];
        assert_eq!(sp.split(&zero, &zero).len(), 1);
        assert_eq!(sp.split(&[5, 5, 5], &[5, 5, 5]), vec![vec![5, 5, 5]]);
    }
}
