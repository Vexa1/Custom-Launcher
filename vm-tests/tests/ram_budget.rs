//! The hard RAM cap, the trim order, and the empty state a tray flush must leave behind.
//!
//! `src/ram_budget.rs` is the real module, included by path. These tests push megabytes of
//! simulated thumbnails, decoded pixels and video frames through it, the way an endless
//! Charts scroll does, and check the tracked total never ends above the cap.

use creblox_vm_tests::ram_budget::{self, Usage};
use std::hint::black_box;

#[test]
fn thousands_of_thumbnail_loads_stay_under_the_hard_cap() {
    let per_card = ram_budget::texture_bytes(256, 144);
    let mut textures = 0usize;
    let mut pending = 0usize;
    let mut fired = false;

    for i in 0..5000 {
        textures += per_card;
        // A download batch lands every few cards: decoded pixels waiting for an upload slot.
        if i % 8 == 0 {
            pending += per_card * 4;
        }
        let usage = Usage {
            thumbnail_textures: textures,
            pending_images: pending,
            ..Default::default()
        };
        if let Some(plan) = ram_budget::plan(usage, ram_budget::TOTAL_CAP_BYTES) {
            if plan.clear_thumbnails {
                textures = 0;
                pending = 0;
                fired = true;
            }
        }
        let after = Usage {
            thumbnail_textures: textures,
            pending_images: pending,
            ..Default::default()
        };
        assert!(
            after.total() <= ram_budget::TOTAL_CAP_BYTES,
            "iteration {i} kept {} bytes with the cap at {}",
            after.total(),
            ram_budget::TOTAL_CAP_BYTES
        );
    }

    black_box(&mut textures);
    assert!(fired, "the cap must fire somewhere in 5000 loads");
}

#[test]
fn a_video_cache_that_can_fit_is_kept_while_page_art_is_trimmed() {
    // A full card lane, a pending batch, one preview and the 3D avatar scene on a 64 MB
    // machine. The avatar is over the ceiling, the preview is not the thing to drop.
    let physical = Some(8 << 30);
    let cap = ram_budget::total_cap_for_memory(physical);
    let usage = Usage {
        thumbnail_textures: ram_budget::card_cap_for_memory(physical),
        pending_images: ram_budget::PENDING_RESERVE_BYTES,
        video_frames: ram_budget::VIDEO_RESERVE_BYTES,
        avatar_scene: 32 << 20,
        ..Default::default()
    };
    assert!(
        usage.total() > cap,
        "the avatar scene must be what puts this over the cap"
    );
    let plan = ram_budget::plan(usage, cap).expect("the avatar scene is over the cap");
    assert!(
        !plan.clear_videos,
        "the preview must not be re-decoded every frame"
    );
    assert!(
        plan.clear_avatar,
        "the 3D scene gives up its 32 MB before the preview"
    );
    assert!(!plan.clear_thumbnails, "the page keeps its pictures");

    // Applying the plan leaves a steady state that fits, so the next frame does nothing.
    let after = Usage {
        avatar_scene: 0,
        ..usage
    };
    assert!(after.total() <= cap);
    assert!(ram_budget::plan(after, cap).is_none());
}

#[test]
fn a_video_cache_too_big_for_the_whole_budget_is_dropped() {
    let usage = Usage {
        thumbnail_textures: 40 << 20,
        video_frames: 300 << 20,
        ..Default::default()
    };
    let plan = ram_budget::plan(usage, ram_budget::TOTAL_CAP_BYTES).expect("over the cap");
    assert!(
        plan.clear_videos,
        "300 MB of previews cannot fit in a 192 MB budget"
    );
    assert!(
        !plan.clear_thumbnails,
        "the page still fits once the previews are gone"
    );
}

#[test]
fn a_pathological_total_clears_the_context_caches_but_keeps_the_preview() {
    let usage = Usage {
        thumbnail_textures: 190 << 20,
        pending_images: 20 << 20,
        video_frames: 10 << 20,
        avatar_scene: 32 << 20,
        profile: 4 << 20,
    };
    let plan = ram_budget::plan(usage, ram_budget::TOTAL_CAP_BYTES).expect("over the cap");
    assert!(
        !plan.clear_videos,
        "the 10 MB preview fits once the other caches are gone"
    );
    assert!(plan.clear_avatar && plan.clear_profile);
    assert!(plan.clear_thumbnails, "nothing else is left to free");
}

#[test]
fn a_low_memory_machine_gets_a_smaller_cache_budget() {
    assert_eq!(ram_budget::total_cap_for_memory(Some(4 << 30)), 64 << 20);
    assert_eq!(ram_budget::total_cap_for_memory(Some(8 << 30)), 64 << 20);
    assert_eq!(ram_budget::total_cap_for_memory(Some(16 << 30)), 128 << 20);
    assert_eq!(
        ram_budget::total_cap_for_memory(Some(32 << 30)),
        ram_budget::TOTAL_CAP_BYTES
    );
    // An unknown platform keeps the desktop ceiling: guessing low re-downloads pictures.
    assert_eq!(
        ram_budget::total_cap_for_memory(None),
        ram_budget::TOTAL_CAP_BYTES
    );
    assert_eq!(ram_budget::card_cap_for_memory(Some(4 << 30)), 24 << 20);
    assert_eq!(ram_budget::card_cap_for_memory(Some(8 << 30)), 24 << 20);
    assert_eq!(ram_budget::card_cap_for_memory(Some(16 << 30)), 64 << 20);
    assert!(ram_budget::card_cap_for_memory(Some(8 << 30)) < ram_budget::CARD_CAP_BYTES);
}

#[test]
fn the_card_lane_leaves_room_for_previews_and_uploads() {
    for ram in [4u64 << 30, 8 << 30, 16 << 30, 32 << 30] {
        let total = ram_budget::total_cap_for_memory(Some(ram));
        let cards = ram_budget::card_cap_for_memory(Some(ram));
        let reserved = ram_budget::video_reserve_for_memory(Some(ram))
            .saturating_add(ram_budget::PENDING_RESERVE_BYTES)
            .saturating_add(ram_budget::OTHER_TEXTURE_RESERVE_BYTES);
        assert!(cards > 0, "the card lane must never collapse to zero");
        assert!(
            cards + reserved <= total,
            "a full card lane on {ram} bytes of RAM leaves no room for the preview and uploads"
        );
    }
    assert_eq!(ram_budget::video_cache_slots_for_memory(Some(8 << 30)), 1);
    assert_eq!(ram_budget::video_cache_slots_for_memory(Some(16 << 30)), 2);
}

#[test]
fn a_hovered_preview_is_not_dropped_and_redecoded_every_frame() {
    let physical = Some(8 << 30);
    let cap = ram_budget::total_cap_for_memory(physical);
    let cards = ram_budget::card_cap_for_memory(physical);
    let pending = ram_budget::PENDING_RESERVE_BYTES;
    let video = ram_budget::VIDEO_RESERVE_BYTES;
    let mut avatar = 32 << 20;
    let mut decodes = 1;

    // 120 frames of a full card lane, a full pending queue and one cached preview. The page
    // refills the lane every frame; the preview must stay decoded across all of them.
    for frame in 0..120 {
        let usage = Usage {
            thumbnail_textures: cards,
            pending_images: pending,
            video_frames: video,
            avatar_scene: avatar,
            ..Default::default()
        };
        let plan = ram_budget::plan(usage, cap);
        if frame > 0 {
            assert!(
                plan.is_none(),
                "steady state must not evict anything on frame {frame}"
            );
        }
        if let Some(plan) = plan {
            if plan.clear_videos {
                decodes += 1;
            }
            if plan.clear_avatar {
                avatar = 0;
            }
        }
    }

    assert_eq!(decodes, 1, "the preview was decoded once and kept");
    assert_eq!(avatar, 0, "the hidden 3D scene was the one that gave way");
}

#[test]
fn the_small_machine_budget_still_trims_back_to_its_cap() {
    let cap = ram_budget::total_cap_for_memory(Some(8 << 30));
    let usage = Usage {
        thumbnail_textures: 70 << 20,
        pending_images: 10 << 20,
        ..Default::default()
    };
    let plan = ram_budget::plan(usage, cap).expect("70 MB of cards is over the 64 MB cap");
    assert!(plan.clear_thumbnails);
}

#[test]
fn the_tray_flush_leaves_nothing_to_evict() {
    // What `flush_image_caches` leaves behind: every tracked cache at zero.
    let after = Usage::default();
    assert_eq!(after.total(), 0);
    assert!(
        ram_budget::plan(after, ram_budget::TRAY_CAP_BYTES).is_none(),
        "a flushed launcher is under the tray budget by a wide margin"
    );
    assert!(after.total() < ram_budget::TRAY_CAP_BYTES);
}

#[test]
fn an_idle_one_screen_cache_is_inside_the_cap() {
    // A realistic steady state: card textures, one hero picture and the pending queue.
    let usage = Usage {
        thumbnail_textures: ram_budget::texture_bytes(256, 144) * 192,
        pending_images: ram_budget::texture_bytes(256, 144) * 48,
        video_frames: ram_budget::texture_bytes(320, 180) * 96,
        avatar_scene: 32 << 20,
        profile: 0,
    };
    assert!(usage.total() < ram_budget::TOTAL_CAP_BYTES);
    assert!(ram_budget::plan(usage, ram_budget::TOTAL_CAP_BYTES).is_none());
}
