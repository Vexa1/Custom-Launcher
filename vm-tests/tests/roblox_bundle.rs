//! The Roblox bundle safety service: per-file backup with a manifest, integrity verification,
//! restore that writes only listed files, stale-version pruning, and path refusals. Every
//! bundle here is a temp directory; no Roblox install and no macOS tool is used.

use creblox_vm_tests::roblox_bundle::{app_bundle_for_player, parse_bundle_version, BackupStore};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = "0.660.0.6600672";
const SKY: &str = "Contents/Resources/content/sky.bin";
const GRASS: &str = "Contents/Resources/content/grass.bin";

fn temp_dir(tag: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "creblox-bundle-{tag}-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_bundle(root: &Path) -> PathBuf {
    let app = root.join("Roblox.app");
    fs::create_dir_all(app.join("Contents/Resources/content")).unwrap();
    fs::write(
        app.join("Contents/Info.plist"),
        r#"<plist><dict><key>CFBundleShortVersionString</key><string>0.660.0.6600672</string></dict></plist>"#,
    )
    .unwrap();
    fs::write(app.join(SKY), b"original-sky").unwrap();
    fs::write(app.join(GRASS), b"original-grass").unwrap();
    app
}

fn backup_path(store: &BackupStore, relative: &str) -> PathBuf {
    store
        .root()
        .join(VERSION)
        .join("files")
        .join(relative)
}

#[test]
fn finds_the_bundle_and_reads_its_version() {
    let app = Path::new("/Applications/Roblox.app");
    assert_eq!(
        app_bundle_for_player(&app.join("Contents/MacOS/RobloxPlayer")).as_deref(),
        Some(app)
    );
    assert!(app_bundle_for_player(Path::new("/Applications/creblox")).is_none());
    let plist = r#"<plist><dict><key>CFBundleShortVersionString</key><string>0.660.0.6600672</string></dict></plist>"#;
    assert_eq!(parse_bundle_version(plist).as_deref(), Some(VERSION));
}

#[test]
fn backup_then_restore_round_trips_only_listed_files() {
    let dir = temp_dir("round-trip");
    let app = fake_bundle(&dir);
    let store = BackupStore::at(dir.join("backup"));

    let report = store
        .backup(&app, VERSION, &[SKY.to_string()])
        .expect("backup");
    assert_eq!(report.backed_up, vec![SKY.to_string()]);
    assert!(report.failed.is_empty());
    assert_eq!(
        fs::read(backup_path(&store, SKY)).unwrap(),
        b"original-sky"
    );
    assert!(store.manifest_path(VERSION).unwrap().is_file());

    // Edit the bundle and add an unrelated file that the manifest never listed.
    fs::write(app.join(SKY), b"edited-sky").unwrap();
    fs::write(app.join("Contents/Resources/content/extra.bin"), b"extra").unwrap();

    let verified = store.verify(&app, VERSION).expect("verify");
    assert_eq!(verified.checked, 1);
    assert_eq!(verified.modified, 1);
    assert_eq!(verified.unchanged, 0);
    assert!(verified.damaged.is_empty());

    let restored = store.restore(&app, VERSION).expect("restore");
    assert_eq!(restored.restored, 1);
    assert!(restored.failed.is_empty());
    assert_eq!(fs::read(app.join(SKY)).unwrap(), b"original-sky");
    assert_eq!(
        fs::read(app.join("Contents/Resources/content/extra.bin")).unwrap(),
        b"extra",
        "restore must not remove or rewrite files it did not back up"
    );

    let after = store.verify(&app, VERSION).expect("verify after restore");
    assert_eq!(after.unchanged, 1);
    assert_eq!(after.modified, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_second_backup_keeps_the_pristine_copy() {
    let dir = temp_dir("pristine");
    let app = fake_bundle(&dir);
    let store = BackupStore::at(dir.join("backup"));

    store.backup(&app, VERSION, &[SKY.to_string()]).unwrap();
    fs::write(app.join(SKY), b"edited-sky").unwrap();
    let again = store.backup(&app, VERSION, &[SKY.to_string()]).unwrap();

    assert!(again.backed_up.is_empty());
    assert_eq!(again.already_backed_up, vec![SKY.to_string()]);
    assert_eq!(
        fs::read(backup_path(&store, SKY)).unwrap(),
        b"original-sky",
        "the saved copy must remain the file from before the first edit"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn restore_skips_a_damaged_saved_copy_and_reports_it() {
    let dir = temp_dir("damaged");
    let app = fake_bundle(&dir);
    let store = BackupStore::at(dir.join("backup"));

    store
        .backup(&app, VERSION, &[SKY.to_string(), GRASS.to_string()])
        .unwrap();
    fs::write(app.join(SKY), b"edited-sky").unwrap();
    fs::write(app.join(GRASS), b"edited-grass").unwrap();
    fs::write(backup_path(&store, SKY), b"corrupted-copy").unwrap();

    let verified = store.verify(&app, VERSION).unwrap();
    assert_eq!(verified.damaged.len(), 1);
    assert_eq!(verified.damaged[0].path, SKY);

    let restored = store.restore(&app, VERSION).unwrap();
    assert_eq!(restored.restored, 1);
    assert_eq!(restored.failed.len(), 1);
    assert_eq!(restored.failed[0].path, SKY);
    assert_eq!(fs::read(app.join(GRASS)).unwrap(), b"original-grass");
    assert_eq!(
        fs::read(app.join(SKY)).unwrap(),
        b"edited-sky",
        "a damaged saved copy must not be written over the bundle"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn paths_outside_the_bundle_are_refused() {
    let dir = temp_dir("paths");
    let app = fake_bundle(&dir);
    let store = BackupStore::at(dir.join("backup"));
    let outside = dir.join("outside.txt");
    fs::write(&outside, b"keep me").unwrap();

    let report = store
        .backup(
            &app,
            VERSION,
            &[
                "../outside.txt".to_string(),
                outside.display().to_string(),
                "Contents/../outside.txt".to_string(),
            ],
        )
        .unwrap();

    assert!(report.backed_up.is_empty());
    assert_eq!(report.failed.len(), 3);
    assert_eq!(fs::read(&outside).unwrap(), b"keep me");
    assert!(!store.manifest_path(VERSION).unwrap().exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stale_sets_are_pruned_but_unknown_folders_are_kept() {
    let dir = temp_dir("stale");
    let app = fake_bundle(&dir);
    let store = BackupStore::at(dir.join("backup"));
    store.backup(&app, VERSION, &[SKY.to_string()]).unwrap();
    fs::create_dir_all(store.root().join("notes")).unwrap();

    let removed = store.prune_stale("0.700.0.7000000").unwrap();
    assert_eq!(removed, vec![VERSION.to_string()]);
    assert!(!store.root().join(VERSION).exists());
    assert!(
        store.root().join("notes").is_dir(),
        "a folder this service did not write is never deleted"
    );

    let status = store.status(Some("0.700.0.7000000"));
    assert!(status.current.is_none());
    assert!(status.stale_versions.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn restoring_without_a_backup_set_is_an_error() {
    let dir = temp_dir("missing");
    let app = fake_bundle(&dir);
    let store = BackupStore::at(dir.join("backup"));

    let error = store.restore(&app, VERSION).unwrap_err();
    assert!(error.contains("no backups"), "{error}");
    assert_eq!(fs::read(app.join(SKY)).unwrap(), b"original-sky");

    let _ = fs::remove_dir_all(&dir);
}
