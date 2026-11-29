//! Home's Continue row: a place-only omni item must be resolved before it can enter the
//! thumbnail queue, and its vote response must be applied after the details labels exist.

use std::collections::{HashMap, HashSet};

use creblox_vm_tests::home_hydrate::{
    apply_votes, games_from_details, ordered_universe_ids, plan_hydration,
    refs_from_recommendation_list, thumbnail_ids, OmniGameRef,
};
use creblox_vm_tests::thumb_pipeline::ThumbQueue;
use serde_json::json;

#[test]
fn continue_place_ids_hydrate_before_thumbs_and_votes() {
    let items = vec![
        // A recommendation that already carries a universe id.
        json!({
            "contentType": "Game",
            "contentId": 111,
            "contentMetadata": {}
        }),
        // The Continue shape: a place, no universe id, no icon and no votes.
        json!({
            "contentType": "Game",
            "contentId": 0,
            "contentMetadata": { "placeId": 9002 }
        }),
        json!({
            "contentType": "Game",
            "contentId": 0,
            "contentMetadata": { "rootPlaceId": 9003 }
        }),
        // Nothing usable: this must never become a zero-id thumbnail request.
        json!({
            "contentType": "Game",
            "contentId": 0,
            "contentMetadata": {}
        }),
        // A duplicate place is one request, not two.
        json!({
            "contentType": "Game",
            "contentId": 0,
            "contentMetadata": { "placeId": 9002 }
        }),
    ];

    let refs = refs_from_recommendation_list(&items);
    assert_eq!(
        refs,
        vec![
            OmniGameRef {
                universe_id: 111,
                place_id: 0
            },
            OmniGameRef {
                universe_id: 0,
                place_id: 9002
            },
            OmniGameRef {
                universe_id: 0,
                place_id: 9003
            },
        ]
    );

    // The first pass may only ask for the known universe. The two places are looked up
    // separately, and zero is never queued as if it were a real id.
    let (known, missing) = plan_hydration(&refs, &HashMap::new());
    assert_eq!(known, vec![111]);
    assert_eq!(missing, vec![9002, 9003]);
    assert!(!known.contains(&0) && !missing.contains(&0));

    // What `multiget-place-details` returns for the missing places.
    let place_universe = HashMap::from([(9002, 202), (9003, 303)]);
    let universe_ids = ordered_universe_ids(&refs, &place_universe);
    assert_eq!(universe_ids, vec![111, 202, 303]);

    // The cards that reach the thumbnail queue carry only resolved universe ids. The old
    // load-once key was the raw Continue id, so a zero or a place id could be marked as
    // attempted before it was ever a game.
    let mut queue = ThumbQueue::new();
    queue.push_visible(universe_ids.iter().copied().chain([0]));
    let batch = queue.pop_batch(10);
    assert_eq!(batch.len(), 3);
    assert_eq!(batch.into_iter().collect::<HashSet<_>>(), HashSet::from([111, 202, 303]));

    // Details alone cannot know the votes; cards start at `--` and must be refreshed after
    // the separate votes response is applied.
    let details = json!({
        "data": [
            {
                "id": 111,
                "rootPlaceId": 9001,
                "name": "Continue One",
                "creator": { "name": "Studio One" },
                "playing": 196500
            },
            {
                "id": 202,
                "rootPlaceId": 9002,
                "name": "Continue Two",
                "creator": { "name": "Studio Two" },
                "playing": 88000
            },
            {
                "id": 303,
                "rootPlaceId": 9003,
                "name": "Continue Three",
                "creator": { "name": "Studio Three" },
                "playing": 42000
            },
            // Invalid details are dropped before they can poison a thumbnail cache.
            { "id": 0, "name": "Not A Game" }
        ]
    });
    let mut games = games_from_details(&details);
    assert_eq!(games.len(), 3);
    assert!(games.iter().all(|g| g.universe_id > 0));
    assert!(games.iter().all(|g| g.rating_text == "--"));

    let votes = json!({
        "data": [
            { "id": 111, "upVotes": 72, "downVotes": 28 },
            { "id": 202, "upVotes": 91, "downVotes": 9 },
            { "id": 303, "upVotes": 84, "downVotes": 16 }
        ]
    });
    apply_votes(&mut games, &votes);
    assert_eq!(
        games.iter().map(|g| g.rating_text.as_str()).collect::<Vec<_>>(),
        vec!["72%", "91%", "84%"]
    );
    assert_eq!(
        thumbnail_ids(&games),
        vec![111, 202, 303],
        "every Continue card requests a real universe id, never zero"
    );
}
