//! Bounded home-network port discovery. A candidate is never treated as a qualified model.
use crate::errors::{BotError, BotResult};
use std::{net::Ipv4Addr, sync::Arc, time::Duration};
use tokio::{net::TcpStream, sync::Semaphore, task::JoinSet};

/// Explicit RFC1918 ranges; excludes VPN fake-IP space such as 198.18.0.0/15.
pub fn is_lan(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168)
}

pub fn parse_network(cidr: &str) -> BotResult<(Ipv4Addr, u8)> {
    let invalid = || {
        BotError::invalid("Укажите LAN IPv4-подсеть /24 или меньше из 10.x, 172.16–31.x или 192.168.x; VPN fake-IP 198.18.x не подходит. Например /discover 192.168.1.0/24")
    };
    let (address, prefix) = cidr.split_once('/').ok_or_else(invalid)?;
    let address: Ipv4Addr = address.parse().map_err(|_| invalid())?;
    let prefix: u8 = prefix.parse().map_err(|_| invalid())?;
    if !(24..=32).contains(&prefix) {
        return Err(invalid());
    }
    let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
    let network = Ipv4Addr::from(u32::from(address) & mask);
    if !is_lan(network) {
        return Err(invalid());
    }
    Ok((network, prefix))
}

pub async fn discover(cidr: &str) -> BotResult<Vec<String>> {
    let (network, prefix) = parse_network(cidr)?;
    let start = u32::from(network);
    let size = 1u64 << (32 - u32::from(prefix));
    // Match Python hosts(): skip network and broadcast addresses except for /31 and /32.
    let hosts: Vec<u32> = if size <= 2 {
        (0..size as u32).map(|i| start + i).collect()
    } else {
        (1..size as u32 - 1).map(|i| start + i).collect()
    };
    let slots = Arc::new(Semaphore::new(64));
    let mut tasks = JoinSet::new();
    for host in hosts {
        let slots = Arc::clone(&slots);
        tasks.spawn(async move {
            let _permit = slots.acquire().await.ok()?;
            let address = Ipv4Addr::from(host);
            tokio::time::timeout(
                Duration::from_millis(350),
                TcpStream::connect((address, 5555)),
            )
            .await
            .ok()?
            .ok()
            .map(|_| (host, address.to_string()))
        });
    }
    let mut found = Vec::new();
    while let Some(result) = tasks.join_next().await {
        if let Ok(Some(item)) = result {
            found.push(item);
        }
    }
    found.sort();
    Ok(found.into_iter().map(|(_, address)| address).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_small_private_lan_networks() {
        assert!(parse_network("192.168.0.0/24").is_ok());
        assert!(parse_network("192.168.0.77/28").is_ok());
        assert!(parse_network("10.1.2.0/24").is_ok());
        assert!(parse_network("172.16.5.0/24").is_ok());
        for bad in [
            "198.18.0.0/24",
            "172.32.0.0/24",
            "8.8.8.0/24",
            "192.168.0.0/16",
            "192.168.0.0/23",
            "::1/64",
            "192.168.0.0",
            "x/24",
            "192.168.0.0/33",
        ] {
            assert!(parse_network(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn finds_only_listening_loopback_hosts() {
        let found = discover("192.168.250.0/30").await.unwrap();
        assert!(found.is_empty());
    }
}
