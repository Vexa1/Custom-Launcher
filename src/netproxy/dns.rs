//! A direct DNS query for the address behind a redirected host.
//!
//! `/etc/hosts` is the thing being edited, so asking the system resolver afterwards would answer
//! `127.0.0.1` and the safety net would splice Roblox's traffic back to this Mac. This module
//! builds its own A query and sends it to `1.1.1.1`, then `8.8.8.8`, over UDP: the answer comes
//! from a resolver that has never seen our block.
//!
//! The caller caches the answer. Nothing here logs it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, SystemTime};

/// Asked in this order. Both are only reached by their address, never by name.
pub const SERVERS: [Ipv4Addr; 2] = [
    Ipv4Addr::new(1, 1, 1, 1),
    Ipv4Addr::new(8, 8, 8, 8),
];

const PORT: u16 = 53;
const TIMEOUT: Duration = Duration::from_secs(2);
const ATTEMPTS: usize = 2;

/// Resolves `host` to its A record, trying each server in turn.
pub fn resolve(host: &str) -> Result<IpAddr, String> {
    let mut errors = Vec::new();
    for server in SERVERS {
        match ask(host, SocketAddr::new(IpAddr::V4(server), PORT)) {
            Ok(ip) => {
                if !usable(ip) {
                    errors.push(format!("{server} answered {ip}, which is not a public address"));
                    continue;
                }
                return Ok(ip);
            }
            Err(error) => errors.push(format!("{server}: {error}")),
        }
    }
    Err(format!("no direct DNS answer for {host} ({})", errors.join("; ")))
}

/// One query to one server. Retries the packet once: UDP is allowed to be lost.
pub fn ask(host: &str, server: SocketAddr) -> Result<IpAddr, String> {
    let id = next_id();
    let packet = build_query(host, id)?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .map_err(|e| format!("could not open a DNS socket: {e}"))?;
    let _ = socket.set_read_timeout(Some(TIMEOUT));
    let mut answer = [0u8; 2048];
    for _ in 0..ATTEMPTS {
        socket
            .send_to(&packet, server)
            .map_err(|e| format!("could not send the DNS query: {e}"))?;
        match socket.recv_from(&mut answer) {
            Ok((len, from)) if from.ip() == server.ip() => {
                return parse_answer(&answer[..len], id, host);
            }
            // Something else answered on this socket: ignore it and keep waiting for ours.
            Ok(_) => continue,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(error) => return Err(format!("the DNS query failed: {error}")),
        }
    }
    Err("the DNS query timed out".to_string())
}

fn next_id() -> u16 {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    ((now ^ (now >> 16)) & 0xffff) as u16
}

/// A recursive A query with one question.
pub fn build_query(host: &str, id: u16) -> Result<Vec<u8>, String> {
    let name = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if name.is_empty() || name.len() > 253 || !name.is_ascii() {
        return Err(format!("{host} is not a usable DNS name"));
    }
    let mut packet = Vec::with_capacity(32 + name.len());
    packet.extend_from_slice(&id.to_be_bytes());
    packet.extend_from_slice(&0x0100u16.to_be_bytes()); // recursion desired
    packet.extend_from_slice(&1u16.to_be_bytes()); // questions
    packet.extend_from_slice(&0u16.to_be_bytes()); // answers
    packet.extend_from_slice(&0u16.to_be_bytes()); // authority
    packet.extend_from_slice(&0u16.to_be_bytes()); // additional
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("{host} has an invalid label"));
        }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0);
    packet.extend_from_slice(&1u16.to_be_bytes()); // A
    packet.extend_from_slice(&1u16.to_be_bytes()); // IN
    Ok(packet)
}

/// The first A record, or a description of why there is none.
pub fn parse_answer(bytes: &[u8], id: u16, host: &str) -> Result<IpAddr, String> {
    if bytes.len() < 12 {
        return Err("the DNS answer was too short".to_string());
    }
    if u16::from_be_bytes([bytes[0], bytes[1]]) != id {
        return Err("the DNS answer does not match the query".to_string());
    }
    let flags = u16::from_be_bytes([bytes[2], bytes[3]]);
    if flags & 0x8000 == 0 {
        return Err("the DNS answer is not a response".to_string());
    }
    if flags & 0x000f != 0 {
        return Err(format!("the DNS server refused ({})", flags & 0x000f));
    }
    if flags & 0x0200 != 0 {
        return Err("the DNS answer was truncated".to_string());
    }
    let questions = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    let answers = u16::from_be_bytes([bytes[6], bytes[7]]) as usize;
    let mut at = 12;
    for _ in 0..questions {
        at = skip_name(bytes, at)?;
        at += 4;
        if at > bytes.len() {
            return Err("the DNS question was cut off".to_string());
        }
    }
    for _ in 0..answers {
        at = skip_name(bytes, at)?;
        if at + 10 > bytes.len() {
            return Err("the DNS record was cut off".to_string());
        }
        let kind = u16::from_be_bytes([bytes[at], bytes[at + 1]]);
        let len = u16::from_be_bytes([bytes[at + 8], bytes[at + 9]]) as usize;
        at += 10;
        if at + len > bytes.len() {
            return Err("the DNS record data was cut off".to_string());
        }
        if kind == 1 && len == 4 {
            return Ok(IpAddr::V4(Ipv4Addr::new(
                bytes[at],
                bytes[at + 1],
                bytes[at + 2],
                bytes[at + 3],
            )));
        }
        at += len;
    }
    Err(format!("{host} has no A record"))
}

/// Walks one (possibly compressed) DNS name and returns the offset after it.
fn skip_name(bytes: &[u8], mut at: usize) -> Result<usize, String> {
    loop {
        let Some(&len) = bytes.get(at) else {
            return Err("the DNS name was cut off".to_string());
        };
        if len == 0 {
            return Ok(at + 1);
        }
        if len & 0xc0 == 0xc0 {
            return Ok(at + 2);
        }
        at += 1 + len as usize;
        if at > bytes.len() {
            return Err("the DNS name was cut off".to_string());
        }
    }
}

/// An address a splice may dial: loopback or link-local would send traffic back to this Mac.
fn usable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback()
                && !v4.is_link_local()
                && !v4.is_unspecified()
                && !v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !matches!(v6.segments()[0] & 0xffc0, 0xfe80 | 0xfec0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(id: u16, ip: [u8; 4]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&id.to_be_bytes());
        bytes.extend_from_slice(&0x8180u16.to_be_bytes());
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&0u16.to_be_bytes());
        bytes.extend_from_slice(&0u16.to_be_bytes());
        // question
        bytes.extend_from_slice(&[1, b'a', 0]);
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&1u16.to_be_bytes());
        // answer: pointer to the question name, A, IN, ttl, length, address
        bytes.extend_from_slice(&[0xc0, 0x0c]);
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&300u32.to_be_bytes());
        bytes.extend_from_slice(&4u16.to_be_bytes());
        bytes.extend_from_slice(&ip);
        bytes
    }

    #[test]
    fn reads_an_a_record() {
        let id = 7;
        let bytes = answer(id, [203, 0, 113, 9]);
        assert_eq!(
            parse_answer(&bytes, id, "assetdelivery.roblox.com"),
            Ok(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9)))
        );
    }

    #[test]
    fn refuses_a_wrong_id_or_a_failure_code() {
        let bytes = answer(7, [203, 0, 113, 9]);
        assert!(parse_answer(&bytes, 8, "a").is_err());
        let mut failed = bytes.clone();
        failed[3] = 0x83; // NXDOMAIN
        assert!(parse_answer(&failed, 7, "a").is_err());
    }

    #[test]
    fn a_query_has_one_question_and_the_labels_in_order() {
        let query = build_query("assetdelivery.roblox.com", 9).expect("query");
        assert_eq!(&query[..2], &9u16.to_be_bytes());
        assert_eq!(&query[..6], &[0, 9, 1, 0, 0, 1]);
        assert_eq!(
            &query[12..],
            b"\x0dassetdelivery\x06roblox\x03com\x00\x00\x01\x00\x01"
        );
    }

    #[test]
    fn a_loopback_answer_is_not_usable() {
        assert!(!usable(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(!usable(IpAddr::V4(Ipv4Addr::new(169, 254, 1, 2))));
        assert!(usable(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))));
    }
}
