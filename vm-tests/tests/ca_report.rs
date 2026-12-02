//! The read-only CA report behind Copy diagnostics: the certificate inside each Roblox CA file,
//! the strict PEM parse, the bytes around our block, and Roblox's own log lines.
//!
//! Diagnostics only: nothing under test writes to a Roblox bundle, so a temporary directory is
//! the whole fixture.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use creblox_vm_tests::netproxy::ca::Authority;
use creblox_vm_tests::netproxy::ca_report;
use creblox_vm_tests::roblox_bundle::{CA_BLOCK_BEGIN, CA_BLOCK_END};

fn unique_dir(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("creblox-ca-report-{name}-{stamp}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn root(dir: &Path) -> (String, Vec<u8>) {
    let authority = Authority::load_or_create(dir).expect("root certificate");
    (authority.cert_pem.clone(), authority.cert_der().as_ref().to_vec())
}

/// The block exactly as the app appends it.
fn bundle_with_block(pem: &str) -> String {
    format!("{pem}{CA_BLOCK_BEGIN}\n{pem}{CA_BLOCK_END}\n")
}

#[test]
fn fingerprint_is_uppercase_colon_separated_sha256() {
    assert_eq!(
        ca_report::fingerprint(b"abc"),
        "BA:78:16:BF:8F:01:CF:EA:41:41:40:DE:5D:AE:22:23:B0:03:61:A3:96:17:7A:9C:B4:10:FF:61:F2:00:15:AD"
    );
}

#[test]
fn a_clean_bundle_parses_without_problems() {
    let dir = unique_dir("clean");
    let (pem, _) = root(&dir);
    let bundle = format!("{pem}\n{pem}\n");
    let check = ca_report::check_pem(bundle.as_bytes());
    assert_eq!(check.blocks, 2, "two certificates: {check:?}");
    assert!(check.ok(), "a clean file has no problems: {check:?}");
    assert!(check.summary().contains("2 certificate(s), strict PEM parse ok"));
}

#[test]
fn a_file_without_a_final_newline_is_reported() {
    let dir = unique_dir("no-newline");
    let (pem, _) = root(&dir);
    let check = ca_report::check_pem(pem.trim_end().as_bytes());
    assert_eq!(check.blocks, 1);
    assert!(
        check
            .problems
            .iter()
            .any(|problem| problem.contains("no newline after END")),
        "{:?}",
        check.problems
    );
    assert!(check.summary().contains("problem(s)"));
}

#[test]
fn crlf_line_endings_are_reported() {
    let dir = unique_dir("crlf");
    let (pem, _) = root(&dir);
    let check = ca_report::check_pem(pem.replace('\n', "\r\n").as_bytes());
    assert!(
        check
            .problems
            .iter()
            .any(|problem| problem.contains("CR at byte")),
        "{:?}",
        check.problems
    );
}

#[test]
fn stray_bytes_outside_a_block_are_reported() {
    let dir = unique_dir("stray");
    let (pem, _) = root(&dir);
    let check = ca_report::check_pem(format!("garbage before the marker\n{pem}").as_bytes());
    assert!(
        check
            .problems
            .iter()
            .any(|problem| problem.contains("stray bytes") && problem.contains("garbage")),
        "{:?}",
        check.problems
    );
}

#[test]
fn a_truncated_body_is_reported_as_der_not_just_base64() {
    let check =
        ca_report::check_pem(b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n");
    assert_eq!(check.blocks, 1);
    assert!(
        check
            .problems
            .iter()
            .any(|problem| problem.contains("DER")),
        "{:?}",
        check.problems
    );
}

#[test]
fn the_block_certificate_matches_the_root_this_build_signs_with() {
    let dir = unique_dir("match");
    let (pem, der) = root(&dir);
    let path = dir.join("cacert.pem");
    std::fs::write(&path, bundle_with_block(&pem)).expect("write bundle");

    let lines = ca_report::ca_file_lines(&path, "player CA file", Some(&der));
    assert!(
        lines.iter().any(|line| line.contains("matches the CREBLOX root")),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("strict PEM parse ok")),
        "{lines:#?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("CA block bytes:") && line.contains("before BEGIN")),
        "{lines:#?}"
    );
}

#[test]
fn a_block_holding_another_root_does_not_match() {
    let dir = unique_dir("mismatch");
    let (pem, _) = root(&dir);
    let other = unique_dir("other-root");
    let (_, other_der) = root(&other);
    let path = dir.join("cacert.pem");
    std::fs::write(&path, bundle_with_block(&pem)).expect("write bundle");

    let lines = ca_report::ca_file_lines(&path, "installer CA file", Some(&other_der));
    assert!(
        lines.iter().any(|line| line.contains("DOES NOT match")),
        "{lines:#?}"
    );
}

#[test]
fn a_file_without_the_block_says_so() {
    let dir = unique_dir("no-block");
    let (pem, der) = root(&dir);
    let path = dir.join("cacert.pem");
    std::fs::write(&path, format!("{pem}\n")).expect("write bundle");

    let lines = ca_report::ca_file_lines(&path, "player CA file", Some(&der));
    assert!(
        lines.iter().any(|line| line.contains("no CREBLOX certificate in the file")),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("no CREBLOX block")),
        "{lines:#?}"
    );
}

#[test]
fn the_block_bytes_show_what_precedes_and_follows_it() {
    let dir = unique_dir("bytes");
    let (pem, _) = root(&dir);
    let text = format!("last original certificate\n{pem}{CA_BLOCK_BEGIN}\n{pem}{CA_BLOCK_END}\n");
    let detail = ca_report::block_bytes(&text).expect("block");
    assert!(detail.contains("before BEGIN"), "{detail}");
    assert!(detail.ends_with("after END 0a \"\\n\""), "{detail}");
    let end_of_file = format!("{pem}{CA_BLOCK_BEGIN}\n{pem}{CA_BLOCK_END}");
    let detail = ca_report::block_bytes(&end_of_file).expect("block");
    assert!(detail.contains("after END none"), "{detail}");
}

#[test]
fn robux_log_counts_and_ca_path_are_reported() {
    let dir = unique_dir("log");
    let name = "2026-02-03T04-05-06_Player_7_last.log";
    std::fs::write(
        dir.join(name),
        "TlsVerificationFail: handshake failed\n\
         info TlsVerificationFail again\n\
         httptrace self-signed certificate in certificate chain (19)\n\
         httptrace self-signed certificate in certificate chain (19)\n\
         CAINFO=/Applications/Roblox.app/Contents/Resources/ssl/cacert.pem\n",
    )
    .expect("write log");
    // A crash handler log is not a player log, whatever it says.
    std::fs::write(
        dir.join("CrashHandler_2026-02-03_Player_7_last.log"),
        "TlsVerificationFail TlsVerificationFail TlsVerificationFail\n",
    )
    .expect("write crash log");

    let lines = ca_report::log_lines(Some(&dir));
    assert!(lines[0].contains(name), "{lines:#?}");
    assert!(lines[0].contains("2 TlsVerificationFail line(s)"), "{lines:#?}");
    assert!(
        lines[0].contains("2 \"self-signed certificate in certificate chain\" line(s)"),
        "{lines:#?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("CA path in log:") && line.contains("cacert.pem")),
        "{lines:#?}"
    );
}

#[test]
fn no_logs_directory_is_not_an_error() {
    let lines = ca_report::log_lines(None);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("no Roblox logs directory"));
    let empty = unique_dir("empty-logs");
    let lines = ca_report::log_lines(Some(&empty));
    assert!(lines[0].contains("no player log"), "{lines:#?}");
}
