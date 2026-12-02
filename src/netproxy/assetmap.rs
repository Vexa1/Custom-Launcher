//! Asset ids learned from Roblox's batch answer, matched to the CDN request that follows.
//!
//! A texture is not fetched with its id in the URL. The client POSTs a batch of ids to
//! `assetdelivery.roblox.com/v1/assets/batch`, and the answer carries, per entry, the `requestId`
//! it asked with and the `location` it should fetch next — a CDN URL that usually has no id in
//! it at all. Learning those pairs is how the capture list can say which asset a CDN request was,
//! which is what Fleasion does.
//!
//! Bounded on purpose: at most [`AssetMap::CAP`] path → id pairs, oldest dropped first, so a long
//! session cannot grow without limit. Only the path is kept — a location can carry a signature in
//! its query, and queries are never stored.

use std::collections::VecDeque;

/// How many path → id pairs are remembered. A full game's first loading burst fits.
pub const CAP: usize = 512;
/// A location longer than this is not a CDN path worth remembering.
const MAX_PATH: usize = 200;

#[derive(Default)]
pub struct AssetMap {
    pairs: VecDeque<(String, u64)>,
}

impl AssetMap {
    pub fn new() -> Self {
        Self {
            pairs: VecDeque::new(),
        }
    }

    /// Learns `requestId -> location` from a `/v1/assets/batch` answer body.
    ///
    /// Returns how many pairs were learned. Wrong shapes, missing keys and non-numeric ids are
    /// skipped one by one: a partial answer still teaches what it does contain.
    pub fn learn(&mut self, body: &[u8]) -> usize {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) else {
            return 0;
        };
        let items: Vec<&serde_json::Value> = match &value {
            serde_json::Value::Array(items) => items.iter().collect(),
            serde_json::Value::Object(map) => map
                .get("data")
                .and_then(|data| data.as_array())
                .map(|items| items.iter().collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut learned = 0;
        for item in items {
            let Some(id) = item.get("requestId").and_then(request_id) else {
                continue;
            };
            let Some(location) = item.get("location").and_then(|value| value.as_str()) else {
                continue;
            };
            let path = path_of(location);
            if id == 0 || path.is_empty() {
                continue;
            }
            self.remember(path, id);
            learned += 1;
        }
        learned
    }

    /// The asset id a CDN request belongs to, if its path was in a batch answer.
    pub fn lookup(&self, target: &str) -> Option<u64> {
        let path = path_of(target);
        self.pairs
            .iter()
            .find(|(known, _)| *known == path)
            .map(|(_, id)| *id)
    }

    /// How many pairs are held; the tests assert the cap with it.
    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    fn remember(&mut self, path: String, id: u64) {
        if let Some(existing) = self.pairs.iter_mut().find(|(known, _)| *known == path) {
            existing.1 = id;
            return;
        }
        self.pairs.push_front((path, id));
        while self.pairs.len() > CAP {
            self.pairs.pop_back();
        }
    }
}

fn request_id(value: &serde_json::Value) -> Option<u64> {
    match value {
        serde_json::Value::Number(number) => number.as_u64().filter(|id| *id > 0),
        // The batch answer sometimes quotes it.
        serde_json::Value::String(text) => text.trim().parse::<u64>().ok().filter(|id| *id > 0),
        _ => None,
    }
}

/// The path without its scheme, host, query or fragment, clipped. Never a signature.
fn path_of(target: &str) -> String {
    let without_scheme = match target.find("://") {
        Some(i) => &target[i + 3..],
        None => target,
    };
    let path = match without_scheme.find('/') {
        Some(i) => &without_scheme[i..],
        None => return String::new(),
    };
    let path = path
        .split(['?', '#'])
        .next()
        .unwrap_or(path)
        .trim_end_matches('/');
    let mut out: String = path.chars().take(MAX_PATH).collect();
    if out.is_empty() || out == "/" {
        out.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BATCH: &[u8] = br#"[
        {"requestId": 1234, "location": "https://fts.rbxcdn.com/9c1f2e3a4b?token=secret", "size": 812},
        {"requestId": "5678", "location": "https://assetdelivery.roblox.com/v1/asset/5678", "size": 44},
        {"requestId": "not a number", "location": "https://fts.rbxcdn.com/nope"},
        {"requestId": 42},
        {"location": "https://fts.rbxcdn.com/no-id"}
    ]"#;

    #[test]
    fn learns_ids_from_the_batch_answer() {
        let mut map = AssetMap::new();
        assert_eq!(map.learn(BATCH), 2, "the malformed entries are skipped");
        assert_eq!(
            map.lookup("https://fts.rbxcdn.com/9c1f2e3a4b?expires=999"),
            Some(1234),
            "the CDN request carries no id, only the path the batch named"
        );
        assert_eq!(
            map.lookup("/v1/asset/5678?expect=1"),
            Some(5678),
            "a quoted requestId is an id too"
        );
        assert_eq!(map.lookup("https://fts.rbxcdn.com/unknown-path"), None);
    }

    #[test]
    fn queries_and_signatures_are_never_kept() {
        let mut map = AssetMap::new();
        map.learn(BATCH);
        for (path, _) in map.pairs.iter() {
            assert!(!path.contains('?'), "{path}");
            assert!(!path.contains("token"), "{path}");
            assert!(path.starts_with('/'), "{path}");
        }
    }

    #[test]
    fn a_repeated_path_keeps_one_entry() {
        let mut map = AssetMap::new();
        map.learn(BATCH);
        let before = map.len();
        map.learn(BATCH);
        assert_eq!(map.len(), before, "learning twice must not grow the list");
        assert_eq!(map.lookup("/9c1f2e3a4b"), Some(1234));
    }

    #[test]
    fn a_wrapped_answer_and_junk_are_handled() {
        let mut wrapped = AssetMap::new();
        let body = br#"{"data":[{"requestId": 7, "location": "https://fts.rbxcdn.com/aa"}]}"#;
        assert_eq!(wrapped.learn(body), 1);
        assert_eq!(wrapped.lookup("/aa"), Some(7));

        let mut junk = AssetMap::new();
        assert_eq!(junk.learn(b"not json"), 0);
        assert_eq!(junk.learn(b"{}"), 0);
        assert_eq!(junk.learn(b"[]"), 0);
        assert!(junk.lookup("/anything").is_none());
    }

    #[test]
    fn the_list_is_bounded() {
        let mut map = AssetMap::new();
        for id in 1..=(CAP as u64 + 40) {
            let body = format!(r#"[{{"requestId": {id}, "location": "https://fts.rbxcdn.com/p{id}"}}]"#);
            map.learn(body.as_bytes());
        }
        assert_eq!(map.len(), CAP, "oldest pairs are dropped");
        // The newest survive; the oldest are gone.
        assert_eq!(map.lookup(&format!("/p{}", CAP + 40)), Some(CAP as u64 + 40));
        assert_eq!(map.lookup("/p1"), None);
    }
}
