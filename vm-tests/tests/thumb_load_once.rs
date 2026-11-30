//! Strict load-once: a picture that is in RAM is never re-fetched, reset or greyed.
//!
//! `src/thumb_pipeline.rs` is the real module, included by path. `src/app.rs` decides with
//! [`should_request`](creblox_vm_tests::thumb_pipeline::should_request) whether an id costs a
//! thumbnail request, and with [`adopt_url`](creblox_vm_tests::thumb_pipeline::adopt_url)
//! whether a freshly resolved URL replaces, aliases or leaves a card's cached image. These
//! cases pin both rules at the seams that used to break them: a list refresh, a tab change,
//! scrolling back to a row, and Roblox's rotated CDN signatures.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use creblox_vm_tests::thumb_alias::{self, Aliases};
use creblox_vm_tests::thumb_pipeline::{
    adopt_media, adopt_url, lane_settled, same_image, should_request, AdoptUrl, TextureBudget,
    CARD_TEXTURE_BYTES,
};

const RETRY: Duration = Duration::from_secs(10);

fn evictions(budget: &mut TextureBudget) -> Vec<String> {
    budget.evictions_keeping_with(&HashSet::new(), &HashSet::new())
}

fn old_url(id: u64) -> String {
    format!("https://tr.rbxcdn.com/30DAY-GameIcon-{id}/384/216/Png")
}

/// The same picture, re-resolved: Roblox appends a new signature on every metadata call.
fn resigned(id: u64, signature: u64) -> String {
    format!("{}?t={signature}", old_url(id))
}

// ---------------------------------------------------------------------------
// A rotated signature is not a new picture.
// ---------------------------------------------------------------------------

#[test]
fn a_rotated_cdn_signature_compares_as_the_same_image() {
    assert!(same_image(&old_url(7), &resigned(7, 1)));
    assert!(same_image(&resigned(7, 1), &resigned(7, 2)));
    // Real changes keep their own path, so they are not the same picture.
    assert!(!same_image(
        "https://tr.rbxcdn.com/30DAY-GameIcon-7/384/216/Png",
        "https://tr.rbxcdn.com/30DAY-GameIcon-8/384/216/Png"
    ));
}

#[test]
fn a_loaded_card_keeps_its_url_when_only_the_signature_rotated() {
    let cached = resigned(7, 1);
    assert_eq!(
        adopt_url(Some(&cached), &resigned(7, 2), true),
        AdoptUrl::Keep,
        "the card paints exactly what it already has; no request, no placeholder"
    );
    assert_eq!(adopt_url(Some(&cached), &cached, true), AdoptUrl::Keep);
}

#[test]
fn a_genuinely_new_picture_aliases_while_the_old_one_is_loaded() {
    let old = old_url(7);
    let fresh = "https://tr.rbxcdn.com/30DAY-GameIcon-7-v2/384/216/Png";
    assert_eq!(
        adopt_url(Some(&old), fresh, true),
        AdoptUrl::Alias,
        "paint the old texture until the replacement is uploaded, then swap on one frame"
    );
    assert_eq!(
        adopt_url(Some(&old), fresh, false),
        AdoptUrl::Replace,
        "nothing is loaded, so there is nothing to keep"
    );
    assert_eq!(adopt_url(None, fresh, false), AdoptUrl::Replace);
}

/// A card's URL never changes back to \"no image\" when a refresh answers with the same art.
#[test]
fn an_already_loaded_thumbnail_stays_loaded_through_a_refresh() {
    let mut textures: HashMap<String, u64> = HashMap::from([(old_url(7), 101)]);
    let mut aliases = Aliases::new();
    let mut cached = old_url(7);

    // Two refreshes in a row, each with a new signature.
    for signature in 1..=2 {
        match adopt_url(Some(&cached), &resigned(7, signature), true) {
            AdoptUrl::Keep => {}
            other => panic!("a rotated signature must keep the card, got {other:?}"),
        }
        // The card keeps resolving its uploaded texture on every frame; it never returns to
        // Loading/Unloaded, and the cache is not touched.
        assert_eq!(
            thumb_alias::find(&textures, &aliases, &cached),
            Some(&101),
            "the picture still paints at full brightness"
        );
    }

    // A genuine icon update: the alias bridges the gap, then the swap is atomic.
    let fresh = "https://tr.rbxcdn.com/30DAY-GameIcon-7-v2/384/216/Png";
    assert_eq!(adopt_url(Some(&cached), fresh, true), AdoptUrl::Alias);
    thumb_alias::record(&mut aliases, fresh, &cached);
    assert_eq!(
        thumb_alias::published(&textures, &aliases).get(fresh),
        Some(&101),
        "the old handle is painted while the new picture decodes"
    );
    textures.insert(fresh.to_string(), 102);
    assert_eq!(
        thumb_alias::published(&textures, &aliases).get(fresh),
        Some(&102),
        "the very next publication paints the new handle"
    );
    cached = fresh.to_string();
    assert_eq!(thumb_alias::find(&textures, &aliases, &cached), Some(&102));
}

// ---------------------------------------------------------------------------
// Requests: only genuinely missing pictures cost one.
// ---------------------------------------------------------------------------

#[test]
fn a_loaded_picture_is_never_requested_again() {
    let now = Instant::now();
    // Loaded ten minutes ago, no download in flight: still nothing to do.
    assert!(!should_request(
        true,
        false,
        Some(now - Duration::from_secs(600)),
        RETRY,
        now
    ));
    // Loaded, with a stale request clock: still nothing.
    assert!(!should_request(true, false, None, RETRY, now));

    // Missing and never asked for: fetch it.
    assert!(should_request(false, false, None, RETRY, now));
    // Missing but a download is on its way: do not start a second one.
    assert!(!should_request(false, true, None, RETRY, now));
    // Missing and an attempt failed just now: wait out the retry window.
    assert!(!should_request(
        false,
        false,
        Some(now - Duration::from_secs(2)),
        RETRY,
        now
    ));
    // The retry window has passed: try once more.
    assert!(should_request(
        false,
        false,
        Some(now - Duration::from_secs(11)),
        RETRY,
        now
    ));
}

/// The launcher's pool, modelled exactly as `request_thumbs` reads it: resolved URLs by
/// universe id, the set of uploaded textures, and the per-id retry clock.
#[derive(Default)]
struct Pool {
    urls: HashMap<u64, String>,
    textures: HashSet<u64>,
    requested: HashMap<u64, Instant>,
    requests: usize,
}

impl Pool {
    fn paint(&mut self, ids: &[u64]) {
        for id in ids {
            self.urls.entry(*id).or_insert_with(|| old_url(*id));
            self.textures.insert(*id);
        }
    }

    /// Runs one `request_thumbs(ids)` pass and returns the ids it would ask the network for.
    fn request(&mut self, ids: &[u64], now: Instant) -> Vec<u64> {
        let mut out = Vec::new();
        for id in ids {
            let loaded = self.textures.contains(id);
            let owned = false;
            if should_request(loaded, owned, self.requested.get(id).copied(), RETRY, now) {
                self.requested.insert(*id, now);
                self.requests += 1;
                out.push(*id);
            }
        }
        out
    }
}

#[test]
fn merging_a_refreshed_list_requests_nothing_for_cached_ids() {
    let so_far = Instant::now();
    let visible = [1u64, 2, 3, 4, 5, 6];
    let mut pool = Pool::default();
    pool.paint(&visible);

    // A background refresh merges new player counts for the same games and one newcomer.
    let refreshed = [1u64, 2, 3, 4, 5, 6, 7];
    let asked = pool.request(&refreshed, so_far + Duration::from_secs(30));
    assert_eq!(asked, vec![7], "only the card with no texture costs a request");
    // Its thumbnail arrives and uploads, exactly as `Msg::Thumbs` + `pump_thumbs` do.
    pool.paint(&[7]);

    // The same refresh answers again a minute later, and again after ten minutes: nothing.
    assert!(pool
        .request(&refreshed, so_far + Duration::from_secs(90))
        .is_empty());
    assert!(pool
        .request(&refreshed, so_far + Duration::from_secs(600))
        .is_empty());
    assert_eq!(pool.requests, 1);
}

#[test]
fn scrolling_away_and_back_requests_nothing_for_loaded_rows() {
    let start = Instant::now();
    let first_screen = [10u64, 11, 12];
    let mut pool = Pool::default();

    // First visit: each card is missing, so each is requested exactly once.
    assert_eq!(pool.request(&first_screen, start).len(), 3);
    // The answer arrives and the textures upload.
    pool.paint(&first_screen);

    // Scroll to the bottom: new cards cost requests, cached ones do not.
    let second_screen = [20u64, 21, 22];
    assert_eq!(
        pool.request(&second_screen, start + Duration::from_secs(5)).len(),
        3
    );
    pool.paint(&second_screen);

    // Scroll back up: every card is already in RAM, so the pass is silent.
    assert!(pool
        .request(&first_screen, start + Duration::from_secs(10))
        .is_empty());
    // Switch tabs and come back: still silent.
    assert!(pool
        .request(&first_screen, start + Duration::from_secs(3600))
        .is_empty());
    assert_eq!(
        pool.requests, 6,
        "three cards per screen, once each, ever"
    );
}

// ---------------------------------------------------------------------------
// Both lanes: a card is resolved when either its cover or its icon is in RAM.
// ---------------------------------------------------------------------------

#[test]
fn an_empty_refresh_reply_never_erases_a_loaded_picture() {
    let cached = old_url(3);
    assert_eq!(
        adopt_url(Some(&cached), "", true),
        AdoptUrl::Keep,
        "a pending/moderated icon is not a new picture"
    );
    assert_eq!(
        adopt_url(Some(&cached), "   ", false),
        AdoptUrl::Keep,
        "whitespace is not a reason to drop a loaded card either"
    );
}

/// The launcher's two URL maps, exactly as `request_thumbs` and `pump_thumbs` read them.
#[derive(Default)]
struct LanePool {
    lanes: HashMap<u64, (String, String)>,
    textures: HashSet<String>,
    busy: HashSet<String>,
    requested: HashMap<u64, Instant>,
    requests: usize,
}

impl LanePool {
    fn paint_icon(&mut self, id: u64) {
        let (_, icon) = self.lanes.get(&id).expect("lanes assigned");
        self.textures.insert(icon.clone());
    }

    fn paint_wide(&mut self, id: u64) {
        let (wide, _) = self.lanes.get(&id).expect("lanes assigned");
        self.textures.insert(wide.clone());
    }

    fn resolved(&self, id: u64) -> bool {
        let Some((wide, icon)) = self.lanes.get(&id) else {
            return false;
        };
        lane_settled([Some(wide.as_str()), Some(icon.as_str())], |url| {
            self.textures.contains(url) || self.busy.contains(url)
        })
    }

    /// One `request_thumbs(ids)` pass: loaded and in-flight both suppress the network.
    fn request(&mut self, ids: &[u64], now: Instant) -> Vec<u64> {
        let mut out = Vec::new();
        for id in ids {
            let Some((wide, icon)) = self.lanes.get(id) else {
                // A brand-new id has no URLs yet: it is the one that costs a request.
                if should_request(false, false, self.requested.get(id).copied(), RETRY, now) {
                    self.requested.insert(*id, now);
                    self.requests += 1;
                    out.push(*id);
                }
                continue;
            };
            let loaded = lane_settled(
                [Some(wide.as_str()), Some(icon.as_str())],
                |url| self.textures.contains(url),
            );
            if should_request(
                loaded,
                self.resolved(*id),
                self.requested.get(id).copied(),
                RETRY,
                now,
            ) {
                self.requested.insert(*id, now);
                self.requests += 1;
                out.push(*id);
            }
        }
        out
    }
}

#[test]
fn icon_only_cards_are_settled_and_refresh_requests_nothing() {
    let start = Instant::now();
    let ids = [1u64, 2, 3];
    let mut pool = LanePool::default();
    for id in ids {
        pool.lanes.insert(id, (old_url(id), resigned(id, 1)));
        pool.paint_icon(id);
    }

    // Only the square icons are uploaded; the wide covers never were. Every card can
    // still paint, so the refresh pass must be silent in both lanes.
    assert!(pool.request(&ids, start).is_empty());
    assert!(ids.iter().all(|id| pool.resolved(*id)));

    // Ten background refreshes over a long session, each with a rotated CDN signature.
    for minute in 1..=10 {
        let when = start + Duration::from_secs(60 * minute);
        for id in ids {
            let icon = resigned(id, minute + 1);
            let cached = pool.lanes.get(&id).unwrap().1.clone();
            assert_eq!(adopt_url(Some(&cached), &icon, true), AdoptUrl::Keep);
        }
        assert!(pool.request(&ids, when).is_empty());
        assert!(ids.iter().all(|id| pool.resolved(*id)));
    }

    // A refresh that adds one genuinely new game requests exactly that game.
    let refreshed = [1u64, 2, 3, 7];
    assert_eq!(pool.request(&refreshed, start + Duration::from_secs(700)), vec![7]);
    pool.lanes.insert(7, (old_url(7), resigned(7, 2)));
    pool.paint_wide(7);
    assert!(pool.request(&refreshed, start + Duration::from_secs(710)).is_empty());

    // Revisiting rows and switching tabs hours later costs no request for any loaded id.
    assert!(pool
        .request(&refreshed, start + Duration::from_secs(36_000))
        .is_empty());
    assert_eq!(pool.requests, 1, "only the newcomer was ever fetched");
    for id in ids {
        assert!(
            pool.textures.contains(&resigned(id, 1)),
            "a loaded icon never drops back to Loading/Unloaded"
        );
    }
}

// ---------------------------------------------------------------------------
// Gallery / media: revalidation keeps the picture on screen.
// ---------------------------------------------------------------------------

#[test]
fn a_revalidated_gallery_keeps_the_urls_it_already_uploaded() {
    let mut fresh = vec![
        resigned(1, 99),
        "https://tr.rbxcdn.com/hero-b/960/540/Png?t=1".to_string(),
        "https://tr.rbxcdn.com/hero-new/960/540/Png".to_string(),
    ];
    let old = vec![
        old_url(1),
        "https://tr.rbxcdn.com/hero-b/960/540/Png".to_string(),
        "https://tr.rbxcdn.com/hero-c/960/540/Png".to_string(),
    ];
    adopt_media(&mut fresh, &old);
    assert_eq!(fresh[0], old[0], "same picture: keep the loaded URL");
    assert_eq!(fresh[1], old[1]);
    assert_eq!(
        fresh[2], "https://tr.rbxcdn.com/hero-new/960/540/Png",
        "a genuinely new picture is adopted and fetched once"
    );
}

// ---------------------------------------------------------------------------
// Budget: the larger cache still fits the RAM ceiling.
// ---------------------------------------------------------------------------

#[test]
fn the_card_cache_can_hold_more_than_a_screen_of_rows() {
    // A Home grid is six cards wide; 64 MB holds ~450 256x144 cards, so scrolling through
    // ten screens and back never evicts a row still in view.
    let card_bytes = 256 * 144 * 4;
    let per_cap = CARD_TEXTURE_BYTES / card_bytes;
    assert!(per_cap >= 250, "the cache holds several screens of cards");
    let mut budget = TextureBudget::default();
    for i in 0..per_cap {
        budget.insert_card(&old_url(i as u64), card_bytes);
    }
    assert!(evictions(&mut budget).is_empty());
    assert!(budget.card_bytes() <= CARD_TEXTURE_BYTES);
}
