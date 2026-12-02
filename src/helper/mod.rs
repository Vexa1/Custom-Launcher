//! The privileged hosts-redirect helper: install, remove, state, and the daemon entry point.
//!
//! The helper exists because pointing Roblox's asset hosts at this Mac needs root: `/etc/hosts`
//! and, later, a listener on port 443. This build installs a launchd daemon that **only answers
//! the control protocol** — `ping`, `status`, and stubbed `hosts`/`relay` commands. It does not
//! edit `/etc/hosts`, does not bind 443, and is not running at all until the user approves the
//! administrator prompt in Settings → Assets → Asset proxy.
//!
//! Costs nothing when it is not installed: [`status`] checks two paths and, only if both exist,
//! asks the socket one short question.

pub mod control;
pub mod hosts;

/// launchd label and the three files an install owns.
pub const LABEL: &str = "com.creblox.helper";
pub const HELPER_BIN: &str = "/Library/PrivilegedHelperTools/com.creblox.helper";
pub const PLIST: &str = "/Library/LaunchDaemons/com.creblox.helper.plist";
pub const SOCKET: &str = "/var/run/com.creblox.helper.sock";
/// The argument launchd starts this same binary with.
pub const DAEMON_FLAG: &str = "--helper-daemon";

/// What the Settings card and Copy diagnostics show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    NotInstalled,
    Running {
        version: String,
    },
    /// Installed, but the daemon did not answer: not loaded, crashed, or the socket is stale.
    Stopped {
        reason: String,
    },
    /// Installed badly, or this platform cannot host it.
    Unavailable {
        reason: String,
    },
}

impl State {
    pub fn label(&self) -> String {
        match self {
            State::NotInstalled => "not installed".to_string(),
            State::Running { version } => format!("running, helper {version}"),
            State::Stopped { reason } => format!("installed, not answering — {reason}"),
            State::Unavailable { reason } => format!("unavailable — {reason}"),
        }
    }

    pub fn version(&self) -> Option<&str> {
        match self {
            State::Running { version } => Some(version.as_str()),
            _ => None,
        }
    }
}

/// The helper's state, cheap enough for the status worker to ask on every refresh.
pub fn status() -> State {
    #[cfg(not(target_os = "macos"))]
    {
        State::Unavailable {
            reason: "the helper is macOS only".to_string(),
        }
    }
    #[cfg(target_os = "macos")]
    {
        let bin = std::path::Path::new(HELPER_BIN).exists();
        let plist = std::path::Path::new(PLIST).exists();
        if !bin && !plist {
            return State::NotInstalled;
        }
        if !bin || !plist {
            return State::Unavailable {
                reason: format!(
                    "the install is incomplete ({} {}, the plist {})",
                    HELPER_BIN,
                    if bin { "is there" } else { "is missing" },
                    if plist { "is there" } else { "is missing" }
                ),
            };
        }
        match ask(control::Request::Ping) {
            Ok(response) if response.ok => State::Running {
                version: response.version,
            },
            Ok(response) => State::Stopped {
                reason: response.detail,
            },
            Err(reason) => State::Stopped { reason },
        }
    }
}

/// One request over the socket, answered or not.
#[cfg(unix)]
pub fn ask(request: control::Request) -> Result<control::Response, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::time::Duration;

    let mut stream = std::os::unix::net::UnixStream::connect(SOCKET)
        .map_err(|e| format!("could not reach the helper socket: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(700)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(700)));
    let text = serde_json::to_string(&request)
        .map_err(|e| format!("could not encode the request: {e}"))?;
    stream
        .write_all(format!("{text}\n").as_bytes())
        .map_err(|e| format!("could not ask the helper: {e}"))?;
    let _ = stream.flush();
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|e| format!("the helper did not answer: {e}"))?;
    let response: control::Response = serde_json::from_str(line.trim())
        .map_err(|_| "the helper answered something that is not a CREBLOX answer".to_string())?;
    if response.protocol != control::PROTOCOL_VERSION {
        return Err(format!(
            "the helper speaks protocol {} and this build expects {}",
            response.protocol,
            control::PROTOCOL_VERSION
        ));
    }
    Ok(response)
}

#[cfg(not(unix))]
pub fn ask(_request: control::Request) -> Result<control::Response, String> {
    Err("the helper is unix only".to_string())
}

/// Installs the daemon. One administrator prompt, one script, no other elevation.
pub fn install() -> Result<String, String> {
    #[cfg(not(target_os = "macos"))]
    {
        Err("the helper is macOS only".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe()
            .map_err(|e| format!("could not find the CREBLOX binary: {e}"))?;
        // SAFETY: getuid takes no arguments and cannot fail.
        let uid = unsafe { libc::getuid() };
        let script = install_script(&exe, uid);
        elevated(&script)?;
        match status() {
            State::Running { version } => Ok(format!(
                "The helper is installed and running (version {version}). It answers ping and \
                 status only; hosts redirect and relay are stubs in this build."
            )),
            other => Err(format!(
                "The helper files were installed, but it did not answer: {}. Try Remove helper \
                 and Install helper again.",
                other.label()
            )),
        }
    }
}

/// Removes the plist, the binary and the socket, and verifies all three are gone.
pub fn remove() -> Result<String, String> {
    #[cfg(not(target_os = "macos"))]
    {
        Err("the helper is macOS only".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        // `launchctl unload` is the Catalina-era spelling; `launchctl bootout` would fail there.
        let script = format!(
            "launchctl unload -w {PLIST} 2>/dev/null || true\n\
             rm -f {PLIST}\n\
             rm -f {HELPER_BIN}\n\
             rm -f {SOCKET}\n"
        );
        elevated(&script)?;
        let mut left: Vec<&str> = Vec::new();
        for path in [PLIST, HELPER_BIN, SOCKET] {
            if std::path::Path::new(path).exists() {
                left.push(path);
            }
        }
        if left.is_empty() {
            Ok("The helper is removed: plist, binary and socket are gone.".to_string())
        } else {
            Err(format!(
                "The helper is still partly installed; these remain: {}.",
                left.join(", ")
            ))
        }
    }
}

#[cfg(target_os = "macos")]
fn install_script(exe: &std::path::Path, uid: u32) -> String {
    format!(
        "set -e\n\
         mkdir -p /Library/PrivilegedHelperTools\n\
         cp -f {exe} {bin}\n\
         chown root:wheel {bin}\n\
         chmod 755 {bin}\n\
         cat > {plist} <<'CREBLOX_PLIST'\n\
         <?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20 <key>Label</key><string>{label}</string>\n\
         \x20 <key>ProgramArguments</key>\n\
         \x20 <array><string>{bin}</string><string>{flag}</string></array>\n\
         \x20 <key>EnvironmentVariables</key>\n\
         \x20 <dict><key>CREBLOX_HELPER_UID</key><string>{uid}</string></dict>\n\
         \x20 <key>RunAtLoad</key><true/>\n\
         \x20 <key>KeepAlive</key><true/>\n\
         \x20 <key>UserName</key><string>root</string>\n\
         </dict>\n\
         </plist>\n\
         CREBLOX_PLIST\n\
         chown root:wheel {plist}\n\
         chmod 644 {plist}\n\
         launchctl unload {plist} 2>/dev/null || true\n\
         launchctl load -w {plist}\n",
        exe = shell_quote(&exe.display().to_string()),
        bin = HELPER_BIN,
        plist = PLIST,
        label = LABEL,
        flag = DAEMON_FLAG,
        uid = uid
    )
}

/// Runs a script as root after macOS's own administrator prompt.
#[cfg(target_os = "macos")]
fn elevated(script: &str) -> Result<(), String> {
    // The script goes in a private folder and is run by /bin/sh, so the AppleScript command
    // line stays short and no quoting of a long script happens inside AppleScript.
    let dir = std::env::temp_dir().join(format!("creblox-helper-{}", std::process::id()));
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not prepare the installer: {e}"))?;
    let path = dir.join("run.sh");
    std::fs::write(&path, script).map_err(|e| format!("could not write the installer: {e}"))?;
    let command = format!("/bin/sh {}", shell_quote(&path.display().to_string()));
    let apple = format!(
        "do shell script {} with administrator privileges",
        applescript_string(&command)
    );
    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(&apple)
        .output()
        .map_err(|e| format!("could not ask macOS for permission: {e}"))?;
    let _ = std::fs::remove_dir_all(&dir);
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr);
    if text.contains("User canceled") || text.contains("-128") {
        return Err("the administrator prompt was cancelled, so nothing was changed".to_string());
    }
    Err(format!("macOS refused the change: {}", text.trim()))
}

/// Single-quoted for /bin/sh.
#[cfg(target_os = "macos")]
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// A double-quoted AppleScript string literal.
#[cfg(target_os = "macos")]
fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `creblox --helper-daemon`: the launchd side. Root only, one uid allowed, no GUI, no log.
pub fn run_daemon() -> Result<(), String> {
    #[cfg(not(unix))]
    {
        Err("the helper daemon is unix only".to_string())
    }
    #[cfg(unix)]
    {
        // SAFETY: geteuid takes no arguments.
        let uid = unsafe { libc::geteuid() };
        if uid != 0 {
            return Err("the helper only runs as root".to_string());
        }
        let allowed: u32 = std::env::var("CREBLOX_HELPER_UID")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .ok_or_else(|| {
                "CREBLOX_HELPER_UID is missing from the launchd job; refusing to start"
                    .to_string()
            })?;
        if allowed == 0 {
            return Err("CREBLOX_HELPER_UID is 0; refusing to serve root".to_string());
        }
        let listener = control::listen(std::path::Path::new(SOCKET))
            .map_err(|e| format!("could not open {SOCKET}: {e}"))?;
        let mut actions = control::StubActions::default();
        control::serve(listener, allowed, &mut actions);
        Ok(())
    }
}
