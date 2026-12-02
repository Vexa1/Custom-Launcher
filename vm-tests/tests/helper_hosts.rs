//! The redirect's file rules, on a real file in a temp folder.
//!
//! Recovery is tested first on purpose: every case here is "what does the file look like after
//! something went wrong", because a wrong answer breaks Roblox networking on the user's Mac.

use std::path::PathBuf;

use creblox_vm_tests::helper_hosts as hosts;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("creblox-hosts-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A file with comments, blank lines, other names and a trailing newline — the shape a real
/// `/etc/hosts` has, and the bytes that must survive untouched.
const ORIGINAL: &str = "\
##
# Host Database
#
# localhost is used to configure the loopback interface
##
127.0.0.1\tlocalhost
255.255.255.255\tbroadcasthost
::1             localhost
fe80::1%lo0     localhost

# a hand-written entry
192.168.1.10    printer.local   printer
# 10.0.0.5 assetdelivery.roblox.com
";

#[test]
fn adds_only_the_block_and_keeps_every_other_byte() {
    let dir = temp_dir("keep");
    let path = dir.join("hosts");
    std::fs::write(&path, ORIGINAL).expect("write original");

    let edited = hosts::plant(ORIGINAL).expect("plant");
    std::fs::write(&path, &edited).expect("write edited");
    let on_disk = std::fs::read_to_string(&path).expect("read edited");

    // Every original line is still there, in order and unchanged.
    let mut rest = on_disk.as_str();
    for line in ORIGINAL.split_inclusive('\n') {
        let at = rest.find(line).unwrap_or_else(|| panic!("lost line {line:?}"));
        rest = &rest[at + line.len()..];
    }
    // Exactly one block, and it is ours.
    assert!(matches!(
        hosts::inspect(&on_disk),
        hosts::Planted::Present { duplicates: 0, .. }
    ));
    assert_eq!(hosts::redirected_hosts(&on_disk), hosts::HOSTS.to_vec());
    assert!(hosts::points_at_us(&on_disk));

    // Removing it gives the original file back, byte for byte.
    let restored = hosts::unplant(&on_disk).expect("unplant");
    std::fs::write(&path, &restored).expect("write restored");
    assert_eq!(std::fs::read(&path).expect("read"), ORIGINAL.as_bytes());
    assert_eq!(hosts::inspect(&restored), hosts::Planted::Absent);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn duplicate_blocks_collapse_to_one() {
    let once = hosts::plant(ORIGINAL).expect("plant");
    let twice = hosts::plant(&once).expect("plant again");
    assert_eq!(once, twice, "planting twice must not add a second block");
    assert!(matches!(
        hosts::inspect(&twice),
        hosts::Planted::Present { duplicates: 0, .. }
    ));
    // Two blocks copied in by hand, and a stale one in the middle, become one.
    let two = format!(
        "{}\n{}\n{}",
        hosts::block(),
        ORIGINAL,
        hosts::block()
    );
    let fixed = hosts::plant(&two).expect("plant over duplicates");
    assert!(matches!(
        hosts::inspect(&fixed),
        hosts::Planted::Present { duplicates: 0, .. }
    ));
    assert_eq!(
        fixed.matches(hosts::BEGIN).count(),
        1,
        "only our single block may remain"
    );
}

#[test]
fn crash_mid_block_is_malformed_and_refused() {
    // A crash after the BEGIN line and two hosts, before END.
    let cut = format!(
        "{ORIGINAL}{}\n127.0.0.1 assetdelivery.roblox.com\n127.0.0.1 fts.rbxcdn.com\n",
        hosts::BEGIN
    );
    match hosts::inspect(&cut) {
        hosts::Planted::Malformed { reason } => assert!(reason.contains("END")),
        other => panic!("expected malformed, got {other:?}"),
    }
    // Editing must refuse rather than write a half-block over the user's file.
    assert!(hosts::plant(&cut).is_err());
    assert!(hosts::unplant(&cut).is_err());

    // An END with no BEGIN is malformed too, and so is BEGIN twice before an END.
    let orphan_end = format!("{ORIGINAL}{}\n", hosts::END);
    assert!(matches!(
        hosts::inspect(&orphan_end),
        hosts::Planted::Malformed { .. }
    ));
    let doubled = format!("{}{}", hosts::BEGIN, hosts::block());
    assert!(matches!(
        hosts::inspect(&doubled),
        hosts::Planted::Malformed { .. }
    ));
}

#[test]
fn stale_block_is_replaced_not_duplicated() {
    // What a crashed run that pointed somewhere else left behind.
    let stale = format!(
        "{ORIGINAL}{}\n10.1.2.3 assetdelivery.roblox.com\n10.1.2.3 fts.rbxcdn.com\n{}\n",
        hosts::BEGIN,
        hosts::END
    );
    assert!(!hosts::points_at_us(&stale), "a foreign address is stale");
    let fixed = hosts::plant(&stale).expect("replace stale block");
    assert!(hosts::points_at_us(&fixed));
    assert_eq!(fixed.matches(hosts::BEGIN).count(), 1);
    assert!(!fixed.contains("10.1.2.3"), "the old block is gone");
    // And removing it from there still gives the original back.
    assert_eq!(hosts::unplant(&fixed).expect("unplant"), ORIGINAL);
}

#[test]
fn restore_after_crash_matches_the_saved_copy() {
    // The backup is written before the first edit; after a crash the file is compared against it.
    let dir = temp_dir("backup");
    let backup = dir.join("hosts.bak");
    let live = dir.join("hosts");
    std::fs::write(&backup, ORIGINAL).expect("write backup");
    std::fs::write(&live, hosts::plant(ORIGINAL).expect("plant")).expect("write live");

    let saved = std::fs::read_to_string(&backup).expect("read backup");
    let current = std::fs::read_to_string(&live).expect("read live");
    assert!(current.contains(hosts::BEGIN), "the crash left the block");
    let restored = hosts::unplant(&current).expect("unplant");
    std::fs::write(&live, &restored).expect("write restored");
    assert_eq!(
        std::fs::read(&live).expect("read"),
        saved.as_bytes(),
        "the restored file must equal the backup byte for byte"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_without_final_newline_keeps_its_lines() {
    let no_newline = "127.0.0.1 localhost\n192.168.1.10 printer";
    let edited = hosts::plant(no_newline).expect("plant");
    assert!(edited.starts_with("127.0.0.1 localhost\n192.168.1.10 printer\n"));
    let restored = hosts::unplant(&edited).expect("unplant");
    assert_eq!(restored.trim_end(), no_newline);
    assert_eq!(restored.lines().count(), 2);
}

#[test]
fn a_block_at_startup_is_stale_only_when_nothing_answers() {
    // What the startup sweep decides, with the probe's answer passed in.
    let planted = hosts::plant(ORIGINAL).expect("plant");
    assert!(hosts::stale(&planted, false), "a dead port means stale");
    assert!(!hosts::stale(&planted, true), "a live listener is not stale");
    assert!(!hosts::stale(ORIGINAL, false), "no block is not stale");
    let damaged = format!("{ORIGINAL}{}\n", hosts::BEGIN);
    assert!(!hosts::stale(&damaged, false), "a damaged marker is not a block");
}

#[test]
fn only_verified_asset_hosts_are_named_one_at_a_time() {
    // The list is the only place a host is added: assetdelivery is verified, the other asset
    // hosts stay out until each is tested on a real Mac.
    assert_eq!(hosts::HOSTS.to_vec(), vec!["assetdelivery.roblox.com"]);
    let planted = hosts::plant(ORIGINAL).expect("plant");
    assert_eq!(
        hosts::redirected_hosts(&planted),
        vec!["assetdelivery.roblox.com".to_string()]
    );
    let block = hosts::block();
    for not_yet in ["fts.rbxcdn.com", "contentdelivery.roblox.com"] {
        assert!(
            !block.contains(not_yet),
            "{not_yet} must stay out of the block until it is verified"
        );
    }
    for forbidden in [
        "www.roblox.com",
        "auth.roblox.com",
        "login.roblox.com",
        "apis.roblox.com",
        "setup.rbxcdn.com",
        " apis.rbxcdn.com",
    ] {
        assert!(
            !block.contains(forbidden),
            "the block must never name {forbidden}"
        );
    }
    // Every line in the block points at this Mac.
    for line in block.lines() {
        if !line.starts_with('#') {
            assert!(line.starts_with("127.0.0.1 "), "unexpected line {line:?}");
        }
    }
}

#[test]
fn only_verified_names_can_be_planted_and_an_empty_block_is_refused() {
    assert!(
        hosts::block_for(&[]).is_err(),
        "a block naming nothing is not a redirect"
    );
    assert!(
        hosts::block_for(&["example.com"]).is_err(),
        "a host outside HOSTS cannot be written"
    );
    let block = hosts::block_for(hosts::HOSTS).expect("the verified hosts");
    assert_eq!(block, hosts::block(), "the subset builder matches the full block");
    let text = "127.0.0.1 localhost\n";
    let planted = hosts::plant_for(text, hosts::HOSTS).expect("plant");
    assert!(hosts::points_at_us(&planted));
    assert_eq!(
        hosts::redirected_hosts(&planted),
        hosts::HOSTS
            .iter()
            .map(|host| host.to_string())
            .collect::<Vec<_>>()
    );
}
