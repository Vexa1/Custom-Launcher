//! Read-only Model Context Protocol server over stdio (JSON-RPC 2.0).
//!
//! The launcher is the server; an MCP client starts `creblox --mcp` and can read a small,
//! explicitly chosen snapshot. There is no write tool, no shell tool, no network tool and no
//! account/cookie/path exposure. Stdout carries protocol lines only.

use serde_json::{Value, json};

/// Everything a tool call may read. Built once at process start so a client cannot race a
/// changing file; no field contains a cookie, token, account name or filesystem path.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub dark: bool,
    pub target_fps: Option<u32>,
    pub overlay_enabled: bool,
    pub keystrokes_enabled: bool,
    pub crash_report_count: usize,
    pub custom_flags: Value,
}

impl Snapshot {
    fn status(&self) -> Value {
        json!({
            "name": "CREBLOX",
            "version": self.version,
            "os": self.os,
            "arch": self.arch,
            "reading": "read-only",
        })
    }

    fn settings(&self) -> Value {
        json!({
            "dark": self.dark,
            "target_fps": self.target_fps,
            "overlay_enabled": self.overlay_enabled,
            "keystrokes_enabled": self.keystrokes_enabled,
            "crash_report_count": self.crash_report_count,
        })
    }
}

fn tools() -> Value {
    let empty = json!({"type": "object", "properties": {}, "additionalProperties": false});
    json!([
        {
            "name": "get_status",
            "description": "CREBLOX version, platform and whether the server is read-only.",
            "inputSchema": empty.clone(),
        },
        {
            "name": "get_launcher_settings",
            "description": "A small safe subset of launcher settings: theme, FPS cap, overlay, keystrokes and local crash-report count.",
            "inputSchema": empty.clone(),
        },
        {
            "name": "list_fastflags",
            "description": "The custom FastFlag key/value map currently configured. Built-in flags are not included.",
            "inputSchema": empty,
        }
    ])
}

fn result(id: Value, value: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": value}).to_string()
}

fn error(id: Value, code: i32, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

fn text_result(id: Value, value: &Value) -> String {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string());
    result(
        id,
        json!({"content": [{"type": "text", "text": text}], "isError": false}),
    )
}

/// Handle one JSON-RPC line. `None` means the message was a notification and needs no reply.
pub fn handle_line(line: &str, snapshot: &Snapshot) -> Option<String> {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Some(error(Value::Null, -32700, "Parse error")),
    };
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let Some(id) = id else {
        // Notification (including notifications/initialized): deliberately silent.
        return None;
    };

    match method {
        "initialize" => Some(result(
            id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "creblox", "version": snapshot.version},
            }),
        )),
        "ping" => Some(result(id, json!({}))),
        "tools/list" => Some(result(id, json!({"tools": tools()}))),
        "tools/call" => {
            let name = request
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            match name {
                "get_status" => Some(text_result(id, &snapshot.status())),
                "get_launcher_settings" => Some(text_result(id, &snapshot.settings())),
                "list_fastflags" => Some(text_result(id, &snapshot.custom_flags)),
                _ => Some(error(id, -32602, "Unknown tool")),
            }
        }
        _ => Some(error(id, -32601, "Method not found")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Snapshot {
        Snapshot {
            version: "test".to_string(),
            os: "linux".to_string(),
            arch: "x86_64".to_string(),
            dark: true,
            target_fps: Some(144),
            overlay_enabled: true,
            keystrokes_enabled: false,
            crash_report_count: 0,
            custom_flags: json!({"FFlagExample": true}),
        }
    }

    #[test]
    fn initializes_and_lists_read_only_tools() {
        let snapshot = sample();
        let init = handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            &snapshot,
        )
        .unwrap();
        assert!(init.contains("2024-11-05"));
        let list = handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            &snapshot,
        )
        .unwrap();
        assert!(list.contains("get_status"));
        assert!(list.contains("list_fastflags"));
        assert!(!list.contains("write"));
    }

    #[test]
    fn calls_return_text_and_unknown_methods_error() {
        let snapshot = sample();
        let call = handle_line(
            r#"{"jsonrpc":"2.0","id":"x","method":"tools/call","params":{"name":"list_fastflags"}}"#,
            &snapshot,
        )
        .unwrap();
        assert!(call.contains("FFlagExample"));
        let missing = handle_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"delete_everything"}}"#,
            &snapshot,
        )
        .unwrap();
        assert!(missing.contains("-32602"));
    }

    #[test]
    fn notifications_are_silent() {
        let snapshot = sample();
        assert!(handle_line(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &snapshot
        )
        .is_none());
    }
}
