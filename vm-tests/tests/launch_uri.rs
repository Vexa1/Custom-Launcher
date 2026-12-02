//! The launch URI parser: the place id is the only part ever recorded or logged.

use creblox_vm_tests::roblox_process::place_id_from_uri;

#[test]
fn the_place_id_is_read_from_a_real_launch_uri() {
    let uri = "roblox-player:1+launchmode:play+gameinfo:ABC123+launchtime:1700000000000\
+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3FplaceId%3D1818%26\
request%3DRequestGame%26browserTrackerId%3D1+robloxLocale:en_us+gameLocale:en_us";
    assert_eq!(place_id_from_uri(uri), 1818);
}

#[test]
fn a_plain_place_id_and_a_missing_one_are_handled() {
    assert_eq!(
        place_id_from_uri("roblox-player:1+launchmode:play+placelauncherurl:https://x/?placeId=920587237"),
        920_587_237
    );
    assert_eq!(
        place_id_from_uri("roblox-player:1+launchmode:play+gameinfo:ticket"),
        0
    );
    assert_eq!(place_id_from_uri("not a uri"), 0);
}
