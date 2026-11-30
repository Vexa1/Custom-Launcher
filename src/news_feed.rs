//! One background fetch of the public release feed.

use std::sync::mpsc::{Receiver, channel};

use crate::news::{NewsItem, parse_releases};

pub const FEED_URL: &str =
    "https://api.github.com/repos/Vexa1/Custom-Launcher/releases?per_page=6";

/// Start the fetch. The UI polls the receiver; no request is made on the UI thread.
pub fn spawn() -> Receiver<Result<Vec<NewsItem>, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let result = crate::api::get_json(FEED_URL)
            .map(|json| parse_releases(&json))
            .map_err(|e| format!("Could not load news: {e}"));
        let _ = tx.send(result);
    });
    rx
}
