//! The Roblox bundle safety service: per-file backup with a manifest, integrity verification,
//! restore that writes only listed files, stale-version pruning, and path refusals. Every
//! bundle here is a temp directory; no Roblox install and no macOS tool is used.

use creblox_vm_tests::roblox_bundle::{
    app_bundle_for_player, ca_block_present, ca_bundle_status, ca_root_in_text,
    count_certificates, install_ca_in_bundle, parse_bundle_version, remove_ca_from_bundle,
    strip_ca_block, version_from_plist_bytes, BackupStore, CaFileResult, ResignReport,
    SignatureState, CA_BLOCK_END, CA_BLOCK_BEGIN, CA_BUNDLE_FILES, UNVERSIONED,
};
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

// ---- CA inside Roblox's own bundle -------------------------------------------------------

const CA_PEM: &str = "-----BEGIN CERTIFICATE-----\nMIIBcreblox-test-root\n-----END CERTIFICATE-----\n";

fn fake_ca_bundle(root: &Path) -> PathBuf {
    let app = root.join("Roblox.app");
    for relative in CA_BUNDLE_FILES {
        let path = app.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"# Roblox bundled roots\nsystem-root\n").unwrap();
    }
    fs::create_dir_all(app.join("Contents/Resources/content")).unwrap();
    fs::write(app.join("Contents/Resources/content/untouched.bin"), b"do-not-touch").unwrap();
    fs::write(
        app.join("Contents/Info.plist"),
        r#"<plist><dict><key>CFBundleShortVersionString</key><string>0.660.0.6600672</string></dict></plist>"#,
    )
    .unwrap();
    app
}

fn fake_resign(_: &Path) -> Result<ResignReport, String> {
    Ok(ResignReport {
        quarantine_cleared: true,
        signature: SignatureState::Unknown,
    })
}

fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push((path.clone(), fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn adds_the_ca_to_both_files_and_touches_nothing_else() {
    let root = temp_dir("ca-install");
    let app = fake_ca_bundle(&root);
    let store = BackupStore::at(root.join("backups"));
    let before = tree(&app);
    let report = install_ca_in_bundle(&store, &app, VERSION, CA_PEM, false, fake_resign)
        .expect("install");
    assert_eq!(report.added, 2);
    assert_eq!(report.already, 0);
    assert!(report.resign.is_some());
    for relative in CA_BUNDLE_FILES {
        let text = fs::read_to_string(app.join(relative)).unwrap();
        assert!(ca_block_present(&text), "{relative} has the block");
        assert!(text.contains("MIIBcreblox-test-root"));
        assert!(text.starts_with("# Roblox bundled roots\nsystem-root\n"));
    }
    let after = tree(&app);
    let changed: Vec<_> = before
        .iter()
        .filter(|(path, bytes)| {
            after
                .iter()
                .find(|(other, _)| other == path)
                .is_some_and(|(_, now)| now != bytes)
        })
        .map(|(path, _)| path.strip_prefix(&app).unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(changed.len(), 2, "only the two CA files changed: {changed:?}");
    for relative in CA_BUNDLE_FILES {
        assert!(changed.contains(&relative.to_string()));
    }
    assert_eq!(before.len(), after.len(), "no files were created");
    let manifest = store.load_manifest(VERSION).unwrap().expect("manifest");
    assert_eq!(manifest.files.len(), 2);
    assert!(report.ok(), "both files verified: {:?}", report.files);
    for relative in CA_BUNDLE_FILES {
        let saved = backup_path(&store, relative);
        assert_eq!(
            fs::read_to_string(&saved).unwrap(),
            "# Roblox bundled roots\nsystem-root\n",
            "{relative} was backed up before the edit"
        );
        let now = fs::read_to_string(app.join(relative)).unwrap();
        assert_eq!(count_certificates(&now), 1, "one root was appended");
        assert!(ca_root_in_text(CA_PEM, &now));
    }
    let status = ca_bundle_status(&app, Some(VERSION), &store, CA_PEM);
    assert!(status.installed());
    for file in &status.files {
        assert!(file.present && file.root_present && file.backed_up);
        assert_eq!(file.certs, 1);
        assert!(file.read_error.is_none());
    }
}

#[test]
fn installing_twice_keeps_the_original_backups_and_reports_already() {
    let root = temp_dir("ca-idempotent");
    let app = fake_ca_bundle(&root);
    let store = BackupStore::at(root.join("backups"));
    install_ca_in_bundle(&store, &app, VERSION, CA_PEM, false, fake_resign).expect("first");
    let again = install_ca_in_bundle(&store, &app, VERSION, CA_PEM, false, fake_resign)
        .expect("second");
    assert_eq!(again.added, 0);
    assert_eq!(again.already, 2);
    for relative in CA_BUNDLE_FILES {
        let saved = backup_path(&store, relative);
        assert_eq!(
            fs::read_to_string(&saved).unwrap(),
            "# Roblox bundled roots\nsystem-root\n",
            "the backup still holds the original"
        );
        let text = fs::read_to_string(app.join(relative)).unwrap();
        assert_eq!(text.matches(CA_BLOCK_BEGIN).count(), 1, "one block only");
    }
}

#[test]
fn a_block_from_an_older_root_is_replaced_not_reported_as_present() {
    let root = temp_dir("ca-old-root");
    let app = fake_ca_bundle(&root);
    let store = BackupStore::at(root.join("backups"));
    let pristine = "# Roblox bundled roots\nsystem-root\n";
    let relatives: Vec<String> = CA_BUNDLE_FILES.iter().map(|p| p.to_string()).collect();
    // The real 0.5.110 tree: a pristine backup already exists, then its block was added.
    store.backup(&app, VERSION, &relatives).expect("pristine backup");
    const OLD_PEM: &str =
        "-----BEGIN CERTIFICATE-----\nMIIBold-ecdsa-root\n-----END CERTIFICATE-----\n";
    for relative in CA_BUNDLE_FILES {
        fs::write(
            app.join(relative),
            format!("{pristine}\n{CA_BLOCK_BEGIN}\n{OLD_PEM}{CA_BLOCK_END}\n"),
        )
        .unwrap();
    }
    let status = ca_bundle_status(&app, Some(VERSION), &store, CA_PEM);
    assert!(!status.installed(), "an older root is not this machine's root");
    assert!(
        status.files.iter().all(|f| f.present && !f.root_present),
        "the marker is there, the current root is not"
    );

    let report = install_ca_in_bundle(&store, &app, VERSION, CA_PEM, false, fake_resign)
        .expect("replace");
    assert!(report.ok(), "{report:?}");
    assert_eq!(report.added, 2, "a replacement counts as a write");
    assert_eq!(report.already, 0);
    assert!(report.resign.is_some(), "the bundle is re-signed");
    for relative in CA_BUNDLE_FILES {
        let text = fs::read_to_string(app.join(relative)).unwrap();
        assert_eq!(text.matches(CA_BLOCK_BEGIN).count(), 1, "one block only");
        assert!(!text.contains("MIIBold-ecdsa-root"), "the old root is gone");
        assert!(ca_root_in_text(CA_PEM, &text));
        assert_eq!(text.matches("system-root").count(), 1, "the rest is untouched");
        assert_eq!(
            fs::read_to_string(backup_path(&store, relative)).unwrap(),
            pristine,
            "the oldest backup is never overwritten"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refuses_to_edit_while_roblox_is_running() {
    let root = temp_dir("ca-running");
    let app = fake_ca_bundle(&root);
    let store = BackupStore::at(root.join("backups"));
    let before = tree(&app);
    let error = install_ca_in_bundle(&store, &app, VERSION, CA_PEM, true, fake_resign)
        .expect_err("refused");
    assert!(error.contains("Quit Roblox"));
    assert_eq!(tree(&app), before);
    assert!(store.load_manifest(VERSION).unwrap().is_none());
    let error = remove_ca_from_bundle(&store, &app, VERSION, true, fake_resign)
        .expect_err("refused");
    assert!(error.contains("Quit Roblox"));
}

#[test]
fn removes_the_ca_and_restores_the_original_hashes() {
    let root = temp_dir("ca-remove");
    let app = fake_ca_bundle(&root);
    let store = BackupStore::at(root.join("backups"));
    install_ca_in_bundle(&store, &app, VERSION, CA_PEM, false, fake_resign).expect("install");
    let report = remove_ca_from_bundle(&store, &app, VERSION, false, fake_resign).expect("remove");
    assert_eq!(report.restored, 2);
    assert_eq!(report.stripped, 0);
    assert!(report.resign.is_some());
    for relative in CA_BUNDLE_FILES {
        let text = fs::read_to_string(app.join(relative)).unwrap();
        assert_eq!(text, "# Roblox bundled roots\nsystem-root\n");
        assert!(!ca_block_present(&text));
        assert_eq!(
            fs::read(backup_path(&store, relative)).unwrap(),
            fs::read(app.join(relative)).unwrap()
        );
    }
    let status = ca_bundle_status(&app, Some(VERSION), &store, CA_PEM);
    assert!(!status.any_present());
    assert_eq!(status.label(), "no (0/2)");
}

#[test]
fn removal_strips_the_block_when_no_backup_exists() {
    let root = temp_dir("ca-strip");
    let app = fake_ca_bundle(&root);
    let store = BackupStore::at(root.join("backups"));
    let relative = CA_BUNDLE_FILES[0];
    let path = app.join(relative);
    let original = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        format!("{original}\n{CA_BLOCK_BEGIN}\n{CA_PEM}{CA_BLOCK_END}\n"),
    )
    .unwrap();
    let report = remove_ca_from_bundle(&store, &app, VERSION, false, fake_resign).expect("strip");
    assert_eq!(report.restored, 0);
    assert_eq!(report.stripped, 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert!(report.resign.is_some());
}

#[test]
fn a_roblox_update_gets_its_own_backup_set() {
    let root = temp_dir("ca-version");
    let store = BackupStore::at(root.join("backups"));
    let v1 = fake_ca_bundle(&root.join("v1"));
    install_ca_in_bundle(&store, &v1, VERSION, CA_PEM, false, fake_resign).expect("v1");
    let new_app = fake_ca_bundle(&root.join("v2"));
    let new_version = "0.661.0.6611000";
    let status = ca_bundle_status(&new_app, Some(new_version), &store, CA_PEM);
    assert_eq!(status.label(), "no (0/2)");
    install_ca_in_bundle(&store, &new_app, new_version, CA_PEM, false, fake_resign)
        .expect("v2");
    assert!(store.load_manifest(VERSION).unwrap().is_some());
    assert!(store.load_manifest(new_version).unwrap().is_some());
    assert_eq!(
        fs::read_to_string(backup_path(&store, CA_BUNDLE_FILES[0])).unwrap(),
        "# Roblox bundled roots\nsystem-root\n",
        "the old version's backup was not reused"
    );
}

#[test]
fn block_stripping_leaves_the_rest_of_the_file_alone() {
    let original = "# roots\nfirst\n";
    let text = format!("{original}\n{CA_BLOCK_BEGIN}\n{CA_PEM}{CA_BLOCK_END}\n");
    let (cleaned, removed) = strip_ca_block(&text);
    assert!(removed);
    assert_eq!(cleaned, original);
    assert_eq!(strip_ca_block(original), (original.to_string(), false));
    assert!(!ca_block_present(&cleaned));
}

#[test]
fn an_unreadable_file_is_reported_by_path_and_the_other_still_changes() {
    let root = temp_dir("ca-unreadable");
    let app = fake_ca_bundle(&root);
    let store = BackupStore::at(root.join("backups"));
    let blocked = app.join(CA_BUNDLE_FILES[1]);
    fs::remove_file(&blocked).unwrap();
    fs::create_dir_all(&blocked).unwrap();
    let report = install_ca_in_bundle(&store, &app, VERSION, CA_PEM, false, fake_resign)
        .expect("per-file report");
    assert!(!report.ok());
    assert_eq!(report.failures(), 1);
    assert_eq!(report.files[0].result, CaFileResult::Added);
    let failed = &report.files[1];
    assert_eq!(failed.result, CaFileResult::Failed);
    assert!(
        failed.detail.contains(CA_BUNDLE_FILES[1]),
        "the failure names the file: {}",
        failed.detail
    );
    assert!(
        failed.detail.contains("Is a directory") || failed.detail.contains("errno"),
        "the failure names the reason: {}",
        failed.detail
    );
    let status = ca_bundle_status(&app, Some(VERSION), &store, CA_PEM);
    assert!(status.files[0].present && status.files[0].root_present);
    assert!(status.files[1].read_error.is_some());
}

#[test]
fn a_binary_plist_still_yields_the_version_without_macos_tools() {
    let mut bytes = b"bplist00".to_vec();
    bytes.extend_from_slice(b"\x5f\x10\x18CFBundleShortVersionString");
    bytes.extend_from_slice(b"\x00\x00\x00\x00\xd1\x01\x02");
    bytes.extend_from_slice(b"0.660.0.6600672");
    bytes.push(0);
    assert_eq!(
        version_from_plist_bytes(&bytes).as_deref(),
        Some("0.660.0.6600672")
    );
    assert_eq!(version_from_plist_bytes(b"not a plist"), None);
}

#[test]
fn an_unknown_version_never_prunes_a_backup_set() {
    let root = temp_dir("ca-unversioned");
    let app = fake_ca_bundle(&root);
    let store = BackupStore::at(root.join("backups"));
    install_ca_in_bundle(&store, &app, VERSION, CA_PEM, false, fake_resign).expect("install");
    let removed = store.prune_stale(UNVERSIONED).unwrap();
    assert!(removed.is_empty());
    assert!(store.load_manifest(VERSION).unwrap().is_some());
}
