//! Reads a TLS ClientHello without terminating TLS.
//!
//! The relay needs one fact before it decides where a redirected connection goes: the name in
//! the SNI. It cannot ask the proxy, because that would mean terminating TLS first — exactly the
//! thing the fallback must avoid. So it peeks at the record stream, takes the name, and forwards
//! every byte it read unchanged. Nothing here validates a certificate, decrypts, or writes.
//!
//! Only what a ClientHello needs is parsed: record framing, the handshake header, and the
//! `server_name` extension. A malformed or absent SNI is `None`, never an error the caller has to
//! interpret: a hello without one simply goes to the proxy as before.

/// What the bytes read so far say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scan {
    /// A handshake record, but not a whole ClientHello yet: read more.
    NeedMore,
    /// Not a TLS handshake, or a ClientHello that cannot be parsed.
    Invalid,
    /// A complete ClientHello, with the SNI when it carried one.
    Hello(Option<String>),
}

/// Scans buffered bytes, which may hold several handshake records (a ClientHello can be split).
pub fn scan(buf: &[u8]) -> Scan {
    if buf.is_empty() {
        return Scan::NeedMore;
    }
    let mut rest = buf;
    let mut handshake: Vec<u8> = Vec::new();
    let mut saw_record = false;
    while !rest.is_empty() {
        if rest.len() < 5 {
            return Scan::NeedMore;
        }
        // record: type, legacy version, length
        if rest[0] != 22 {
            return Scan::Invalid;
        }
        let len = u16::from_be_bytes([rest[3], rest[4]]) as usize;
        if len == 0 || len > 18_432 {
            return Scan::Invalid;
        }
        if rest.len() < 5 + len {
            return Scan::NeedMore;
        }
        handshake.extend_from_slice(&rest[5..5 + len]);
        rest = &rest[5 + len..];
        saw_record = true;
        if handshake.len() >= 4 {
            if handshake[0] != 1 {
                return Scan::Invalid;
            }
            let body_len = ((handshake[1] as usize) << 16)
                | ((handshake[2] as usize) << 8)
                | handshake[3] as usize;
            if body_len > 64 * 1024 {
                return Scan::Invalid;
            }
            if handshake.len() >= 4 + body_len {
                return Scan::Hello(server_name(&handshake[4..4 + body_len]));
            }
        }
    }
    if saw_record {
        Scan::NeedMore
    } else {
        Scan::NeedMore
    }
}

/// The `server_name` extension of one ClientHello body, if present.
fn server_name(body: &[u8]) -> Option<String> {
    // legacy_version(2) + random(32)
    if body.len() < 34 {
        return None;
    }
    let mut at = 34;
    // session_id
    let session = *body.get(at)? as usize;
    at += 1 + session;
    // cipher_suites
    let suites = u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]) as usize;
    at += 2 + suites;
    // compression_methods
    let methods = *body.get(at)? as usize;
    at += 1 + methods;
    // extensions
    let ext_len = u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]) as usize;
    at += 2;
    let end = at.checked_add(ext_len)?;
    if end > body.len() {
        return None;
    }
    while at + 4 <= end {
        let kind = u16::from_be_bytes([body[at], body[at + 1]]);
        let len = u16::from_be_bytes([body[at + 2], body[at + 3]]) as usize;
        at += 4;
        if at + len > end {
            return None;
        }
        if kind == 0 {
            let data = &body[at..at + len];
            // list length(2), name_type(1), name length(2), name
            if data.len() < 5 || data[2] != 0 {
                return None;
            }
            let name_len = u16::from_be_bytes([data[3], data[4]]) as usize;
            let name = data.get(5..5 + name_len)?;
            let text = std::str::from_utf8(name).ok()?.trim();
            if text.is_empty() || text.len() > 253 {
                return None;
            }
            return Some(text.to_ascii_lowercase());
        }
        at += len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a ClientHello record with an SNI, without a TLS stack.
    pub fn hello_with_sni(name: &str) -> Vec<u8> {
        let mut ext = Vec::new();
        // server_name: list len, type 0, name len, name
        let mut sni = Vec::new();
        sni.extend_from_slice(&((name.len() + 3) as u16).to_be_bytes());
        sni.push(0);
        sni.extend_from_slice(&(name.len() as u16).to_be_bytes());
        sni.extend_from_slice(name.as_bytes());
        ext.extend_from_slice(&0u16.to_be_bytes());
        ext.extend_from_slice(&(sni.len() as u16).to_be_bytes());
        ext.extend_from_slice(&sni);
        // An extra extension after it, so the parser cannot just read the tail.
        ext.extend_from_slice(&10u16.to_be_bytes()); // supported_groups
        ext.extend_from_slice(&4u16.to_be_bytes());
        ext.extend_from_slice(&[0x00, 0x02, 0x00, 0x1d]);

        let mut body = Vec::new();
        body.extend_from_slice(&[0x03, 0x03]); // TLS 1.2
        body.extend_from_slice(&[0x11; 32]); // random
        body.push(0); // no session id
        body.extend_from_slice(&2u16.to_be_bytes()); // one cipher suite
        body.extend_from_slice(&[0x13, 0x01]);
        body.push(1); // one compression method
        body.push(0);
        body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
        body.extend_from_slice(&ext);

        let mut handshake = vec![1u8];
        let len = body.len();
        handshake.extend_from_slice(&[(len >> 16) as u8, (len >> 8) as u8, len as u8]);
        handshake.extend_from_slice(&body);

        let mut record = vec![22u8, 3, 1];
        record.extend_from_slice(&(handshake.len() as u16).to_be_bytes());
        record.extend_from_slice(&handshake);
        record
    }

    fn without_extensions() -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&[0x03, 0x03]);
        body.extend_from_slice(&[0x22; 32]);
        body.push(0);
        body.extend_from_slice(&2u16.to_be_bytes());
        body.extend_from_slice(&[0x13, 0x02]);
        body.push(1);
        body.push(0);
        body.extend_from_slice(&0u16.to_be_bytes());
        let mut handshake = vec![1u8, 0, 0, body.len() as u8];
        handshake.extend_from_slice(&body);
        let mut record = vec![22u8, 3, 1];
        record.extend_from_slice(&(handshake.len() as u16).to_be_bytes());
        record.extend_from_slice(&handshake);
        record
    }

    #[test]
    fn reads_the_name_from_a_client_hello() {
        let hello = hello_with_sni("assetdelivery.roblox.com");
        assert_eq!(
            scan(&hello),
            Scan::Hello(Some("assetdelivery.roblox.com".to_string()))
        );
    }

    #[test]
    fn the_name_is_lowercased_and_a_missing_one_is_none() {
        assert_eq!(
            scan(&hello_with_sni("AssetDelivery.Roblox.COM")),
            Scan::Hello(Some("assetdelivery.roblox.com".to_string()))
        );
        assert_eq!(scan(&without_extensions()), Scan::Hello(None));
    }

    #[test]
    fn a_partial_record_asks_for_more_and_other_bytes_are_invalid() {
        let hello = hello_with_sni("assetdelivery.roblox.com");
        assert_eq!(scan(&hello[..10]), Scan::NeedMore);
        assert_eq!(scan(b"GET / HTTP/1.1\r\n\r\n"), Scan::Invalid);
        assert_eq!(scan(&[]), Scan::NeedMore);
    }

    #[test]
    fn a_hello_split_over_two_records_is_reassembled() {
        let hello = hello_with_sni("assetdelivery.roblox.com");
        let split = 20;
        let mut two = Vec::new();
        two.extend_from_slice(&[22u8, 3, 1]);
        two.extend_from_slice(&((split) as u16).to_be_bytes());
        two.extend_from_slice(&hello[5..5 + split]);
        two.extend_from_slice(&[22u8, 3, 1]);
        two.extend_from_slice(&((hello.len() - 5 - split) as u16).to_be_bytes());
        two.extend_from_slice(&hello[5 + split..]);
        assert_eq!(
            scan(&two),
            Scan::Hello(Some("assetdelivery.roblox.com".to_string()))
        );
    }
}
