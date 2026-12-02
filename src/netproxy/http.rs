//! The small piece of HTTP/1.1 the asset proxy needs.
//!
//! Only what Roblox's asset and telemetry clients actually send: a request line, headers, and a
//! body framed by `Content-Length`, `Transfer-Encoding: chunked`, or end of stream. Every read
//! is bounded, so a broken or hostile peer cannot make the proxy allocate without limit.

use std::io::{self, BufRead, Read, Write};

/// A request or response head larger than this is refused instead of buffered.
pub const MAX_HEAD_BYTES: usize = 16 * 1024;
/// The largest body the proxy will copy for one message.
pub const MAX_BODY_BYTES: u64 = 64 * 1024 * 1024;
/// Request bodies (replacements are uploaded nowhere, so this only needs to fit a form post).
pub const MAX_REQUEST_BODY_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// `METHOD target HTTP/1.1` or `HTTP/1.1 200 OK`.
    pub first: String,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn method(&self) -> &str {
        self.first.split_whitespace().next().unwrap_or("")
    }

    pub fn target(&self) -> &str {
        self.first.split_whitespace().nth(1).unwrap_or("")
    }

    pub fn status(&self) -> Option<u16> {
        self.first.split_whitespace().nth(1)?.parse().ok()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn content_length(&self) -> Option<u64> {
        self.header("content-length")?.trim().parse().ok()
    }

    pub fn chunked(&self) -> bool {
        self.header("transfer-encoding")
            .map(|v| v.to_ascii_lowercase().contains("chunked"))
            .unwrap_or(false)
    }

    /// The peer does not want another message on this connection.
    pub fn wants_close(&self) -> bool {
        match self.header("connection") {
            Some(v) => v.to_ascii_lowercase().contains("close"),
            None => self.first.ends_with("HTTP/1.0"),
        }
    }

    /// Headers are not trusted as UTF-8: each value is stored lossily.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = String::from_utf8_lossy(bytes);
        let mut lines = text.split("\r\n");
        let first = lines.next().unwrap_or("").trim().to_string();
        if first.is_empty() {
            return Err("empty request line".to_string());
        }
        let mut headers = Vec::new();
        for line in lines {
            if line.is_empty() {
                break;
            }
            if line.starts_with(' ') || line.starts_with('\t') {
                // Obsolete line folding: safer to refuse than to guess which header it extends.
                return Err("folded header".to_string());
            }
            let Some((name, value)) = line.split_once(':') else {
                return Err("header without a colon".to_string());
            };
            let name = name.trim();
            if name.is_empty() || name.len() > 64 {
                return Err("header name".to_string());
            }
            headers.push((name.to_string(), value.trim().to_string()));
            if headers.len() > 128 {
                return Err("too many headers".to_string());
            }
        }
        Ok(Self { first, headers })
    }

    /// Rebuilds the head for the next hop. `extra` headers are appended, hop-by-hop headers
    /// the next hop must not see are dropped, and the connection is set explicitly.
    pub fn serialize(&self, extra: &[(&str, &str)], keep_alive: bool) -> Vec<u8> {
        let mut out = String::with_capacity(256);
        out.push_str(&self.first);
        out.push_str("\r\n");
        for (name, value) in &self.headers {
            let lower = name.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "connection" | "proxy-connection" | "keep-alive" | "upgrade" | "te" | "trailer"
            ) {
                continue;
            }
            out.push_str(name);
            out.push_str(": ");
            out.push_str(value);
            out.push_str("\r\n");
        }
        for (name, value) in extra {
            out.push_str(name);
            out.push_str(": ");
            out.push_str(value);
            out.push_str("\r\n");
        }
        out.push_str(if keep_alive {
            "Connection: keep-alive\r\n\r\n"
        } else {
            "Connection: close\r\n\r\n"
        });
        out.into_bytes()
    }

    pub fn set_first(&mut self, first: impl Into<String>) {
        self.first = first.into();
    }

    pub fn remove_header(&mut self, name: &str) {
        self.headers
            .retain(|(k, _)| !k.eq_ignore_ascii_case(name));
    }

    pub fn set_header(&mut self, name: &str, value: &str) {
        self.remove_header(name);
        self.headers.push((name.to_string(), value.to_string()));
    }
}

/// Reads one head, up to [`MAX_HEAD_BYTES`]. `Ok(None)` means the peer closed cleanly first.
pub fn read_head<R: BufRead>(reader: &mut R) -> io::Result<Option<Head>> {
    let mut raw = Vec::with_capacity(512);
    let mut line = Vec::with_capacity(128);
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 {
            if raw.is_empty() {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "connection closed inside the head",
            ));
        }
        if raw.len() + line.len() > MAX_HEAD_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "head too large",
            ));
        }
        if line == b"\r\n" || line == b"\n" {
            break;
        }
        raw.extend_from_slice(&line);
    }
    match Head::parse(&raw) {
        Ok(head) => Ok(Some(head)),
        Err(e) => Err(io::Error::new(io::ErrorKind::InvalidData, e)),
    }
}

/// Copies one body with its original framing, never more than `cap` bytes of payload.
///
/// Chunked bodies are forwarded with their chunk sizes intact; the caller gets the number of
/// payload bytes copied, not counting framing.
pub fn copy_body<R: BufRead, W: Write>(
    from: &mut R,
    to: &mut W,
    head: &Head,
    cap: u64,
) -> io::Result<u64> {
    if head.chunked() {
        let mut copied = 0u64;
        let mut line = Vec::with_capacity(64);
        loop {
            line.clear();
            let n = from.read_until(b'\n', &mut line)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "chunked body ended early",
                ));
            }
            let size_text = String::from_utf8_lossy(&line);
            let size_text = size_text.trim();
            let size_hex = size_text.split(';').next().unwrap_or("").trim();
            let size = u64::from_str_radix(size_hex, 16)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "chunk size"))?;
            if copied.saturating_add(size) > cap {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "body too large",
                ));
            }
            to.write_all(&line)?;
            if size == 0 {
                // Trailers end with an empty line; a plain CRLF is the common case.
                loop {
                    line.clear();
                    let n = from.read_until(b'\n', &mut line)?;
                    if n == 0 {
                        break;
                    }
                    to.write_all(&line)?;
                    if line == b"\r\n" || line == b"\n" {
                        break;
                    }
                }
                break;
            }
            let copied_now = copy_bounded(from, to, size)?;
            if copied_now != size {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "chunk ended early",
                ));
            }
            copied += size;
            let mut crlf = [0u8; 2];
            from.read_exact(&mut crlf)?;
            if &crlf != b"\r\n" {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "chunk terminator"));
            }
            to.write_all(&crlf)?;
        }
        Ok(copied)
    } else if let Some(len) = head.content_length() {
        if len > cap {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "body too large",
            ));
        }
        let copied = copy_bounded(from, to, len)?;
        if copied != len {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "body ended early",
            ));
        }
        Ok(copied)
    } else {
        let copied = copy_bounded(from, to, cap.saturating_add(1))?;
        if copied > cap {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "body too large",
            ));
        }
        Ok(copied)
    }
}

/// Copies at most `n` bytes, leaving the rest of the stream in place.
fn copy_bounded<R: Read, W: Write>(from: &mut R, to: &mut W, n: u64) -> io::Result<u64> {
    let mut limited = from.by_ref().take(n);
    io::copy(&mut limited, to)
}

/// Whether a message has a body at all, for framing purposes.
pub fn has_body(head: &Head) -> bool {
    head.content_length().is_some_and(|n| n > 0) || head.chunked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn parses_and_rewrites_a_head() {
        let raw = b"GET /asset/?id=1 HTTP/1.1\r\nHost: example.test\r\nConnection: keep-alive\r\nX-Keep: yes\r\n\r\n";
        let head = Head::parse(raw).unwrap();
        assert_eq!(head.method(), "GET");
        assert_eq!(head.target(), "/asset/?id=1");
        assert_eq!(head.header("x-keep"), Some("yes"));
        let out = String::from_utf8(head.serialize(&[("Host", "new.test")], false)).unwrap();
        assert!(out.contains("X-Keep: yes\r\n"));
        assert!(out.contains("Host: new.test\r\n"));
        assert!(!out.contains("keep-alive"));
        assert!(out.ends_with("Connection: close\r\n\r\n"));
    }

    #[test]
    fn copies_content_length_and_chunked_bodies() {
        let head = Head::parse(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n").unwrap();
        let mut out = Vec::new();
        let n = copy_body(&mut Cursor::new(b"helloEXTRA"), &mut out, &head, 64).unwrap();
        assert_eq!(n, 5);
        assert_eq!(out, b"hello");

        let head = Head::parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
        let mut out = Vec::new();
        let n = copy_body(
            &mut Cursor::new(b"3\r\nabc\r\n0\r\n\r\n"),
            &mut out,
            &head,
            64,
        )
        .unwrap();
        assert_eq!(n, 3);
        assert_eq!(out, b"3\r\nabc\r\n0\r\n\r\n");
    }

    #[test]
    fn refuses_an_oversized_head_or_body() {
        let mut big = b"GET / HTTP/1.1\r\n".to_vec();
        for _ in 0..2_000 {
            big.extend_from_slice(b"X-Pad: 0123456789012345678901234567890123456789\r\n");
        }
        big.extend_from_slice(b"\r\n");
        assert!(read_head(&mut Cursor::new(big)).is_err());

        let head = Head::parse(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n").unwrap();
        let mut out = Vec::new();
        assert!(copy_body(&mut Cursor::new(vec![0u8; 100]), &mut out, &head, 10).is_err());
    }
}
