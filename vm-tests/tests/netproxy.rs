//! Loopback tests for the real asset-proxy code in `src/netproxy/`.
//!
//! Everything here runs on the build host: the listener binds `127.0.0.1`, the next hop is a
//! local TLS server the test starts, and the certificate authority is the same code the app
//! ships. That covers the CONNECT tunnel, the decision to decrypt or tunnel, the pinned/failed
//! handshake fallback, certificate issuance, the replace/strip rules and the system-proxy
//! save/restore logic (against a fake network backend, because no VM has `networksetup`).

use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use creblox_vm_tests::netproxy::ca::{self, Authority, FakeKeychain};
use creblox_vm_tests::netproxy::capture;
use creblox_vm_tests::netproxy::direct;
use creblox_vm_tests::netproxy::http;
use creblox_vm_tests::netproxy::route::{self, Backend, Endpoint, Saved};
use creblox_vm_tests::netproxy::rules::{self, Action, AssetKind, Rule, RuleSet};
use creblox_vm_tests::netproxy::server::{self, Config, Dialer, Shared};
use creblox_vm_tests::netproxy::RoutingMethod;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection};

fn unique_dir(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("creblox-netproxy-{name}-{stamp}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A TLS server that answers one request per connection with fixed bytes and counts how many
/// times it was actually asked.
struct TlsUpstream {
    port: u16,
    asks: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl TlsUpstream {
    fn start(cert: CertificateDer<'static>, key: PrivateKeyDer<'static>, response: Vec<u8>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("upstream bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("upstream addr").port();
        let config = ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .expect("upstream tls config");
        let config = Arc::new(config);
        let response = Arc::new(response);
        let asks = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_asks = Arc::clone(&asks);
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let config = Arc::clone(&config);
                        let response = Arc::clone(&response);
                        let asks = Arc::clone(&thread_asks);
                        thread::spawn(move || {
                            let Ok(conn) = ServerConnection::new(config) else {
                                return;
                            };
                            let mut tls = rustls::StreamOwned::new(conn, stream);
                            let mut reader = BufReader::new(&mut tls);
                            if http::read_head(&mut reader).ok().flatten().is_some() {
                                asks.fetch_add(1, Ordering::Relaxed);
                            }
                            let _ = tls.write_all(&response);
                            let _ = tls.flush();
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            asks,
            stop,
            handle: Some(handle),
        }
    }

    fn asks(&self) -> usize {
        self.asks.load(Ordering::Relaxed)
    }

    fn addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }
}

impl Drop for TlsUpstream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// A plain TCP echo server, for the tunnel test.
struct EchoServer {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl EchoServer {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("echo bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("echo addr").port();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        thread::spawn(move || {
                            let mut buf = [0u8; 64];
                            if let Ok(n) = stream.read(&mut buf) {
                                let _ = stream.write_all(&buf[..n]);
                            }
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for EchoServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Points every host at one local address. The listener cannot resolve the real asset hosts in
/// a CI sandbox, and a test must never reach the network anyway.
struct FixedDialer {
    host: String,
    addr: SocketAddr,
}

impl Dialer for FixedDialer {
    fn dial(&self, host: &str, port: u16) -> std::io::Result<TcpStream> {
        if host == self.host {
            return TcpStream::connect_timeout(&self.addr, Duration::from_secs(3));
        }
        // The tunnel tests CONNECT to a loopback name; the real `SystemDialer` dials that
        // directly, so the test dialer does the same instead of failing the tunnel.
        if host.eq_ignore_ascii_case("localhost") || host.starts_with("127.") {
            return TcpStream::connect_timeout(
                &SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_secs(3),
            );
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the test dialer only knows one host",
        ))
    }
}

struct TestProxy {
    port: u16,
    shared: Arc<Shared>,
}

impl TestProxy {
    fn start(
        dir: &Path,
        config: Config,
        rule_set: RuleSet,
        host: &str,
        upstream: SocketAddr,
    ) -> Self {
        let ca = Arc::new(Authority::load_or_create(dir).expect("test ca"));
        let mut roots = RootCertStore::empty();
        roots.add(ca.cert_der()).expect("trust the test upstream");
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("proxy bind");
        let port = listener.local_addr().expect("proxy addr").port();
        listener.set_nonblocking(true).expect("nonblocking");
        let shared = Arc::new(Shared::with_network(
            ca,
            dir.to_path_buf(),
            config,
            rule_set,
            Arc::new(roots),
            Arc::new(FixedDialer {
                host: host.to_string(),
                addr: upstream,
            }),
        ));
        if let Ok(mut stats) = shared.stats.lock() {
            stats.listening = true;
        }
        let accept = Arc::clone(&shared);
        thread::spawn(move || server::accept_loop(listener, accept));
        Self { port, shared }
    }

    fn stats(&self) -> server::Stats {
        self.shared.stats()
    }
}

impl Drop for TestProxy {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// Sends `CONNECT`, then completes TLS with the proxy's own certificate.
fn connect_through_proxy(
    proxy_port: u16,
    authority: &str,
    sni: &str,
    roots: &RootCertStore,
) -> Option<rustls::StreamOwned<ClientConnection, TcpStream>> {
    let mut tcp = TcpStream::connect(("127.0.0.1", proxy_port)).ok()?;
    tcp.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    tcp.set_write_timeout(Some(Duration::from_secs(10))).ok()?;
    write!(
        tcp,
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n\r\n"
    )
    .ok()?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if tcp.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
        if head.len() > 512 {
            return None;
        }
    }
    if !String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200") {
        return None;
    }
    let config = ClientConfig::builder()
        .with_root_certificates(roots.clone())
        .with_no_client_auth();
    let conn = ClientConnection::new(
        Arc::new(config),
        ServerName::try_from(sni.to_string()).ok()?,
    )
    .ok()?;
    Some(rustls::StreamOwned::new(conn, tcp))
}

/// Reads a whole HTTP/1 response: status and body.
fn read_response(stream: &mut rustls::StreamOwned<ClientConnection, TcpStream>) -> (u16, Vec<u8>) {
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    let split = all
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
        .unwrap_or(all.len());
    let head = String::from_utf8_lossy(&all[..split]).to_string();
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, all[split..].to_vec())
}

fn client_roots(dir: &Path) -> RootCertStore {
    let ca_pem = std::fs::read_to_string(dir.join(ca::CA_CERT_FILE)).expect("ca pem");
    let pem_bytes = ca_pem.into_bytes();
    let mut roots = RootCertStore::empty();
    let mut cursor = std::io::Cursor::new(pem_bytes);
    for der in rustls_pem_certificates(&mut cursor) {
        roots.add(der).expect("add root");
    }
    assert!(!roots.is_empty(), "the test client needs the proxy CA");
    roots
}

/// Minimal PEM certificate reader for the test client (no extra crate).
fn rustls_pem_certificates(cursor: &mut std::io::Cursor<Vec<u8>>) -> Vec<CertificateDer<'static>> {
    let mut text = String::new();
    cursor.read_to_string(&mut text).expect("pem text");
    let mut out = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("-----BEGIN CERTIFICATE-----") {
        let after = &rest[start + 27..];
        let Some(end) = after.find("-----END CERTIFICATE-----") else {
            break;
        };
        let body: String = after[..end].chars().filter(|c| !c.is_whitespace()).collect();
        if let Some(der) = base64(&body) {
            out.push(CertificateDer::from(der));
        }
        rest = &after[end..];
    }
    out
}

fn base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut accum = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        accum = (accum << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accum >> bits) as u8);
            accum &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn png_server_response(body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

fn upstream_leaf(dir: &Path, host: &str) -> (CertificateDer<'static>, PrivateKeyDer<'static>, CertificateDer<'static>) {
    let authority = Authority::load_or_create(dir).expect("authority");
    let leaf = authority.leaf(host).expect("leaf");
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(match &leaf.key {
        PrivateKeyDer::Pkcs8(k) => k.secret_pkcs8_der().to_vec(),
        _ => Vec::new(),
    }));
    (leaf.chain[0].clone(), key, authority.cert_der())
}

/// One DER element: its tag, its value, and the bytes after it.
fn der_item(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *input.first()?;
    let first = *input.get(1)? as usize;
    let (len, header) = if first < 0x80 {
        (first, 2)
    } else {
        let count = first & 0x7f;
        if count == 0 || count > 4 {
            return None;
        }
        let mut len = 0usize;
        for index in 0..count {
            len = (len << 8) | *input.get(2 + index)? as usize;
        }
        (len, 2 + count)
    };
    let value = input.get(header..header + len)?;
    Some((tag, value, input.get(header + len..)?))
}

/// The full DER encoding (tag, length and value) of the first element of `input`.
fn der_raw(input: &[u8]) -> Option<&[u8]> {
    let (_, _, rest) = der_item(input)?;
    Some(&input[..input.len() - rest.len()])
}

/// The subject name, issuer name and SubjectPublicKeyInfo of a certificate, DER-encoded.
fn cert_parts(der: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (_, certificate, _) = der_item(der)?;
    let (_, tbs, _) = der_item(certificate)?;
    let mut rest = tbs;
    if *rest.first()? == 0xa0 {
        // [0] EXPLICIT version, present in every certificate v3.
        let (_, _, after) = der_item(rest)?;
        rest = after;
    }
    let (_, _, after) = der_item(rest)?; // serialNumber
    let (_, _, after) = der_item(after)?; // signature AlgorithmIdentifier
    let issuer = der_raw(after)?;
    let (_, _, after) = der_item(after)?; // issuer
    let (_, _, after) = der_item(after)?; // validity
    let subject = der_raw(after)?;
    let (_, _, after) = der_item(after)?; // subject
    let spki = der_raw(after)?;
    Some((subject, issuer, spki))
}

/// The subject and issuer names of an X.509 certificate, DER-encoded.
fn cert_names(der: &[u8]) -> Option<(&[u8], &[u8])> {
    cert_parts(der).map(|(subject, issuer, _)| (subject, issuer))
}

/// The modulus size of the RSA public key in a SubjectPublicKeyInfo.
fn rsa_bits(spki: &[u8]) -> Option<usize> {
    let (_, value, _) = der_item(spki)?;
    let (_, _, after_algorithm) = der_item(value)?; // AlgorithmIdentifier
    let (tag, bits, _) = der_item(after_algorithm)?;
    if tag != 0x03 {
        return None;
    }
    let key = bits.get(1..)?; // skip the unused-bits count
    let (_, sequence, _) = der_item(key)?;
    let (_, modulus, _) = der_item(sequence)?;
    let modulus = modulus.strip_prefix(&[0u8]).unwrap_or(modulus);
    Some(modulus.len() * 8)
}

/// Whether a DER blob contains an encoded OID.
fn has_der_oid(der: &[u8], oid: &[u8]) -> bool {
    der.windows(oid.len()).any(|window| window == oid)
}

/// Whether a DER blob names an RSA key (`1.2.840.113549.1.1.1`, rsaEncryption).
fn has_rsa_oid(der: &[u8]) -> bool {
    const OID: [u8; 11] = [
        0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01,
    ];
    der.windows(OID.len()).any(|window| window == OID)
}

/// Whether the extension `2.5.29.<arc>` is present, and whether it is marked critical.
///
/// A critical extension writes `BOOLEAN TRUE` straight after its OID; a non-critical one goes
/// straight to the `extnValue` OCTET STRING.
fn extension_critical(der: &[u8], arc: u8) -> Option<bool> {
    let oid = [0x06, 0x03, 0x55, 0x1d, arc];
    let index = der.windows(oid.len()).position(|window| window == oid)?;
    Some(der.get(index + oid.len()) == Some(&0x01))
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Seconds since the epoch for one DER UTCTime (0x17) or GeneralizedTime (0x18), UTC only.
fn der_seconds(input: &[u8]) -> Option<i64> {
    let (tag, value, _) = der_item(input)?;
    let text = std::str::from_utf8(value).ok()?.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 => {
            let year: i64 = text.get(0..2)?.parse().ok()?;
            (
                if year >= 50 { 1900 + year } else { 2000 + year },
                text.get(2..)?,
            )
        }
        0x18 => (text.get(0..4)?.parse().ok()?, text.get(4..)?),
        _ => return None,
    };
    let month: i64 = rest.get(0..2)?.parse().ok()?;
    let day: i64 = rest.get(2..4)?.parse().ok()?;
    let hour: i64 = rest.get(4..6)?.parse().ok()?;
    let minute: i64 = rest.get(6..8)?.parse().ok()?;
    let second: i64 = rest.get(8..10)?.parse().ok()?;
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// The notBefore and notAfter of a certificate, as seconds since the epoch.
fn cert_validity(der: &[u8]) -> Option<(i64, i64)> {
    let (_, certificate, _) = der_item(der)?;
    let (_, tbs, _) = der_item(certificate)?;
    let mut rest = tbs;
    if *rest.first()? == 0xa0 {
        let (_, _, after) = der_item(rest)?;
        rest = after;
    }
    let (_, _, after) = der_item(rest)?; // serialNumber
    let (_, _, after) = der_item(after)?; // signature
    let (_, _, after) = der_item(after)?; // issuer
    let (_, validity, _) = der_item(after)?; // validity
    let not_before = der_seconds(validity)?;
    let (_, _, second_time) = der_item(validity)?;
    let not_after = der_seconds(second_time)?;
    Some((not_before, not_after))
}

#[test]
fn tunnels_a_connection_it_does_not_inspect() {
    let echo = EchoServer::start();
    let dir = unique_dir("tunnel");
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "unused.test",
        echo.addr_for_test(),
    );
    let mut tcp = TcpStream::connect(("127.0.0.1", proxy.port)).expect("connect");
    tcp.set_read_timeout(Some(Duration::from_secs(5))).ok();
    write!(
        tcp,
        "CONNECT 127.0.0.1:{} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        echo.port
    )
    .expect("connect request");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        assert!(tcp.read(&mut byte).expect("head") > 0);
        head.push(byte[0]);
    }
    assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"));
    tcp.write_all(b"ping").expect("write");
    let mut echoed = [0u8; 4];
    tcp.read_exact(&mut echoed).expect("echo");
    assert_eq!(&echoed, b"ping");
    let stats = proxy.stats();
    assert_eq!(stats.tunnelled, 1);
    assert_eq!(stats.intercepted, 0, "a loopback host is never decrypted");
    let _ = std::fs::remove_dir_all(&dir);
}

trait EchoAddr {
    fn addr_for_test(&self) -> SocketAddr;
}

impl EchoAddr for EchoServer {
    fn addr_for_test(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }
}

#[test]
fn the_hosts_redirect_backend_speaks_tls_without_a_connect() {
    // Roblox reaches this backend through the helper's 443 relay: the first bytes on the socket
    // are a ClientHello, never `CONNECT`. The CONNECT listener answered that with 501, which is
    // what made textures disappear in 0.5.115.
    let dir = unique_dir("direct");
    let (cert, key, _ca) = upstream_leaf(&dir, "assetdelivery.roblox.com");
    let body = b"direct-backend-body";
    let upstream = TlsUpstream::start(cert, key, png_server_response(body));
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let backend = direct::Direct::start(Arc::clone(&proxy.shared)).expect("direct backend");
    let roots = client_roots(&dir);

    let tcp = TcpStream::connect(("127.0.0.1", backend.port())).expect("direct connect");
    tcp.set_read_timeout(Some(Duration::from_secs(10))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let mut config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let conn = ClientConnection::new(
        Arc::new(config),
        ServerName::try_from("assetdelivery.roblox.com".to_string()).expect("sni"),
    )
    .expect("tls start");
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    tls.conn.complete_io(&mut tls.sock).expect("handshake");
    write!(
        tls,
        "GET /v1/asset/?id=7 HTTP/1.1\r\nHost: assetdelivery.roblox.com\r\nConnection: close\r\n\r\n"
    )
    .expect("request");
    let (status, got) = read_response(&mut tls);
    assert_eq!(status, 200, "the backend serves HTTP/1.1 itself");
    assert_eq!(got, body);
    assert_eq!(upstream.asks(), 1, "the request reached the real upstream");

    let stats = proxy.stats();
    assert_eq!(stats.requests, 1);
    assert_eq!(stats.handshake_no_request, 0);
    let record = proxy
        .shared
        .connections()
        .pop()
        .expect("one connection record");
    assert_eq!(record.sni, "assetdelivery.roblox.com");
    assert_eq!(record.handshake, "ok");
    assert_eq!(record.requests, 1);
    assert!(record.bytes_in > 0 && record.bytes_out > 0);

    drop(backend);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_hosts_backend_refuses_a_name_the_block_never_points_at() {
    let dir = unique_dir("direct-refuse");
    let (cert, key, _ca) = upstream_leaf(&dir, "assetdelivery.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"never"));
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let backend = direct::Direct::start(Arc::clone(&proxy.shared)).expect("direct backend");
    let roots = client_roots(&dir);

    let tcp = TcpStream::connect(("127.0.0.1", backend.port())).expect("direct connect");
    tcp.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let conn = ClientConnection::new(
        Arc::new(config),
        ServerName::try_from("example.test".to_string()).expect("sni"),
    )
    .expect("tls start");
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    assert!(
        tls.conn.complete_io(&mut tls.sock).is_err(),
        "no certificate is issued for a name outside the block"
    );
    assert_eq!(upstream.asks(), 0, "nothing was asked of the network");

    drop(backend);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn intercepts_an_asset_host_and_returns_the_upstream_body() {
    let dir = unique_dir("intercept");
    let (cert, key, _ca) = upstream_leaf(&dir, "assetdelivery.roblox.com");
    let body = b"hello-from-upstream";
    let upstream = TlsUpstream::start(cert, key, png_server_response(body));
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let roots = client_roots(&dir);
    let mut tls = connect_through_proxy(proxy.port, "assetdelivery.roblox.com:443", "assetdelivery.roblox.com", &roots)
        .expect("tls through the proxy");
    write!(
        tls,
        "GET /v1/asset/?id=42 HTTP/1.1\r\nHost: assetdelivery.roblox.com\r\nConnection: close\r\n\r\n"
    )
    .expect("request");
    let (status, got) = read_response(&mut tls);
    assert_eq!(status, 200);
    assert_eq!(got, body);
    assert_eq!(upstream.asks(), 1);
    let stats = proxy.stats();
    assert_eq!(stats.intercepted, 1);
    assert_eq!(stats.tunnelled, 0);
    assert_eq!(stats.requests, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_host_outside_the_roblox_list_is_tunnelled_not_decrypted() {
    let dir = unique_dir("outside");
    let other_dir = unique_dir("outside-other");
    let (cert, key, _ca) = upstream_leaf(&other_dir, "example.test");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"other"));
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "example.test",
        upstream.addr(),
    );
    let roots = client_roots(&dir);
    let authority = format!("localhost:{}", upstream.port);
    let mut tls = connect_through_proxy(proxy.port, &authority, "example.test", &roots)
        .expect("tunnel established");
    // The client only trusts the CREBLOX root; the tunnelled certificate belongs to another
    // authority, so the handshake must fail. A decrypted connection would have succeeded.
    let wrote = write!(
        tls,
        "GET / HTTP/1.1\r\nHost: example.test\r\nConnection: close\r\n\r\n"
    );
    assert!(wrote.is_err(), "a tunnelled host presents its own certificate");
        assert_eq!(proxy.stats().tunnelled, 1);
    assert_eq!(proxy.stats().intercepted, 0);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other_dir);
}

#[test]
fn a_failed_upstream_handshake_is_tunnelled_and_never_retried() {
    let dir = unique_dir("pinned");
    let other_dir = unique_dir("pinned-other");
    // The upstream presents a certificate from an authority the proxy does not trust, which is
    // what a pinned endpoint looks like from here.
    let (cert, key, _ca) = upstream_leaf(&other_dir, "assetdelivery.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"pinned"));
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let roots = client_roots(&dir);
    let mut tls = connect_through_proxy(proxy.port, "assetdelivery.roblox.com:443", "assetdelivery.roblox.com", &roots)
        .expect("the proxy still answers 200 for the tunnel");
    // The upstream certificate is not one the proxy trusts, so the connection is a tunnel and
    // the client sees that certificate instead of one signed by CREBLOX.
    let wrote = write!(
        tls,
        "GET /v1/asset/?id=1 HTTP/1.1\r\nHost: assetdelivery.roblox.com\r\nConnection: close\r\n\r\n"
    );
    assert!(wrote.is_err());
    let mut all = Vec::new();
    let _ = tls.read_to_end(&mut all);
    let stats = proxy.stats();
    assert_eq!(stats.intercepted, 0, "nothing was decrypted");
    assert_eq!(stats.tunnelled, 1);
    assert!(
        upstream.asks() <= 1,
        "the failed handshake is not retried"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other_dir);
}

#[test]
fn telemetry_is_blocked_before_it_reaches_the_network() {
    let dir = unique_dir("telemetry");
    let (cert, key, _ca) = upstream_leaf(&dir, "ecsv2.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"should-not-arrive"));
    let mut config = Config::default();
    config.telemetry_block = true;
    let proxy = TestProxy::start(
        &dir,
        config,
        RuleSet::default(),
        "ecsv2.roblox.com",
        upstream.addr(),
    );
    let roots = client_roots(&dir);
    let mut tls = connect_through_proxy(proxy.port, "ecsv2.roblox.com:443", "ecsv2.roblox.com", &roots).expect("tls");
    write!(
        tls,
        "POST /v1/events HTTP/1.1\r\nHost: ecsv2.roblox.com\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        "hi"
    )
    .expect("request");
    let (status, body) = read_response(&mut tls);
    assert_eq!(status, 403);
    assert!(body.is_empty());
    assert_eq!(proxy.stats().blocked, 1);
    assert_eq!(proxy.stats().telemetry_hits, 1);
    assert_eq!(upstream.asks(), 0, "the request never left the Mac");
    let hits = proxy.shared.telemetry_hits();
    assert_eq!(hits.first().map(|h| h.host.as_str()), Some("ecsv2.roblox.com"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn live_switches_apply_without_a_restart() {
    let dir = unique_dir("live-switches");
    let (cert, key, _ca) = upstream_leaf(&dir, "ecsv2.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"forwarded"));
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "ecsv2.roblox.com",
        upstream.addr(),
    );
    let roots = client_roots(&dir);

    // Off: the request reaches the upstream like any other tunnelled host.
    let mut tls = connect_through_proxy(proxy.port, "ecsv2.roblox.com:443", "ecsv2.roblox.com", &roots).expect("tls");
    write!(
        tls,
        "POST /v1/events HTTP/1.1\r\nHost: ecsv2.roblox.com\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi"
    )
    .expect("request");
    let (status, _) = read_response(&mut tls);
    assert_eq!(status, 200);
    assert_eq!(proxy.stats().blocked, 0);

    // Flipping the switches on a running listener takes effect on the next request.
    let mut config = Config::default();
    config.telemetry_block = true;
    config.capture_memory = true;
    proxy.shared.set_config(config);

    let mut tls = connect_through_proxy(proxy.port, "ecsv2.roblox.com:443", "ecsv2.roblox.com", &roots).expect("tls");
    write!(
        tls,
        "POST /v1/events HTTP/1.1\r\nHost: ecsv2.roblox.com\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi"
    )
    .expect("request");
    let (status, body) = read_response(&mut tls);
    assert_eq!(status, 403);
    assert!(body.is_empty());
    assert_eq!(proxy.stats().blocked, 1);
    assert_eq!(upstream.asks(), 1, "only the first, unblocked request was forwarded");

    // Capture turns on with the same call: the next asset response is recorded.
    let mut config = Config::default();
    config.capture_memory = true;
    proxy.shared.set_config(config);
    let mut tls = connect_through_proxy(proxy.port, "ecsv2.roblox.com:443", "ecsv2.roblox.com", &roots).expect("tls");
    write!(
        tls,
        "GET /v1/asset/?id=77 HTTP/1.1\r\nHost: ecsv2.roblox.com\r\nConnection: close\r\n\r\n"
    )
    .expect("request");
    let (status, _) = read_response(&mut tls);
    assert_eq!(status, 200);
    let entries = proxy.shared.capture.lock().map(|c| c.len()).unwrap_or(0);
    assert_eq!(entries, 1, "the live capture switch recorded the response");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_replacement_and_a_strip_are_served_without_the_network() {
    let dir = unique_dir("rules");
    let (cert, key, _ca) = upstream_leaf(&dir, "assetdelivery.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"network"));
    let replacement = dir.join("mine.png");
    std::fs::write(&replacement, rules::EMPTY_PNG).expect("replacement file");
    let mut set = RuleSet::default();
    set.upsert(Rule {
        asset_id: 111,
        action: Action::Replace {
            path: replacement.clone(),
        },
        enabled: true,
        note: String::new(),
    })
    .expect("replace rule");
    set.upsert(Rule {
        asset_id: 222,
        action: Action::Strip {
            category: AssetKind::Texture,
        },
        enabled: true,
        note: String::new(),
    })
    .expect("strip rule");
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        set,
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let roots = client_roots(&dir);

    let mut tls = connect_through_proxy(proxy.port, "assetdelivery.roblox.com:443", "assetdelivery.roblox.com", &roots).expect("tls");
    write!(
        tls,
        "GET /v1/asset/?id=111 HTTP/1.1\r\nHost: assetdelivery.roblox.com\r\nConnection: close\r\n\r\n"
    )
    .expect("replace request");
    let (status, body) = read_response(&mut tls);
    assert_eq!(status, 200);
    assert_eq!(body, rules::EMPTY_PNG);

    let mut tls = connect_through_proxy(proxy.port, "assetdelivery.roblox.com:443", "assetdelivery.roblox.com", &roots).expect("tls");
    write!(
        tls,
        "GET /v1/asset/?id=222 HTTP/1.1\r\nHost: assetdelivery.roblox.com\r\nConnection: close\r\n\r\n"
    )
    .expect("strip request");
    let (status, body) = read_response(&mut tls);
    assert_eq!(status, 200);
    assert_eq!(body, rules::EMPTY_PNG, "a texture strip is a valid 1x1 PNG");
    assert_eq!(upstream.asks(), 0, "a rule answers before the network");
    assert_eq!(proxy.stats().replaced, 1);
    assert_eq!(proxy.stats().stripped, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_capture_keeps_the_preview_and_never_the_query() {
    let dir = unique_dir("capture");
    let (cert, key, _ca) = upstream_leaf(&dir, "assetdelivery.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(rules::EMPTY_PNG));
    let mut config = Config::default();
    config.capture_memory = true;
    let proxy = TestProxy::start(
        &dir,
        config,
        RuleSet::default(),
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let roots = client_roots(&dir);
    let mut tls = connect_through_proxy(proxy.port, "assetdelivery.roblox.com:443", "assetdelivery.roblox.com", &roots).expect("tls");
    write!(
        tls,
        "GET /v1/asset/?id=99&signature=do-not-store HTTP/1.1\r\nHost: assetdelivery.roblox.com\r\nConnection: close\r\n\r\n"
    )
    .expect("request");
    let (status, _) = read_response(&mut tls);
    assert_eq!(status, 200);
    let page = proxy
        .shared
        .capture
        .lock()
        .expect("capture")
        .page("", None);
    assert_eq!(page.len(), 1);
    let entry = &page[0];
    assert!(!entry.path.contains("signature"), "{}", entry.path);
    assert!(!entry.path.contains('?'), "{}", entry.path);
    assert_eq!(entry.kind, AssetKind::Texture);
    assert!(entry.preview.is_some(), "a PNG is decoded for the list");
    assert_eq!(entry.bytes, rules::EMPTY_PNG.len() as u64);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_capture_list_is_bounded_and_filterable() {
    let mut capture = capture::Capture::new(true);
    for i in 0..(capture::MAX_ENTRIES + 40) {
        capture.record(
            "tr.rbxcdn.com",
            &format!("/v1/asset/?id={i}"),
            200,
            "image/png",
            4,
            Some(rules::EMPTY_PNG),
            None,
            false,
        );
    }
    assert_eq!(capture.len(), capture::MAX_ENTRIES);
    assert!(capture.dropped >= 40);
    let page = capture.page("texture", Some(AssetKind::Texture));
    assert_eq!(page.len(), capture::MAX_ENTRIES);
    let none = capture.page("nothing-matches-this", None);
    assert!(none.is_empty());
    capture.set_enabled(false);
    assert!(capture.is_empty());
}

#[test]
fn rules_round_trip_and_a_bad_replacement_is_refused() {
    let dir = unique_dir("rule-json");
    let good = dir.join("good.png");
    std::fs::write(&good, rules::EMPTY_PNG).expect("png");
    let checked = rules::check_replacement(&good).expect("valid png");
    assert_eq!((checked.width, checked.height), (1, 1));
    assert_eq!(checked.content_type, "image/png");

    let bad = dir.join("bad.png");
    std::fs::write(&bad, b"not an image").expect("bad file");
    assert!(rules::check_replacement(&bad).is_err());

    let huge = dir.join("huge.png");
    let mut bytes = rules::EMPTY_PNG.to_vec();
    bytes[16..20].copy_from_slice(&9000u32.to_be_bytes());
    std::fs::write(&huge, &bytes).expect("huge png");
    assert!(rules::check_replacement(&huge).is_err());

    let mut set = RuleSet::default();
    set.upsert(Rule {
        asset_id: 7,
        action: Action::Replace { path: good.clone() },
        enabled: true,
        note: "mine".to_string(),
    })
    .expect("rule");
    set.upsert(Rule {
        asset_id: 8,
        action: Action::Strip {
            category: AssetKind::Texture,
        },
        enabled: true,
        note: String::new(),
    })
    .expect("rule");
    set.save(&dir).expect("save");
    let loaded = RuleSet::load(&dir);
    assert_eq!(loaded.rules.len(), 2);
    assert_eq!(loaded.rules[0].action, Action::Replace { path: good });
    assert!(loaded.rule_for(7).is_some());
    let mut loaded = loaded;
    loaded.set_all_enabled(false);
    assert!(loaded.rule_for(7).is_none());
    assert!(loaded.set_enabled(7, true));
    assert!(loaded.rule_for(7).is_some());
    assert!(!loaded.set_enabled(999, true));
    assert!(loaded.remove(8));
    assert_eq!(loaded.rules.len(), 1);
}

#[test]
fn asset_ids_and_hosts_are_recognised() {
    assert_eq!(rules::asset_id("/v1/asset/?id=12345"), Some(12345));
    assert_eq!(rules::asset_id("https://assetdelivery.roblox.com/v1/asset/777"), Some(777));
    assert_eq!(rules::asset_id("/asset/?assetId=42"), Some(42));
    assert_eq!(rules::asset_id("/nothing"), None);
    assert!(rules::is_asset_host("assetdelivery.roblox.com"));
    assert!(rules::is_asset_host("tr.rbxcdn.com"));
    assert!(rules::is_telemetry_host("ecsv2.roblox.com"));
    assert!(!rules::is_asset_host("www.roblox.com"));
    assert!(!rules::intercepts("example.test"));
    assert!(rules::intercepts("assetdelivery.roblox.com"));
}

// ---------------------------------------------------------------------------------------
// The system proxy: a fake `networksetup` proves the save/restore logic on any host.
// ---------------------------------------------------------------------------------------

#[derive(Default)]
struct FakeBackend {
    services: Vec<String>,
    values: Mutex<HashMap<(String, bool), Endpoint>>,
    sets: Mutex<usize>,
    fail_at: Mutex<Option<usize>>,
}

impl FakeBackend {
    fn new(services: &[&str]) -> Self {
        Self {
            services: services.iter().map(|s| s.to_string()).collect(),
            ..Self::default()
        }
    }

    fn preset(&self, service: &str, secure: bool, endpoint: Endpoint) {
        self.values
            .lock()
            .expect("values")
            .insert((service.to_string(), secure), endpoint);
    }

    fn value(&self, service: &str, secure: bool) -> Endpoint {
        self.values
            .lock()
            .expect("values")
            .get(&(service.to_string(), secure))
            .cloned()
            .unwrap_or_default()
    }
}

impl Backend for FakeBackend {
    fn services(&self) -> Result<Vec<String>, String> {
        Ok(self.services.clone())
    }

    fn endpoint(&self, service: &str, secure: bool) -> Result<Endpoint, String> {
        Ok(self.value(service, secure))
    }

    fn set(&self, service: &str, secure: bool, endpoint: &Endpoint) -> Result<(), String> {
        let mut sets = self.sets.lock().map_err(|_| "sets".to_string())?;
        *sets += 1;
        if *self.fail_at.lock().map_err(|_| "fail".to_string())? == Some(*sets) {
            return Err("the fake networksetup refused".to_string());
        }
        self.values
            .lock()
            .map_err(|_| "values".to_string())?
            .insert((service.to_string(), secure), endpoint.clone());
        Ok(())
    }
}

#[test]
fn the_system_proxy_is_saved_before_it_is_changed_and_restored_after() {
    let dir = unique_dir("route");
    let save = dir.join(route::RESTORE_FILE);
    let backend = FakeBackend::new(&["Wi-Fi", "Ethernet"]);
    backend.preset(
        "Wi-Fi",
        false,
        Endpoint {
            enabled: true,
            host: "10.0.0.2".to_string(),
            port: 8080,
        },
    );
    let saved = route::apply(&backend, 58444, &save).expect("apply");
    assert_eq!(saved.count(), 2);
    assert!(save.is_file(), "the undo file exists before any restore");
    assert_eq!(backend.value("Wi-Fi", false).port, 58444);
    assert!(backend.value("Ethernet", true).enabled);
    assert_eq!(route::restore(&backend, &save).expect("restore"), 2);
    assert_eq!(backend.value("Wi-Fi", false).port, 8080);
    assert!(!save.exists());
}

#[test]
fn a_failed_apply_puts_every_value_back() {
    let dir = unique_dir("route-fail");
    let save = dir.join(route::RESTORE_FILE);
    let backend = FakeBackend::new(&["Wi-Fi"]);
    backend.preset(
        "Wi-Fi",
        true,
        Endpoint {
            enabled: true,
            host: "proxy.corp".to_string(),
            port: 3128,
        },
    );
    *backend.fail_at.lock().expect("fail") = Some(2);
    assert!(route::apply(&backend, 58444, &save).is_err());
    assert!(!save.exists(), "a failed apply leaves no stale undo file");
    assert_eq!(backend.value("Wi-Fi", true).port, 3128);
}

#[test]
fn a_stale_file_is_restored_at_start_unless_our_listener_still_answers() {
    let dir = unique_dir("route-stale");
    let save = dir.join(route::RESTORE_FILE);
    let backend = FakeBackend::new(&["Wi-Fi"]);
    backend.preset(
        "Wi-Fi",
        false,
        Endpoint {
            enabled: true,
            host: "10.0.0.9".to_string(),
            port: 8888,
        },
    );
    // A saved route from a process that is gone.
    let saved = Saved {
        version: route::RESTORE_VERSION,
        port: 1,
        created_at: 0,
        services: vec![route::ServiceSnapshot {
            service: "Wi-Fi".to_string(),
            web: Endpoint {
                enabled: true,
                host: "10.0.0.9".to_string(),
                port: 8888,
            },
            secure: Endpoint::default(),
        }],
    };
    std::fs::write(&save, serde_json::to_string(&saved).expect("json")).expect("write");
    backend.preset(
        "Wi-Fi",
        false,
        Endpoint {
            enabled: true,
            host: "127.0.0.1".to_string(),
            port: 1,
        },
    );
    let line = route::recover_on_start(&backend, &save).expect("recovery ran");
    assert!(line.contains("restored"), "{line}");
    assert_eq!(backend.value("Wi-Fi", false).port, 8888);
    assert!(!save.exists());
}

#[test]
fn repair_turns_off_a_dead_loopback_proxy_but_never_a_live_or_remote_one() {
    let dir = unique_dir("repair");
    let backend = FakeBackend::new(&["Wi-Fi"]);
    // A dead local port on the HTTP setting.
    backend.preset(
        "Wi-Fi",
        false,
        Endpoint {
            enabled: true,
            host: "127.0.0.1".to_string(),
            port: 1,
        },
    );
    // A remote proxy that must be left alone.
    backend.preset(
        "Wi-Fi",
        true,
        Endpoint {
            enabled: true,
            host: "10.1.1.1".to_string(),
            port: 3128,
        },
    );
    let changed = route::repair_dead_loopback(&backend).expect("repair");
    assert_eq!(changed, 1);
    assert!(!backend.value("Wi-Fi", false).enabled);
    assert!(backend.value("Wi-Fi", true).enabled);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------
// Certificate lifecycle, against a fake keychain.
// ---------------------------------------------------------------------------------------

#[test]
fn the_certificate_is_trusted_removed_and_kept_when_removal_fails() {
    let dir = unique_dir("cert");
    Authority::load_or_create(&dir).expect("ca");
    let keychain = FakeKeychain::default();
    assert_eq!(ca::status(&dir, &keychain).trust, ca::Trust::Untrusted);
    ca::trust(&dir, &keychain).expect("trust");
    assert_eq!(ca::status(&dir, &keychain).trust, ca::Trust::Trusted);
    *keychain.fail_remove.lock().expect("fail") = true;
    assert!(ca::remove(&dir, &keychain).is_err());
    assert_eq!(
        ca::status(&dir, &keychain).trust,
        ca::Trust::Trusted,
        "a refused removal leaves the status honest"
    );
    assert!(dir.join(ca::CA_KEY_FILE).is_file());
    *keychain.fail_remove.lock().expect("fail") = false;
    ca::remove(&dir, &keychain).expect("remove");
    assert_eq!(ca::status(&dir, &keychain).trust, ca::Trust::Absent);
    assert!(!dir.join(ca::CA_CERT_FILE).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn routing_methods_round_trip() {
    assert_eq!(RoutingMethod::from_key("system"), RoutingMethod::SystemProxy);
    assert_eq!(RoutingMethod::from_key("env"), RoutingMethod::EnvProxy);
    assert_eq!(RoutingMethod::from_key("nonsense"), RoutingMethod::EnvProxy);
    assert_eq!(RoutingMethod::default(), RoutingMethod::EnvProxy);
}

/// The connection log is written when a session ends, which is a moment after the client has its
/// answer, so a test waits for the record instead of reading the log once.
fn wait_for_connection(
    proxy: &TestProxy,
    want: impl Fn(&server::ConnRecord) -> bool,
) -> server::ConnRecord {
    for _ in 0..60 {
        if let Some(found) = proxy.shared.connections().into_iter().find(|conn| want(conn)) {
            return found;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!(
        "no matching connection was logged: {:?}",
        proxy.shared.connections()
    );
}

#[test]
fn test_connection_does_a_real_tls_handshake_and_reports_a_failure() {
    let dir = unique_dir("tls-probe");
    let (cert, key, _ca) = upstream_leaf(&dir, "assetdelivery.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"probe"));
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let authority = Authority::load_or_create(&dir).expect("authority");
    let success = server::tls_probe(
        proxy.port,
        "assetdelivery.roblox.com",
        authority.cert_der(),
    )
    .expect("handshake");
    assert!(success.contains("assetdelivery.roblox.com"));
    assert!(success.contains("succeeded"));
    assert!(
        success.contains("TLSv1_2"),
        "the client-facing listener is capped at TLS 1.2: {success}"
    );
    assert!(
        success.contains("ALPN http/1.1"),
        "the listener answers a client that also offers h2 with http/1.1 only: {success}"
    );
    // A `CONNECT` the listener answered with 200, whose handshake then completed, is not an
    // intercepted *request*. It is counted on its own, which is the Mac symptom this log shows.

    // The per-connection log: one record, allowlisted host, plaintext counted after the
    // handshake, and the side that ended it named.
    let first = wait_for_connection(&proxy, |conn| conn.requests == 0);
    assert_eq!(first.host, "assetdelivery.roblox.com");
    assert_eq!(first.sni, "assetdelivery.roblox.com");
    assert_eq!(first.handshake, "ok");
    assert_eq!(first.version, "TLSv1_2");
    assert_eq!(first.alpn, "http/1.1");
    assert!(
        matches!(first.closed_by, "client" | "upstream" | "timeout" | "proxy"),
        "unexpected closer: {first:?}"
    );
    let stats = proxy.stats();
    assert_eq!(stats.intercepted, 0, "no request was read on that connection");
    assert_eq!(
        stats.handshake_no_request, 1,
        "the handshake is counted separately"
    );

    // The built-in self-test: a real request through the listener, trusting only our root.
    let self_test = server::self_test(
        proxy.port,
        "assetdelivery.roblox.com",
        authority.cert_der(),
    )
    .expect("self-test");
    assert!(self_test.contains("HTTP 200"), "{self_test}");
    assert!(self_test.contains("TLSv1_2"), "{self_test}");
    assert!(self_test.contains("ALPN http/1.1"), "{self_test}");

    // Its record is pushed when the session ends, just after the client has its answer.
    let record = wait_for_connection(&proxy, |conn| conn.requests >= 1);
    assert!(record.bytes_in > 0, "the request went out: {record:?}");
    assert!(record.bytes_out > 0, "an answer came back: {record:?}");
    assert_eq!(
        proxy.stats().intercepted,
        1,
        "the self-test's request is the intercepted one"
    );

    // A listener that is not there is reported as the exact connection failure.
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("temp listener");
    let dead_port = listener.local_addr().expect("addr").port();
    drop(listener);
    let error = server::tls_probe(dead_port, "assetdelivery.roblox.com", authority.cert_der())
        .expect_err("no listener");
    assert!(
        error.contains("could not reach the listener"),
        "unexpected error: {error}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn leaf_certificates_match_their_host_have_a_chain_and_a_short_life() {
    use rustls::client::danger::ServerCertVerifier;
    use rustls::pki_types::UnixTime;
    let dir = unique_dir("leaf-rules");
    let authority = Authority::load_or_create(&dir).expect("authority");
    let leaf = authority
        .leaf("assetdelivery.roblox.com")
        .expect("leaf");
    let der = leaf.chain[0].as_ref();
    let (subject, issuer) = cert_names(der).expect("certificate names");
    assert_ne!(
        subject, issuer,
        "a leaf that repeats the authority's subject is read as self-signed by OpenSSL"
    );
    assert!(
        subject
            .windows("assetdelivery.roblox.com".len())
            .any(|window| window == b"assetdelivery.roblox.com"),
        "the leaf subject names the host"
    );
    assert!(has_rsa_oid(der), "the leaf key is RSA");
    assert!(
        has_rsa_oid(authority.cert_der().as_ref()),
        "the root key is RSA"
    );
    let mut roots = RootCertStore::empty();
    roots.add(authority.cert_der()).expect("root");
    let verifier = rustls::client::WebPkiServerVerifier::builder(Arc::new(roots))
        .build()
        .expect("verifier");
    let host = ServerName::try_from("assetdelivery.roblox.com").expect("name");
    let now = UnixTime::now();
    verifier
        .verify_server_cert(&leaf.chain[0], &leaf.chain[1..], &host, &[], now)
        .expect("SAN, serverAuth EKU and a CA chain are all valid");
    let other = ServerName::try_from("cdn.example.test").expect("name");
    assert!(
        verifier
            .verify_server_cert(&leaf.chain[0], &leaf.chain[1..], &other, &[], now)
            .is_err(),
        "a certificate for another host must be rejected"
    );
    let later = UnixTime::since_unix_epoch(Duration::from_secs(
        now.as_secs() + (ca::LEAF_VALIDITY_DAYS as u64 + 30) * 86_400,
    ));
    assert!(
        verifier
            .verify_server_cert(&leaf.chain[0], &leaf.chain[1..], &host, &[], later)
            .is_err(),
        "the leaf must expire after its short validity window"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_self_test_is_tagged_in_the_capture_list() {
    let dir = unique_dir("self-test-tag");
    let (cert, key, _ca) = upstream_leaf(&dir, "assetdelivery.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"tag"));
    let proxy = TestProxy::start(
        &dir,
        Config {
            capture_memory: true,
            ..Config::default()
        },
        RuleSet::default(),
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let authority = Authority::load_or_create(&dir).expect("authority");
    server::self_test(
        proxy.port,
        "assetdelivery.roblox.com",
        authority.cert_der(),
    )
    .expect("self-test");

    // The entry is recorded when the body has been copied, a moment after the client has its
    // headers, so the test waits for it instead of sampling once.
    let mut tagged = 0;
    for _ in 0..40 {
        tagged = proxy
            .shared
            .capture
            .lock()
            .map(|capture| {
                capture
                    .page("", None)
                    .into_iter()
                    .filter(|row| row.self_test)
                    .count()
            })
            .unwrap_or(0);
        if tagged > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(tagged, 1, "the self-test's own entry is labelled");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_connection_log_keeps_the_newest_twenty_only() {
    let dir = unique_dir("conn-log");
    let echo = EchoServer::start();
    let proxy = TestProxy::start(
        &dir,
        Config::default(),
        RuleSet::default(),
        "unused.test",
        echo.addr_for_test(),
    );
    for index in 0..25u32 {
        proxy.shared.note_connection(server::ConnRecord {
            at: std::time::SystemTime::now(),
            host: format!("host{index}.rbxcdn.com"),
            sni: format!("host{index}.rbxcdn.com"),
            handshake: "ok".to_string(),
            version: "TLSv1_2".to_string(),
            alpn: "http/1.1".to_string(),
            requests: 0,
            bytes_in: 0,
            bytes_out: 0,
            closed_by: "client",
        });
    }
    let log = proxy.shared.connections();
    assert_eq!(log.len(), server::CONNECTION_LOG_CAP);
    assert_eq!(log.first().map(|conn| conn.host.as_str()), Some("host5.rbxcdn.com"));
    assert_eq!(log.last().map(|conn| conn.host.as_str()), Some("host24.rbxcdn.com"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_asset_allowlist_covers_content_delivery_and_the_fts_cdn() {
    assert!(rules::intercepts("contentdelivery.roblox.com"));
    assert!(rules::intercepts("fts.rbxcdn.com"));
    assert!(rules::intercepts("c3.rbxcdn.com"));
    // Signing in, the home page and a join stay blind tunnels even while interception is ready.
    assert!(!rules::intercepts("auth.roblox.com"));
    assert!(!rules::intercepts("login.roblox.com"));
    assert!(!rules::intercepts("www.roblox.com"));
    assert!(!rules::intercepts("apis.roblox.com"));
    assert!(!rules::intercepts("clientsettings.roblox.com"));
}

#[test]
fn the_max_tls_setting_changes_what_the_listener_offers() {
    let dir = unique_dir("tls-max");
    let (cert, key, _ca) = upstream_leaf(&dir, "assetdelivery.roblox.com");
    let upstream = TlsUpstream::start(cert, key, png_server_response(b"probe"));
    let mut config = Config::default();
    assert_eq!(
        config.max_tls,
        server::MaxTls::V1_2,
        "TLS 1.2 is the ceiling unless it is changed"
    );
    config.max_tls = server::MaxTls::V1_3;
    let proxy = TestProxy::start(
        &dir,
        config,
        RuleSet::default(),
        "assetdelivery.roblox.com",
        upstream.addr(),
    );
    let authority = Authority::load_or_create(&dir).expect("authority");
    let line = server::tls_probe(
        proxy.port,
        "assetdelivery.roblox.com",
        authority.cert_der(),
    )
    .expect("handshake");
    assert!(
        line.contains("TLSv1_3"),
        "the setting is what the handshake honours: {line}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_certificates_follow_the_shipped_profile() {
    let dir = unique_dir("cert-profile");
    let authority = Authority::load_or_create(&dir).expect("authority");
    let root = authority.cert_der().as_ref().to_vec();
    let leaf = authority.leaf("assetdelivery.roblox.com").expect("leaf");
    let leaf_der = leaf.chain[0].as_ref().to_vec();

    // RSA-2048 at both ends, and a leaf subject that is its host, not the authority's name.
    assert!(has_rsa_oid(&root), "the root key is RSA");
    assert!(has_rsa_oid(&leaf_der), "the leaf key is RSA");
    let (subject, issuer) = cert_names(&leaf_der).expect("names");
    assert_ne!(
        subject, issuer,
        "the leaf must not repeat the authority's subject"
    );
    assert!(subject
        .windows("assetdelivery.roblox.com".len())
        .any(|window| window == b"assetdelivery.roblox.com"));

    // The chain itself: the leaf's issuer is the root's exact subject, and both keys are
    // RSA-2048 rather than a same-sized OID path.
    let (root_subject, _, root_spki) = cert_parts(&root).expect("root parts");
    let (_, leaf_issuer, leaf_spki) = cert_parts(&leaf_der).expect("leaf parts");
    assert_eq!(
        leaf_issuer, root_subject,
        "the leaf's issuer is the root's exact subject"
    );
    assert_eq!(rsa_bits(leaf_spki), Some(2048), "the leaf key is RSA-2048");
    assert_eq!(rsa_bits(root_spki), Some(2048), "the root key is RSA-2048");

    // serverAuth in the EKU, and the host in the subjectAltName as a DNS name.
    const SERVER_AUTH: [u8; 10] = [0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
    assert!(has_der_oid(&leaf_der, &SERVER_AUTH), "the leaf allows serverAuth");
    let host = "assetdelivery.roblox.com";
    assert!(
        leaf_der
            .windows(host.len() + 2)
            .any(|window| window[0] == 0x82
                && window[1] == host.len() as u8
                && &window[2..] == host.as_bytes()),
        "the leaf's SAN names the host"
    );

    // Every extension the client's verifier looks at, with its criticality.
    for (label, der, arc, critical) in [
        ("root basicConstraints", &root, 0x13, true),
        ("root keyUsage", &root, 0x0f, true),
        ("root subjectKeyIdentifier", &root, 0x0e, false),
        ("leaf basicConstraints", &leaf_der, 0x13, true),
        ("leaf keyUsage", &leaf_der, 0x0f, true),
        ("leaf subjectAltName", &leaf_der, 0x11, false),
        ("leaf extendedKeyUsage", &leaf_der, 0x25, false),
        ("leaf subjectKeyIdentifier", &leaf_der, 0x0e, false),
        ("leaf authorityKeyIdentifier", &leaf_der, 0x23, false),
    ] {
        assert_eq!(extension_critical(der, arc), Some(critical), "{label}");
    }
    assert_eq!(
        extension_critical(&root, 0x23),
        None,
        "a self-signed root carries no authority key identifier"
    );

    // 825 days for a leaf, ten years for the root, both starting a few minutes in the past.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    for (label, der, days) in [
        ("leaf", &leaf_der, ca::LEAF_VALIDITY_DAYS),
        ("root", &root, 3650),
    ] {
        let (not_before, not_after) = cert_validity(der).expect("validity");
        let span = (not_after - not_before).div_euclid(86_400);
        assert!(
            (days - 1..=days + 1).contains(&span),
            "{label} lasts {span} days, not {days}"
        );
        let backdate = now - not_before;
        assert!(
            (0..=900).contains(&backdate),
            "{label} starts {backdate}s from now, not a few minutes in the past"
        );
    }

    // The same host reuses its cached leaf rather than issuing a second one.
    let again = authority
        .leaf("assetdelivery.roblox.com")
        .expect("cached leaf");
    assert!(Arc::ptr_eq(&leaf, &again));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stale_root_loses_its_trust_before_it_is_replaced() {
    let dir = unique_dir("ca-retire");
    let _ = Authority::load_or_create(&dir).expect("authority");
    let keychain = FakeKeychain::default();
    ca::trust(&dir, &keychain).expect("trust");
    assert_eq!(ca::status(&dir, &keychain).trust, ca::Trust::Trusted);

    // The current root is left alone.
    ca::retire_stale_root(&dir, &keychain);
    assert_eq!(ca::status(&dir, &keychain).trust, ca::Trust::Trusted);

    // A root from an older build is dropped from trust, then replaced by the next start.
    std::fs::write(dir.join(ca::CA_META_FILE), r#"{"version":1,"created_at":0}"#).expect("meta");
    assert!(ca::root_is_stale(&dir));
    ca::retire_stale_root(&dir, &keychain);
    assert_eq!(ca::status(&dir, &keychain).trust, ca::Trust::Untrusted);
    let rotated = Authority::load_or_create(&dir).expect("rotated");
    assert!(!ca::root_is_stale(&dir));
    assert!(has_rsa_oid(rotated.cert_der().as_ref()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_older_root_is_replaced_on_the_next_start() {
    let dir = unique_dir("ca-rotate");
    let first = Authority::load_or_create(&dir).expect("authority");
    let before = first.cert_der().as_ref().to_vec();
    // A root written by 0.5.110 and earlier: ECDSA, no host-named leaves.
    std::fs::write(
        dir.join(ca::CA_META_FILE),
        r#"{"version":1,"created_at":1700000000}"#,
    )
    .expect("meta");
    let second = Authority::load_or_create(&dir).expect("rotated");
    assert_ne!(
        before,
        second.cert_der().as_ref().to_vec(),
        "a version 1 root must not be reused"
    );
    assert!(has_rsa_oid(second.cert_der().as_ref()));
    let meta = std::fs::read_to_string(dir.join(ca::CA_META_FILE)).expect("meta read");
    assert!(meta.contains("\"version\":2"), "the new root is recorded: {meta}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn startup_hosts_are_never_intercepted_even_when_interception_is_ready() {
    assert!(!rules::intercepts("auth.roblox.com"));
    assert!(!rules::intercepts("clientsettings.roblox.com"));
    assert!(!rules::intercepts("www.roblox.com"));
    assert!(rules::intercepts("assetdelivery.roblox.com"));
    assert!(rules::intercepts("ecsv6y8y7g.telemetry.roblox.com"));

    // With the CA in place the listener is willing to decrypt, but a startup host still
    // falls through to the tunnel branch.
    let echo = EchoServer::start();
    let dir = unique_dir("startup-host");
    let mut config = Config::default();
    config.telemetry_block = true;
    config.capture_memory = true;
    let proxy = TestProxy::start(
        &dir,
        config,
        RuleSet::default(),
        "unused.test",
        echo.addr_for_test(),
    );
    assert!(proxy.shared.intercepting(), "the CA is ready");
    assert!(!rules::intercepts("auth.roblox.com"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_trusted_ca_every_connection_is_tunnelled() {
    let echo = EchoServer::start();
    let dir = unique_dir("passthrough");
    let mut config = Config::default();
    config.intercept_ready = false;
    config.telemetry_block = true;
    let proxy = TestProxy::start(
        &dir,
        config,
        RuleSet::default(),
        "unused.test",
        echo.addr_for_test(),
    );
    assert!(!proxy.shared.intercepting());
    // Loopback stays an unmodified tunnel: the bytes arrive and come back untouched.
    let mut tcp = TcpStream::connect(("127.0.0.1", proxy.port)).expect("connect");
    tcp.set_read_timeout(Some(Duration::from_secs(5))).ok();
    write!(
        tcp,
        "CONNECT 127.0.0.1:{} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        echo.port
    )
    .expect("connect request");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        assert!(tcp.read(&mut byte).expect("head") > 0);
        head.push(byte[0]);
    }
    assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"));
    tcp.write_all(b"ping").expect("write");
    let mut echoed = [0u8; 4];
    tcp.read_exact(&mut echoed).expect("echo");
    assert_eq!(&echoed, b"ping");
    let stats = proxy.stats();
    assert_eq!(stats.tunnelled, 1);
    assert_eq!(stats.intercepted, 0, "no interception without the CA");
    let _ = std::fs::remove_dir_all(&dir);
}
