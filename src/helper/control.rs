//! The privileged helper's control protocol and socket.
//!
//! One JSON object per line in, one JSON object per line out. The socket is root-owned, mode
//! `0600`, and every connection is checked with the kernel's peer credentials: an answer is
//! produced for the uid recorded at install time and for nobody else. There is no TCP listener
//! anywhere in this module, so the helper is not reachable from another machine.
//!
//! This build accepts `ping`, `status`, `hosts add/remove` (optionally for a subset of the
//! verified hosts), `relay start/stop` (with the real address of each redirected host),
//! `relay_fail` and `flush_dns`. `hosts` writes the marked redirect block through
//! [`crate::helper::apply`], or removes it; `relay` binds 127.0.0.1:443 and forwards to the
//! proxy, splicing a host the proxy could not serve straight to its real address; `flush_dns`
//! drops the system's cached answers for the edited file. Nothing here listens on a network
//! address.
//!
//! [`PROTOCOL_VERSION`] is checked by the app, not here: a helper from an older build still
//! answers, and the app recognises the mismatch and replaces the binary instead of refusing the
//! redirect.

use serde::{Deserialize, Serialize};

/// Bumped when the request or response shape changes. The app refuses every command from a
/// helper that answers with a different number, reports it as outdated, and reinstalls it.
pub const PROTOCOL_VERSION: u32 = 3;

/// What the app may ask for. Only these four shapes parse; anything else is answered with
/// `error` and changes nothing. (Serde does not enforce `deny_unknown_fields` on a tagged enum,
/// so an extra field is ignored rather than refused — it cannot select a command on its own.)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Status,
    Hosts {
        action: Side,
        /// Empty plants every host in [`crate::helper::hosts::HOSTS`]. A non-empty list is the
        /// checked subset that is left after a host failed its probe.
        #[serde(default)]
        hosts: Vec<String>,
    },
    /// `port` is the proxy's loopback port to forward to; absent means "keep the current one"
    /// for `stop` only, and is refused for `start`. `routes` carries the real address of each
    /// redirected host, resolved directly before this command, for the raw fallback.
    Relay {
        action: Side,
        #[serde(default)]
        port: Option<u16>,
        #[serde(default)]
        routes: Vec<Route>,
    },
    /// The proxy could not serve `host`: splice its connections to the real address for 60 s.
    RelayFail { host: String },
    /// Drop the system DNS cache after the block changed, so nothing keeps using the old answer.
    FlushDns,
}

/// One redirected host and the real address it resolves to, resolved by the app through a direct
/// DNS query (never through the file being edited).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub host: String,
    pub ip: String,
}

/// `add` / `remove` for hosts, `start` / `stop` for the relay. One enum, because both commands
/// take the same two words and neither side needs to know which command it arrived with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Add,
    Remove,
    Start,
    Stop,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Side::Add => "add",
            Side::Remove => "remove",
            Side::Start => "start",
            Side::Stop => "stop",
        }
    }
}

/// The answer. `result` is a short machine word (`pong`, `status`, `stubbed`, `denied`,
/// `error`); `detail` is the sentence a person reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    pub result: String,
    pub detail: String,
    pub version: String,
    pub protocol: u32,
}

impl Response {
    fn new(ok: bool, result: &str, detail: impl Into<String>) -> Self {
        Self {
            ok,
            result: result.to_string(),
            detail: detail.into(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            protocol: PROTOCOL_VERSION,
        }
    }

    pub fn pong() -> Self {
        Self::new(true, "pong", "The helper is running.")
    }

    pub fn status(detail: impl Into<String>) -> Self {
        Self::new(true, "status", detail)
    }

    /// The command is understood but this build must not act on it. Nothing was changed.
    /// Only the reference backend answers this way now that the relay is real; the tests use it.
    #[allow(dead_code)]
    pub fn stubbed(what: &str) -> Self {
        Self::new(
            true,
            "stubbed",
            format!("{what} is not implemented in this build; nothing was changed."),
        )
    }

    /// A command that ran. `result` is the short machine word (`planted`, `removed`, …).
    pub fn done(result: &str, detail: impl Into<String>) -> Self {
        Self::new(true, result, detail)
    }

    pub fn error(detail: impl Into<String>) -> Self {
        Self::new(false, "error", detail)
    }

    /// The caller is not the user this helper was installed for.
    pub fn denied() -> Self {
        Self::new(false, "denied", "This user may not talk to the helper.")
    }
}

/// What the daemon can actually do. The shipping implementation is `DaemonActions` in
/// [`crate::helper`]; [`StubActions`] changes nothing and exists for the protocol tests. A test
/// can supply its own, which is how the routing is checked without a privileged process.
pub trait Actions {
    fn status(&mut self) -> Response;
    fn hosts(&mut self, action: Side, wanted: Vec<String>) -> Response;
    fn relay(&mut self, action: Side, port: Option<u16>, routes: Vec<Route>) -> Response;
    /// Marks `host` as unservable by the proxy, so the relay bypasses it for 60 seconds.
    fn relay_fail(&mut self, host: String) -> Response;
    /// Drops the system DNS cache. Root only, which is why it goes through the helper.
    fn flush_dns(&mut self) -> Response;
    /// Liveness, and the daemon's heartbeat: a planted block is removed when these stop.
    fn ping(&mut self) -> Response {
        Response::pong()
    }
}

/// A backend that answers and changes nothing: the protocol tests drive it, and it is the
/// reference for what "understood but did nothing" looks like.
#[derive(Default)]
#[allow(dead_code)]
pub struct StubActions {
    /// Sent in the `status` detail, so the app can show what it is talking to.
    pub uptime_note: String,
}

impl Actions for StubActions {
    fn status(&mut self) -> Response {
        let note = if self.uptime_note.is_empty() {
            "hosts redirect and relay are not implemented in this build".to_string()
        } else {
            self.uptime_note.clone()
        };
        Response::status(note)
    }

    fn hosts(&mut self, action: Side, wanted: Vec<String>) -> Response {
        let _ = wanted;
        Response::stubbed(&format!("hosts {}", action.label()))
    }

    fn relay(&mut self, action: Side, port: Option<u16>, routes: Vec<Route>) -> Response {
        let _ = (port, routes);
        Response::stubbed(&format!("relay {}", action.label()))
    }

    fn relay_fail(&mut self, host: String) -> Response {
        Response::stubbed(&format!("relay fail for {host}"))
    }

    fn flush_dns(&mut self) -> Response {
        Response::stubbed("flush dns")
    }
}

/// Turns one request into one answer.
pub fn dispatch<A: Actions + ?Sized>(request: Request, actions: &mut A) -> Response {
    match request {
        Request::Ping => actions.ping(),
        Request::Status => actions.status(),
        Request::Hosts { action, hosts } => {
            if !matches!(action, Side::Add | Side::Remove) {
                return Response::error("hosts takes add or remove");
            }
            if action == Side::Remove && !hosts.is_empty() {
                return Response::error("hosts remove takes no host list");
            }
            actions.hosts(action, hosts)
        }
        Request::Relay {
            action,
            port,
            routes,
        } => {
            if !matches!(action, Side::Start | Side::Stop) {
                return Response::error("relay takes start or stop");
            }
            if action == Side::Start && port.is_none() {
                return Response::error("relay start needs the proxy port");
            }
            actions.relay(action, port, routes)
        }
        Request::RelayFail { host } => {
            if host.trim().is_empty() {
                return Response::error("relay fail needs a host");
            }
            actions.relay_fail(host)
        }
        Request::FlushDns => actions.flush_dns(),
    }
}

/// One line of a reply, exactly as it goes on the wire.
pub fn encode(response: &Response) -> String {
    // The struct is plain data with no map keys, so this cannot fail in practice; the fallback
    // still answers rather than panicking inside a root process.
    match serde_json::to_string(response) {
        Ok(text) => text,
        Err(_) => format!(
            "{{\"ok\":false,\"result\":\"error\",\"detail\":\"could not encode the answer\",\
             \"version\":\"{}\",\"protocol\":{PROTOCOL_VERSION}}}",
            env!("CARGO_PKG_VERSION")
        ),
    }
}

#[cfg(unix)]
mod unix {
    use super::{dispatch, encode, Actions, Request, Response};
    use std::io::{BufRead, BufReader, Write};
    use std::os::raw::c_void;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::time::Duration;

    /// Binds the control socket at `path` and restricts it to its owner.
    ///
    /// The mode is set on the socket file, before anything can connect, so even a wrong
    /// credential check could not expose it to another account. The owner is still root here:
    /// [`super::control::own_socket`] hands it to the installing user right after.
    pub fn listen(path: &Path) -> std::io::Result<UnixListener> {
        // A stale socket from a crashed helper would make bind fail; it is ours to replace and
        // holds nothing but the listening address.
        let _ = std::fs::remove_file(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    /// Hands the control socket to the user who installed the helper, keeping it owner-only.
    ///
    /// The daemon binds as root, so without this the socket is `srw------- root` and the app
    /// cannot connect at all (`Permission denied`, errno 13) — exactly what a real Mac reported
    /// for 0.5.115. `chown(2)` and `chmod(2)` are the same calls Catalina has always had; the
    /// group is left alone with `(gid_t)-1`.
    pub fn own_socket(path: &Path, uid: u32) -> std::io::Result<()> {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "the socket path has a NUL")
        })?;
        let no_change = u32::MAX;
        // SAFETY: `c` is a valid NUL-terminated path and chown only changes the file's owner;
        // the uid comes from launchd's environment, not from a client.
        let rc = unsafe { libc::chown(c.as_ptr(), uid, no_change) };
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }

    /// The socket file's owner uid and permission bits, for the diagnostics report.
    pub fn socket_owner(path: &Path) -> Option<(u32, u32)> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(path).ok()?;
        Some((meta.uid(), meta.mode() & 0o777))
    }

    /// Whether the folder holding the socket can be walked through by other accounts.
    ///
    /// `/var/run` is a symlink to `/private/var/run`, normally `drwxr-xr-x root wheel`. If the
    /// execute bit for others is gone, the app cannot reach the socket whatever its owner is, and
    /// that is worth failing on at start instead of debuging as a connect error later.
    pub fn runtime_reachable(dir: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(dir)
            .map(|meta| meta.mode() & 0o001 != 0)
            .unwrap_or(false)
    }

    /// Answers connections until the process is stopped. Single-threaded on purpose: every
    /// command is a few bytes and returns immediately, and a stalled client is cut off by the
    /// read timeout instead of holding a thread.
    pub fn serve(listener: UnixListener, allowed_uid: u32, actions: &mut dyn Actions) {
        let never = std::sync::atomic::AtomicBool::new(false);
        serve_until(listener, allowed_uid, actions, &never);
    }

    /// [`serve`], stopping when `stop` is set. The daemon's SIGTERM handler sets it so the block
    /// comes out *before* the process exits: launchd stopping the helper must not leave a
    /// redirect pointing at nothing.
    pub fn serve_until(
        listener: UnixListener,
        allowed_uid: u32,
        actions: &mut dyn Actions,
        stop: &std::sync::atomic::AtomicBool,
    ) {
        use std::sync::atomic::Ordering;
        let _ = listener.set_nonblocking(true);
        while !stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    // macOS hands accepted sockets the listener's flags; `handle` expects to
                    // block on its own timeouts.
                    let _ = stream.set_nonblocking(false);
                    let _ = handle(stream, allowed_uid, actions);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// One connection: credential check, one request, one answer.
    pub fn handle(
        stream: UnixStream,
        allowed_uid: u32,
        actions: &mut dyn Actions,
    ) -> std::io::Result<Option<Response>> {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let peer = peer_uid(&stream);
        // Read first so a denied client still gets an answer instead of a closed socket.
        let mut line = String::new();
        let mut reader = BufReader::new(stream.try_clone()?);
        let _ = reader.read_line(&mut line);

        let response = match peer {
            // The installing user, and root (which can reach the socket anyway), are the only
            // peers allowed. Anyone else is refused and left in the helper log.
            Some(uid) if uid == allowed_uid || uid == 0 => {
                match serde_json::from_str::<Request>(line.trim()) {
                    Ok(request) => dispatch(request, actions),
                    Err(_) => Response::error("the request was not understood"),
                }
            }
            other => {
                record_rejection(other, allowed_uid);
                Response::denied()
            }
        };

        let mut out = stream;
        out.write_all(encode(&response).as_bytes())?;
        out.write_all(b"\n")?;
        out.flush()?;
        Ok(Some(response))
    }

    /// Where a refused peer is recorded: `/var/log`, owner root, mode 0644, and nothing but a
    /// uid and the reason — never a request, a cookie or an address.
    ///
    /// World-readable on purpose: the app shows the last line in Copy diagnostics, which is how a
    /// "Permission denied" report can say who was refused. Best effort, because a helper that
    /// cannot write its log must still answer (or refuse) correctly.
    pub const LOG: &str = "/var/log/com.creblox.helper.log";

    fn record_rejection(peer: Option<u32>, allowed: u32) {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let who = match peer {
            Some(uid) => format!("uid {uid}"),
            None => "an unidentified uid".to_string(),
        };
        let line = format!(
            "t={now} refused {who}: this helper belongs to uid {allowed} (root is allowed)\n"
        );
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(LOG)
        {
            let _ = file.write_all(line.as_bytes());
        }
        let _ = std::fs::set_permissions(LOG, std::fs::Permissions::from_mode(0o644));
    }

    /// The uid on the other end of a connected unix socket, as the kernel reports it.
    ///
    /// Darwin spells this `LOCAL_PEERCRED` at `SOL_LOCAL` and answers with a `xucred`; Linux
    /// spells it `SO_PEERCRED` and answers with a `ucred`. Neither reads anything the client
    /// sends, which is the point: the uid cannot be forged.
    #[cfg(target_os = "macos")]
    pub fn peer_uid(stream: &UnixStream) -> Option<u32> {
        // struct xucred { u_int cr_version; uid_t cr_uid; short cr_ngroups; gid_t cr_groups[16]; }
        #[repr(C)]
        struct Xucred {
            cr_version: u32,
            cr_uid: u32,
            cr_ngroups: i16,
            cr_groups: [u32; 16],
        }
        const SOL_LOCAL: std::os::raw::c_int = 0;
        const LOCAL_PEERCRED: std::os::raw::c_int = 0x0001;
        let mut cred = Xucred {
            cr_version: 0,
            cr_uid: 0,
            cr_ngroups: 0,
            cr_groups: [0; 16],
        };
        let mut len = std::mem::size_of::<Xucred>() as u32;
        // SAFETY: `cred` is a plain C struct of the documented shape, `len` its size, and the
        // call only writes into that buffer.
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                SOL_LOCAL,
                LOCAL_PEERCRED,
                &mut cred as *mut Xucred as *mut c_void,
                &mut len,
            )
        };
        (rc == 0).then_some(cred.cr_uid)
    }

    #[cfg(not(target_os = "macos"))]
    pub fn peer_uid(stream: &UnixStream) -> Option<u32> {
        // struct ucred { pid_t pid; uid_t uid; gid_t gid; }
        #[repr(C)]
        struct Ucred {
            pid: i32,
            uid: u32,
            gid: u32,
        }
        let mut cred = Ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<Ucred>() as u32;
        // SAFETY: as above: a documented C struct and its size.
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut cred as *mut Ucred as *mut c_void,
                &mut len,
            )
        };
        (rc == 0).then_some(cred.uid)
    }
}

// `handle` and `peer_uid` are the hook the vm-tests drive the same socket with; the app itself
// only needs `listen` and `serve`, so the wider re-export is allowed to look unused here.
#[cfg(unix)]
#[allow(unused_imports)]
pub use unix::{
    handle, listen, own_socket, peer_uid, runtime_reachable, serve, serve_until, socket_owner, LOG,
};
