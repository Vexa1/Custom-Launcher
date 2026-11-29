//! Pure tests for the customizable Discord Rich Presence.
//!
//! The IPC socket is not opened here: the tests drive the same renderer and equality gate the
//! worker uses, then parse the exact SET_ACTIVITY payload it would send.

use creblox_vm_tests::discord_rpc::{
    ActivityGate, DiscordButton, PresenceContext, PresenceOptions, build_set_activity_payload,
    render_game_activity, render_template,
};

fn sample() -> PresenceContext {
    PresenceContext {
        game: Some("Murder Mystery 2".to_string()),
        username: Some("maya".to_string()),
        display_name: Some("Maya".to_string()),
        place_id: Some(142823291),
        players: Some(12),
        region: Some("Sydney, AU".to_string()),
        ping_ms: Some(32),
        party_size: Some(3),
        party_max: Some(8),
        game_icon: Some("https://tr.rbxcdn.com/example.png".to_string()),
    }
}

#[test]
fn template_tokens_substitute_cleanly() {
    let ctx = sample();
    assert_eq!(
        render_template("Playing {game}", &ctx, "CREBLOX"),
        "Playing Murder Mystery 2"
    );
    assert_eq!(
        render_template("In {region} · {ping} ms", &ctx, "In-game via CREBLOX"),
        "In Sydney, AU · 32 ms"
    );
    assert_eq!(
        render_template("Party ({party_size}/{party_max})", &ctx, "Solo"),
        "Party (3/8)"
    );
    assert_eq!(
        render_template(
            "{display_name} (@{username}) · {players} players · {place_id}",
            &ctx,
            "CREBLOX"
        ),
        "Maya (@maya) · 12 players · 142823291"
    );
}

#[test]
fn unknown_or_absent_values_disappear_with_their_separator() {
    let empty = PresenceContext::default();
    assert_eq!(
        render_template("Playing {game}", &empty, "Browsing CREBLOX"),
        "Browsing CREBLOX",
        "a template whose only token is unknown falls back"
    );
    assert_eq!(
        render_template("In {region} · {ping} ms", &empty, "In-game via CREBLOX"),
        "In-game via CREBLOX",
        "missing values must not leave a fragment like \"In · ms\""
    );

    let region_only = PresenceContext {
        region: Some("Sydney, AU".to_string()),
        ..PresenceContext::default()
    };
    assert_eq!(
        render_template("In {region} · {ping} ms", &region_only, "In-game"),
        "In Sydney, AU",
        "the missing ping disappears together with · and ms"
    );

    let ping_only = PresenceContext {
        ping_ms: Some(32),
        ..PresenceContext::default()
    };
    assert_eq!(
        render_template("{region} · {ping} ms", &ping_only, "In-game"),
        "32 ms",
        "the missing region takes its separator with it"
    );

    assert_eq!(
        render_template("Just chatting", &empty, "CREBLOX"),
        "Just chatting",
        "literal custom text does not need a token"
    );
    assert_eq!(
        render_template("{unknown_token} hello", &empty, "CREBLOX"),
        "CREBLOX",
        "unknown tokens use the fallback rather than leaking braces"
    );
}

#[test]
fn display_toggles_build_the_expected_assets_and_buttons() {
    let ctx = sample();
    let options = PresenceOptions::default();
    let activity = render_game_activity(
        &ctx,
        &options,
        Some(1_700_000_000),
        "Murder Mystery 2",
        "Sydney, AU",
    );
    assert_eq!(activity.start_epoch_secs, 1_700_000_000);
    assert_eq!(activity.large_image.as_deref(), ctx.game_icon.as_deref());
    assert!(activity.small_image.is_some());
    assert_eq!(activity.buttons.len(), 1);
    assert_eq!(activity.buttons[0].label, "View Game");
    assert_eq!(
        activity.buttons[0].url,
        "https://www.roblox.com/games/142823291"
    );

    let mut off = options.clone();
    off.show_elapsed = false;
    off.show_game_icon = false;
    off.show_badge = false;
    off.show_game_button = false;
    let minimal =
        render_game_activity(&ctx, &off, Some(1_700_000_000), "Murder Mystery 2", "Sydney, AU");
    assert_eq!(minimal.start_epoch_secs, 0);
    assert!(minimal.large_image.is_none());
    assert!(minimal.small_image.is_none());
    assert!(minimal.buttons.is_empty());
}

#[test]
fn identical_activity_is_deduplicated_and_off_clears_cleanly() {
    let ctx = sample();
    let options = PresenceOptions::default();
    let activity = render_game_activity(&ctx, &options, Some(1_700_000_000), "Game", "State");
    let mut gate = ActivityGate::default();
    let mut writes = 0;

    for _ in 0..10 {
        if gate.should_send("1005469189907173486", Some(&activity)) {
            writes += 1;
        }
    }
    assert_eq!(writes, 1, "identical rendered payloads must write once");

    let mut changed = activity.clone();
    changed.state.push_str("!");
    assert!(
        gate.should_send("1005469189907173486", Some(&changed)),
        "a changed rendered state must write again"
    );
    assert!(
        !gate.should_send("1005469189907173486", Some(&changed)),
        "the changed payload is now the cached one"
    );

    // Turning Rich Presence off sends the explicit null activity. This is the same payload
    // the worker uses when it disconnects, and it must parse as SET_ACTIVITY + null.
    let cleared = build_set_activity_payload(42, None, 7);
    let value: serde_json::Value = serde_json::from_str(&cleared).expect("clear payload JSON");
    assert_eq!(value["cmd"], "SET_ACTIVITY");
    assert!(value["args"]["activity"].is_null());

    assert!(
        gate.should_send("1005469189907173486", None),
        "clearing is a distinct state and must be published"
    );
    assert!(
        !gate.should_send("1005469189907173486", None),
        "a repeated clear is deduplicated"
    );
}

#[test]
fn two_buttons_are_serialized_in_order() {
    let activity = creblox_vm_tests::discord_rpc::DiscordActivity {
        details: "Murder Mystery 2".to_string(),
        state: "Sydney, AU".to_string(),
        start_epoch_secs: 0,
        large_image: None,
        large_text: None,
        small_image: None,
        small_text: None,
        buttons: vec![
            DiscordButton {
                label: "View Game".to_string(),
                url: "https://www.roblox.com/games/1".to_string(),
            },
            DiscordButton {
                label: "Party Invite".to_string(),
                url: "https://example.com/party".to_string(),
            },
        ],
    };
    let raw = build_set_activity_payload(42, Some(&activity), 7);
    let value: serde_json::Value = serde_json::from_str(&raw).expect("activity payload JSON");
    assert_eq!(value["args"]["activity"]["buttons"][0]["label"], "View Game");
    assert_eq!(
        value["args"]["activity"]["buttons"][1]["label"],
        "Party Invite"
    );
}
