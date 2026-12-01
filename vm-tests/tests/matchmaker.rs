//! The Matchmaker's launch decision, driven through the real policy in `src/matchmaker.rs`.
//!
//! These check the promises the "join best server" action makes: one described fetch, a pick
//! only when a server qualifies, and - when nothing does - a fallback with a line that says
//! why, instead of joining a server that was filtered out.

use creblox_vm_tests::matchmaker::{
    add_skip, candidates, choose, valid_job_id, Candidate, Fallback, MatchmakerPrefs, Rejections,
};
use creblox_vm_tests::types::ServerItem;
use std::cell::RefCell;

fn server(id: &str, playing: u64, max_players: u64, ping: Option<u64>) -> ServerItem {
    ServerItem {
        id: id.to_string(),
        playing,
        max_players,
        ping,
        fps: Some(60.0),
    }
}

#[test]
fn the_best_server_is_lowest_ping_and_the_whole_list_is_read_once() {
    let fetches = RefCell::new(0usize);
    let listed = vec![
        server("aaaaaaaa-0000-0000-0000-000000000001", 19, 20, Some(95)),
        server("bbbbbbbb-0000-0000-0000-000000000002", 6, 20, Some(31)),
        server("cccccccc-0000-0000-0000-000000000003", 12, 20, Some(44)),
    ];
    let picked = choose(MatchmakerPrefs::default(), &[], || {
        *fetches.borrow_mut() += 1;
        Ok(listed.clone())
    })
    .expect("a qualifying server");
    assert_eq!(picked.job_id, "bbbbbbbb-0000-0000-0000-000000000002");
    assert_eq!(*fetches.borrow(), 1, "one sweep, not one request per server");
    assert!(picked.line().contains("31 ms"));
}

#[test]
fn a_filtered_out_server_is_reported_not_joined() {
    // Every server is full, over the ceiling, or on the skip list.
    let listed = vec![
        server("ffffffff-0000-0000-0000-000000000001", 10, 10, Some(8)),
        server("ffffffff-0000-0000-0000-000000000002", 2, 10, Some(300)),
        server("ffffffff-0000-0000-0000-000000000003", 2, 10, Some(9)),
    ];
    let skip = vec!["ffffffff-0000-0000-0000-000000000003".to_string()];
    let prefs = MatchmakerPrefs {
        max_ping: Some(60),
    };
    match choose(prefs, &skip, || Ok(listed.clone())) {
        Err(Fallback::NothingQualified {
            listed: n,
            rejections,
            cap_ms,
        }) => {
            assert_eq!(n, 3);
            assert_eq!(
                rejections,
                Rejections {
                    full: 1,
                    too_far: 1,
                    skipped: 1
                }
            );
            assert_eq!(cap_ms, Some(60));
            let line = Fallback::NothingQualified {
                listed: n,
                rejections,
                cap_ms,
            }
            .line();
            assert!(line.contains("1 full"));
            assert!(line.contains("1 over 60 ms"));
            assert!(line.contains("1 skipped"));
        }
        other => panic!("expected a fallback, got {other:?}"),
    }
}

#[test]
fn a_room_list_failure_never_joins_anything() {
    let fetches = RefCell::new(0usize);
    let result = choose(MatchmakerPrefs::default(), &[], || {
        *fetches.borrow_mut() += 1;
        Err("rate limited".to_string())
    });
    assert!(matches!(result, Err(Fallback::Api(_))));
    assert_eq!(*fetches.borrow(), 1);
}

#[test]
fn skip_list_matches_guid_job_ids_case_insensitively() {
    let mut skip = Vec::new();
    assert!(valid_job_id("abcdef12-3456-7890-abcd-ef1234567890"));
    assert!(!valid_job_id("../../etc/passwd"));
    assert!(!valid_job_id("ffffffff-0000-0000-0000-00000000000z"));
    assert!(add_skip(&mut skip, "ABCDEF12-3456-7890-ABCD-EF1234567890"));
    assert!(!add_skip(&mut skip, "abcdef12-3456-7890-abcd-ef1234567890"));
    let listed = vec![
        server("abcdef12-3456-7890-abcd-ef1234567890", 1, 10, Some(5)),
        server("12345678-0000-0000-0000-000000000000", 9, 10, Some(90)),
    ];
    // The skipped server has the better ping and more room, and is still not chosen.
    let picked = choose(MatchmakerPrefs::default(), &skip, || Ok(listed.clone())).unwrap();
    assert_eq!(picked.job_id, "12345678-0000-0000-0000-000000000000");
}

#[test]
fn candidates_count_free_seats_for_the_status_line() {
    let listed = vec![server("aaaa", 7, 20, Some(21))];
    let (pool, rejected): (Vec<Candidate>, Rejections) =
        candidates(&listed, MatchmakerPrefs::default(), &[]);
    assert_eq!(rejected.full, 0);
    assert_eq!(pool[0].free_slots, 13);
    assert!(pool[0].line().contains("13 free"));
}
