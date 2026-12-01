//! The process-priority choice through the real settings file, plus the real syscall path.
//!
//! The mapping is the contract: if a build ever sends a different nice value than the one the
//! user picked, these tests fail instead of a user noticing later that "High" meant something
//! else.

use creblox_vm_tests::process_priority::{apply, ProcessPriority};
use creblox_vm_tests::settings::Settings;
use creblox_vm_tests::settings_json::{load_settings_from, save_settings_to, SaveOutcome};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "creblox-priority-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp priority directory");
    dir
}

#[test]
fn writes_the_choice_as_a_stable_key_and_reads_it_back() {
    let dir = temp_dir("round-trip");
    let mut s = Settings::default();
    s.roblox_priority = ProcessPriority::High;

    assert_eq!(save_settings_to(&dir, &s), SaveOutcome::Written);
    let text = fs::read_to_string(dir.join("settings.json")).expect("settings file");
    let v: Value = serde_json::from_str(&text).expect("valid json");
    assert_eq!(v["roblox_priority"], "high");
    assert_eq!(
        load_settings_from(&dir).roblox_priority,
        ProcessPriority::High
    );
}

#[test]
fn an_old_file_without_the_key_keeps_the_default() {
    let dir = temp_dir("old");
    fs::write(dir.join("settings.json"), r#"{"schema":2,"dark":true}"#).expect("write old file");
    let s = load_settings_from(&dir);
    assert_eq!(s.roblox_priority, ProcessPriority::Default);
    assert!(s.dark, "the rest of the file still loads");
}

#[test]
fn an_unknown_value_keeps_the_default_instead_of_guessing() {
    let dir = temp_dir("unknown");
    fs::write(
        dir.join("settings.json"),
        r#"{"schema":2,"roblox_priority":"turbo"}"#,
    )
    .expect("write unknown file");
    assert_eq!(
        load_settings_from(&dir).roblox_priority,
        ProcessPriority::Default
    );
}

#[test]
fn every_choice_survives_a_save_and_load() {
    let dir = temp_dir("every-choice");
    for priority in ProcessPriority::ALL {
        let mut s = Settings::default();
        s.roblox_priority = priority;
        assert_eq!(save_settings_to(&dir, &s), SaveOutcome::Written);
        assert_eq!(load_settings_from(&dir).roblox_priority, priority);
    }
}

#[cfg(unix)]
#[test]
fn applies_the_exact_value_or_reports_the_refusal() {
    use std::process::{Command, Stdio};

    let mut child = Command::new("sleep")
        .arg("5")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sleep");
    let pid = child.id();

    // Default is an exact request too (nice 0), and must be accepted.
    assert!(apply(pid, ProcessPriority::Default).is_ok());

    // -10 needs privilege. The test accepts either a real -10 or a refusal that names -10;
    // it fails if the code quietly used any other value.
    match apply(pid, ProcessPriority::High) {
        Ok(()) => {
            let got = unsafe { libc::getpriority(libc::PRIO_PROCESS, pid as libc::id_t) };
            assert_eq!(got, ProcessPriority::High.nice());
        }
        Err(err) => assert!(
            err.contains("nice -10"),
            "the refusal must name the exact request, got: {err}"
        ),
    }

    assert!(apply(0, ProcessPriority::High).is_err());

    let _ = child.kill();
    let _ = child.wait();
}
