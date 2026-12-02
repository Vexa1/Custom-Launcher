//! Editing a hosts file on disk: atomic writes, idempotence, and the recovery paths.
//!
//! Each test works on a copy in a temp folder, which is the same code path the helper runs on
//! `/etc/hosts` — only the path differs.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use creblox_vm_tests::helper::apply::HostsFile;
use creblox_vm_tests::helper::hosts;

const ORIGINAL: &str = "##\n# Host Database\n##\n127.0.0.1\tlocalhost\n::1             localhost\n\n10.0.0.7   nas.local\n";

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("creblox-apply-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn fixture(tag: &str) -> (PathBuf, PathBuf) {
    let dir = temp_dir(tag);
    let path = dir.join("hosts");
    std::fs::write(&path, ORIGINAL).expect("write fixture");
    (dir, path)
}

#[test]
fn plant_then_unplant_round_trips_on_a_real_file() {
    let (dir, path) = fixture("round");
    let file = HostsFile::at(&path);

    assert!(file.plant().expect("plant"), "the first plant changed it");
    let edited = file.read().expect("read");
    assert!(matches!(
        hosts::inspect(&edited),
        hosts::Planted::Present { duplicates: 0, .. }
    ));
    assert_eq!(hosts::redirected_hosts(&edited), hosts::HOSTS.to_vec());
    // Everything the file had is still there, byte for byte.
    for line in ORIGINAL.split_inclusive('\n') {
        assert!(edited.contains(line), "lost {line:?}");
    }

    assert!(file.unplant().expect("unplant"));
    assert_eq!(
        std::fs::read(&path).expect("read back"),
        ORIGINAL.as_bytes(),
        "removing the block must give the original bytes back"
    );
    assert_eq!(file.state().expect("state"), hosts::Planted::Absent);
    assert!(!file.unplant().expect("unplant again"), "nothing left to do");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plant_is_idempotent_and_folds_duplicates() {
    let (dir, path) = fixture("dupes");
    let file = HostsFile::at(&path);

    assert!(file.plant().expect("plant"));
    assert!(!file.plant().expect("plant again"), "already correct");
    assert_eq!(
        file.read().expect("read").matches(hosts::BEGIN).count(),
        1,
        "planting twice must not duplicate the block"
    );

    // Two copies, as a crashed run and a hand edit could leave behind.
    let doubled = format!(
        "{}{}\n{}",
        file.read().expect("read"),
        hosts::block(),
        hosts::block()
    );
    std::fs::write(&path, &doubled).expect("write doubled");
    assert!(file.plant().expect("fold duplicates"));
    let folded = file.read().expect("read");
    assert_eq!(folded.matches(hosts::BEGIN).count(), 1);
    assert!(hosts::points_at_us(&folded));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_block_is_refused_and_the_file_is_not_touched() {
    let (dir, path) = fixture("damaged");
    let damaged = format!(
        "{ORIGINAL}{}\n127.0.0.1 assetdelivery.roblox.com\n",
        hosts::BEGIN
    );
    std::fs::write(&path, &damaged).expect("write damaged");
    let file = HostsFile::at(&path);

    let error = file.plant().expect_err("must refuse");
    assert!(error.contains("Repair"), "error should point at Repair: {error}");
    assert!(file.unplant().is_err(), "removal must refuse too");
    assert_eq!(
        std::fs::read(&path).expect("read"),
        damaged.as_bytes(),
        "a refused edit must not change a single byte"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn crash_recovery_matches_the_saved_copy_byte_for_byte() {
    // The backup is what the app writes before its first edit.
    let (dir, path) = fixture("crash");
    let backup = dir.join("hosts.bak");
    std::fs::write(&backup, ORIGINAL).expect("write backup");

    let file = HostsFile::at(&path);
    file.plant().expect("plant");

    // Crash: nothing runs, the block is left in place. Next start (or the watchdog) unplants.
    file.unplant().expect("unplant after crash");

    assert_eq!(
        std::fs::read(&path).expect("restored"),
        std::fs::read(&backup).expect("backup"),
        "the file after recovery must equal the saved copy"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn restoring_the_saved_copy_verifies_by_reading_back() {
    let (dir, path) = fixture("repair");
    let backup = dir.join("hosts.bak");
    std::fs::write(&backup, ORIGINAL).expect("write backup");

    let file = HostsFile::at(&path);
    file.plant().expect("plant");
    // Repair: put the saved copy back, then read the file again to confirm it took.
    std::fs::copy(&backup, &path).expect("copy backup over hosts");
    let after = file.read().expect("read");
    assert_eq!(after, ORIGINAL);
    assert_eq!(file.state().expect("state"), hosts::Planted::Absent);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_write_is_atomic_and_keeps_the_file_mode() {
    let (dir, path) = fixture("atomic");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let file = HostsFile::at(&path);

    file.plant().expect("plant");
    let mode = std::fs::metadata(&path).expect("mode").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "the file's own mode is restored");

    // The temporary file is renamed, never left behind.
    let leftovers: Vec<String> = std::fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| name.contains("creblox-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_file_is_reported_not_created() {
    let dir = temp_dir("missing");
    let missing = dir.join("nope");
    let file = HostsFile::at(&missing);
    assert!(file.read().is_err());
    assert!(file.plant().is_err(), "never invent a hosts file");
    assert!(!missing.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
