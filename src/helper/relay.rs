//! The root relay: `127.0.0.1:443` to the proxy's loopback port.
//!
//! A hosts redirect makes Roblox open `https://<asset host>:443`, and the block points that name
//! at `127.0.0.1`. Nothing outside the helper may bind 443, so the helper listens there and
//! forwards each connection untouched to the proxy, which terminates TLS exactly as it always
//! has. **Nothing is decrypted here**: the RSA-2048 leaf, the TLS 1.2 cap and ALPN http/1.1 all
//! stay in the proxy's own configuration, and this file moves bytes only.
//!
//! Loopback only, no TCP elsewhere, and every connection has an idle timeout so a silent client
//! cannot hold a thread for the life of the machine.

use std::io;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Where Roblox's redirected connections arrive.
pub const PORT: u16 = 443;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(90);
/// The same concurrent-connection budget the proxy uses.
const MAX_CONNECTIONS: usize = 24;

/// A running relay. Dropping it stops the listener and waits for the accept loop.
pub struct Relay {
    port: u16,
    target: u16,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

impl Relay {
    /// Binds `port` on `127.0.0.1` and forwards to `target` on the same address. Port 0 picks a
    /// free one, which is how the tests run without root.
    pub fn start(port: u16, target: u16) -> Result<Self, String> {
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
        let accept = thread::Builder::new()
            .name("creblox-relay".to_string())
            .spawn(move || serve(listener, target, accept_stop))
            .map_err(|e| format!("could not start the relay thread: {e}"))?;
        Ok(Self {
            port: bound,
            target,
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

fn serve(listener: TcpListener, target: u16, stop: Arc<AtomicBool>) {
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
                let _ = thread::Builder::new()
                    .name("creblox-relay-conn".to_string())
                    .spawn(move || {
                        let _ = forward(client, target);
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

/// One connection: connect to the proxy, then copy both directions until either side is done.
fn forward(client: TcpStream, target: u16) -> io::Result<()> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, target));
    let upstream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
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

