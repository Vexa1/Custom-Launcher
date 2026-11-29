//! Home's Continue row hydration.
//!
//! Omni recommendations do not always hand out a universe id. The Continue sort in
//! particular can describe a game with only a place id (or `rootPlaceId`) and no
//! `universeId`, icon or vote counts, while the game-details and thumbnail endpoints all
//! speak in universe ids. This module keeps the pure parts of that translation testable:
//! reading the recommendation item, planning which place ids still need a universe lookup,
//! and merging details + votes into the card labels.
//!
//! A zero id is never a game. Callers drop it here rather than inserting it into a
//! thumbnail request, an owned-texture set or a "loaded" cache.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::chart_feed::fill_labels;
use crate::types::Game;

/// A Continue entry before its place id (if any) has been resolved to a universe id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct OmniGameRef {
    pub universe_id: u64,
    pub place_id: u64,
}

impl OmniGameRef {
    pub fn is_empty(&self) -> bool {
        self.universe_id == 0 && self.place_id == 0
    }
}

fn number(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
        .unwrap_or(0)
}

fn field(v: &Value, key: &str) -> u64 {
    v.get(key).map(number).unwrap_or(0)
}

fn first_id(values: [&Value; 5]) -> u64 {
    values
        .into_iter()
        .map(number)
        .find(|id| *id > 0)
        .unwrap_or(0)
}

/// Reads one omni recommendation item.
///
/// Explicit universe ids win. If only a place is present, the item is kept with
/// `universe_id == 0` so the caller can resolve it before asking for details, votes or
/// icons. A bare `contentId` is treated as a universe id only when no place id is offered;
/// that is the shape the non-Continue omni sorts use.
pub fn ref_from_omni_item(item: &Value) -> Option<OmniGameRef> {
    if item["contentType"].as_str() != Some("Game") {
        return None;
    }
    let meta = &item["contentMetadata"];
    if meta["isSponsored"].as_bool() == Some(true) {
        return None;
    }

    let explicit_universe = first_id([
        &item["universeId"],
        &meta["universeId"],
        &item["universe_id"],
        &meta["universe_id"],
        &Value::Null,
    ]);
    let place_id = first_id([
        &item["placeId"],
        &meta["placeId"],
        &item["rootPlaceId"],
        &meta["rootPlaceId"],
        &meta["universeRootPlaceId"],
    ]);
    let content_id = field(item, "contentId");

    let universe_id = if explicit_universe > 0 {
        explicit_universe
    } else if place_id == 0 {
        content_id
    } else {
        0
    };
    let out = OmniGameRef {
        universe_id,
        place_id,
    };
    (!out.is_empty()).then_some(out)
}

/// Parses a sort's `recommendationList`, capped at 24 like the old Continue parser.
pub fn refs_from_recommendation_list(items: &[Value]) -> Vec<OmniGameRef> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let Some(game) = ref_from_omni_item(item) else {
            continue;
        };
        if seen.insert(game) {
            out.push(game);
            if out.len() >= 24 {
                break;
            }
        }
    }
    out
}

/// Splits Continue refs into universe ids that are already known and unique place ids that
/// still need a lookup. Only non-zero ids leave this function.
pub fn plan_hydration(
    refs: &[OmniGameRef],
    place_universe: &HashMap<u64, u64>,
) -> (Vec<u64>, Vec<u64>) {
    let mut universes = Vec::new();
    let mut unknown_places = Vec::new();
    let mut seen_universes = HashSet::new();
    let mut seen_places = HashSet::new();

    for game in refs {
        let universe = if game.universe_id > 0 {
            game.universe_id
        } else if game.place_id > 0 {
            place_universe.get(&game.place_id).copied().unwrap_or(0)
        } else {
            0
        };
        if universe > 0 {
            if seen_universes.insert(universe) {
                universes.push(universe);
            }
        } else if game.place_id > 0 && seen_places.insert(game.place_id) {
            unknown_places.push(game.place_id);
        }
    }
    (universes, unknown_places)
}

/// Resolves refs to their universe ids in card order, dropping anything that cannot be
/// resolved. Used after place lookups have filled `place_universe`.
pub fn ordered_universe_ids(
    refs: &[OmniGameRef],
    place_universe: &HashMap<u64, u64>,
) -> Vec<u64> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for game in refs {
        let universe = if game.universe_id > 0 {
            game.universe_id
        } else if game.place_id > 0 {
            place_universe.get(&game.place_id).copied().unwrap_or(0)
        } else {
            0
        };
        if universe > 0 && seen.insert(universe) {
            out.push(universe);
        }
    }
    out
}

/// Parses `games.roblox.com/v1/games` details into cards. Labels are formatted before the
/// votes response arrives and again by [`apply_votes`]; otherwise a Continue card would keep
/// the `--` label that the details response alone earns.
pub fn games_from_details(v: &Value) -> Vec<Game> {
    let mut out = Vec::new();
    for game in v["data"].as_array().into_iter().flatten() {
        let universe_id = field(game, "id");
        if universe_id == 0 {
            continue;
        }
        let mut card = Game {
            universe_id,
            place_id: field(game, "rootPlaceId"),
            name: game["name"].as_str().unwrap_or("").to_string(),
            creator: game["creator"]["name"].as_str().unwrap_or("").to_string(),
            creator_verified: game["creator"]["hasVerifiedBadge"]
                .as_bool()
                .unwrap_or(false),
            playing: field(game, "playing"),
            up: field(game, "totalUpVotes"),
            down: field(game, "totalDownVotes"),
            description: game["description"].as_str().unwrap_or("").to_string(),
            ..Game::default()
        };
        fill_labels(&mut card);
        out.push(card);
    }
    out
}

/// Applies `games.roblox.com/v1/games/votes` to already parsed cards, then refreshes every
/// label. The second `fill_labels` pass is the one that turns `--` into `84%`.
pub fn apply_votes(games: &mut [Game], votes: &Value) {
    let mut by_id = HashMap::new();
    for game in games.iter().enumerate() {
        by_id.insert(game.1.universe_id, game.0);
    }
    for vote in votes["data"].as_array().into_iter().flatten() {
        let id = field(vote, "id");
        let Some(index) = by_id.get(&id).copied() else {
            continue;
        };
        games[index].up = field(vote, "upVotes");
        games[index].down = field(vote, "downVotes");
    }
    for game in games {
        fill_labels(game);
    }
}

/// The card ids that may enter the thumbnail pipeline. Zero is never a request.
pub fn thumbnail_ids(games: &[Game]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for game in games {
        if game.universe_id > 0 && seen.insert(game.universe_id) {
            out.push(game.universe_id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_id_is_never_a_thumbnail_request() {
        let games = [
            Game {
                universe_id: 0,
                ..Game::default()
            },
            Game {
                universe_id: 42,
                ..Game::default()
            },
        ];
        assert_eq!(thumbnail_ids(&games), vec![42]);
    }
}
