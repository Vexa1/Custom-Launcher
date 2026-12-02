//! The root relay: `127.0.0.1:443` to the proxy's loopback port.
//!
//! A hosts redirect makes Roblox open `https://<asset host>:443`, and the block points that name
//! at `127.0.0.1`. Nothing outside the helper may bind 443, so the helper listens there and
//! forwards each connection untouched to the proxy, which terminates TLS exactly as it always
//! has. **Nothing is decrypted here**: the RSA-2048 leaf, the TLS 1.2 cap and ALPN http/1.1 all
//! stay in the proxy's own configuration, and this file moves bytes only.
//!
//! There is one exception, and it exists so a broken intercept cannot remove an asset: when the
//! proxy reports that it could not serve a redirected host (handshake, parse, upstream error or
//! timeout), that host is failed for [`FAIL_WINDOW`]. Its *new* connections are then spliced raw
//! to the real address resolved before the hosts file changed — no TLS termination, no rewrite,
//! just the public Roblox endpoint talking to Roblox. After the window the proxy is tried again.
//!
//! To know which host a connection is for, the relay reads the ClientHello far enough to take
//! the SNI (see [`crate::netproxy::tlshello`]) and forwards every byte it read, unchanged, to
//! whichever side it picked.
//!
//! Loopback only, no TCP elsewhere, and every connection has an idle timeout so a silent client
//! cannot hold a thread for the life of the machine.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::netproxy::tlshello;

/// Where Roblox's redirected connections arrive.
pub const PORT: u16 = 443;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(90);
/// How long a ClientHello may take to arrive before the connection is handed to the proxy with
/// whatever bytes came.
const HELLO_WAIT: Duration = Duration::from_secs(2);
/// A ClientHello is a few hundred bytes; anything this large is not one, and is not worth
/// holding in memory to look for an SNI.
const HELLO_LIMIT: usize = 16 * 1024;
/// The same concurrent-connection budget the proxy uses.
const MAX_CONNECTIONS: usize = 24;
/// How long a host the proxy failed to serve is spliced straight to its real address.
pub const FAIL_WINDOW: Duration = Duration::from_secs(60);

/// Where one connection goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Proxy,
    Real(SocketAddr),
}

/// The routing table and the per-host failure windows, behind one lock so a decision is atomic.
#[derive(Debug)]
struct RouteState {
    target: u16,
    real: HashMap<String, SocketAddr>,
    failed: HashMap<String, Instant>,
}

impl RouteState {
    fn new(target: u16, routes: Vec<(String, SocketAddr)>) -> Self {
        let real = routes
            .into_iter()
            .map(|(host, addr)| (host.trim().to_ascii_lowercase(), addr))
            .filter(|(host, _)| !host.is_empty())
            .collect();
        Self {
            target,
            real,
            failed: HashMap::new(),
        }
    }

    /// Proxy, or the real address when the host is inside its failure window.
    fn decide(&mut self, sni: Option<&str>) -> Target {
        let Some(host) = sni else {
            return Target::Proxy;
        };
        let host = host.to_ascii_lowercase();
        if let Some(since) = self.failed.get(&host) {
            if since.elapsed() < FAIL_WINDOW {
                if let Some(addr) = self.real.get(&host) {
                    return Target::Real(*addr);
                }
            } else {
                self.failed.remove(&host);
            }
        }
        Target::Proxy
    }

    fn fail(&mut self, host: &str) {
        let host = host.trim().to_ascii_lowercase();
        if host.is_empty() {
            return;
        }
        self.failed.insert(host, Instant::now());
    }

    /// The hosts currently bypassed, for the status line.
    fn bypassing(&mut self) -> Vec<String> {
        self.failed
            .retain(|_, since| since.elapsed() < FAIL_WINDOW);
        let mut names: Vec<String> = self.failed.keys().cloned().collect();
        names.sort();
        names
    }
}

fn lock_state(state: &Mutex<RouteState>) -> MutexGuard<'_, RouteState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A running relay. Dropping it stops the listener and waits for the accept loop.
pub struct Relay {
    port: u16,
    target: u16,
    state: Arc<Mutex<RouteState>>,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

impl Relay {
    /// Binds `port` on `127.0.0.1` and forwards to `target` on the same address. Port 0 picks a
    /// free one, which is how the tests run without root. No fallback route: every connection
    /// goes to the proxy, exactly as before the fallback existed.
    pub fn start(port: u16, target: u16) -> Result<Self, String> {
        Self::start_routed(port, target, Vec::new())
    }

    /// [`start`](Self::start) with the real address of each redirected host, reached on 443 when
    /// the proxy fails to serve it.
    pub fn start_routed(
        port: u16,
        target: u16,
        routes: Vec<(String, IpAddr)>,
    ) -> Result<Self, String> {
        let routes = routes
            .into_iter()
            .map(|(host, ip)| (host, SocketAddr::new(ip, PORT)))
            .collect();
        Self::start_with(port, target, routes)
    }

    /// [`start`](Self::start) with full addresses, so a test can point a host at a local server.
    pub fn start_with(
        port: u16,
        target: u16,
        routes: Vec<(String, SocketAddr)>,
    ) -> Result<Self, String> {
        if target == 0 || target == port {
            return Err("the relay needs a different target port".to_string());
        }
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let listener = TcpListener::bind(addr)
            .map_err(|e| format!("could not listen on 127.0.0.1:{port}: {e}"))?;
        let bound = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("could not prepare the relay: {e}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let accept_stop = Arc::clone(&stop);
        let state = Arc::new(Mutex::new(RouteState::new(target, routes)));
        let accept_state = Arc::clone(&state);
        let accept = thread::Builder::new()
            .name("creblox-relay".to_string())
            .spawn(move || serve(listener, accept_state, accept_stop))
            .map_err(|e| format!("could not start the relay thread: {e}"))?;
        Ok(Self {
            port: bound,
            target,
            state,
            stop,
            accept: Some(accept),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The address it is listening on. Always loopback; the tests assert it.
    #[allow(dead_code)]
    pub fn address(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
    }

    pub fn target(&self) -> u16 {
        self.target
    }

    /// The proxy could not serve this host: splice its new connections to the real address for
    /// [`FAIL_WINDOW`]. Idempotent, and a second failure restarts the window.
    pub fn mark_failed(&self, host: &str) {
        lock_state(&self.state).fail(host);
    }

    /// The hosts currently inside a failure window, sorted. For `status`.
    pub fn bypassing(&self) -> Vec<String> {
        lock_state(&self.state).bypassing()
    }

    /// Stops accepting and waits for the loop to finish. Connections already open finish on
    /// their own idle timeouts; they are not cut off mid-request.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve(listener: TcpListener, state: Arc<Mutex<RouteState>>, stop: Arc<AtomicBool>) {
    let live = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((client, _)) => {
                let _ = client.set_nonblocking(false);
                if live.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    let _ = client.shutdown(Shutdown::Both);
                    continue;
                }
                live.fetch_add(1, Ordering::Relaxed);
                let live = Arc::clone(&live);
                let state = Arc::clone(&state);
                let _ = thread::Builder::new()
                    .name("creblox-relay-conn".to_string())
                    .spawn(move || {
                        let _ = forward(client, &state);
                        live.fetch_sub(1, Ordering::Relaxed);
                    });
            }
            // Non-blocking: a poll tick instead of a thread that cannot be joined.
            Err(ref error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Reads the ClientHello's SNI, forwarding nothing yet. Everything read is returned so the
/// caller can hand it on before any later byte: the proxy must see the connection exactly as
/// Roblox sent it.
fn read_hello(client: &mut TcpStream) -> Vec<u8> {
    let mut hello = Vec::with_capacity(1024);
    let _ = client.set_read_timeout(Some(HELLO_WAIT));
    let mut buf = [0u8; 4096];
    while hello.len() < HELLO_LIMIT {
        match client.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hello.extend_from_slice(&buf[..n]);
                match tlshello::scan(&hello) {
                    tlshello::Scan::Hello(_) => break,
                    tlshello::Scan::NeedMore => continue,
                    tlshello::Scan::Invalid => break,
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break
            }
            Err(_) => break,
        }
    }
    hello
}

/// The SNI in bytes already read, if any.
fn hello_name(hello: &[u8]) -> Option<String> {
    match tlshello::scan(hello) {
        tlshello::Scan::Hello(name) => name,
        _ => None,
    }
}

/// One connection: peek the hello, choose the proxy or the real address, then copy both ways.
fn forward(client: TcpStream, state: &Mutex<RouteState>) -> io::Result<()> {
    let mut client = client;
    let hello = read_hello(&mut client);
    let name = hello_name(&hello);
    let target = lock_state(state).target;
    let first = lock_state(state).decide(name.as_deref());
    let proxy = SocketAddr::from((Ipv4Addr::LOCALHOST, target));
    let mut upstream = match first {
        Target::Real(addr) => match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => stream,
            // The real endpoint is unreachable: try the proxy after all, so one failing fallback
            // does not turn into a closed connection.
            Err(_) => TcpStream::connect_timeout(&proxy, CONNECT_TIMEOUT)?,
        },
        Target::Proxy => TcpStream::connect_timeout(&proxy, CONNECT_TIMEOUT)?,
    };
    if !hello.is_empty() {
        upstream.write_all(&hello)?;
        upstream.flush()?;
    }
    let _ = client.set_read_timeout(Some(IDLE));
    let _ = client.set_write_timeout(Some(IDLE));
    let _ = upstream.set_read_timeout(Some(IDLE));
    let _ = upstream.set_write_timeout(Some(IDLE));
    let _ = client.set_nodelay(true);
    let _ = upstream.set_nodelay(true);

    let mut client_read = client.try_clone()?;
    let mut upstream_write = upstream.try_clone()?;
    let back = thread::Builder::new()
        .name("creblox-relay-up".to_string())
        .spawn(move || {
            let _ = io::copy(&mut client_read, &mut upstream_write);
            let _ = upstream_write.shutdown(Shutdown::Write);
        })?;
    let mut upstream_read = upstream;
    let mut client_write = client;
    let _ = io::copy(&mut upstream_read, &mut client_write);
    let _ = client_write.shutdown(Shutdown::Write);
    let _ = back.join();
    Ok(())
}

/// The relay's own health, for the daemon's `status` answer: is the port it owns still listening?
pub fn listening(port: u16) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
}
