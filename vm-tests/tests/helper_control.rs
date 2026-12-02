//! The helper's control channel: what it accepts, what it refuses, and who may talk to it.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;

use creblox_vm_tests::helper_control as control;

fn current_uid() -> u32 {
    // SAFETY: geteuid has no arguments and no failure mode.
    unsafe { libc::geteuid() }
}

/// A backend that records what it was asked, so the protocol's routing is what is under test.
#[derive(Default)]
struct Fake {
    hosts: Vec<(control::Side, Vec<String>)>,
    relay: Vec<(control::Side, Option<u16>, Vec<control::Route>)>,
    failed: Vec<String>,
    flushed: usize,
}

impl control::Actions for Fake {
    fn status(&mut self) -> control::Response {
        control::Response::status("fake backend")
    }

    fn hosts(&mut self, action: control::Side, wanted: Vec<String>) -> control::Response {
        self.hosts.push((action, wanted));
        control::Response::status(format!("hosts {}", action.label()))
    }

    fn relay(
        &mut self,
        action: control::Side,
        port: Option<u16>,
        routes: Vec<control::Route>,
    ) -> control::Response {
        self.relay.push((action, port, routes));
        control::Response::status(format!("relay {}", action.label()))
    }

    fn relay_fail(&mut self, host: String) -> control::Response {
        self.failed.push(host);
        control::Response::status("relay fail")
    }

    fn flush_dns(&mut self) -> control::Response {
        self.flushed += 1;
        control::Response::status("flush dns")
    }
}

/// One request over a socket pair: the client end writes and reads, the server end is the
/// peer the kernel reports the credential for.
fn ask(request: &str, allowed: u32) -> (control::Response, String) {
    let (mut client, server) = UnixStream::pair().expect("pair");
    client
        .write_all(format!("{request}\n").as_bytes())
        .expect("write");
    let mut actions = control::StubActions::default();
    let response = control::handle(server, allowed, &mut actions)
        .expect("handle")
        .expect("an answer");
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).expect("read");
    (response, line)
}

#[test]
fn every_documented_command_is_routed() {
    let mut fake = Fake::default();
    for (text, want) in [
        (r#"{"cmd":"ping"}"#, "pong"),
        (r#"{"cmd":"status"}"#, "status"),
        (r#"{"cmd":"hosts","action":"add"}"#, "hosts add"),
        (r#"{"cmd":"hosts","action":"remove"}"#, "hosts remove"),
        (
            r#"{"cmd":"hosts","action":"add","hosts":["assetdelivery.roblox.com"]}"#,
            "hosts add",
        ),
        (r#"{"cmd":"relay","action":"start","port":58444}"#, "relay start"),
        (r#"{"cmd":"relay","action":"stop"}"#, "relay stop"),
        (
            r#"{"cmd":"relay","action":"start","port":58444,"routes":[{"host":"assetdelivery.roblox.com","ip":"203.0.113.9"}]}"#,
            "relay start",
        ),
        (
            r#"{"cmd":"relay_fail","host":"assetdelivery.roblox.com"}"#,
            "relay fail",
        ),
        (r#"{"cmd":"flush_dns"}"#, "flush dns"),
    ] {
        let request: control::Request = serde_json::from_str(text).expect(text);
        let response = control::dispatch(request, &mut fake);
        assert!(response.ok, "{text}");
        assert_eq!(response.protocol, control::PROTOCOL_VERSION);
        assert!(!response.version.is_empty());
        if want == "pong" || want == "status" {
            assert_eq!(response.result, want, "{text}");
        } else {
            // The fake reports through `detail`, so the routing is visible.
            assert_eq!(response.detail, want, "{text}");
        }
    }
    assert_eq!(
        fake.hosts,
        vec![
            (control::Side::Add, Vec::new()),
            (control::Side::Remove, Vec::new()),
            (
                control::Side::Add,
                vec!["assetdelivery.roblox.com".to_string()]
            ),
        ],
        "hosts commands and an explicit subset reached the backend in order"
    );
    assert_eq!(fake.relay.len(), 3, "start, stop and a routed start");
    assert_eq!(fake.relay[0], (control::Side::Start, Some(58_444), Vec::new()));
    assert_eq!(fake.relay[1], (control::Side::Stop, None, Vec::new()));
    assert_eq!(
        fake.relay[2],
        (
            control::Side::Start,
            Some(58_444),
            vec![control::Route {
                host: "assetdelivery.roblox.com".to_string(),
                ip: "203.0.113.9".to_string(),
            }]
        ),
        "the real address reaches the backend with the relay start"
    );
    assert_eq!(
        fake.failed,
        vec!["assetdelivery.roblox.com".to_string()],
        "a failure report names the host"
    );
    assert_eq!(fake.flushed, 1, "the DNS flush reached the backend");
}

#[test]
fn the_shipped_backend_changes_nothing() {
    let mut actions = control::StubActions::default();
    for text in [
        r#"{"cmd":"hosts","action":"add"}"#,
        r#"{"cmd":"hosts","action":"remove"}"#,
        r#"{"cmd":"relay","action":"start","port":58444}"#,
        r#"{"cmd":"relay","action":"stop"}"#,
        r#"{"cmd":"relay_fail","host":"assetdelivery.roblox.com"}"#,
        r#"{"cmd":"flush_dns"}"#,
    ] {
        let request: control::Request = serde_json::from_str(text).expect(text);
        let response = control::dispatch(request, &mut actions);
        assert!(response.ok, "{text}");
        assert_eq!(response.result, "stubbed", "{text}");
        assert!(
            response.detail.contains("nothing was changed"),
            "{text}: {}",
            response.detail
        );
    }
}

#[test]
fn only_known_commands_are_accepted() {
    assert!(
        serde_json::from_str::<control::Request>(r#"{"cmd":"format_disk"}"#).is_err(),
        "an unknown command is not a request"
    );
    assert!(
        serde_json::from_str::<control::Request>(r#"{"cmd":"hosts","action":"start"}"#)
            .map(|request| control::dispatch(request, &mut control::StubActions::default()))
            .is_ok_and(|response| !response.ok),
        "hosts takes add or remove, not start"
    );
    assert!(
        serde_json::from_str::<control::Request>(r#"{"cmd":"relay","action":"start"}"#)
            .map(|request| control::dispatch(request, &mut control::StubActions::default()))
            .is_ok_and(|response| !response.ok),
        "relay start needs the proxy port"
    );
}

#[test]
fn a_peer_that_is_not_the_installed_user_is_refused() {
    let uid = current_uid();
    let (refused, line) = ask(r#"{"cmd":"ping"}"#, uid.wrapping_add(1));
    assert!(!refused.ok);
    assert_eq!(refused.result, "denied");
    let parsed: control::Response = serde_json::from_str(line.trim()).expect("json answer");
    assert_eq!(parsed.result, "denied", "the refusal is on the wire too");

    let (allowed, _) = ask(r#"{"cmd":"ping"}"#, uid);
    assert!(allowed.ok);
    assert_eq!(allowed.result, "pong");

    // Garbage from the allowed user is an error answer, never a panic or a silent close.
    let (garbage, _) = ask("not json at all", uid);
    assert!(!garbage.ok);
    assert_eq!(garbage.result, "error");
}

#[test]
fn an_old_protocol_is_outdated_not_running() {
    use creblox_vm_tests::helper::{self, State};

    let answer = |protocol: u32| helper::control::Response {
        ok: true,
        result: "pong".to_string(),
        detail: "The helper is running.".to_string(),
        version: "0.5.115".to_string(),
        protocol,
    };

    match State::from_ping(Ok(answer(control::PROTOCOL_VERSION - 1))) {
        State::Outdated { version, protocol } => {
            assert_eq!(version, "0.5.115");
            assert_eq!(protocol, control::PROTOCOL_VERSION - 1);
        }
        other => panic!("an old protocol must be outdated, not {other:?}"),
    }
    assert!(matches!(
        State::from_ping(Ok(answer(control::PROTOCOL_VERSION))),
        State::Running { .. }
    ));
    assert!(matches!(
        State::from_ping(Err("no socket".to_string())),
        State::Stopped { .. }
    ));
    // The label the Settings card shows has to name the fix, not just the problem.
    let label = State::from_ping(Ok(answer(control::PROTOCOL_VERSION - 1))).label();
    assert!(label.contains("reinstall"), "{label}");
}

#[test]
fn the_socket_is_handed_to_the_installing_user() {
    let path = std::env::temp_dir().join(format!(
        "creblox-owner-{}-{}.sock",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let listener = control::listen(&path).expect("listen");
    let uid = current_uid();

    // The daemon binds as root; this is the call that makes the socket the user's.
    control::own_socket(&path, uid).expect("own the socket");
    let (owner, mode) = control::socket_owner(&path).expect("socket metadata");
    assert_eq!(owner, uid, "the socket belongs to the installing user");
    assert_eq!(mode, 0o600, "owner-only, so no other account can connect");

    drop(listener);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_runtime_folder_must_be_traversable_by_others() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("creblox-runtime-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("0700");
    assert!(
        !control::runtime_reachable(&dir),
        "without other-execute the app could not walk to the socket"
    );
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("0755");
    assert!(control::runtime_reachable(&dir));
    let _ = std::fs::remove_dir(&dir);
}

#[test]
fn the_socket_is_owner_only_and_answers_over_the_filesystem() {
    let path = std::env::temp_dir().join(format!(
        "creblox-helper-{}-{}.sock",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let listener = control::listen(&path).expect("listen");
    let mode = std::fs::metadata(&path)
        .expect("socket metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "only the owner may connect");

    let uid = current_uid();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut actions = control::StubActions::default();
        control::handle(stream, uid, &mut actions).expect("handle")
    });

    let mut client = UnixStream::connect(&path).expect("connect");
    client
        .write_all(b"{\"cmd\":\"status\"}\n")
        .expect("write");
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).expect("read");
    let response: control::Response = serde_json::from_str(line.trim()).expect("json");
    assert!(response.ok);
    assert_eq!(response.result, "status");
    assert!(server.join().expect("join").is_some());

    let _ = std::fs::remove_file(&path);
}
