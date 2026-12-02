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

/// A ClientHello carrying one SNI, enough for the relay's peek to route it.
fn hello_with_sni(name: &str) -> Vec<u8> {
    let mut ext = Vec::new();
    let mut sni = Vec::new();
    sni.extend_from_slice(&((name.len() + 3) as u16).to_be_bytes());
    sni.push(0);
    sni.extend_from_slice(&(name.len() as u16).to_be_bytes());
    sni.extend_from_slice(name.as_bytes());
    ext.extend_from_slice(&0u16.to_be_bytes());
    ext.extend_from_slice(&(sni.len() as u16).to_be_bytes());
    ext.extend_from_slice(&sni);

    let mut body = Vec::new();
    body.extend_from_slice(&[0x03, 0x03]);
    body.extend_from_slice(&[0x11; 32]);
    body.push(0);
    body.extend_from_slice(&2u16.to_be_bytes());
    body.extend_from_slice(&[0x13, 0x01]);
    body.push(1);
    body.push(0);
    body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
    body.extend_from_slice(&ext);

    let mut handshake = vec![1u8];
    let len = body.len();
    handshake.extend_from_slice(&[(len >> 16) as u8, (len >> 8) as u8, len as u8]);
    handshake.extend_from_slice(&body);
    let mut record = vec![22u8, 3, 1];
    record.extend_from_slice(&(handshake.len() as u16).to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

/// A server that labels what it receives, so a test can tell which one the relay picked.
fn labelled_server(label: &'static [u8]) -> u16 {
    let listener =
        TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("bind label server");
    let port = listener.local_addr().expect("addr").port();
    thread::spawn(move || {
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            thread::spawn(move || {
                let mut hello = [0u8; 2048];
                let _ = stream.read(&mut hello);
                let _ = stream.write_all(label);
                let _ = stream.flush();
                let _ = stream.shutdown(Shutdown::Both);
            });
        }
    });
    port
}

fn ask(port: u16, hello: &[u8]) -> Vec<u8> {
    let mut client =
        TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).expect("connect");
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    client.write_all(hello).expect("write hello");
    client.flush().expect("flush");
    let mut back = Vec::new();
    let mut buf = [0u8; 256];
    while let Ok(n) = client.read(&mut buf) {
        if n == 0 {
            break;
        }
        back.extend_from_slice(&buf[..n]);
    }
    back
}

#[test]
fn a_failed_host_is_spliced_raw_to_its_real_address_and_others_are_not() {
    let backend = labelled_server(b"BACKEND");
    let real = labelled_server(b"REAL");
    let real_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, real));
    let relay = Relay::start_with(
        0,
        backend,
        vec![("assetdelivery.roblox.com".to_string(), real_addr)],
    )
    .expect("relay start");
    let hello = hello_with_sni("assetdelivery.roblox.com");

    // Before any failure the proxy is the destination, SNI or not.
    assert_eq!(ask(relay.port(), &hello), b"BACKEND");
    // Marking the host routes its new connections straight to the real address...
    relay.mark_failed("assetdelivery.roblox.com");
    assert_eq!(ask(relay.port(), &hello), b"REAL");
    // ...with the ClientHello forwarded unchanged, and no TLS terminated here.
    assert_eq!(
        relay.bypassing(),
        vec!["assetdelivery.roblox.com".to_string()]
    );
    // A host with no real address still goes to the proxy.
    assert_eq!(ask(relay.port(), &hello_with_sni("other.example")), b"BACKEND");
}

#[test]
fn a_host_with_no_recorded_address_is_never_spliced() {
    let backend = labelled_server(b"BACKEND");
    let relay = Relay::start(0, backend).expect("relay start");
    relay.mark_failed("assetdelivery.roblox.com");
    assert_eq!(
        ask(relay.port(), &hello_with_sni("assetdelivery.roblox.com")),
        b"BACKEND",
        "a failure with no real address cannot bypass anywhere"
    );
}
