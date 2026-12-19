//! Адреса дата-центров Telegram: какой DC за IP, куда идти по WebSocket и по TCP.
use std::net::Ipv4Addr;

/// DC и признак «медиа» по IP, к которому подключается клиент. Только уверенные диапазоны; неизвестное = None.
pub fn dc_for_ip(ip: Ipv4Addr) -> Option<(i16, bool)> {
    let [a, b, c, d] = ip.octets();
    match (a, b, c) {
        (149, 154, 175) => match d {
            40..=69 => Some((1, false)),
            100..=129 => Some((3, false)),
            _ => None,
        },
        (149, 154, 167) => match d {
            35..=59 => Some((2, false)),
            85..=99 => Some((4, false)),
            151..=152 => Some((2, true)),
            220 => Some((2, false)),
            _ => None,
        },
        (149, 154, 171) => Some((5, false)),
        (91, 108, 56) => Some((5, false)),
        _ => None,
    }
}

/// Куда подключаться по WebSocket (как dc_redirects у tg-ws-proxy). Остальные DC идут через Cloudflare-домены.
pub fn ws_redirect(dc: i16) -> Option<Ipv4Addr> {
    match dc {
        2 | 4 => Some(Ipv4Addr::new(149, 154, 167, 220)),
        _ => None,
    }
}

/// Имена хостов WebSocket для DC (для медиа сначала `kwsN-1`).
pub fn ws_domains(dc: i16, media: bool) -> Vec<String> {
    if media {
        vec![format!("kws{dc}-1.web.telegram.org"), format!("kws{dc}.web.telegram.org")]
    } else {
        vec![format!("kws{dc}.web.telegram.org")]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammers_default_dcs_are_recognised() {
        for (ip, dc) in [([149, 154, 175, 53], 1), ([149, 154, 167, 41], 2), ([149, 154, 175, 100], 3), ([149, 154, 167, 92], 4), ([91, 108, 56, 104], 5), ([149, 154, 167, 51], 2)] {
            assert_eq!(dc_for_ip(Ipv4Addr::from(ip)), Some((dc, false)), "{ip:?}");
        }
        assert_eq!(dc_for_ip(Ipv4Addr::new(149, 154, 167, 151)), Some((2, true)));
        assert_eq!(dc_for_ip(Ipv4Addr::new(8, 8, 8, 8)), None);
        assert_eq!(dc_for_ip(Ipv4Addr::new(149, 154, 167, 200)), None);
    }

    #[test]
    fn ws_targets() {
        assert_eq!(ws_redirect(2), Some(Ipv4Addr::new(149, 154, 167, 220)));
        assert_eq!(ws_redirect(1), None);
        assert_eq!(ws_domains(2, false), vec!["kws2.web.telegram.org"]);
        assert_eq!(ws_domains(4, true), vec!["kws4-1.web.telegram.org", "kws4.web.telegram.org"]);
    }
}
