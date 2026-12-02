//! The crash path: when the app stops answering, the block and the root listener both go.

use std::net::{Ipv4Addr, TcpListener};
use std::sync::Mutex;

use creblox_vm_tests::helper::apply::HostsFile;
use creblox_vm_tests::helper::hosts;
use creblox_vm_tests::helper::relay::{self, Relay};
use creblox_vm_tests::helper::stand_down;

fn temp_hosts(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "creblox-watchdog-{}-{name}",
        std::process::id()
    ));
    std::fs::write(
        &path,
        "127.0.0.1\tlocalhost\n255.255.255.255\tbroadcasthost\n",
    )
    .expect("seed hosts");
    path
}

#[test]
fn a_silent_app_loses_the_block_and_port_443() {
    let path = temp_hosts("both");
    let file = HostsFile::at(&path);
    assert!(file.plant().expect("plant"), "the block is written");
    assert!(
        matches!(file.state().expect("state"), hosts::Planted::Present { .. }),
        "the fixture really has a block"
    );

    // A free target port; the relay only connects to it when a client arrives.
    let target = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("target bind")
        .local_addr()
        .expect("target addr")
        .port();
    let relay = Relay::start(0, target).expect("relay start");
    let port = relay.port();
    assert!(relay::listening(port), "the relay answers before the stand-down");

    let shared = Mutex::new(Some(relay));
    stand_down(&file, &shared);

    assert!(
        !relay::listening(port),
        "the watchdog closed 443 instead of leaving it up"
    );
    assert!(
        shared.lock().expect("lock").is_none(),
        "the slot is empty, so a later stop is a no-op"
    );
    assert!(
        matches!(file.state().expect("state"), hosts::Planted::Absent),
        "the block is gone from the file"
    );

    // A second tick on an already-clean helper is a no-op, not a panic.
    stand_down(&file, &shared);
    assert!(!relay::listening(port));

    let _ = std::fs::remove_file(&path);
}
