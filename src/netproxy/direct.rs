//! The Hosts-redirect backend: a direct TLS server on loopback, the way Fleasion does it.
//!
//! In this mode `/etc/hosts` points Roblox's asset hosts at `127.0.0.1`, the root helper accepts
//! on `127.0.0.1:443` and forwards each connection here, and **this** listener speaks TLS
//! immediately: it reads the ClientHello, takes the SNI, issues a leaf for that host from this
//! machine's root, and serves HTTP/1.1 over the same socket.
//!
//! There is deliberately no `CONNECT` anywhere on this path. Roblox never sends one in this
//! mode, and answering a ClientHello with the CONNECT listener's `501 Not Implemented` is exactly
//! what made 0.5.115's textures disappear.
//!
//! Only the hosts the block redirects are accepted; any other SNI is dropped before a
//! certificate is issued.
//!
//! Every way of failing to serve an allowlisted host — no leaf, no TLS, or an HTTP/upstream
//! error — is reported through [`Shared::note_host_failure`]. The redirect answers that by
//! having the root relay splice the host's new connections straight to its real address for a
//! minute, so a local failure cannot take assets away.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::server::Acceptor;
use rustls::{ClientConfig, ClientConnection, RootCertStore};

use crate::netproxy::server::{self, ConnRecord, Shared, MAX_CONNECTIONS};
use crate::netproxy::rules;

/// How long a client may take to send its ClientHello, and to answer afterwards.
const HELLO_TIMEOUT: Duration = Duration::from_secs(12);
const IO_TIMEOUT: Duration = Duration::from_secs(30);
/// The port Roblox is pointed at by the hosts block; the helper's relay listens there.
pub const REDIRECT_PORT: u16 = 443;

/// A running direct-TLS backend. Dropping it stops the accept loop.
pub struct Direct {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Direct {
    /// Binds an ephemeral loopback port and starts accepting. The helper relay is pointed at
    /// [`Direct::port`]; binding 0 means two CREBLOX runs can never fight over the backend.
    pub fn start(shared: Arc<Shared>) -> Result<Self, String> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let listener = TcpListener::bind(addr)
            .map_err(|e| format!("could not bind the Hosts redirect TLS backend: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("could not read the Hosts redirect backend port: {e}"))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("could not prepare the Hosts redirect backend: {e}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let accept_stop = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("creblox-hosts-tls".to_string())
            .spawn(move || accept_loop(listener, shared, accept_stop))
            .map_err(|e| format!("could not start the Hosts redirect backend: {e}"))?;
        Ok(Self {
            port,
            stop,
            handle: Some(handle),
        })
    }

    /// The loopback port the relay must forward to.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Stops accepting and waits for the loop. Open connections finish on their own timeouts.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>, stop: Arc<AtomicBool>) {
    let slots = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                if slots.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                slots.fetch_add(1, Ordering::Relaxed);
                let shared = Arc::clone(&shared);
                let worker_slots = Arc::clone(&slots);
                let spawned = thread::Builder::new()
                    .name("creblox-hosts-tls-conn".to_string())
                    .spawn(move || {
                        handle(stream, &shared);
                        worker_slots.fetch_sub(1, Ordering::Relaxed);
                    });
                if spawned.is_err() {
                    slots.fetch_sub(1, Ordering::Relaxed);
                }
            }
            Err(ref error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// One connection: ClientHello, SNI, leaf, TLS, then HTTP/1.1 over the same socket.
fn handle(mut stream: TcpStream, shared: &Arc<Shared>) {
    let _ = stream.set_read_timeout(Some(HELLO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HELLO_TIMEOUT));
    let accepted = match read_client_hello(&mut stream) {
        Ok(accepted) => accepted,
        Err(reason) => {
            log_line("(none)", &reason);
            return;
        }
    };
    let Some(host) = accepted.client_hello().server_name().map(str::to_string) else {
        log_line("(none)", "the ClientHello named no host, so no certificate can be issued");
        return;
    };
    if !rules::intercepts(&host) {
        // The block only points the three asset hosts here; anything else gets no certificate.
        log_line(&server::loggable(&host), "refused: not an allowlisted host");
        return;
    }
    let config = match server::tls_config(shared, &host) {
        Ok(config) => config,
        Err(error) => {
            log_line(&server::loggable(&host), &format!("could not issue a certificate: {error}"));
            shared.note_host_failure(&host);
            return;
        }
    };
    let conn = match accepted.into_connection(Arc::new(config)) {
        Ok(conn) => conn,
        Err((error, _alert)) => {
            log_line(&server::loggable(&host), &format!("could not start TLS: {error}"));
            shared.note_host_failure(&host);
            return;
        }
    };
    let mut tls = rustls::StreamOwned::new(conn, stream);
    let _ = tls.sock.set_read_timeout(Some(IO_TIMEOUT));
    let _ = tls.sock.set_write_timeout(Some(IO_TIMEOUT));
    if let Err(error) = tls.conn.complete_io(&mut tls.sock) {
        let detail = server::redact(&format!("{error} [{error:?}]"));
        log_line(
            &server::loggable(&host),
            &format!("handshake failed: {detail}"),
        );
        shared.note_connection(ConnRecord {
            at: SystemTime::now(),
            host: server::loggable(&host),
            sni: server::loggable(&host),
            handshake: detail,
            version: "none".to_string(),
            alpn: "none".to_string(),
            requests: 0,
            bytes_in: 0,
            bytes_out: 0,
            closed_by: "client",
        });
        shared.note_host_failure(&host);
        return;
    }
    let mut record = ConnRecord {
        at: SystemTime::now(),
        host: server::loggable(&host),
        sni: server::loggable(&host),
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
    // The same HTTP engine the backend always had: rules, capture, upstream TLS and framing.
    match server::serve(
        &host,
        REDIRECT_PORT,
        server::ClientStream::new(tls),
        None,
        shared,
    ) {
        Ok(outcome) => {
            record.requests = outcome.requests;
            record.bytes_in = outcome.bytes_in;
            record.bytes_out = outcome.bytes_out;
            record.closed_by = outcome.closed_by;
            // `server::serve` reports an unreachable upstream and a request that timed out as
            // an outcome rather than an error. Both mean this Mac could not serve the host; a
            // keep-alive socket going quiet after a served request (`requests > 0`) is not a
            // failure and is left alone.
            if outcome.closed_by == "upstream"
                || (outcome.closed_by == "timeout" && outcome.requests == 0)
            {
                shared.note_host_failure(&host);
            }
        }
        Err(error) => {
            // An upstream or framing failure: the next connection for this host is spliced to
            // the real address without TLS termination, so Roblox still gets its asset.
            log_line(
                &server::loggable(&host),
                &format!("could not serve the request: {}", server::redact(&error.to_string())),
            );
            shared.note_host_failure(&host);
        }
    }
    if record.requests == 0 {
        if let Ok(mut stats) = shared.stats.lock() {
            stats.handshake_no_request = stats.handshake_no_request.saturating_add(1);
        }
    }
    // One line per connection, in the app's own log: SNI, handshake, requests, bytes each way.
    log_line(
        &record.sni,
        &format!(
            "handshake {} · {} request(s) · {} bytes in / {} bytes out",
            record.handshake, record.requests, record.bytes_in, record.bytes_out
        ),
    );
    shared.note_connection(record);
}

/// Reads TLS records until the ClientHello is complete. The handshake is not answered yet, so
/// the caller can issue exactly the leaf the SNI asks for.
fn read_client_hello(stream: &mut TcpStream) -> Result<rustls::server::Accepted, String> {
    let mut acceptor = Acceptor::default();
    loop {
        match acceptor.read_tls(stream) {
            Ok(0) => return Err("the client closed before sending a ClientHello".to_string()),
            Ok(_) => {}
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                return Err("no ClientHello arrived before the timeout".to_string())
            }
            Err(error) => return Err(format!("could not read the ClientHello: {error}")),
        }
        match acceptor.accept() {
            Ok(Some(accepted)) => return Ok(accepted),
            Ok(None) => {}
            Err((error, _alert)) => {
                return Err(format!("the ClientHello was not usable: {error}"))
            }
        }
    }
}

/// One line in the app log for this connection. Host names only — never an address or a query.
fn log_line(host: &str, what: &str) {
    crate::auth::log(&format!("hosts redirect: SNI {host} · {what}"));
}

/// A real request through `127.0.0.1:443`, the way Roblox makes it: TLS with SNI, then `GET /`.
///
/// Copy diagnostics prints the line. It goes through the helper's relay, so a pass is evidence
/// about the whole Hosts-redirect path — relay, leaf, HTTP — and not about the certificate alone.
pub fn self_test(host: &str, root: CertificateDer<'static>) -> Result<String, String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, REDIRECT_PORT));
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("could not reach 127.0.0.1:{REDIRECT_PORT}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let mut roots = RootCertStore::empty();
    roots
        .add(root)
        .map_err(|e| format!("could not trust the CREBLOX root: {e}"))?;
    let mut config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let name = ServerName::try_from(host.to_string())
        .map_err(|e| format!("{host} is not a valid TLS name: {e}"))?;
    let conn = ClientConnection::new(Arc::new(config), name)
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
        "GET / HTTP/1.1\r\nHost: {host}\r\n{}: 1\r\nConnection: close\r\n\r\n",
        server::SELF_TEST_HEADER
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
            Err(error)
                if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
            {
                break
            }
            Err(error) => return Err(format!("the answer ended early: {error}")),
        }
    }
    let status = String::from_utf8_lossy(&response)
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "no HTTP status line came back".to_string())?;
    Ok(format!(
        "TLS {version} ALPN {alpn}, HTTP {status} from {host}, {} bytes received",
        response.len()
    ))
}

