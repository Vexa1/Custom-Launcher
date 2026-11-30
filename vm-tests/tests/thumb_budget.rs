//! Byte-capped texture lanes: cards are evicted by measured pixels, by least recent use.
//!
//! `src/thumb_pipeline.rs` is the real module, included by path. These tests model the launcher
//! uploading card thumbnails and Game Details gallery pictures into the same `thumb_tex` map:
//! the card lane is capped in bytes (not card count) and is least-recently-used, the gallery
//! and pass lanes are separate, and none of them may evict another lane's pictures.

use std::collections::HashSet;

use creblox_vm_tests::thumb_pipeline::{self, TextureBudget};

/// What one 256x144 RGBA card thumbnail costs once uploaded, exactly as `pump_thumbs` passes it.
const CARD_BYTES: usize = 256 * 144 * 4;

fn card(i: usize) -> String {
    format!("https://cdn.example/card-{i}.png")
}

fn hero(i: usize) -> String {
    format!("https://cdn.example/hero-{i}.png")
}

/// How many cards fit in the byte cap without an eviction.
fn cards_at_cap() -> usize {
    thumb_pipeline::CARD_TEXTURE_BYTES / CARD_BYTES
}

/// Evict with nothing protected: the plain LRU rule the byte cap is built on.
fn evictions(budget: &mut TextureBudget) -> Vec<String> {
    budget.evictions_keeping_with(&HashSet::new(), &HashSet::new())
}

fn fill_cards(budget: &mut TextureBudget, count: usize) {
    for i in 0..count {
        budget.insert_card(&card(i), CARD_BYTES);
    }
}

#[test]
fn a_card_lane_at_its_byte_cap_drops_nothing() {
    let mut budget = TextureBudget::default();
    fill_cards(&mut budget, cards_at_cap());
    assert_eq!(budget.card_bytes(), cards_at_cap() * CARD_BYTES);
    assert!(
        evictions(&mut budget).is_empty(),
        "a lane that fits is never trimmed"
    );
}

#[test]
fn only_the_oldest_cards_go_when_the_byte_cap_is_exceeded() {
    let mut budget = TextureBudget::default();
    let full = cards_at_cap();
    fill_cards(&mut budget, full);

    budget.insert_card(&card(full), CARD_BYTES);
    assert_eq!(
        evictions(&mut budget),
        vec![card(0)],
        "one card over the cap evicts exactly the oldest one"
    );
    assert!(budget.card_bytes() <= thumb_pipeline::CARD_TEXTURE_BYTES);
}

#[test]
fn a_card_on_screen_survives_while_untouched_rows_are_evicted() {
    let mut budget = TextureBudget::default();
    let full = cards_at_cap();
    fill_cards(&mut budget, full);

    // The card the user is looking at is touched every frame; the ones they scrolled past
    // are not. The next upload must take the least recently used card, not the oldest.
    budget.touch_card(&card(0));
    budget.touch_card(&card(1));
    budget.insert_card(&card(full), CARD_BYTES);

    assert_eq!(
        evictions(&mut budget),
        vec![card(2)],
        "LRU: the row still on screen is not the one evicted"
    );
    assert!(budget.card_bytes() <= thumb_pipeline::CARD_TEXTURE_BYTES);
}

#[test]
fn gallery_pictures_never_evict_card_thumbnails() {
    let mut budget = TextureBudget::default();
    fill_cards(&mut budget, cards_at_cap());
    assert!(evictions(&mut budget).is_empty());

    // Open several game pages: the gallery budget overflows, the cards stay put.
    for i in 0..thumb_pipeline::GALLERY_TEXTURE_CAP + 3 {
        budget.insert_gallery(&hero(i));
    }
    let dropped = evictions(&mut budget);
    assert_eq!(
        dropped,
        vec![hero(0), hero(1), hero(2)],
        "the oldest pictures are the ones that go"
    );
    assert!(
        dropped.iter().all(|url| !url.contains("card-")),
        "no card thumbnail was evicted by the gallery"
    );

    // The card lane is exactly at its cap, so one more card evicts a card - the oldest one.
    budget.insert_card(&card(9999), CARD_BYTES);
    assert_eq!(evictions(&mut budget), vec![card(0)]);
}

#[test]
fn a_texture_uploaded_twice_takes_one_slot() {
    let mut budget = TextureBudget::default();
    for _ in 0..5 {
        budget.insert_gallery("hero.png");
    }
    for i in 0..thumb_pipeline::GALLERY_TEXTURE_CAP {
        budget.insert_gallery(&hero(i));
    }
    // The duplicate never took a slot, so only the first real picture overflows.
    assert_eq!(evictions(&mut budget), vec!["hero.png".to_string()]);
}

#[test]
fn a_card_reinserted_keeps_one_slot_and_its_latest_size() {
    let mut budget = TextureBudget::default();
    budget.insert_card(&card(0), CARD_BYTES);
    budget.insert_card(&card(0), CARD_BYTES);
    assert_eq!(budget.card_bytes(), CARD_BYTES);
    assert!(evictions(&mut budget).is_empty());
}

#[test]
fn the_hero_asks_for_the_picture_it_is_showing() {
    let media = vec!["a.png".to_string(), "b.png".to_string(), "c.png".to_string()];
    assert_eq!(
        thumb_pipeline::shown_media(&media, 0).map(String::as_str),
        Some("a.png")
    );
    // The index is wrapped, exactly as the hero wraps it when stepping past the last picture.
    assert_eq!(
        thumb_pipeline::shown_media(&media, 4).map(String::as_str),
        Some("b.png")
    );
    assert_eq!(thumb_pipeline::shown_media(&[], 0), None);
    assert_eq!(thumb_pipeline::shown_media(&vec![String::new()], 0), None);
}

#[test]
fn pass_pictures_have_their_own_lane_too() {
    let mut budget = TextureBudget::default();
    fill_cards(&mut budget, cards_at_cap());
    for i in 0..thumb_pipeline::GALLERY_TEXTURE_CAP {
        budget.insert_gallery(&hero(i));
    }
    for i in 0..thumb_pipeline::PASS_TEXTURE_CAP + 2 {
        budget.insert_pass(&format!("pass-{i}.png"));
    }
    // Opening stores overflows only the pass lane: no card and no gallery picture moves.
    assert_eq!(
        evictions(&mut budget),
        vec!["pass-0.png".to_string(), "pass-1.png".to_string()]
    );
}
