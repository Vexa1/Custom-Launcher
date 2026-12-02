//! The Roblox cache is moved, never deleted, and a restore puts it back without overwriting.

use std::fs;

use creblox_vm_tests::roblox_cache;

fn sandbox(tag: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "creblox-cache-{tag}-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = fs::remove_dir_all(&root);
    let source = root.join("Roblox");
    let backups = root.join("backups");
    fs::create_dir_all(&source).expect("source");
    (root, source, backups)
}

fn write_cache(source: &std::path::Path) {
    fs::create_dir_all(source.join("rbx-storage")).expect("storage dir");
    fs::write(source.join("rbx-storage").join("blob"), b"x").expect("blob");
    for name in [
        "rbx-storage-sc",
        "rbx-storage.db",
        "rbx-storage.db-shm",
        "rbx-storage.db-wal",
        "rbx-storage.id",
    ] {
        fs::write(source.join(name), b"y").expect(name);
    }
    // Neither of these is ever moved.
    fs::create_dir_all(source.join("InExperience_cache")).expect("in-experience");
    fs::write(source.join("InExperience_cache").join("keep"), b"z").expect("keep");
    fs::create_dir_all(source.join("UniversalApp_cache")).expect("universal");
}

#[test]
fn clearing_moves_the_six_items_and_restoring_puts_them_back() {
    let (root, source, backups) = sandbox("roundtrip");
    write_cache(&source);

    let message = roblox_cache::clear_in(&source, &backups).expect("clear");
    assert!(message.contains("Moved 6 item(s)"), "{message}");
    for name in roblox_cache::NAMES {
        assert!(!source.join(name).exists(), "{name} was left behind");
    }
    assert!(
        source.join("InExperience_cache").join("keep").exists(),
        "InExperience_cache must not be touched"
    );
    assert!(
        source.join("UniversalApp_cache").is_dir(),
        "UniversalApp_cache must not be touched"
    );

    let restored = roblox_cache::restore_from(&source, &backups).expect("restore");
    assert!(restored.contains("Restored 6 item(s)"), "{restored}");
    assert!(source.join("rbx-storage").join("blob").exists());
    assert!(source.join("rbx-storage.db").exists());
    assert!(
        roblox_cache::newest_backup_in(&backups).is_none(),
        "the emptied backup folder is gone"
    );

    // Nothing to move is an answer, not an error.
    fs::remove_dir_all(source.join("rbx-storage")).expect("clean storage");
    for name in [
        "rbx-storage-sc",
        "rbx-storage.db",
        "rbx-storage.db-shm",
        "rbx-storage.db-wal",
        "rbx-storage.id",
    ] {
        fs::remove_file(source.join(name)).expect(name);
    }
    let again = roblox_cache::clear_in(&source, &backups).expect("second clear");
    assert!(again.contains("Nothing to move"), "{again}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_restore_refuses_to_overwrite_and_keeps_the_backup() {
    let (root, source, backups) = sandbox("overwrite");
    write_cache(&source);
    let message = roblox_cache::clear_in(&source, &backups).expect("clear");
    assert!(message.contains("Moved 6 item(s)"), "{message}");

    // Roblox recreated one of them while the backup was sitting there.
    fs::write(source.join("rbx-storage.db"), b"new").expect("recreated");

    let restored = roblox_cache::restore_from(&source, &backups).expect("restore");
    assert!(restored.contains("Restored 5 item(s)"), "{restored}");
    assert!(
        restored.contains("rbx-storage.db"),
        "the skipped item is named: {restored}"
    );
    assert_eq!(
        fs::read(source.join("rbx-storage.db")).expect("read"),
        b"new",
        "the file Roblox wrote is not overwritten"
    );
    let kept = roblox_cache::newest_backup_in(&backups).expect("backup kept");
    assert!(kept.join("rbx-storage.db").exists(), "the backup copy stays");

    let _ = fs::remove_dir_all(&root);
}
