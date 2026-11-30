//! `creblox --mcp`: a local, opt-in, read-only MCP server.
//!
//! It never opens a browser, listens on a port or accepts a remote connection. The parent MCP
//! client owns stdin/stdout; the launcher does not start this path unless asked to.

use std::io::{BufRead, Write};

use crate::mcp_protocol::{Snapshot, handle_line};

fn snapshot() -> Snapshot {
    let settings = crate::auth::load_settings();
    let flags = crate::fastflags::load_fastflags();
    let custom_flags = serde_json::to_value(&flags.custom_flags).unwrap_or(serde_json::json!({}));
    Snapshot {
        version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        dark: settings.dark,
        target_fps: settings.target_fps,
        overlay_enabled: settings.overlay_enabled,
        keystrokes_enabled: settings.keystrokes_enabled,
        crash_report_count: crate::crash_report::report_count(),
        custom_flags,
    }
}

/// Serve line-delimited JSON-RPC until stdin closes.
pub fn run() -> std::io::Result<()> {
    let snapshot = snapshot();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        // A bounded protocol line keeps a hostile/pasted input from allocating without end.
        if line.len() > 1_048_576 {
            let _ = writeln!(
                stdout,
                "{}",
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {"code": -32600, "message": "Request too large"}
                })
            );
            let _ = stdout.flush();
            continue;
        }
        if let Some(response) = handle_line(&line, &snapshot) {
            writeln!(stdout, "{response}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
