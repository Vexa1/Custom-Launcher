//! Thumbnail scheduling: what gets asked for, in what order, and how much at a time.
//!
//! The thumbnail path used to be implicit: a card drew an `imageUrl` and egui's own loader
//! fetched it whenever it felt like it. That made the order the network worked in an
//! accident of layout, and cards scrolled past still cost bandwidth. This module owns the
//! order instead:
//!
//! * two lanes - cards on screen and cards in the lookahead band - so a request for a row
//!   the user can see always beats a request for a row two rows below;
//! * LIFO inside each lane, so the last card handed in (the one that just scrolled into
//!   view) is served first;
//! * pruning against the set of cards still on screen, so an id that has scrolled away is
//!   dropped before its request is ever sent;
//! * batch sizes that match Roblox's thumbnail endpoints (`50`-`100` ids per call).
//!
//! Everything is in RAM. No path in this module can write to disk.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Ids per `thumbnails.roblox.com` call. The endpoints accept 100 universe or asset ids and
/// one call is one round trip, so a grid row of cards costs a fraction of a request.
pub const MAX_BATCH: usize = 100;

/// Textures uploaded per frame. Uploading a whole batch in one frame is a visible hitch; a
/// handful per frame is not, and the queue is drained in a few frames either way.
pub const UPLOADS_PER_FRAME: usize = 6;

/// Concurrent CDN downloads. Four keeps the shared agent's connection pool busy without
/// opening a socket per image, and leaves the UI thread - and the old Wi-Fi of a mid-2012
/// MacBook Pro - breathing room while a row of cards arrives.
pub const WORKERS: usize = 4;

/// Rows built above and below the viewport, so a flick scroll finds its thumbnails already
/// on their way.
pub const LOOKAHEAD_ROWS: usize = 2;

/// Decoded card texture budget, in bytes, on a machine with plenty of RAM. A 256x144 RGBA card
/// is ~147 KB, so 64 MB holds roughly 450 cards - ten-plus screens of Home or Charts, and
/// every row on screen. [`TextureBudget`] scales this down to 24 MB on a 4-8 GB Mac. Eviction
/// is byte-accurate and skips the cards the grid is currently drawing
/// ([`TextureBudget::evictions_keeping`]), so a scroll drops the rows behind the user, never
/// the row in front of them. Gallery, pass and inventory pictures have their own lanes and
/// never count against it.
pub const CARD_TEXTURE_BYTES: usize = crate::ram_budget::CARD_CAP_BYTES;

/// The size a card's wide thumbnail is decoded to. The grid card is ~220 px wide, so this
/// covers a 2x display without holding the 384x216 download in memory.
pub const WIDE_TARGET: [u32; 2] = [256, 144];

/// The size an icon is decoded to; icon chips are drawn at 16-40 px.
pub const ICON_TARGET: [u32; 2] = [64, 64];

/// Decoded gallery pictures kept alive. A gallery picture is a full hero image (960x540 RGBA
/// is ~2 MB), so it gets its own small budget instead of sharing the cards' one.
/// Kept deliberately small: the gallery lane must not approach the cards' own budget.
pub const GALLERY_TEXTURE_CAP: usize = 4;

/// The size a Game Store pass picture is decoded to: the pass card is at most ~190 px wide,
/// so this covers a 2x display without holding the download size in memory.
pub const PASS_TARGET: [u32; 2] = [256, 256];

/// Decoded pass pictures kept alive. A pass tile is small (~256 KB), so a store's worth of
/// passes across a few games fits in its own lane.
pub const PASS_TEXTURE_CAP: usize = 12;

/// Decoded user headshots kept alive. They are tiny (~90 KB at 150x150) and the Friends
/// strip, profile headers and request lists share them; a few screens' worth is plenty.
pub const HEADSHOT_TARGET: [u32; 2] = [150, 150];
pub const HEADSHOT_TEXTURE_CAP: usize = 64;

/// Friend bubbles kept ready to the right of the Home strip's clip. Horizontal scrolling then
/// finds its faces already uploaded, exactly like the grid's lookahead rows.
pub const FRIEND_LOOKAHEAD: usize = 12;

/// How many times an `avatar-headshot` slot is asked for again while Roblox reports it
/// `Pending`. Roblox renders a 150x150 face on demand, so the first answer for a friend whose
/// avatar just changed is routinely empty - and asking once is what left the strip grey.
pub const HEADSHOT_ATTEMPTS: usize = 4;

/// Decoded `ColorImage`s that may wait for an upload slot. Past this the newest batch is
/// dropped (and its URLs forgotten) so it is re-requested instead of decoded into RAM.
pub const MAX_PENDING_IMAGES: usize = 48;

/// A download that failed stops owning its URL. The card falls back for that frame, and the
/// same URL is retried only after this window, so a broken CDN reply cannot spin the queue.
pub const FAILED_RETRY: std::time::Duration = std::time::Duration::from_secs(10);

/// Whether a failed URL may be requested again. `None` means it never failed.
pub fn failed_retry_ready(
    failed_at: Option<std::time::Instant>,
    now: std::time::Instant,
    window: std::time::Duration,
) -> bool {
    failed_at.is_none_or(|at| now.saturating_duration_since(at) >= window)
}

/// Decoded pixels that may wait for an upload slot, in bytes: the space the RAM budget
/// reserves for this queue. The count cap alone lets 48 gallery-size pictures (96 MB) pile up,
/// which is more than the whole low-memory image budget.
pub const MAX_PENDING_BYTES: usize = crate::ram_budget::PENDING_RESERVE_BYTES;

/// Player Inventory thumbnails, in bytes. An inventory card draws a 108 px square, so a
/// 150x150 RGBA texture (~90 KB) is already oversampled; 16 MB holds ~180 of them. The lane is
/// byte-capped like the cards, evicts off-screen assets first, and its bytes count inside the
/// same 192 MB launcher total.
pub const INVENTORY_TEXTURE_BYTES: usize = 16 * 1024 * 1024;

/// Decoded inventory thumbnails that may wait for an upload slot, in bytes.
pub const INVENTORY_PENDING_BYTES: usize = 4 * 1024 * 1024;

/// Images per download batch. A 100-id scroll would otherwise decode 200 pictures into one
/// message; the rest are asked for again on a later frame.
pub const MAX_DOWNLOADS_PER_BATCH: usize = 32;

/// Largest picture one decode may allocate: 2560x2560, about 26 MB of RGBA.
///
/// Every guard in `ram_budget` counts bytes *after* a decode, but the decoder allocates the
/// full-size pixels first - a 20000x20000 PNG is a 1.6 GB `ColorImage` in one worker before
/// any budget sees it. Thumbnails are drawn at 256x144 to 960x540, so refusing anything past
/// this costs nothing visible.
pub const MAX_DECODE_PIXELS: u64 = 2560 * 2560;

/// Largest download a thumbnail worker will read before giving up on it.
pub const MAX_IMAGE_BYTES: u64 = 12 * 1024 * 1024;

/// Whether a picture of `width`x`height` is small enough to decode inside the budget.
pub fn decode_fits(width: u32, height: u32) -> bool {
    (width as u64).saturating_mul(height as u64) <= MAX_DECODE_PIXELS
}

/// The ids the grid is building right now: cards inside the viewport plus the lookahead
/// rows. Shared with the download workers, which re-check it before a request and before a
/// decode so a row the user scrolled past stops costing bandwidth and RAM immediately.
pub type Viewport = std::sync::Arc<Mutex<HashSet<u64>>>;

/// Whether a download or decode for `id` is still worth finishing.
///
/// The queue is pruned once per frame, but a job already handed to a worker outlives that
/// frame: the user can flick three screens past it before its socket even opens. `id == 0`
/// means the picture is not tied to a grid row (a pass, a headshot, a gallery hero) and is
/// never cancelled.
pub fn still_wanted(id: u64, viewport: &Viewport) -> bool {
    if id == 0 {
        return true;
    }
    viewport
        .lock()
        .map(|alive| alive.contains(&id))
        .unwrap_or(true)
}

/// Whether one `avatar-headshot` row is still waiting on Roblox's renderer.
///
/// A pending slot answers with `state: "Pending"` and an empty `imageUrl`. Treating that as
/// "this user has no picture" is what let a whole Friends strip settle on grey circles; the
/// slot has to be asked for again instead.
pub fn headshot_pending(state: &str, url: &str) -> bool {
    url.trim().is_empty() || state.trim().eq_ignore_ascii_case("pending")
}

/// The ids in one `avatar-headshot` answer that must be re-requested.
///
/// `rows` is `(user id, state, imageUrl)` exactly as Roblox reports it. Order follows the
/// answer, so a retry asks for faces in the same order the strip draws them.
pub fn headshots_to_retry(rows: &[(u64, String, String)]) -> Vec<u64> {
    rows.iter()
        .filter(|(id, state, url)| *id != 0 && headshot_pending(state, url))
        .map(|(id, _, _)| *id)
        .collect()
}

/// How long a friend face with a resolved URL waits after a failed download or an eviction
/// before it is asked for again. A loaded face is never re-fetched.
pub const HEADSHOT_URL_RETRY: Duration = Duration::from_secs(5);

/// How long a user id waits before Roblox is asked to render its face again. Avatar renders
/// are expensive, so a pending slot is retried far less often than a download.
pub const HEADSHOT_ID_RETRY: Duration = Duration::from_secs(30);

/// What one frame should do with one visible friend face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadshotAction {
    /// Nothing: the face is loaded, already on the wire, or inside its retry window.
    Idle,
    /// The face has a URL but no texture: hand it to the download pool.
    FetchUrl,
    /// The face has no URL yet: ask `avatar-headshot` to render it by user id.
    ResolveId,
}

/// Decides whether a visible friend face needs work on this frame.
///
/// This is the keep-alive rule shared by the Friends strip, the party row, profile headers and
/// the friend-request list. `busy` means the URL is uploaded, downloading or waiting for an
/// upload slot; `id_in_flight` means the user id is already in an `avatar-headshot` batch.
/// `last_url_try` and `last_id_try` are the retry clocks, and id `0` is a picture with no user
/// to resolve.
pub fn headshot_action(
    id: u64,
    url: &str,
    busy: bool,
    id_in_flight: bool,
    last_url_try: Option<Instant>,
    last_id_try: Option<Instant>,
    now: Instant,
) -> HeadshotAction {
    if url.trim().is_empty() {
        if id == 0
            || id_in_flight
            || last_id_try.is_some_and(|at| now.saturating_duration_since(at) < HEADSHOT_ID_RETRY)
        {
            return HeadshotAction::Idle;
        }
        HeadshotAction::ResolveId
    } else if busy
        || last_url_try.is_some_and(|at| now.saturating_duration_since(at) < HEADSHOT_URL_RETRY)
    {
        HeadshotAction::Idle
    } else {
        HeadshotAction::FetchUrl
    }
}

/// Whether two image URLs point at the same picture, ignoring the CDN's signed query.
///
/// Roblox hands out a fresh `?t=...` signature every time a thumbnail is re-resolved, so a
/// plain string comparison calls the same picture a new image and downloads it again. The
/// path carries the content hash: it changes when the art changes, and only then.
pub fn same_image(a: &str, b: &str) -> bool {
    fn path(url: &str) -> &str {
        let end = url.find(|c| c == '?' || c == '#').unwrap_or(url.len());
        &url[..end]
    }
    path(a) == path(b)
}

/// What to do with a freshly resolved image URL for a card that may already have one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdoptUrl {
    /// The same picture (or the same URL): keep the cached entry untouched.
    Keep,
    /// A genuinely new picture while the old texture is loaded: keep painting the old one
    /// until the replacement is uploaded, then swap on one frame.
    Alias,
    /// Nothing is loaded for the old URL: just take the new one.
    Replace,
}

/// Decides whether a re-resolved URL replaces, aliases or leaves a card's cached image.
///
/// A rotated signature is not a new picture, so it must not cost a request or a placeholder
/// frame. `cached_loaded` says a texture for the cached URL is already in RAM.
pub fn adopt_url(cached: Option<&str>, incoming: &str, cached_loaded: bool) -> AdoptUrl {
    match cached {
        None => AdoptUrl::Replace,
        // A refresh that answers without art (a pending or moderated icon) is not a new
        // picture. Keeping the entry is what stops a loaded card from turning into a blank
        // placeholder until the next successful resolve.
        Some(_) if incoming.trim().is_empty() => AdoptUrl::Keep,
        Some(old) if old == incoming || same_image(old, incoming) => AdoptUrl::Keep,
        Some(_) if cached_loaded => AdoptUrl::Alias,
        Some(_) => AdoptUrl::Replace,
    }
}

/// Whether one of a card's two image lanes is already resolved.
///
/// A game has a wide cover and a square icon; either lane is enough to paint the card, and a
/// refresh must not fetch the other one again just because its own map has no texture. The
/// callback answers whether a URL is uploaded, waiting for upload, or downloading.
pub fn lane_settled<'a, I, F>(urls: I, resolved: F) -> bool
where
    I: IntoIterator<Item = Option<&'a str>>,
    F: Fn(&str) -> bool,
{
    urls.into_iter()
        .flatten()
        .any(|url| !url.trim().is_empty() && resolved(url))
}

/// Replaces each freshly resolved gallery URL with the one already on screen when only the
/// CDN signature changed.
///
/// Without this a Game Details revalidation looks like a brand-new gallery on every visit:
/// every picture is re-downloaded and the hero passes through a placeholder even though the
/// same art is already uploaded.
pub fn adopt_media(fresh: &mut [String], old: &[String]) {
    for (fresh, old) in fresh.iter_mut().zip(old.iter()) {
        if same_image(old, fresh) {
            *fresh = old.clone();
        }
    }
}

/// Whether an id whose thumbnail was asked for before needs the network again.
///
/// Strict load-once: a texture that exists is never re-resolved, re-downloaded or reset,
/// however often a list refreshes, a tab changes or a row scrolls back into view. `owned`
/// covers a download already in flight or queued, and `last` is the retry clock for a
/// picture that genuinely failed to arrive.
pub fn should_request(
    loaded: bool,
    owned: bool,
    last: Option<Instant>,
    retry: Duration,
    now: Instant,
) -> bool {
    !loaded && !owned && last.is_none_or(|at| now.saturating_duration_since(at) >= retry)
}

/// The two texture budgets share one map but never each other's evictions.
///
/// Card thumbnails and Game Details gallery pictures are both `TextureHandle`s in
/// the shared thumbnail cache. They used to share one insertion queue, so opening a few game pages
/// pushed card thumbnails out of the cache and every row then re-downloaded. Gallery pictures
/// are an order of magnitude bigger, so they get their own queue and their own, smaller budget.
#[derive(Debug, Clone)]
pub struct TextureBudget {
    /// Resident card thumbnails with their real uploaded byte size. The deque is the set of
    /// cached cards; eviction order comes from `last_use`, not from the deque's position.
    cards: VecDeque<(String, usize)>,
    card_bytes: usize,
    /// Last-use tick for every resident card. A touch updates one hash entry instead of
    /// scanning the deque, so a frame with a screen full of cards stays O(cards).
    last_use: HashMap<String, u64>,
    next_tick: u64,
    /// The card lane's ceiling for this machine, fixed when the budget is created.
    card_cap: usize,
    passes: VecDeque<String>,
    gallery: VecDeque<String>,
    headshots: VecDeque<String>,
}

impl Default for TextureBudget {
    fn default() -> Self {
        Self {
            cards: VecDeque::new(),
            card_bytes: 0,
            last_use: HashMap::new(),
            next_tick: 0,
            // Never above the desktop lane, however a future cap is reported.
            card_cap: crate::ram_budget::card_cap_bytes().min(CARD_TEXTURE_BYTES),
            passes: VecDeque::new(),
            gallery: VecDeque::new(),
            headshots: VecDeque::new(),
        }
    }
}

impl TextureBudget {
    /// The card lane's ceiling in bytes: smaller on a 4-8 GB Mac.
    pub fn card_cap(&self) -> usize {
        self.card_cap
    }

    /// Records an uploaded card thumbnail and its uploaded size in bytes.
    pub fn insert_card(&mut self, url: &str, bytes: usize) {
        if let Some(pos) = self.cards.iter().position(|(seen, _)| seen == url) {
            self.card_bytes = self
                .card_bytes
                .saturating_sub(self.cards[pos].1)
                .saturating_add(bytes);
            self.cards[pos].1 = bytes;
            self.mark_used(url);
            return;
        }
        self.card_bytes = self.card_bytes.saturating_add(bytes);
        self.cards.push_back((url.to_string(), bytes));
        self.mark_used(url);
    }

    /// Assigns the next tick to a card that is being inserted or re-inserted.
    fn mark_used(&mut self, url: &str) {
        let tick = self.next_tick;
        self.next_tick = self.next_tick.wrapping_add(1);
        if let Some(last) = self.last_use.get_mut(url) {
            *last = tick;
        } else {
            self.last_use.insert(url.to_string(), tick);
        }
    }

    /// Marks a resident card thumbnail as just used, so it is the last one evicted.
    ///
    /// Cards on screen are touched every frame; a row that scrolled away stops being touched
    /// and therefore becomes the oldest tick in the eviction scan. No allocation or deque
    /// movement happens here, and a touch for a card that is not resident is a no-op.
    pub fn touch_card(&mut self, url: &str) {
        let tick = self.next_tick;
        self.next_tick = self.next_tick.wrapping_add(1);
        if let Some(last) = self.last_use.get_mut(url) {
            *last = tick;
        }
    }

    /// Bytes of uploaded card thumbnails currently held.
    pub fn card_bytes(&self) -> usize {
        self.card_bytes
    }

    /// Records an uploaded Game Store pass picture.
    pub fn insert_pass(&mut self, url: &str) {
        Self::insert(&mut self.passes, url);
    }

    /// Records an uploaded user headshot.
    pub fn insert_headshot(&mut self, url: &str) {
        Self::insert(&mut self.headshots, url);
    }

    /// Records an uploaded gallery picture.
    pub fn insert_gallery(&mut self, url: &str) {
        Self::insert(&mut self.gallery, url);
    }

    fn insert(lane: &mut VecDeque<String>, url: &str) {
        if lane.iter().any(|seen| seen == url) {
            return;
        }
        lane.push_back(url.to_string());
    }

    pub fn clear(&mut self) {
        self.cards.clear();
        self.card_bytes = 0;
        self.last_use.clear();
        self.next_tick = 0;
        self.passes.clear();
        self.gallery.clear();
        self.headshots.clear();
    }

    /// The URLs to drop now, oldest use first: over-budget card thumbnails, then pass
    /// pictures, then gallery pictures. A lane is only ever asked to give up its own entries,
    /// so opening game pages and stores cannot push card thumbnails out of the cache.
    ///
    /// Cards are evicted only while their lane is strictly over the lane's cap (see
    /// [`TextureBudget::card_cap`]), so a cache that fits is never trimmed at all.
    /// The URLs to drop now, oldest use first, protecting the cards the grid is drawing.
    ///
    /// `keep` holds the image URLs of this frame's visible rows and lookahead band. Eviction
    /// walks the least-recently-used end of the card lane and skips those entries, so a scroll
    /// through a long feed drops the rows behind the user and never blanks a card in front of
    /// them. The byte cap is still hard: when the protected set alone is over it, the oldest
    /// on-screen picture goes too rather than letting the cache grow.
    /// Also protecting the friend headshots the Home strip is drawing.
    ///
    /// Friends are not grid rows: their faces are never re-queued by a card walk, so an
    /// evicted one would stay a grey circle until the next friends refresh. `keep_headshots`
    /// holds every face the strip is showing (and its horizontal lookahead), and the lane
    /// walks past those while it is over its cap. The cap is still hard: when every face in
    /// the lane is on screen the oldest one goes too, rather than letting the lane grow.
    pub fn evictions_keeping_with(
        &mut self,
        keep: &HashSet<String>,
        keep_headshots: &HashSet<String>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let mut protected = false;
        while self.card_bytes > self.card_cap {
            // Pick the smallest last-use tick among admissible cards. Ticks are unique, so
            // this is exactly the order the old recency deque represented; the deque itself
            // is only the residency set now.
            let mut pick: Option<(usize, u64)> = None;
            for (pos, (url, _)) in self.cards.iter().enumerate() {
                if !protected && keep.contains(url) {
                    continue;
                }
                let tick = self.last_use.get(url).copied().unwrap_or(0);
                if pick.is_none_or(|(_, best)| tick < best) {
                    pick = Some((pos, tick));
                }
            }
            let Some((pos, _)) = pick else {
                if protected {
                    break;
                }
                // Everything left is on screen: the cap still wins, oldest first.
                protected = true;
                continue;
            };
            let Some((old, bytes)) = self.cards.remove(pos) else {
                break;
            };
            self.card_bytes = self.card_bytes.saturating_sub(bytes);
            self.last_use.remove(&old);
            out.push(old);
        }
        while self.passes.len() > PASS_TEXTURE_CAP {
            if let Some(old) = self.passes.pop_front() {
                out.push(old);
            }
        }
        while self.gallery.len() > GALLERY_TEXTURE_CAP {
            if let Some(old) = self.gallery.pop_front() {
                out.push(old);
            }
        }
        while self.headshots.len() > HEADSHOT_TEXTURE_CAP {
            let pos = self
                .headshots
                .iter()
                .position(|url| !keep_headshots.contains(url))
                .unwrap_or(0);
            if let Some(old) = self.headshots.remove(pos) {
                out.push(old);
            } else {
                break;
            }
        }
        out
    }
}

/// The one gallery picture the hero is showing, wrapped into `media`.
///
/// Only this URL is asked for: pre-loading a whole gallery costs a download for every picture
/// the user may never open, and each one takes budget the cards need.
pub fn shown_media(media: &[String], index: usize) -> Option<&String> {
    if media.is_empty() {
        return None;
    }
    media
        .get(index % media.len())
        .filter(|url| !url.trim().is_empty())
}

/// The pixel budget of a Game Details gallery picture. The hero is at most ~580 px wide, so
/// this covers a 2x display; the picture keeps its own aspect inside these bounds.
pub const GALLERY_TARGET: [u32; 2] = [960, 540];

/// A two-lane LIFO queue of thumbnail ids.
///
/// `visible` is what the user is looking at; `lookahead` is the band just outside the
/// viewport. `pop_batch` always empties `visible` first, newest first, and only then starts
/// on the lookahead band.
#[derive(Debug, Default, Clone)]
pub struct ThumbQueue {
    visible: Vec<u64>,
    lookahead: Vec<u64>,
    queued: HashSet<u64>,
}

impl ThumbQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cards inside the viewport. Call in draw order; the last one handed in wins.
    pub fn push_visible(&mut self, ids: impl IntoIterator<Item = u64>) {
        for id in ids {
            if id != 0 && self.queued.insert(id) {
                self.visible.push(id);
            }
        }
    }

    /// Cards in the lookahead band, above or below the viewport.
    pub fn push_lookahead(&mut self, ids: impl IntoIterator<Item = u64>) {
        for id in ids {
            if id != 0 && self.queued.insert(id) {
                self.lookahead.push(id);
            }
        }
    }

    /// Drops everything that is no longer on screen. Returns how many ids were cancelled.
    ///
    /// Called before every batch is taken, so an id the user scrolled past never becomes a
    /// request.
    pub fn prune(&mut self, alive: &HashSet<u64>) -> usize {
        let before = self.visible.len() + self.lookahead.len();
        self.visible.retain(|id| alive.contains(id));
        self.lookahead.retain(|id| alive.contains(id));
        self.queued.retain(|id| alive.contains(id));
        before - (self.visible.len() + self.lookahead.len())
    }

    /// Takes up to `max` ids: the newest on-screen ones, then the newest lookahead ones.
    pub fn pop_batch(&mut self, max: usize) -> Vec<u64> {
        let mut out = Vec::new();
        while out.len() < max {
            let next = self.visible.pop().or_else(|| self.lookahead.pop());
            let Some(id) = next else { break };
            // A pruned id is still in `queued` only if it is alive; this keeps the two lanes
            // and the dedupe set in step whatever order they were touched in.
            if self.queued.remove(&id) {
                out.push(id);
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.visible.len() + self.lookahead.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&mut self) {
        self.visible.clear();
        self.lookahead.clear();
        self.queued.clear();
    }
}

/// Splits ids into request-sized chunks, largest first, with no id repeated.
///
/// A `250`-id row set becomes `100 + 100 + 50` calls, which is the whole point: a scroll
/// that reveals three rows costs one call per 100 cards instead of one per card.
pub fn chunks(ids: &[u64], max: usize) -> Vec<Vec<u64>> {
    let max = max.max(1).min(MAX_BATCH);
    let mut seen = HashSet::new();
    let mut unique: Vec<u64> = Vec::with_capacity(ids.len());
    for id in ids {
        if *id != 0 && seen.insert(*id) {
            unique.push(*id);
        }
    }
    unique.chunks(max).map(<[u64]>::to_vec).collect()
}

/// The size Roblox is asked for, per kind of thumbnail.
///
/// Cards draw a 16:9 tile ~220 px wide. `256x144` is the largest request a grid thumbnail
/// may make: at 2x it covers the tile, and it is a quarter of the pixels of a `512x512`
/// cover - the size that turned a long scroll into hundreds of megabytes of decode churn.
/// Icons are chips, not covers: `150x150` is already more than a 32 px chip can show.
pub const WIDE_REQUEST: &str = "256x144";
pub const ICON_REQUEST: &str = "150x150";
