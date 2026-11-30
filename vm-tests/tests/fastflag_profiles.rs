use creblox_vm_tests::fastflag_profiles::{
    FlagMap, delete_from, filter, load_from, save_to,
};
use serde_json::json;

fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("creblox-vm-{name}-{}.json", std::process::id()))
}

#[test]
fn profile_store_round_trips_and_filters() {
    let path = temp("profiles");
    let _ = std::fs::remove_file(&path);
    let mut flags = FlagMap::new();
    flags.insert("FFlagFast".into(), json!(true));
    flags.insert("DFIntQuality".into(), json!(5));

    assert_eq!(save_to(&path, "Fast", &flags).unwrap(), "Fast");
    assert_eq!(load_from(&path).get("Fast"), Some(&flags));
    assert_eq!(filter(&flags, "fflag").len(), 1);
    assert_eq!(filter(&flags, "5").len(), 1);

    delete_from(&path, "Fast").unwrap();
    assert!(load_from(&path).is_empty());
    let _ = std::fs::remove_file(&path);
}
