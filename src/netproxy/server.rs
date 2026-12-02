//! The loopback listener: `CONNECT` tunnels, and TLS termination for Roblox asset hosts only.
//!
//! The order of operations is what makes this safe to leave enabled:
//!
//! 1. Every `CONNECT` is answered only after the next hop is known to work.
//! 2. A host this build does not recognise is tunnelled byte for byte; nothing is inspected.
//! 3. For a Roblox host the upstream TLS handshake is completed *first*. If it fails for any
//!    reason (a pinned certificate, a corporate proxy, an unexpected protocol) the request is
//!    tunnelled instead - once, with no retry and no downgrade - so a proxy bug can never break
//!    a game, only leave it uninspected.
//! 4. Every read and write has a timeout and a size cap. There is no unbounded buffer.
//!
//! The listener only exists while the master switch is on: [`start`] is called from
//! `Controller::ensure_running`, which nothing calls when the feature is off.

use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection};

use crate::netproxy::upstream::Upstreams;
use crate::netproxy::{assetmap, ca, capture, http, rules};

/// Concurrent client connections. A 2012 MacBook Pro with 8 GB does not need more; extra
/// connections are closed immediately instead of becoming threads nobody can afford.
pub const MAX_CONNECTIONS: usize = 24;
/// Idle tunnel lifetime. Asset traffic is request/response; a tunnel quiet for a minute is dead.
const TUNNEL_IDLE: Duration = Duration::from_secs(60);
const HEAD_TIMEOUT: Duration = Duration::from_secs(12);
/// Response bodies larger than this are streamed but not copied into the capture list.
const CAPTURE_COPY_CAP: usize = 2 * 1024 * 1024;

/// The highest TLS version the interception listener offers a client.
///
/// TLS 1.2 is the default because that is what the Roblox client's bundled TLS stack negotiates;
/// the ceiling is a setting rather than a literal so a future client can be met without editing
/// the handshake, and Copy diagnostics reports the value actually in force.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaxTls {
    #[default]
    V1_2,
    V1_3,
}

impl MaxTls {
    pub fn label(self) -> &'static str {
        match self {
            Self::V1_2 => "TLS 1.2",
            Self::V1_3 => "TLS 1.3",
        }
    }

    /// The value stored in `settings.json`.
    pub fn key(self) -> &'static str {
        match self {
            Self::V1_2 => "1.2",
            Self::V1_3 => "1.3",
        }
    }

    /// Reads that value. Anything unrecognised is TLS 1.2, so a hand-edited settings file can
    /// never raise the ceiling by accident.
    pub fn from_key(key: &str) -> Self {
        if key.trim() == Self::V1_3.key() {
            Self::V1_3
        } else {
            Self::V1_2
        }
    }
}

/// What the user turned on. Changing any of these restarts the listener from the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub port: u16,
    pub telemetry_block: bool,
    pub capture_memory: bool,
    pub capture_disk: bool,
    /// The highest TLS version offered on the client-facing side of an intercepted connection.
    pub max_tls: MaxTls,
    /// Roblox's own CA files carry the CREBLOX root. Without that, an intercepted handshake is
    /// rejected by the client, so the listener tunnels everything instead of breaking startup.
    /// The loopback tests set this explicitly; the app computes it from the bundle status.
    pub intercept_ready: bool,
    /// Real addresses for the hosts a hosts-file redirect points at this Mac, captured before
    /// the block was planted so the proxy's own connections cannot loop back to itself.
    pub upstream: Upstreams,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: rules::DEFAULT_PORT,
            telemetry_block: false,
            capture_memory: false,
            capture_disk: false,
            max_tls: MaxTls::default(),
            intercept_ready: true,
            upstream: Upstreams::default(),
        }
    }
}

/// One intercepted host whose TLS handshake the client aborted, with the exact alert. A reset
/// with no alert arrives as the rustls/io message (for example "peer closed connection").
#[derive(Clone, Debug, Default)]
pub struct TlsFailure {
    pub host: String,
    pub count: u64,
    pub last: String,
}

/// Counters and the last failure. Copied into the Settings card once per frame.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub listening: bool,
    pub requests: u64,
    pub tunnelled: u64,
    /// Connections that got as far as a decrypted HTTP request. A `CONNECT` that completed the
    /// handshake and then went quiet is *not* counted here.
    pub intercepted: u64,
    /// Intercepted connections whose TLS handshake finished but which never sent a request.
    /// Roblox resetting this way is what the per-connection log investigates.
    pub handshake_no_request: u64,
    pub blocked: u64,
    pub replaced: u64,
    pub stripped: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub telemetry_hits: u64,
    /// `gamejoin.roblox.com` connections and bytes. The join API is tunnelled, never decrypted;
    /// a non-zero count is proof the join traffic reached the listener.
    pub gamejoin_connections: u64,
    pub gamejoin_bytes: u64,
    pub last_traffic: Option<SystemTime>,
    pub last_error: Option<String>,
    pub last_error_at: Option<SystemTime>,
    /// Capped at 16 hosts; counts keep going.
    pub tls_failures: Vec<TlsFailure>,
}

/// How many intercepted connections Copy diagnostics keeps. Recent ones only: the point is to
/// see the last launch, not to build a history of the machine's traffic.
pub const CONNECTION_LOG_CAP: usize = 20;

/// One intercepted connection, for Copy diagnostics.
///
/// Everything here is a number or a name from the interception allowlist. No address, URI, query
/// string, cookie or body is ever copied into a record, and rustls' error text passes through
/// [`redact`] like every other diagnostic string.
#[derive(Clone, Debug)]
pub struct ConnRecord {
    pub at: SystemTime,
    /// The `CONNECT` target, recorded only when it is an allowlisted host.
    pub host: String,
    /// The name in the client's ClientHello, under the same rule.
    pub sni: String,
    /// `ok`, or the rustls error with the alert it carries.
    pub handshake: String,
    pub version: String,
    pub alpn: String,
    pub requests: u64,
    /// Plaintext moved after the handshake finished.
    pub bytes_in: u64,
    pub bytes_out: u64,
    /// The side that ended the session: `client`, `upstream`, `timeout` or `proxy`.
    pub closed_by: &'static str,
}

/// What one served connection did, filled in by [`serve`].
#[derive(Clone, Debug)]
pub struct SessionOutcome {
    pub requests: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub closed_by: &'static str,
}

impl Default for SessionOutcome {
    fn default() -> Self {
        Self {
            requests: 0,
            bytes_in: 0,
            bytes_out: 0,
            closed_by: "client",
        }
    }
}

/// The name a diagnostic may print: an allowlisted host, or a placeholder for anything else.
pub(crate) fn loggable(host: &str) -> String {
    let host = host.trim_end_matches('.');
    if rules::intercepts(host) {
        host.to_ascii_lowercase()
    } else {
        "(not allowlisted)".to_string()
    }
}

/// The client half of one intercepted connection, counting the plaintext that passes.
///
/// The counters start at zero when the handshake has finished, which is what Copy diagnostics
/// reports as "bytes after handshake": evidence that a connection carried traffic rather than
/// only completing a handshake and stopping.
pub(crate) struct ClientStream {
    tls: rustls::StreamOwned<ServerConnection, TcpStream>,
    bytes_in: u64,
    bytes_out: u64,
}

impl ClientStream {
    pub(crate) fn new(tls: rustls::StreamOwned<ServerConnection, TcpStream>) -> Self {
        Self {
            tls,
            bytes_in: 0,
            bytes_out: 0,
        }
    }
}

impl Read for ClientStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.tls.read(buf)?;
        self.bytes_in = self.bytes_in.saturating_add(n as u64);
        Ok(n)
    }
}

impl Write for ClientStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.tls.write(buf)?;
        self.bytes_out = self.bytes_out.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tls.flush()
    }
}

type ClientReader = BufReader<ClientStream>;

/// The next hop. A trait so the loopback tests can point a Roblox host at a local TLS server,
/// and so a future Fleasion hand-off has one place to change the next hop.
pub trait Dialer: Send + Sync {
    fn dial(&self, host: &str, port: u16) -> io::Result<TcpStream>;
    /// The next hops captured before a hosts redirect. A test dialer keeps its own answers.
    fn set_upstream(&self, _upstream: Upstreams) {}
}

/// The real network: resolve and connect, or use the address captured before a redirect.
pub struct SystemDialer {
    upstream: Mutex<Upstreams>,
}

impl SystemDialer {
    pub fn new() -> Self {
        Self::with_upstream(Upstreams::default())
    }

    pub fn with_upstream(upstream: Upstreams) -> Self {
        Self {
            upstream: Mutex::new(upstream),
        }
    }
}

impl Default for SystemDialer {
    fn default() -> Self {
        Self::new()
    }
}

impl Dialer for SystemDialer {
    fn dial(&self, host: &str, port: u16) -> io::Result<TcpStream> {
        // The captured address wins: after a hosts redirect, resolving this name again returns
        // 127.0.0.1 and would dial ourselves.
        let captured = self
            .upstream
            .lock()
            .ok()
            .and_then(|upstream| upstream.get(host, port));
        match captured {
            Some(addr) => connect_addrs(std::iter::once(addr)),
            None => dial(host, port),
        }
    }

    fn set_upstream(&self, upstream: Upstreams) {
        if let Ok(mut slot) = self.upstream.lock() {
            *slot = upstream;
        }
    }
}

/// A blocked telemetry host, with how often it was asked for.
#[derive(Clone, Debug, Default)]
pub struct TelemetryHit {
    pub host: String,
    pub count: u64,
}

/// Shared by the accept loop, every connection worker and the UI.
pub struct Shared {
    pub ca: Arc<ca::Authority>,
    pub data_dir: PathBuf,
    /// Public roots for the upstream leg. A test adds its own CA; production trusts the web.
    pub roots: Arc<RootCertStore>,
    pub dialer: Arc<dyn Dialer>,
    pub config: Mutex<Config>,
    pub stats: Mutex<Stats>,
    pub capture: Mutex<capture::Capture>,
    pub rules: Mutex<rules::RuleSet>,
    pub telemetry: Mutex<Vec<TelemetryHit>>,
    /// Asset ids learned from batch answers, matched to the CDN paths they name.
    pub asset_map: Mutex<assetmap::AssetMap>,
    /// The newest [`CONNECTION_LOG_CAP`] intercepted connections. Replaced wholesale on a start,
    /// so the counters and the log always describe the same run.
    pub connections: Mutex<VecDeque<ConnRecord>>,
    pub stop: AtomicBool,
    /// Called when the direct backend cannot serve a redirected host. The redirect sets it to
    /// tell the root relay to bypass that host for a minute; nothing else uses it.
    host_failure: Mutex<Option<Arc<dyn Fn(&str) + Send + Sync>>>,
}

impl Shared {
    pub fn new(
        ca: Arc<ca::Authority>,
        data_dir: PathBuf,
        config: Config,
        rules: rules::RuleSet,
    ) -> Self {
        // Read before `config` moves into the listener: this is the redirect's next hop.
        let dialer = Arc::new(SystemDialer::with_upstream(config.upstream.clone()));
        Self::with_network(
            ca,
            data_dir,
            config,
            rules,
            Arc::new(root_store()),
            dialer,
        )
    }

    /// The same listener against an explicit next hop and trust store: used by the loopback
    /// tests, which cannot resolve or trust the real asset hosts.
    pub fn with_network(
        ca: Arc<ca::Authority>,
        data_dir: PathBuf,
        config: Config,
        rules: rules::RuleSet,
        roots: Arc<RootCertStore>,
        dialer: Arc<dyn Dialer>,
    ) -> Self {
        let capture = capture::Capture::new(config.capture_memory);
        Self {
            ca,
            data_dir,
            roots,
            dialer,
            config: Mutex::new(config),
            stats: Mutex::new(Stats::default()),
            capture: Mutex::new(capture),
            rules: Mutex::new(rules),
            telemetry: Mutex::new(Vec::new()),
            asset_map: Mutex::new(assetmap::AssetMap::new()),
            connections: Mutex::new(VecDeque::new()),
            stop: AtomicBool::new(false),
            host_failure: Mutex::new(None),
        }
    }

    /// Points the backend's failure reports at `hook`. The redirect installs one that asks the
    /// helper to bypass the host.
    pub fn set_host_failure_hook(&self, hook: Arc<dyn Fn(&str) + Send + Sync>) {
        if let Ok(mut slot) = self.host_failure.lock() {
            *slot = Some(hook);
        }
    }

    /// This host cannot be served: let the redirect bypass it. Safe to call from a connection
    /// thread; the hook is short (one helper command) and its own failure is ignored.
    pub fn note_host_failure(&self, host: &str) {
        let hook = self
            .host_failure
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        if let Some(hook) = hook {
            hook(host);
        }
    }

    pub fn config(&self) -> Config {
        self.config
            .lock()
            .map(|c| c.clone())
            .unwrap_or_default()
    }

    /// Live changes that do not need a new listener: the switches and the rule list.
    pub fn set_config(&self, config: Config) {
        if let Ok(mut current) = self.config.lock() {
            *current = config.clone();
        }
        if let Ok(mut capture) = self.capture.lock() {
            capture.set_enabled(config.capture_memory);
        }
    }

    pub fn stats(&self) -> Stats {
        self.stats.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Keeps the newest [`CONNECTION_LOG_CAP`] connections for Copy diagnostics.
    pub fn note_connection(&self, record: ConnRecord) {
        if let Ok(mut log) = self.connections.lock() {
            while log.len() >= CONNECTION_LOG_CAP {
                log.pop_front();
            }
            log.push_back(record);
        }
    }

    pub fn connections(&self) -> Vec<ConnRecord> {
        self.connections
            .lock()
            .map(|log| log.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Whether this listener may decrypt anything right now. Passthrough is the safe default:
    /// without the CA inside Roblox's own files, every `CONNECT` stays a blind tunnel and a
    /// launch behaves exactly like a normal one.
    pub fn intercepting(&self) -> bool {
        self.config().intercept_ready
    }

    pub fn error(&self, message: impl Into<String>) {
        let message = redact(&message.into());
        if let Ok(mut stats) = self.stats.lock() {
            stats.last_error = Some(message);
            stats.last_error_at = Some(SystemTime::now());
        }
    }

    fn note_traffic(&self) {
        if let Ok(mut stats) = self.stats.lock() {
            stats.last_traffic = Some(SystemTime::now());
        }
    }

    /// Records the client's TLS alert for one intercepted host, so the Settings card and Copy
    /// diagnostics can name it instead of only showing "0 bytes".
    fn note_tls_failure(&self, host: &str, detail: &str) {
        let detail = redact(detail);
        if let Ok(mut stats) = self.stats.lock() {
            if let Some(entry) = stats
                .tls_failures
                .iter_mut()
                .find(|entry| entry.host == host)
            {
                entry.count = entry.count.saturating_add(1);
                entry.last = detail.clone();
            } else if stats.tls_failures.len() < 16 {
                stats.tls_failures.push(TlsFailure {
                    host: host.to_string(),
                    count: 1,
                    last: detail.clone(),
                });
            }
            stats.last_error = Some(format!("TLS with {host} failed: {detail}"));
            stats.last_error_at = Some(SystemTime::now());
        }
    }

    fn note_telemetry(&self, host: &str) {
        if let Ok(mut list) = self.telemetry.lock() {
            if let Some(hit) = list.iter_mut().find(|h| h.host.eq_ignore_ascii_case(host)) {
                hit.count = hit.count.saturating_add(1);
            } else if list.len() < 32 {
                list.push(TelemetryHit {
                    host: host.to_string(),
                    count: 1,
                });
            }
            list.sort_by(|a, b| b.count.cmp(&a.count));
        }
    }

    pub fn telemetry_hits(&self) -> Vec<TelemetryHit> {
        self.telemetry
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default()
    }
}

/// The one host Test connection asks the proxy for.
/// Marks a request made by CREBLOX's own self-test, so its capture entry says so.
pub const SELF_TEST_HEADER: &str = "x-creblox-self-test";

pub const TEST_HOST: &str = "assetdelivery.roblox.com";

/// Opens a `CONNECT` tunnel and hands back the raw socket once the listener answered `200`.
fn open_tunnel(port: u16, host: &str) -> Result<TcpStream, String> {
    use std::io::{BufRead, Write};
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("could not reach the listener: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok();
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .ok();
    let mut stream = stream;
    write!(
        stream,
        "CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\nProxy-Connection: keep-alive\r\n\r\n"
    )
    .map_err(|e| format!("could not ask the listener for {host}: {e}"))?;
    let mut reader = std::io::BufReader::new(stream);
    let mut status = String::new();
    reader
        .read_line(&mut status)
        .map_err(|e| format!("the listener did not answer: {e}"))?;
    if status.split_whitespace().nth(1) != Some("200") {
        return Err(format!("the listener answered: {}", status.trim()));
    }
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) if line == "\r\n" || line == "\n" => break,
            Ok(_) => {}
            Err(e) => return Err(format!("the listener's answer was cut off: {e}")),
        }
    }
    Ok(reader.into_inner())
}

/// Runs a real TLS handshake through the listener and reports the exact failure when it breaks.
///
/// The certificate the proxy presents is verified against `root` with the same rules Roblox uses:
/// SAN matching the host, serverAuth EKU, a chain to the root and a current validity window. A
/// handshake that fails here is the failure the game would see, including the alert type.
pub fn tls_probe(
    port: u16,
    host: &str,
    root: rustls::pki_types::CertificateDer<'static>,
) -> Result<String, String> {
    let stream = open_tunnel(port, host)?;
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(root)
        .map_err(|e| format!("could not trust the proxy certificate: {e}"))?;
    let mut config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    // Offer both what a browser-shaped client would and the one this listener promises, so the
    // probe proves which the listener actually selected.
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|e| format!("{host} is not a valid TLS name: {e}"))?;
    let connection = rustls::ClientConnection::new(std::sync::Arc::new(config), name)
        .map_err(|e| format!("could not start TLS: {e}"))?;
    let mut tls = rustls::StreamOwned::new(connection, stream);
    match tls.conn.complete_io(&mut tls.sock) {
        Ok(_) => {
            let bytes = tls
                .conn
                .peer_certificates()
                .and_then(|chain| chain.first())
                .map(|cert| cert.len())
                .unwrap_or(0);
            let version = tls
                .conn
                .protocol_version()
                .map(|v| format!("{v:?}"))
                .unwrap_or_else(|| "version unknown".to_string());
            let alpn = tls
                .conn
                .alpn_protocol()
                .map(|p| String::from_utf8_lossy(p).to_string())
                .unwrap_or_else(|| "none".to_string());
            Ok(format!(
                "TLS handshake with {host} succeeded ({version}, ALPN {alpn}, leaf {bytes} bytes, chain trusted for the host)."
            ))
        }
        Err(e) => {
            let detail = format!("{e:?}");
            Err(format!("TLS handshake with {host} failed: {e} [{detail}]"))
        }
    }
}

/// A real request through the listener, from a client that trusts **only** this machine's root.
///
/// The `CONNECT`, the handshake, the leaf and one `GET /` all have to work for this to pass, so
/// the line Copy diagnostics prints is evidence about the whole path rather than about a
/// certificate alone. Nothing from the answer is stored, and the request carries no identity.
pub fn self_test(port: u16, host: &str, root: rustls::pki_types::CertificateDer<'static>) -> Result<String, String> {
    use std::io::Write;
    let stream = open_tunnel(port, host)?;
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(root)
        .map_err(|e| format!("could not trust the proxy certificate: {e}"))?;
    let mut config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let name = ServerName::try_from(host.to_string())
        .map_err(|e| format!("{host} is not a valid TLS name: {e}"))?;
    let conn = ClientConnection::new(std::sync::Arc::new(config), name)
        .map_err(|e| format!("could not start TLS: {e}"))?;
    let mut tls = rustls::StreamOwned::new(conn, stream);
    tls.conn
        .complete_io(&mut tls.sock)
        .map_err(|e| format!("TLS handshake failed: {e} [{e:?}]"))?;
    let version = tls
        .conn
        .protocol_version()
        .map(|v| format!("{v:?}"))
        .unwrap_or_else(|| "unknown".to_string());
    let alpn = tls
        .conn
        .alpn_protocol()
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .unwrap_or_else(|| "none".to_string());
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {host}\r\n{SELF_TEST_HEADER}: 1\r\nConnection: close\r\n\r\n"
    );
    tls.write_all(request.as_bytes())
        .map_err(|e| format!("could not send the request: {e}"))?;
    tls.flush().ok();
    let mut response = Vec::new();
    let mut buf = [0u8; 4096];
    while response.len() < 64 * 1024 {
        match tls.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                response.extend_from_slice(&buf[..n]);
                if response.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                break
            }
            Err(e) => return Err(format!("the answer ended early: {e}")),
        }
    }
    let head = String::from_utf8_lossy(&response);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "no HTTP status line came back".to_string())?;
    Ok(format!(
        "HTTP {status} from {host} over {version}, ALPN {alpn}, {} bytes back",
        response.len()
    ))
}

/// Replaces anything that looks like an address with a placeholder, so `log.txt` never holds
/// one, and drops the query from any URL in a message (it can carry a signature).
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for token in text.split_inclusive(' ') {
        let trimmed = token.trim_end_matches(|c: char| c.is_whitespace());
        let trailing = &token[trimmed.len()..];
        let candidate = trimmed.split(['?', ',', ';', ')']).next().unwrap_or(trimmed);
        let is_v4 = {
            let parts: Vec<&str> = candidate.split('.').collect();
            parts.len() == 4
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
        };
        if is_v4 {
            out.push_str("[ip]");
            out.push_str(trailing);
        } else if trimmed.contains('?') && trimmed.contains("://") {
            out.push_str(trimmed.split('?').next().unwrap_or(trimmed));
            out.push_str(trailing);
        } else {
            out.push_str(token);
        }
    }
    out
}

/// Binds the loopback port. Called on the UI thread: a bind is immediate and either works or
/// reports why, which the Settings card shows instead of a spinner.
pub fn bind(port: u16) -> Result<TcpListener, String> {
    if port == 0 {
        return Err("the proxy port is not set".to_string());
    }
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
        .map_err(|e| format!("could not listen on 127.0.0.1:{port}: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("could not configure the listener: {e}"))?;
    Ok(listener)
}

/// Accepts connections until `stop` is set. One thread, no work at all while blocked.
pub fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    let slots = Arc::new(AtomicUsize::new(0));
    while !shared.stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _addr)) => {
                let _ = stream.set_nonblocking(false);
                if slots.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    // Closing is the honest answer: a queued connection would only add latency.
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                slots.fetch_add(1, Ordering::Relaxed);
                let shared = Arc::clone(&shared);
                let worker_slots = Arc::clone(&slots);
                let spawned = thread::Builder::new()
                    .name("creblox-proxy".to_string())
                    .spawn(move || {
                        handle(stream, &shared);
                        worker_slots.fetch_sub(1, Ordering::Relaxed);
                    });
                if spawned.is_err() {
                    slots.fetch_sub(1, Ordering::Relaxed);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                shared.error(format!("the listener stopped accepting: {e}"));
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
    if let Ok(mut stats) = shared.stats.lock() {
        stats.listening = false;
    }
}

fn handle(stream: TcpStream, shared: &Arc<Shared>) {
    let _ = stream.set_read_timeout(Some(HEAD_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HEAD_TIMEOUT));
    let mut stream = stream;
    let head = match read_connect_head(&mut stream) {
        Ok(Some(head)) => head,
        Ok(None) => return,
        Err(e) => {
            shared.error(format!("could not read the proxy request: {e}"));
            let _ = respond_status(&mut stream, 400, "Bad Request");
            return;
        }
    };
    if !head.method().eq_ignore_ascii_case("CONNECT") {
        let _ = respond_status(&mut stream, 501, "Not Implemented");
        return;
    }
    let Some((host, port)) = split_authority(head.target()) else {
        let _ = respond_status(&mut stream, 400, "Bad Request");
        return;
    };
    shared.note_traffic();

    // Fail open: no interception while the CA is not inside Roblox's own files, or while no
    // feature needs it, and never for startup hosts. A blind tunnel is always correct.
    if !shared.intercepting() || !rules::intercepts(&host) {
        pass_through(stream, &host, port, shared);
        return;
    }

    // Roblox asset or telemetry host from here on. The upstream has to answer TLS before a
    // single byte is decrypted; otherwise this is a tunnel and nothing else.
    let upstream = match upstream_tls(&host, port, shared) {
        Ok(upstream) => upstream,
        Err(reason) => {
            let detail = format!("{host} was not intercepted: {reason}");
            shared.error(format!("proxy: {detail}"));
            crate::auth::log(&format!("proxy: {detail}"));
            pass_through(stream, &host, port, shared);
            return;
        }
    };
    let leaf = match shared.ca.leaf(&host) {
        Ok(leaf) => leaf,
        Err(e) => {
            shared.error(format!("could not issue a certificate for {host}: {e}"));
            pass_through(stream, &host, port, shared);
            return;
        }
    };
    // One version to reason about: the client half of this hop is capped at the configured
    // maximum (TLS 1.2 by default), which is what the Roblox client's bundled TLS stack
    // negotiates, so a handshake cannot land on a version that stack has not been exercised
    // against. Copy diagnostics reports the value in force.
    let max_tls = shared.config().max_tls;
    let versions: &[&rustls::SupportedProtocolVersion] = match max_tls {
        MaxTls::V1_2 => &[&rustls::version::TLS12],
        MaxTls::V1_3 => &[&rustls::version::TLS13],
    };
    let builder = match ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(versions)
    {
        Ok(builder) => builder,
        Err(e) => {
            shared.error(format!("could not cap TLS at {}: {e}", max_tls.label()));
            pass_through(stream, &host, port, shared);
            return;
        }
    };
    let mut config = match builder
        .with_no_client_auth()
        .with_single_cert(leaf.chain.clone(), leaf.key.clone_key())
    {
        Ok(config) => config,
        Err(e) => {
            shared.error(format!("could not prepare TLS for {host}: {e}"));
            pass_through(stream, &host, port, shared);
            return;
        }
    };
    // HTTP/1.1 only. The client speaks HTTP/1.1 through these hosts, and advertising h2 would
    // promise a framing this listener does not implement.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let Ok(conn) = ServerConnection::new(Arc::new(config)) else {
        pass_through(stream, &host, port, shared);
        return;
    };
    if write_all(&mut stream, b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err() {
        return;
    }
    let mut tls = rustls::StreamOwned::new(conn, stream);
    // Finish the handshake here so a rejection is recorded with its alert type instead of
    // surfacing later as a generic HTTP read error.
    if let Err(error) = tls.conn.complete_io(&mut tls.sock) {
        let text = format!("{error}");
        shared.note_tls_failure(&host, &text);
        shared.note_connection(ConnRecord {
            at: SystemTime::now(),
            host: loggable(&host),
            sni: tls
                .conn
                .server_name()
                .map(loggable)
                .unwrap_or_else(|| "(none)".to_string()),
            handshake: redact(&format!("{error} [{error:?}]")),
            version: tls
                .conn
                .protocol_version()
                .map(|v| format!("{v:?}"))
                .unwrap_or_else(|| "none".to_string()),
            alpn: "none".to_string(),
            requests: 0,
            bytes_in: 0,
            bytes_out: 0,
            closed_by: if text.contains("timed out") {
                "timeout"
            } else {
                "client"
            },
        });
        return;
    }
    let mut record = ConnRecord {
        at: SystemTime::now(),
        host: loggable(&host),
        sni: tls
            .conn
            .server_name()
            .map(loggable)
            .unwrap_or_else(|| "(none)".to_string()),
        handshake: "ok".to_string(),
        version: tls
            .conn
            .protocol_version()
            .map(|v| format!("{v:?}"))
            .unwrap_or_else(|| "none".to_string()),
        alpn: tls
            .conn
            .alpn_protocol()
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .unwrap_or_else(|| "none".to_string()),
        requests: 0,
        bytes_in: 0,
        bytes_out: 0,
        closed_by: "client",
    };
    if let Ok(outcome) = serve(
        &host,
        port,
        ClientStream::new(tls),
        Some(upstream),
        shared,
    ) {
        record.requests = outcome.requests;
        record.bytes_in = outcome.bytes_in;
        record.bytes_out = outcome.bytes_out;
        record.closed_by = outcome.closed_by;
    }
    if record.handshake == "ok" && record.requests == 0 {
        if let Ok(mut stats) = shared.stats.lock() {
            stats.handshake_no_request = stats.handshake_no_request.saturating_add(1);
        }
    }
    shared.note_connection(record);
}

/// A blind tunnel: dial the real host, answer `200`, and copy bytes both ways untouched.
/// This is the normal path while interception is off and for every startup host.
fn pass_through(mut stream: TcpStream, host: &str, port: u16, shared: &Arc<Shared>) {
    let upstream = match shared.dialer.dial(host, port) {
        Ok(upstream) => upstream,
        Err(error) => {
            shared.error(format!("could not reach {host}: {error}"));
            let _ = respond_status(&mut stream, 502, "Bad Gateway");
            return;
        }
    };
    if write_all(&mut stream, b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err() {
        return;
    }
    if let Ok(mut stats) = shared.stats.lock() {
        stats.tunnelled = stats.tunnelled.saturating_add(1);
    }
    let (sent, received) = tunnel(stream, upstream).unwrap_or((0, 0));
    if host.eq_ignore_ascii_case(rules::GAMEJOIN_HOST) {
        if let Ok(mut stats) = shared.stats.lock() {
            stats.gamejoin_connections = stats.gamejoin_connections.saturating_add(1);
            stats.gamejoin_bytes = stats.gamejoin_bytes.saturating_add(sent + received);
        }
    }
}

/// One TLS session with the client, one request at a time, each with its own upstream
/// connection unless the first one was prepared before the `200`.
pub(crate) fn serve(
    host: &str,
    port: u16,
    client: ClientStream,
    mut prepared_upstream: Option<rustls::StreamOwned<ClientConnection, TcpStream>>,
    shared: &Arc<Shared>,
) -> io::Result<SessionOutcome> {
    let mut client = BufReader::new(client);
    let mut rules_snapshot = shared.rules.lock().map(|r| r.clone()).unwrap_or_default();
    let mut outcome = SessionOutcome::default();

    loop {
        let head = match http::read_head(&mut client) {
            Ok(Some(head)) => head,
            Ok(None) => break,
            Err(e) => {
                if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
                    outcome.closed_by = "timeout";
                }
                shared.error(format!("proxy: bad request from the game: {e}"));
                break;
            }
        };
        outcome.requests = outcome.requests.saturating_add(1);
        if let Ok(mut stats) = shared.stats.lock() {
            stats.requests = stats.requests.saturating_add(1);
            // Interception is proven by a request, not by a `CONNECT` that was answered. A
            // client that handshakes and then goes quiet is counted separately below.
            if outcome.requests == 1 {
                stats.intercepted = stats.intercepted.saturating_add(1);
            }
        }
        let keep_alive = !head.wants_close();
        let target = head.target().to_string();
        let asset_id = rules::asset_id(&target);

        if let Some(rule) = asset_id.and_then(|id| rules_snapshot.rule_for(id)).cloned() {
            let served = serve_rule(&mut client, &head, &rule, shared);
            if served.is_err() || !keep_alive {
                break;
            }
            continue;
        }

        if rules::is_telemetry_host(host) && shared.config().telemetry_block {
            shared.note_telemetry(host);
            if let Ok(mut stats) = shared.stats.lock() {
                stats.blocked = stats.blocked.saturating_add(1);
                stats.telemetry_hits = stats.telemetry_hits.saturating_add(1);
            }
            let _ = write_all(
                client.get_mut(),
                b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n",
            );
            if !keep_alive {
                break;
            }
            continue;
        }

        // A fresh upstream per request: the prepared one is only usable once, and reaching the
        // network here is what keeps a burst of asset requests from sharing a broken socket.
        let mut upstream = match prepared_upstream.take() {
            Some(upstream) => upstream,
            None => match upstream_tls(host, port, shared) {
                Ok(upstream) => upstream,
                Err(reason) => {
                    outcome.closed_by = "upstream";
                    shared.error(format!("proxy: could not reach {host}: {reason}"));
                    let _ = respond_via_client(&mut client, 502, "Bad Gateway", b"");
                    break;
                }
            },
        };
        let self_test = head.header(SELF_TEST_HEADER).is_some();
        let forwarded = forward(
            &mut client,
            &mut upstream,
            &head,
            host,
            shared,
            keep_alive,
            self_test,
        );
        let _ = upstream.conn.send_close_notify();
        match forwarded {
            Ok(()) if keep_alive => {}
            Ok(()) => {
                // The client asked for the connection to end.
                outcome.closed_by = "client";
                break;
            }
            Err((error, who)) => {
                outcome.closed_by = if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) {
                    "timeout"
                } else {
                    who
                };
                break;
            }
        }
        if let Ok(rules) = shared.rules.lock() {
            rules_snapshot = rules.clone();
        }
    }
    let stream = client.get_ref();
    outcome.bytes_in = stream.bytes_in;
    outcome.bytes_out = stream.bytes_out;
    Ok(outcome)
}

/// Serves a replace or strip rule without touching the network.
fn serve_rule(
    client: &mut ClientReader,
    head: &http::Head,
    rule: &rules::Rule,
    shared: &Arc<Shared>,
) -> io::Result<()> {
    // A request body still has to be consumed to keep the connection framed.
    if http::has_body(head) {
        let mut sink = io::sink();
        http::copy_body(&mut *client, &mut sink, head, http::MAX_REQUEST_BODY_BYTES)?;
    }
    let (status, content_type, body) = match &rule.action {
        rules::Action::Replace { path } => {
            let Ok(bytes) = std::fs::read(path) else {
                shared.error(format!("rule {}: the replacement file is gone", rule.asset_id));
                return respond_via_client(client, 404, "Not Found", b"");
            };
            if bytes.len() as u64 > rules::MAX_REPLACEMENT_BYTES {
                shared.error(format!("rule {}: the replacement file is too large", rule.asset_id));
                return respond_via_client(client, 413, "Payload Too Large", b"");
            }
            let info = rules::image_info(&bytes).unwrap_or((0, 0, "application/octet-stream"));
            (200u16, info.2, bytes)
        }
        rules::Action::Strip { category } => match category {
            // A 1x1 transparent PNG is a valid texture and decal that draws nothing.
            rules::AssetKind::Texture | rules::AssetKind::Decal => {
                (200u16, "image/png", rules::EMPTY_PNG.to_vec())
            }
            // Meshes, animations and audio have no valid empty form; an empty answer makes the
            // client treat the asset as missing instead of firing a parse error at the player.
            _ => (204u16, "application/octet-stream", Vec::new()),
        },
    };
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
        body.len()
    );
    write_all(client.get_mut(), header.as_bytes())?;
    write_all(client.get_mut(), &body)?;
    if let Ok(mut stats) = shared.stats.lock() {
        match rule.action {
            rules::Action::Replace { .. } => {
                stats.replaced = stats.replaced.saturating_add(1);
            }
            rules::Action::Strip { .. } => {
                stats.stripped = stats.stripped.saturating_add(1);
            }
        }
    }
    Ok(())
}

fn forward(
    client: &mut ClientReader,
    upstream: &mut rustls::StreamOwned<ClientConnection, TcpStream>,
    head: &http::Head,
    host: &str,
    shared: &Arc<Shared>,
    keep_alive: bool,
    self_test: bool,
) -> Result<(), (io::Error, &'static str)> {
    // Request: origin form, a single Host, and one request per upstream connection.
    let mut out = head.clone();
    let target = head.target().to_string();
    let path = origin_form(&target);
    out.set_first(format!("{} {} HTTP/1.1", head.method(), path));
    let host_header = match head.header("host") {
        Some(h) => h.to_string(),
        None => host.to_string(),
    };
    out.set_header("Host", &host_header);
    write_all(upstream, &out.serialize(&[], false)).map_err(|e| (e, "upstream"))?;
    if http::has_body(head) {
        let mut tee = Tee::new(upstream, 0);
        let copied = http::copy_body(&mut *client, &mut tee, head, http::MAX_REQUEST_BODY_BYTES)
            .map_err(|e| (e, "client"))?;
        if let Ok(mut stats) = shared.stats.lock() {
            stats.bytes_in = stats.bytes_in.saturating_add(copied);
        }
    }

    let mut upstream_reader = BufReader::new(&mut *upstream);
    let response = match http::read_head(&mut upstream_reader) {
        Ok(Some(response)) => response,
        Ok(None) => {
            shared.error(format!("proxy: {host} closed before answering"));
            return respond_via_client(client, 502, "Bad Gateway", b"")
                .map_err(|e| (e, "client"));
        }
        Err(e) => {
            shared.error(format!("proxy: bad answer from {host}: {e}"));
            return respond_via_client(client, 502, "Bad Gateway", b"")
                .map_err(|e| (e, "client"));
        }
    };
    let status = response.status().unwrap_or(0);
    let content_type = response.header("content-type").unwrap_or("").to_string();
    let framing_known = response.content_length().is_some() || response.chunked();
    let client_keep = keep_alive && framing_known;
    let mut response_out = response.clone();
    response_out.remove_header("proxy-connection");
    write_all(client.get_mut(), &response_out.serialize(&[], client_keep))
        .map_err(|e| (e, "client"))?;

    let capture_on = shared.config().capture_memory;
    let cap = if capture_on { CAPTURE_COPY_CAP } else { 0 };
    let mut tee = Tee::new(client.get_mut(), cap);
    let body_result = http::copy_body(&mut upstream_reader, &mut tee, &response, http::MAX_BODY_BYTES);
    let copied = body_result.as_ref().map(|n| *n).unwrap_or(0);
    tee.flush().ok();
    drop(upstream_reader);
    if let Ok(mut stats) = shared.stats.lock() {
        stats.bytes_out = stats.bytes_out.saturating_add(copied);
    }
    if let Err(error) = body_result {
        shared.error(format!("proxy: the answer from {host} ended early"));
        return Err((error, "upstream"));
    }

    if capture_on {
        // The batch answer names, per entry, the id the client asked for and the CDN URL it
        // should fetch next; learning those pairs is what gives the CDN request an id.
        if path.contains("/v1/assets/batch") {
            if let Some(body) = tee.collected() {
                if let Ok(mut map) = shared.asset_map.lock() {
                    map.learn(body);
                }
            }
        }
        let asset_id = shared
            .asset_map
            .lock()
            .ok()
            .and_then(|map| map.lookup(&target));
        if let Ok(mut capture) = shared.capture.lock() {
            capture.record(
                host,
                &target,
                status,
                &content_type,
                copied,
                tee.collected(),
                asset_id,
                self_test,
            );
        }
        if shared.config().capture_disk && rules::is_asset_host(host) {
            if let (Some(id), Some(bytes)) = (rules::asset_id(&target), tee.collected()) {
                let cache = capture::DiskCache::new(shared.data_dir.join("cache"));
                let _ = cache.put(id, &content_type, bytes);
            }
        }
    }
    if !client_keep {
        // Framing or the request itself said the connection ends here, so this proxy closed it.
        return Err((
            io::Error::new(io::ErrorKind::ConnectionAborted, "closed"),
            "proxy",
        ));
    }
    Ok(())
}

/// Writes an error response the client can understand, then reports whether it was sent.
fn respond_via_client(
    client: &mut ClientReader,
    status: u16,
    reason: &str,
    body: &[u8],
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    write_all(client.get_mut(), head.as_bytes())?;
    write_all(client.get_mut(), body)
}

/// A writer that forwards everything and keeps a bounded copy for the capture list.
struct Tee<'a> {
    inner: &'a mut dyn Write,
    cap: usize,
    collected: Vec<u8>,
    truncated: bool,
}

impl<'a> Tee<'a> {
    fn new(inner: &'a mut dyn Write, cap: usize) -> Self {
        Self {
            inner,
            cap,
            collected: Vec::new(),
            truncated: false,
        }
    }

    fn collected(&self) -> Option<&[u8]> {
        if self.truncated {
            None
        } else {
            Some(&self.collected)
        }
    }
}

impl Write for Tee<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        if self.collected.len() < self.cap {
            let room = self.cap - self.collected.len();
            let take = room.min(n);
            self.collected.extend_from_slice(&buf[..take]);
            if take < n {
                self.truncated = true;
            }
        } else if n > 0 {
            self.truncated = true;
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn write_all(stream: &mut dyn Write, bytes: &[u8]) -> io::Result<()> {
    stream.write_all(bytes)?;
    stream.flush()
}

fn respond_status(stream: &mut TcpStream, status: u16, reason: &str) -> io::Result<()> {
    let text = format!("HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    write_all(stream, text.as_bytes())
}

/// Reads the `CONNECT` head without consuming a byte of the TLS that follows it.
fn read_connect_head(stream: &mut TcpStream) -> io::Result<Option<http::Head>> {
    let deadline = Instant::now() + HEAD_TIMEOUT;
    let mut buf = vec![0u8; http::MAX_HEAD_BYTES];
    loop {
        match stream.peek(&mut buf) {
            Ok(0) => return Ok(None),
            Ok(n) => {
                if let Some(end) = find_head_end(&buf[..n]) {
                    let mut raw = vec![0u8; end];
                    stream.read_exact(&mut raw)?;
                    return http::Head::parse(&raw)
                        .map(Some)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e));
                }
                if n >= buf.len() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "head too large"));
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(e),
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no proxy request"));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

/// `host:port`, with the host lowercased and checked for anything that could split a header.
pub fn split_authority(authority: &str) -> Option<(String, u16)> {
    let authority = authority.trim();
    if authority.is_empty() || authority.len() > 300 {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (authority, 443),
    };
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if host.is_empty() || port == 0 {
        return None;
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
    {
        return None;
    }
    Some((host, port))
}

/// The path and query of a target, whether the client sent an absolute URL or not.
pub fn origin_form(target: &str) -> String {
    let without_scheme = match target.find("://") {
        Some(i) => &target[i + 3..],
        None => target,
    };
    match without_scheme.find('/') {
        Some(i) => without_scheme[i..].to_string(),
        None => "/".to_string(),
    }
}

fn dial(host: &str, port: u16) -> io::Result<TcpStream> {
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs()?.take(4).collect();
    if addrs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the host did not resolve",
        ));
    }
    connect_addrs(addrs.into_iter())
}

fn connect_addrs(addrs: impl Iterator<Item = SocketAddr>) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no address");
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(8)) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn root_store() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots
}

fn upstream_tls(
    host: &str,
    port: u16,
    shared: &Arc<Shared>,
) -> Result<rustls::StreamOwned<ClientConnection, TcpStream>, String> {
    let mut config = ClientConfig::builder()
        .with_root_certificates((*shared.roots).clone())
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let name = ServerName::try_from(host.to_string()).map_err(|_| "bad host name".to_string())?;
    let conn = ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    let tcp = shared.dialer.dial(host, port).map_err(|e| e.to_string())?;
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    while tls.conn.is_handshaking() {
        if let Err(e) = tls.conn.complete_io(&mut tls.sock) {
            return Err(format!("TLS handshake failed: {e}"));
        }
    }
    Ok(tls)
}

/// The server-side TLS settings for one host: a leaf from this root, a capped version and ALPN
/// http/1.1 only. Used by the Hosts-redirect backend; the CONNECT path keeps its own fallbacks.
pub(crate) fn tls_config(shared: &Arc<Shared>, host: &str) -> Result<ServerConfig, String> {
    let leaf = shared.ca.leaf(host)?;
    let max_tls = shared.config().max_tls;
    let versions: &[&rustls::SupportedProtocolVersion] = match max_tls {
        MaxTls::V1_2 => &[&rustls::version::TLS12],
        MaxTls::V1_3 => &[&rustls::version::TLS13],
    };
    let builder = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(versions)
    .map_err(|e| format!("could not cap TLS at {}: {e}", max_tls.label()))?;
    let mut config = builder
        .with_no_client_auth()
        .with_single_cert(leaf.chain.clone(), leaf.key.clone_key())
        .map_err(|e| format!("could not prepare TLS for {host}: {e}"))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// Copies bytes in both directions until either side is done. Returns (sent, received).
fn tunnel(client: TcpStream, upstream: TcpStream) -> io::Result<(u64, u64)> {
    let _ = client.set_read_timeout(Some(TUNNEL_IDLE));
    let _ = client.set_write_timeout(Some(TUNNEL_IDLE));
    let _ = upstream.set_read_timeout(Some(TUNNEL_IDLE));
    let _ = upstream.set_write_timeout(Some(TUNNEL_IDLE));
    let mut client_read = client.try_clone()?;
    let mut upstream_write = upstream.try_clone()?;
    let forward = thread::Builder::new()
        .name("creblox-tunnel".to_string())
        .spawn(move || {
            let copied = io::copy(&mut client_read, &mut upstream_write).unwrap_or(0);
            let _ = upstream_write.shutdown(Shutdown::Write);
            copied
        });
    let mut client_write = client;
    let mut upstream_read = upstream;
    let received = io::copy(&mut upstream_read, &mut client_write).unwrap_or(0);
    let _ = client_write.shutdown(Shutdown::Write);
    let sent = forward.ok().and_then(|handle| handle.join().ok()).unwrap_or(0);
    Ok((sent, received))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_an_authority_and_refuses_junk() {
        assert_eq!(
            split_authority("assetdelivery.roblox.com:443"),
            Some(("assetdelivery.roblox.com".to_string(), 443))
        );
        assert_eq!(
            split_authority("tr.rbxcdn.com"),
            Some(("tr.rbxcdn.com".to_string(), 443))
        );
        assert!(split_authority("").is_none());
        assert!(split_authority("bad host:443").is_none());
        assert!(split_authority("host:notaport").is_none());
        assert!(split_authority("host:0").is_none());
    }

    #[test]
    fn keeps_the_path_and_drops_the_scheme() {
        assert_eq!(origin_form("https://host/a/b?c=1"), "/a/b?c=1");
        assert_eq!(origin_form("/a/b?c=1"), "/a/b?c=1");
        assert_eq!(origin_form("https://host"), "/");
    }

    #[test]
    fn redacts_addresses_and_queries() {
        let text = redact("connect to 192.168.1.5 failed at https://x.test/a?token=abc");
        assert!(!text.contains("192.168"), "{text}");
        assert!(!text.contains("token=abc"), "{text}");
        assert!(text.contains("https://x.test/a"), "{text}");
    }

    #[test]
    fn the_empty_stub_is_a_png_with_a_zero_size_canvas() {
        assert!(rules::EMPTY_PNG.starts_with(b"\x89PNG\r\n\x1a\n"));
        let info = rules::image_info(rules::EMPTY_PNG).unwrap();
        assert_eq!(info.0, 1);
        assert_eq!(info.1, 1);
    }
}
