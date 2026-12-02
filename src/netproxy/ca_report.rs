//! Why Roblox's own TLS stack can reject a chain that `curl` verifies with the same
//! `cacert.pem`: a read-only report of which certificate the CREBLOX block holds, whether that
//! is the root this build signs leaves with, how a strict OpenSSL-shaped PEM reader sees the
//! file, the exact bytes around our block, and Roblox's own failure lines.
//!
//! Diagnostics only. Nothing here writes, repairs, plants or decides anything.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::roblox_bundle::{CA_BLOCK_BEGIN, CA_BLOCK_END};

const PEM_BEGIN: &str = "-----BEGIN CERTIFICATE-----";
const PEM_END: &str = "-----END CERTIFICATE-----";
/// Enough of Roblox's newest player log to hold a whole session's TLS failures.
const LOG_READ_CAP: u64 = 16 * 1024 * 1024;
/// How many CA-path lines from the log are worth copying.
const CAINFO_LINES: usize = 4;
/// How many problems per file are shown before the rest are only counted.
const PROBLEMS_SHOWN: usize = 4;
/// How many bytes on each side of the CREBLOX block are described.
const AROUND_BYTES: usize = 24;

/// The SHA-256 of a DER certificate, uppercase and colon-separated, the form certificate tools
/// print and the form a person can compare by eye.
pub fn fingerprint(der: &[u8]) -> String {
    let mut hasher = crate::sha256::Sha256::new();
    hasher.update(der);
    let text = hasher.finish_hex();
    text.as_bytes()
        .chunks(2)
        .map(|pair| String::from_utf8_lossy(pair).to_uppercase())
        .collect::<Vec<_>>()
        .join(":")
}

/// The DER of the first certificate inside the marked CREBLOX block.
pub fn block_certificate_der(text: &str) -> Option<Vec<u8>> {
    let start = text.find(CA_BLOCK_BEGIN)?;
    let end = text[start..].find(CA_BLOCK_END)? + start;
    let block = &text[start..end];
    let body_start = block.find(PEM_BEGIN)? + PEM_BEGIN.len();
    let body_end = block[body_start..].find(PEM_END)? + body_start;
    base64_lenient(&block[body_start..body_end])
}

/// The exact bytes on each side of the CREBLOX block, escaped and in hex.
///
/// A missing newline before the marker, or a stray carriage return after it, is exactly the
/// kind of thing a strict PEM reader objects to, and it is invisible in a printed file.
pub fn block_bytes(text: &str) -> Option<String> {
    let begin = text.find(CA_BLOCK_BEGIN)?;
    let end = text[begin..].find(CA_BLOCK_END)? + begin + CA_BLOCK_END.len();
    let bytes = text.as_bytes();
    let before = &bytes[begin.saturating_sub(AROUND_BYTES)..begin];
    let after = &bytes[end..(end + AROUND_BYTES).min(bytes.len())];
    Some(format!(
        "before BEGIN {} \"{}\"; after END {} \"{}\"",
        hex_bytes(before),
        escape(before),
        hex_bytes(after),
        escape(after)
    ))
}

/// What a strict OpenSSL-shaped PEM parse found in one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PemCheck {
    pub blocks: usize,
    pub problems: Vec<String>,
}

impl PemCheck {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }

    /// One diagnostics line: the certificate count, then every problem (or the first few).
    pub fn summary(&self) -> String {
        if self.blocks == 0 && self.problems.is_empty() {
            return "no certificate blocks".to_string();
        }
        if self.problems.is_empty() {
            return format!("{} certificate(s), strict PEM parse ok", self.blocks);
        }
        let shown: Vec<&str> = self
            .problems
            .iter()
            .take(PROBLEMS_SHOWN)
            .map(String::as_str)
            .collect();
        let more = self.problems.len().saturating_sub(shown.len());
        format!(
            "{} certificate(s), strict PEM parse: {} problem(s) — {}{}",
            self.blocks,
            self.problems.len(),
            shown.join(" | "),
            if more > 0 {
                format!(" (+{more} more)")
            } else {
                String::new()
            }
        )
    }
}

/// Parses a PEM file the way a strict reader does.
///
/// OpenSSL's own reader is forgiving about the bytes before the first BEGIN; the checks here are
/// the ones the user asked for and the ones that break real files in practice: LF line endings,
/// a BEGIN line that is exactly the marker, a newline after END, nothing but whitespace outside
/// a block, a base64 body that decodes, and a DER length that matches its bytes.
pub fn check_pem(bytes: &[u8]) -> PemCheck {
    let mut check = PemCheck::default();
    let mut problems: Vec<String> = Vec::new();
    if let Some(pos) = bytes.iter().position(|byte| *byte == b'\r') {
        problems.push(format!(
            "CR at byte {pos} (line {}); a strict PEM reader wants LF line endings",
            line_number(bytes, pos)
        ));
    }

    let mut lines: Vec<(usize, &[u8], bool)> = Vec::new();
    let mut start = 0usize;
    let mut number = 1usize;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            lines.push((number, &bytes[start..index], true));
            start = index + 1;
            number += 1;
        }
    }
    if start < bytes.len() {
        lines.push((number, &bytes[start..], false));
    }

    let begin = PEM_BEGIN.as_bytes();
    let end = PEM_END.as_bytes();
    let mut open: Option<(usize, Vec<u8>)> = None;
    for (line, text, terminated) in lines {
        let trimmed = trim_ascii(text);
        match open.as_mut() {
            Some((begin_line, body)) => {
                if trimmed == end {
                    if text != end {
                        problems.push(format!(
                            "line {line}: the END line has bytes around the marker"
                        ));
                    }
                    if !terminated {
                        problems.push(format!(
                            "line {line}: no newline after END (the file ends right after the marker)"
                        ));
                    }
                    check.blocks += 1;
                    validate_block(*begin_line, body, &mut problems);
                    open = None;
                } else {
                    for &byte in text {
                        if byte.is_ascii_whitespace() {
                            continue;
                        }
                        // `=` is kept so the body length and padding are checked together;
                        // anything else outside the alphabet is a problem on its own.
                        if base64_byte(byte).is_some() || byte == b'=' {
                            body.push(byte);
                        } else if problems.len() < PROBLEMS_SHOWN {
                            problems.push(format!(
                                "line {line}: byte 0x{byte:02x} inside the base64 body"
                            ));
                        }
                    }
                }
            }
            None => {
                if trimmed.is_empty() {
                    continue;
                }
                // Our own marker comments sit beside the certificate on purpose; they are not
                // certificates and a PEM reader ignores them like any other comment line.
                if trimmed == CA_BLOCK_BEGIN.as_bytes() || trimmed == CA_BLOCK_END.as_bytes() {
                    continue;
                }
                if trimmed == begin {
                    if text != begin {
                        problems.push(format!(
                            "line {line}: the BEGIN line has bytes around the marker"
                        ));
                    }
                    if !terminated {
                        problems.push(format!("line {line}: no newline after BEGIN"));
                    }
                    open = Some((line, Vec::new()));
                } else {
                    let snippet: Vec<u8> = trimmed[..trimmed.len().min(32)].to_vec();
                    problems.push(format!(
                        "line {line}: stray bytes outside any certificate — \"{}\"",
                        escape(&snippet)
                    ));
                }
            }
        }
    }
    if let Some((begin_line, _)) = open {
        problems.push(format!("line {begin_line}: BEGIN without END"));
    }
    check.problems = problems;
    check
}

/// Reads one Roblox CA file and describes it: the certificate in our block and whether it is the
/// root this build signs leaves with, the strict PEM result, and the bytes around the block.
pub fn ca_file_lines(path: &Path, label: &str, root: Option<&[u8]>) -> Vec<String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            return vec![format!(
                "CA root fingerprint: {label} — could not be read: {error}"
            )]
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = Vec::new();
    match block_certificate_der(&text) {
        Some(der) => {
            let ours = fingerprint(&der);
            let verdict = match root {
                Some(root) if fingerprint(root) == ours => {
                    "matches the CREBLOX root this build signs leaves with"
                }
                Some(_) => "DOES NOT match the CREBLOX root this build signs leaves with",
                None => "no CREBLOX root on disk to compare with",
            };
            lines.push(format!("CA root fingerprint: {label} SHA-256 {ours} — {verdict}"));
        }
        None => lines.push(format!(
            "CA root fingerprint: {label} — no CREBLOX certificate in the file"
        )),
    }
    lines.push(format!("CA PEM: {label} — {}", check_pem(&bytes).summary()));
    lines.push(match block_bytes(&text) {
        Some(detail) => format!("CA block bytes: {label} — {detail}"),
        None => format!("CA block bytes: {label} — no CREBLOX block"),
    });
    lines
}

/// What one Roblox player log says about certificate verification.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogScan {
    /// Bytes actually read, after the cap.
    pub bytes: u64,
    pub truncated: bool,
    pub tls_failures: usize,
    pub self_signed: usize,
    /// Log lines that name a CA file, trimmed, without duplicates.
    pub cainfo: Vec<String>,
}

/// Counts the two failure lines and keeps the CA-path lines of one player log.
pub fn scan_log(path: &Path) -> std::io::Result<LogScan> {
    let mut file = fs::File::open(path)?;
    let mut buf = Vec::new();
    file.by_ref().take(LOG_READ_CAP).read_to_end(&mut buf)?;
    let truncated = fs::metadata(path)
        .map(|meta| meta.len() > LOG_READ_CAP)
        .unwrap_or(false);
    let text = String::from_utf8_lossy(&buf);
    let mut scan = LogScan {
        bytes: buf.len() as u64,
        truncated,
        ..LogScan::default()
    };
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("tlsverificationfail") {
            scan.tls_failures += 1;
        }
        if lower.contains("self-signed certificate in certificate chain") {
            scan.self_signed += 1;
        }
        let names_ca = lower.contains("cainfo")
            || lower.contains("cacert.pem")
            || lower.contains("ssl_cert_file")
            || lower.contains("curl_ca_bundle");
        if names_ca && scan.cainfo.len() < CAINFO_LINES {
            let trimmed: String = line.trim().chars().take(240).collect();
            if !scan.cainfo.iter().any(|seen| *seen == trimmed) {
                scan.cainfo.push(trimmed);
            }
        }
    }
    Ok(scan)
}

/// The Roblox logs directory for this platform, or `None` where Roblox keeps none.
pub fn logs_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        Some(
            PathBuf::from(std::env::var_os("HOME")?)
                .join("Library")
                .join("Logs")
                .join("Roblox"),
        )
    }
    #[cfg(windows)]
    {
        Some(
            PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
                .join("Roblox")
                .join("logs"),
        )
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

/// The most recently written player log in a Roblox logs directory.
pub fn newest_player_log(dir: &Path) -> Option<PathBuf> {
    let macos = cfg!(target_os = "macos");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name();
        if !crate::game_log::is_player_log_name(&name.to_string_lossy(), macos) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(seen, _)| modified > *seen) {
            best = Some((modified, entry.path()));
        }
    }
    best.map(|(_, path)| path)
}

/// The diagnostics block for Roblox's own log: its name, both failure counts, and the CA path
/// the client logged.
pub fn log_lines(dir: Option<&Path>) -> Vec<String> {
    let Some(dir) = dir else {
        return vec!["Roblox log: no Roblox logs directory on this platform".to_string()];
    };
    if !dir.is_dir() {
        return vec![format!(
            "Roblox log: {} does not exist, so no player log was read",
            dir.display()
        )];
    }
    let Some(path) = newest_player_log(dir) else {
        return vec![format!(
            "Roblox log: no player log in {}",
            dir.display()
        )];
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let scan = match scan_log(&path) {
        Ok(scan) => scan,
        Err(error) => return vec![format!("Roblox log: {name} — could not be read: {error}")],
    };
    let mut lines = vec![format!(
        "Roblox log: {name} (newest player log, {} KB{}) — {} TlsVerificationFail line(s), \
         {} \"self-signed certificate in certificate chain\" line(s)",
        scan.bytes / 1024,
        if scan.truncated {
            ", first 16 MB read"
        } else {
            ""
        },
        scan.tls_failures,
        scan.self_signed
    )];
    if scan.cainfo.is_empty() {
        lines.push(
            "Roblox CA path in log: no CAINFO, cacert.pem or SSL_CERT_FILE line in this log"
                .to_string(),
        );
    } else {
        for line in &scan.cainfo {
            lines.push(format!("Roblox CA path in log: {line}"));
        }
    }
    lines
}

/// The block's base64 body, checked like a certificate rather than only decoded.
fn validate_block(begin_line: usize, body: &[u8], problems: &mut Vec<String>) {
    let Ok(text) = std::str::from_utf8(body) else {
        problems.push(format!("line {begin_line}: certificate body is not ASCII"));
        return;
    };
    match base64_strict(text) {
        Ok(der) => {
            if let Some(problem) = der_problem(&der) {
                problems.push(format!("line {begin_line}: {problem}"));
            }
        }
        Err(error) => problems.push(format!("line {begin_line}: body: {error}")),
    }
}

/// Base64 with the padding and length rules a PEM reader applies.
fn base64_strict(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return Err("empty base64 body".to_string());
    }
    if bytes.len() % 4 != 0 {
        return Err(format!(
            "base64 length {} is not a multiple of 4",
            bytes.len()
        ));
    }
    let padding = bytes.iter().rev().take_while(|byte| **byte == b'=').count();
    if padding > 2 {
        return Err(format!("{padding} padding characters"));
    }
    let body = &bytes[..bytes.len() - padding];
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut accum = 0u32;
    let mut bits = 0u8;
    for &byte in body {
        let Some(value) = base64_byte(byte) else {
            return Err(format!("0x{byte:02x} is not a base64 character"));
        };
        accum = (accum << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accum >> bits) as u8);
            accum &= (1 << bits) - 1;
        }
    }
    if padding > 0 && accum != 0 {
        return Err("non-zero bits in the base64 padding".to_string());
    }
    Ok(out)
}

/// The DER framing a certificate must have, so a body truncated by a bad write is reported.
fn der_problem(der: &[u8]) -> Option<String> {
    if der.len() < 2 {
        return Some("DER is shorter than a certificate header".to_string());
    }
    if der[0] != 0x30 {
        return Some(format!(
            "DER starts with 0x{:02x}, not a SEQUENCE (0x30)",
            der[0]
        ));
    }
    let (length, header) = if der[1] < 0x80 {
        (der[1] as usize, 2usize)
    } else {
        let count = (der[1] & 0x7f) as usize;
        if count == 0 || count > 4 || der.len() < 2 + count {
            return Some("DER length header is truncated".to_string());
        }
        let mut length = 0usize;
        for &byte in &der[2..2 + count] {
            length = (length << 8) | byte as usize;
        }
        (length, 2 + count)
    };
    if header.saturating_add(length) != der.len() {
        return Some(format!(
            "DER length says {} byte(s) but the body is {} byte(s)",
            header + length,
            der.len()
        ));
    }
    None
}

fn base64_byte(byte: u8) -> Option<u8> {
    Some(match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    })
}

/// Decodes a PEM body without the padding rules: enough to fingerprint what is there.
fn base64_lenient(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut accum = 0u32;
    let mut bits = 0u8;
    for byte in text.bytes() {
        if byte.is_ascii_whitespace() || byte == b'=' {
            continue;
        }
        let value = base64_byte(byte)? as u32;
        accum = (accum << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accum >> bits) as u8);
            accum &= (1 << bits) - 1;
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
    while bytes.first().is_some_and(|byte| byte.is_ascii_whitespace()) {
        bytes = &bytes[1..];
    }
    while bytes.last().is_some_and(|byte| byte.is_ascii_whitespace()) {
        bytes = &bytes[..bytes.len() - 1];
    }
    bytes
}

fn line_number(bytes: &[u8], pos: usize) -> usize {
    bytes[..pos.min(bytes.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

fn hex_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "none".to_string();
    }
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn escape(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "none (start or end of file)".to_string();
    }
    let mut out = String::new();
    for &byte in bytes {
        match byte {
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(byte as char),
            _ => out.push_str(&format!("\\x{byte:02x}")),
        }
    }
    out
}
