//! A long scroll through 1,500+ game thumbnails: the card lane stays inside its 64 MB byte
//! cap, evicts the rows behind the user before the ones on screen, and never spends a request
//! on a row that has already scrolled past.

use std::collections::HashSet;

use creblox_vm_tests::thumb_pipeline::{
    chunks, still_wanted, TextureBudget, ThumbQueue, Viewport, CARD_TEXTURE_BYTES, MAX_BATCH,
    WIDE_REQUEST, WIDE_TARGET,
};

/// One 256x256 RGBA thumbnail: the worst-case size the spec budgets against.
const THUMB_BYTES: usize = 256 * 256 * 4;

fn card(i: usize) -> String {
    format!("https://cdn.example/thumb-{i}.png")
}

#[test]
fn fifteen_hundred_thumbnails_never_take_the_cache_past_64_mb() {
    assert_eq!(
        CARD_TEXTURE_BYTES,
        64 * 1024 * 1024,
        "the thumbnail cache cap is 64 MB"
    );
    // Without eviction this scroll would hold 366 MB of pixels - the 400 MB spike.
    assert!(THUMB_BYTES * 1_500 > 300 * 1024 * 1024);

    let mut budget = TextureBudget::default();
    let mut peak = 0;
    for i in 0..1_500 {
        budget.insert_card(&card(i), THUMB_BYTES);
        // The grid is showing the last 24 cards it built; everything before scrolled away.
        let keep: HashSet<String> = (i.saturating_sub(23)..=i).map(card).collect();
        let evicted = budget.evictions_keeping_with(&keep, &HashSet::new());
        assert!(
            evicted.iter().all(|url| !keep.contains(url)),
            "evicted a card that is still on screen at card {i}"
        );
        peak = peak.max(budget.card_bytes());
        assert!(
            budget.card_bytes() <= CARD_TEXTURE_BYTES,
            "the cache grew past 64 MB at card {i}"
        );
    }
    assert!(peak <= CARD_TEXTURE_BYTES);
    assert!(
        budget.card_bytes() + THUMB_BYTES > CARD_TEXTURE_BYTES,
        "the cache stays full instead of collapsing to nothing"
    );
}

#[test]
fn the_row_on_screen_survives_a_scroll_the_rows_behind_it_do_not() {
    let mut budget = TextureBudget::default();
    for i in 0..400 {
        budget.insert_card(&card(i), THUMB_BYTES);
        budget.evictions_keeping_with(&HashSet::new(), &HashSet::new());
    }
    assert!(budget.card_bytes() <= CARD_TEXTURE_BYTES);

    // Scroll to the end: the last 24 cards are on screen while the rest goes by.
    let keep: HashSet<String> = (376..400).map(card).collect();
    let mut evicted_all: HashSet<String> = HashSet::new();
    for i in 400..520 {
        budget.insert_card(&card(i), THUMB_BYTES);
        let evicted = budget.evictions_keeping_with(&keep, &HashSet::new());
        assert!(
            evicted.iter().all(|url| !keep.contains(url)),
            "an on-screen card was evicted at card {i}"
        );
        evicted_all.extend(evicted);
    }
    assert!(budget.card_bytes() <= CARD_TEXTURE_BYTES);
    for i in 376..400 {
        assert!(
            !evicted_all.contains(&card(i)),
            "card {i} was on screen and must still be cached"
        );
    }
}

#[test]
fn the_cap_is_hard_even_when_every_cached_card_is_on_screen() {
    let mut budget = TextureBudget::default();
    // 300 x 256 KB = 75 MB, all of it visible (a pathological viewport).
    for i in 0..300 {
        budget.insert_card(&card(i), THUMB_BYTES);
    }
    let keep: HashSet<String> = (0..300).map(card).collect();
    let evicted = budget.evictions_keeping_with(&keep, &HashSet::new());
    assert!(!evicted.is_empty(), "75 MB of visible cards is over the cap");
    assert!(
        budget.card_bytes() <= CARD_TEXTURE_BYTES,
        "the 64 MB cap is not advisory"
    );
}

#[test]
fn a_flick_past_two_screens_cancels_the_rows_left_behind() {
    let mut q = ThumbQueue::new();
    q.push_visible(0..90);
    // One flick later only the last screen and its lookahead are still near the viewport.
    let alive: HashSet<u64> = (80..110).collect();
    // 89 real ids were queued (id 0 is never asked for); ten are still near the viewport.
    let dropped = q.prune(&alive);
    assert_eq!(dropped, 79, "every row scrolled past is cancelled");
    let batch = q.pop_batch(MAX_BATCH);
    assert!(batch.iter().all(|id| alive.contains(id)));
    assert_eq!(batch.len(), 10, "only the surviving visible cards are requested");
    assert_eq!(
        batch.first(),
        Some(&89u64),
        "LIFO: the card that just scrolled into view is first"
    );
}

#[test]
fn a_worker_gate_skips_a_picture_the_user_scrolled_past() {
    let viewport: Viewport = std::sync::Arc::new(std::sync::Mutex::new(
        [7u64, 8].into_iter().collect::<HashSet<u64>>(),
    ));
    assert!(still_wanted(7, &viewport));
    assert!(
        !still_wanted(9, &viewport),
        "a scrolled-past id is cancelled before its fetch or decode"
    );
    assert!(
        still_wanted(0, &viewport),
        "passes, headshots and gallery heroes are never cancelled"
    );
    // The grid scrolls again: the same id is wanted once it is near the viewport.
    *viewport.lock().unwrap() = [9u64].into_iter().collect();
    assert!(still_wanted(9, &viewport));
}

#[test]
fn fifteen_hundred_cards_cost_fifteen_metadata_calls() {
    let ids: Vec<u64> = (1..=1_500).collect();
    let batches = chunks(&ids, MAX_BATCH);
    assert_eq!(batches.len(), 15);
    assert!(batches.iter().all(|batch| batch.len() == 100));
}

#[test]
fn a_grid_thumbnail_never_asks_for_more_than_256_pixels() {
    assert_eq!(WIDE_REQUEST, "256x144");
    assert_eq!(WIDE_TARGET, [256, 144]);
    let (width, height) = WIDE_REQUEST.split_once('x').expect("WxH");
    assert!(width.parse::<u32>().unwrap() <= 256);
    assert!(height.parse::<u32>().unwrap() <= 256);
}
