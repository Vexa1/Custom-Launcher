//! Matchmaker: "best server at launch".
//!
//! When a Play press goes through the Matchmaker, the launcher lists the place's public
//! servers, drops the ones that cannot be joined (full, too far away, on the skip list), and
//! ranks what is left by ping, with free space only breaking a tie. Only a qualifying server
//! is joined;
//! when nothing does, the launch falls back to the normal one and the caller shows the reason
//! this module wrote.
//!
//! Everything here is pure: no sockets, no `egui`, no `Settings`. `vm-tests` drives these rules
//! against mock server lists, and `app.rs` supplies them from the live API and settings.

use crate::types::ServerItem;

/// How many public servers a Matchmaker launch reads. Three pages is the most the room-list
/// endpoint will hand back in one sweep, and it is the same budget the Server Hop uses.
pub const PAGES: usize = 3;

/// One server that passed every filter, with the numbers the ranking used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub job_id: String,
    pub playing: u64,
    pub max_players: u64,
    /// A positive ping, when Roblox published one for this server.
    pub ping: Option<u64>,
    /// Seats still free on this server.
    pub free_slots: u64,
}

impl Candidate {
    /// One line for the status bar and the success toast.
    pub fn line(&self) -> String {
        match self.ping {
            Some(ms) => format!(
                "Joining {} ms server ({} of {} players, {} free)",
                ms, self.playing, self.max_players, self.free_slots
            ),
            None => format!(
                "Joining server ({} of {} players, {} free)",
                self.playing, self.max_players, self.free_slots
            ),
        }
    }
}

/// The Matchmaker's inputs, flattened out of `Settings` so the policy stays testable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MatchmakerPrefs {
    /// Ping ceiling in milliseconds; `None` (or `0`) means no limit.
    pub max_ping: Option<u32>,
}

impl MatchmakerPrefs {
    /// `Some(ping)` with a usable ceiling, else `None`.
    fn cap(self) -> Option<u64> {
        self.max_ping.filter(|ms| *ms > 0).map(u64::from)
    }
}

/// Everything the filters threw away, so the fallback line can say what happened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rejections {
    /// Servers that had no free seat.
    pub full: usize,
    /// Servers whose ping is above the preferred ceiling (or not known at all, when one was set).
    pub too_far: usize,
    /// Servers on the player's skip list.
    pub skipped: usize,
}

/// Drop what cannot be joined, keep what can.
///
/// A server is a candidate when it has a job id, at least one free seat, is not on the skip
/// list, and - when a ping ceiling is set - reports a ping at or under it. A server that did
/// not report a ping cannot be shown to be close, so a ceiling excludes it; with no ceiling it
/// stays a candidate and simply ranks after the ones that did report.
pub fn candidates(
    servers: &[ServerItem],
    prefs: MatchmakerPrefs,
    skip: &[String],
) -> (Vec<Candidate>, Rejections) {
    let cap = prefs.cap();
    let mut out = Vec::new();
    let mut rejected = Rejections::default();
    for s in servers {
        if s.id.is_empty() {
            continue;
        }
        if skip.iter().any(|id| id.eq_ignore_ascii_case(&s.id)) {
            rejected.skipped += 1;
            continue;
        }
        if s.max_players == 0 {
            // "Unlimited/unknown capacity" is not published in practice; treat it as
            // unknown rather than inventing a seat count.
            rejected.full += 1;
            continue;
        }
        let free = s.max_players.saturating_sub(s.playing);
        if free == 0 {
            rejected.full += 1;
            continue;
        }
        let ping = s.ping.filter(|p| *p > 0);
        if let Some(cap) = cap {
            match ping {
                Some(ms) if ms <= cap => {}
                _ => {
                    rejected.too_far += 1;
                    continue;
                }
            }
        }
        out.push(Candidate {
            job_id: s.id.clone(),
            playing: s.playing,
            max_players: s.max_players,
            ping,
            free_slots: free,
        });
    }
    (out, rejected)
}

/// Rank candidates best first: lowest ping, then the most free seats.
///
/// "Then" is a real tie-break: two servers 4 ms apart are both chosen by ping before free
/// space matters, so a busy low-ping server is still preferred over an empty distant one.
/// Servers without a ping rank last, ordered by free seats, since proximity is unknown.
pub fn rank(mut pool: Vec<Candidate>) -> Option<Candidate> {
    pool.sort_by(|a, b| {
        a.ping
            .unwrap_or(u64::MAX)
            .cmp(&b.ping.unwrap_or(u64::MAX))
            .then_with(|| b.free_slots.cmp(&a.free_slots))
            .then_with(|| b.playing.cmp(&a.playing))
            .then_with(|| a.job_id.cmp(&b.job_id))
    });
    pool.into_iter().next()
}

/// Why the launch fell back to the normal path. Every variant has a user-facing sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// The room list had no entries at all.
    NoServers,
    /// Entries existed, but all were full, too far away or skipped.
    NothingQualified {
        listed: usize,
        rejections: Rejections,
        cap_ms: Option<u32>,
    },
    /// The room list could not be fetched.
    Api(String),
}

impl Fallback {
    /// The status line shown instead of joining a server.
    pub fn line(&self) -> String {
        match self {
            Fallback::NoServers => {
                "No public servers were listed - launching normally".to_string()
            }
            Fallback::NothingQualified {
                listed,
                rejections,
                cap_ms,
            } => {
                let mut why: Vec<String> = Vec::new();
                if rejections.full > 0 {
                    why.push(format!("{} full", rejections.full));
                }
                if let Some(cap) = cap_ms.filter(|c| *c > 0) {
                    if rejections.too_far > 0 {
                        why.push(format!("{} over {cap} ms", rejections.too_far));
                    }
                }
                if rejections.skipped > 0 {
                    why.push(format!("{} skipped", rejections.skipped));
                }
                let detail = if why.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", why.join(", "))
                };
                format!(
                    "No server qualified of {listed} listed{detail} - launching normally"
                )
            }
            Fallback::Api(e) => format!("Could not list servers ({e}) - launching normally"),
        }
    }
}

/// The whole decision, with the fetch injected.
///
/// `fetch` returns one sweep of the place's public servers. A successful pick is returned with
/// no side effects whatsoever - the caller is the only thing that launches - so a failed or
/// empty lookup can never cost the player a running game.
pub fn choose<F>(
    prefs: MatchmakerPrefs,
    skip: &[String],
    mut fetch: F,
) -> Result<Candidate, Fallback>
where
    F: FnMut() -> Result<Vec<ServerItem>, String>,
{
    let listed = fetch().map_err(Fallback::Api)?;
    if listed.is_empty() {
        return Err(Fallback::NoServers);
    }
    let total = listed.len();
    let (pool, rejections) = candidates(&listed, prefs, skip);
    rank(pool).ok_or(Fallback::NothingQualified {
        listed: total,
        rejections,
        cap_ms: prefs.max_ping,
    })
}

/// Whether a Job ID is one the skip list can hold. Hex digits and hyphens only (Roblox jobs
/// are GUIDs), so a stray line in the file cannot grow the list with prose.
pub fn valid_job_id(id: &str) -> bool {
    let id = id.trim();
    (8..=64).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        && id.bytes().any(|b| b.is_ascii_hexdigit())
}

/// Add a Job ID to the skip list, de-duplicated case-insensitively and bounded at 64.
/// Returns whether the list changed.
pub fn add_skip(skip: &mut Vec<String>, job_id: &str) -> bool {
    if !valid_job_id(job_id) {
        return false;
    }
    let job_id = job_id.trim();
    if skip.iter().any(|id| id.eq_ignore_ascii_case(job_id)) {
        return false;
    }
    if skip.len() >= 64 {
        skip.remove(0);
    }
    skip.push(job_id.to_string());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(id: &str, playing: u64, max_players: u64, ping: Option<u64>) -> ServerItem {
        ServerItem {
            id: id.to_string(),
            playing,
            max_players,
            ping,
            fps: None,
        }
    }

    #[test]
    fn lowest_ping_then_most_free_seats() {
        let listed = vec![
            // Same ping family, different free space: the roomiest wins.
            server("aaaa", 5, 20, Some(40)),
            server("bbbb", 10, 20, Some(42)),
            // Best ping of all.
            server("cccc", 18, 20, Some(12)),
        ];
        let picked = choose(MatchmakerPrefs::default(), &[], || Ok(listed.clone()));
        assert_eq!(picked.unwrap().job_id, "cccc");
    }

    #[test]
    fn free_seats_break_a_ping_tie() {
        let listed = vec![
            server("aaaa", 19, 20, Some(30)),
            server("bbbb", 3, 20, Some(30)),
        ];
        let picked = choose(MatchmakerPrefs::default(), &[], || Ok(listed.clone())).unwrap();
        assert_eq!(picked.job_id, "bbbb");
    }

    #[test]
    fn a_ping_ceiling_excludes_far_and_unmeasured_servers() {
        let listed = vec![
            server("fast", 2, 20, Some(28)),
            server("far", 2, 20, Some(400)),
            server("noping", 2, 20, None),
        ];
        let prefs = MatchmakerPrefs {
            max_ping: Some(60),
        };
        let picked = choose(prefs, &[], || Ok(listed.clone())).unwrap();
        assert_eq!(picked.job_id, "fast");
    }

    #[test]
    fn without_a_ceiling_unmeasured_servers_rank_last_but_still_qualify() {
        let listed = vec![
            server("noping", 2, 20, None),
            server("slow", 2, 20, Some(300)),
        ];
        let picked = choose(MatchmakerPrefs::default(), &[], || Ok(listed.clone())).unwrap();
        assert_eq!(picked.job_id, "slow");
    }

    #[test]
    fn full_and_skipped_servers_are_never_chosen() {
        let listed = vec![
            server("full", 20, 20, Some(5)),
            server("skipme", 2, 20, Some(6)),
            server("ok", 2, 20, Some(9)),
        ];
        let skip = vec!["skipme".to_string()];
        let picked = choose(MatchmakerPrefs::default(), &skip, || Ok(listed.clone())).unwrap();
        assert_eq!(picked.job_id, "ok");
    }

    #[test]
    fn all_rejected_explains_why_and_falls_back() {
        let listed = vec![server("full", 20, 20, Some(5))];
        match choose(MatchmakerPrefs::default(), &[], || Ok(listed.clone())) {
            Err(Fallback::NothingQualified {
                listed: n,
                rejections,
                ..
            }) => {
                assert_eq!(n, 1);
                assert_eq!(rejections.full, 1);
            }
            other => panic!("expected a fallback, got {other:?}"),
        }
        let line = Fallback::NothingQualified {
            listed: 2,
            rejections: Rejections {
                full: 1,
                too_far: 1,
                skipped: 0,
            },
            cap_ms: Some(60),
        }
        .line();
        assert!(line.contains("1 full"));
        assert!(line.contains("1 over 60 ms"));
        assert!(line.ends_with("launching normally"));
    }

    #[test]
    fn an_api_error_falls_back_instead_of_launching_anywhere() {
        match choose(MatchmakerPrefs::default(), &[], || Err("offline".to_string())) {
            Err(Fallback::Api(e)) => assert_eq!(e, "offline"),
            other => panic!("expected an API fallback, got {other:?}"),
        }
    }

    #[test]
    fn an_empty_list_falls_back() {
        assert_eq!(
            choose(MatchmakerPrefs::default(), &[], || Ok(Vec::new())),
            Err(Fallback::NoServers)
        );
    }

    #[test]
    fn skip_list_is_validated_deduplicated_and_bounded() {
        let mut skip = Vec::new();
        assert!(!add_skip(&mut skip, ""));
        assert!(!add_skip(&mut skip, "not a job id"));
        assert!(add_skip(&mut skip, "abcdef12-3456-7890-abcd-ef1234567890"));
        assert!(!add_skip(&mut skip, "ABCDEF12-3456-7890-ABCD-EF1234567890"));
        for i in 0..80u32 {
            add_skip(&mut skip, &format!("{i:08x}"));
        }
        assert_eq!(skip.len(), 64);
    }
}
