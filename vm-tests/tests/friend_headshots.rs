//! Friends' faces on the Home strip are not grid rows: scrolling the vertical game grid must
//! never cancel, prune or evict a visible friend headshot, and a `Pending` CDN slot must be
//! asked for again instead of settling on a grey circle.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use creblox_vm_tests::thumb_pipeline::{
    chunks, headshot_action, headshot_pending, headshots_to_retry, still_wanted, HeadshotAction,
    TextureBudget, Viewport, CARD_TEXTURE_BYTES, FRIEND_LOOKAHEAD, HEADSHOT_ATTEMPTS,
    HEADSHOT_ID_RETRY, HEADSHOT_TEXTURE_CAP, HEADSHOT_URL_RETRY, MAX_BATCH,
};

/// One 256x256 RGBA card: the worst case the card lane budgets against.
const CARD_BYTES: usize = 256 * 256 * 4;

fn face(name: &str) -> String {
    format!("https://tr.rbxcdn.com/{name}/150/150/AvatarHeadshot/Png")
}

fn card(i: usize) -> String {
    format!("https://tr.rbxcdn.com/card-{i}/256/144/Image/Png")
}

#[test]
fn the_grid_viewport_never_cancels_a_friend_headshot() {
    let viewport: Viewport = Arc::new(Mutex::new((0..24).collect::<HashSet<u64>>()));
    // A headshot is decoded as id 0, the "not a grid row" id: the workers' vertical gate
    // never drops it, however far the game grid has scrolled.
    for screen in 0..1_500u64 {
        *viewport.lock().unwrap() = (screen..screen + 24).collect();
        assert!(still_wanted(0, &viewport));
    }
    // A game card in that same churn is cancelled the moment it leaves the grid, while the
    // friend's face is still never cancelled.
    *viewport.lock().unwrap() = (1_476..1_500).collect();
    assert!(still_wanted(1_480, &viewport));
    assert!(!still_wanted(1_000, &viewport));
    assert!(still_wanted(0, &viewport));
}

#[test]
fn scrolling_fifteen_hundred_cards_never_evicts_a_visible_face() {
    let friends: [&str; 5] = ["zay", "CodyJebs", "Sakura", "Banana", "vinebb"];
    let faces: HashSet<String> = friends.iter().map(|n| face(n)).collect();
    let mut budget = TextureBudget::default();
    for url in &faces {
        budget.insert_headshot(url);
    }

    let mut evicted_faces: Vec<String> = Vec::new();
    for i in 0..1_500 {
        budget.insert_card(&card(i), CARD_BYTES);
        // The grid is showing the last 24 cards it built; everything before scrolled away.
        let cards_on_screen: HashSet<String> = (i.saturating_sub(23)..=i).map(card).collect();
        let evicted = budget.evictions_keeping_with(&cards_on_screen, &faces);
        evicted_faces.extend(evicted.into_iter().filter(|url| faces.contains(url)));
        assert!(
            budget.card_bytes() <= CARD_TEXTURE_BYTES,
            "the card lane still obeys its 64 MB cap"
        );
    }
    assert!(
        evicted_faces.is_empty(),
        "a friend the strip is showing lost its face: {evicted_faces:?}"
    );
}

#[test]
fn the_headshot_lane_protects_visible_faces_and_keeps_its_cap_hard() {
    let shot = |i: usize| format!("https://cdn.example/face-{i}.png");
    let mut budget = TextureBudget::default();
    for i in 0..HEADSHOT_TEXTURE_CAP {
        budget.insert_headshot(&shot(i));
    }
    let keep: HashSet<String> = (0..HEADSHOT_TEXTURE_CAP).map(shot).collect();
    assert!(
        budget
            .evictions_keeping_with(&HashSet::new(), &keep)
            .is_empty(),
        "a full lane of visible faces fits without evicting one"
    );

    // One face too many: the oldest off-screen one goes, never a visible one.
    budget.insert_headshot(&shot(HEADSHOT_TEXTURE_CAP));
    let visible: HashSet<String> = (5..=HEADSHOT_TEXTURE_CAP).map(shot).collect();
    assert_eq!(
        budget.evictions_keeping_with(&HashSet::new(), &visible),
        vec![shot(0)]
    );

    // Every face on screen: the cap still wins, oldest first.
    budget.insert_headshot(&shot(0));
    let all: HashSet<String> = (0..=HEADSHOT_TEXTURE_CAP).map(shot).collect();
    assert_eq!(
        budget.evictions_keeping_with(&HashSet::new(), &all),
        vec![shot(1)],
        "the face cap is not advisory"
    );
}

#[test]
fn a_pending_headshot_slot_is_retried_instead_of_remembered_as_no_face() {
    assert!(headshot_pending("Pending", ""));
    assert!(headshot_pending("Completed", "   "));
    assert!(!headshot_pending("Completed", &face("zay")));
    let rows = vec![
        (11u64, "Pending".to_string(), String::new()),
        (12, "Completed".to_string(), face("CodyJebs")),
        (13, "Completed".to_string(), String::new()),
    ];
    assert_eq!(headshots_to_retry(&rows), vec![11, 13]);
    assert!(
        HEADSHOT_ATTEMPTS >= 2,
        "a pending slot is asked for again, not remembered as blank"
    );
}

#[test]
fn a_face_with_a_url_is_fetched_once_per_retry_window() {
    let now = Instant::now();
    let url = face("zay");
    assert_eq!(
        headshot_action(7, &url, false, false, None, None, now),
        HeadshotAction::FetchUrl,
        "a face that was never tried is fetched"
    );
    // Loaded, downloading or queued: no request.
    assert_eq!(
        headshot_action(7, &url, true, false, None, None, now),
        HeadshotAction::Idle
    );
    // A face whose download failed waits out its retry window.
    let recent = now - Duration::from_millis(100);
    assert_eq!(
        headshot_action(7, &url, false, false, Some(recent), None, now),
        HeadshotAction::Idle
    );
    let stale = now - HEADSHOT_URL_RETRY - Duration::from_millis(1);
    assert_eq!(
        headshot_action(7, &url, false, false, Some(stale), None, now),
        HeadshotAction::FetchUrl
    );
    // An evicted face (not loaded, retry window passed) is asked for again.
    assert_eq!(
        headshot_action(7, &url, false, false, Some(stale), Some(stale), now),
        HeadshotAction::FetchUrl
    );
}

#[test]
fn an_unrendered_face_is_resolved_by_id_on_a_slower_clock() {
    let now = Instant::now();
    assert_eq!(
        headshot_action(42, "", false, false, None, None, now),
        HeadshotAction::ResolveId,
        "a blank face is asked for by user id"
    );
    assert_eq!(
        headshot_action(42, "   ", false, false, None, None, now),
        HeadshotAction::ResolveId
    );
    // Already batched: not asked twice.
    assert_eq!(
        headshot_action(42, "", false, true, None, None, now),
        HeadshotAction::Idle
    );
    // A pending avatar renders on a slower clock than a failed download.
    let recent = now - Duration::from_secs(1);
    assert_eq!(
        headshot_action(42, "", false, false, None, Some(recent), now),
        HeadshotAction::Idle
    );
    let stale = now - HEADSHOT_ID_RETRY - Duration::from_millis(1);
    assert_eq!(
        headshot_action(42, "", false, false, None, Some(stale), now),
        HeadshotAction::ResolveId
    );
    // No user to ask about.
    assert_eq!(
        headshot_action(0, "", false, false, None, None, now),
        HeadshotAction::Idle
    );
}

#[test]
fn two_hundred_and_fifty_friend_faces_cost_three_batched_calls() {
    let ids: Vec<u64> = (1..=250).collect();
    let batches = chunks(&ids, MAX_BATCH);
    assert_eq!(batches.len(), 3);
    assert_eq!(batches[0].len(), 100);
    assert_eq!(batches[1].len(), 100);
    assert_eq!(batches[2].len(), 50);
    // The strip's horizontal lookahead is about a screen of faces, not the whole list.
    assert_eq!(FRIEND_LOOKAHEAD, 12);
}
