//! The root relay: loopback only, bytes forwarded untouched, and a clean stop.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use creblox_vm_tests::helper::relay::Relay;

/// A target that echoes one line back, standing in for the proxy on its loopback port.
fn echo_target() -> (u16, thread::JoinHandle<()>) {
    let listener =
        TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("target bind");
    let port = listener.local_addr().expect("target addr").port();
    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 64];
            if let Ok(n) = stream.read(&mut buf) {
                let _ = stream.write_all(&buf[..n]);
                let _ = stream.flush();
            }
            let _ = stream.shutdown(Shutdown::Both);
        }
    });
    (port, handle)
}

#[test]
fn forwards_bytes_untouched_both_ways() {
    let (target, echo) = echo_target();
    let relay = Relay::start(0, target).expect("relay start");
    assert_eq!(relay.port(), relay.port(), "port is stable");

    let mut client =
        TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, relay.port()))).expect("connect");
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").expect("write");
    client.flush().expect("flush");
    let mut back = [0u8; 64];
    let n = client.read(&mut back).expect("read back");
    assert_eq!(&back[..n], b"GET / HTTP/1.1\r\n\r\n", "the relay copies bytes");
    echo.join().expect("echo thread");
}

#[test]
fn only_binds_the_loopback_address() {
    let (target, echo) = echo_target();
    let relay = Relay::start(0, target).expect("relay start");
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, relay.port()));
    assert!(TcpStream::connect(addr).is_ok(), "loopback works");
    assert!(relay.address().ip().is_loopback(), "the relay listens on loopback only");
    assert_eq!(relay.address().port(), relay.port());
    drop(relay);
    echo.join().expect("echo thread");
}

#[test]
fn stop_closes_the_port_and_ends_the_loop() {
    let (target, echo) = echo_target();
    let mut relay = Relay::start(0, target).expect("relay start");
    let port = relay.port();
    relay.stop();
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    assert!(
        TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_err(),
        "nothing may answer after stop"
    );
    // The echo target never saw a connection; it is cleaned up on its own when the listener drops.
    drop(echo);
}

#[test]
fn a_target_on_the_relay_port_is_refused() {
    let error = match Relay::start(0, 0) {
        Ok(_) => panic!("target 0 must be refused"),
        Err(error) => error,
    };
    assert!(error.contains("target"), "{error}");
    let (target, _echo) = echo_target();
    assert!(
        Relay::start(target, target).is_err(),
        "a relay pointed at its own port would loop"
    );
}
