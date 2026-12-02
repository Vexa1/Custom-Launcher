//! The `/etc/hosts` block for the redirect: what the file says, and how to put it back.
//!
//! Nothing here writes a file. Each function takes the current text and returns the new text,
//! so marking, duplicate removal and recovery from a half-written block are all testable
//! without root. That is deliberate: this is the part that can break Roblox networking, so it
//! is proven on strings before the helper ever opens a real file.
//!
//! Rules, all enforced here:
//! - Only one clearly marked block is ever present. Planting strips every existing block first,
//!   so a block pointing at an old address is replaced, never duplicated.
//! - Lines outside the markers are returned exactly as they were.
//! - A marker without its pair is *malformed*: every edit refuses rather than guessing, and the
//!   UI offers the saved copy instead.
//! - Only the asset hosts in [`HOSTS`] are ever written. Startup, auth and login hosts, and
//!   asset hosts that are not verified yet, are not in the list and cannot end up in the block.

/// First line of the block. The `BEGIN`/`END` pair is what makes the block findable.
pub const BEGIN: &str = "# CREBLOX BEGIN hosts redirect (managed by CREBLOX; do not edit)";
pub const END: &str = "# CREBLOX END hosts redirect";

/// The only hosts the redirect may ever name, one verified host at a time.
///
/// Only `assetdelivery.roblox.com` is proven end to end, so `fts.rbxcdn.com` and
/// `contentdelivery.roblox.com` stay out until each is tested on a real Mac and added here.
/// Adding one is this one line: the block, the upstream capture, the relay and the per-host
/// diagnostics all read this list.
pub const HOSTS: &[&str] = &["assetdelivery.roblox.com"];

/// Where the block points: the relay on this Mac.
pub const TARGET: &str = "127.0.0.1";

/// What the file currently says about our block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Planted {
    Absent,
    /// One or more complete blocks. `duplicates` counts the extra ones, which [`plant`] folds
    /// back into a single block.
    Present {
        hosts: Vec<String>,
        duplicates: usize,
    },
    /// A marker on its own: half-written, hand-edited, or cut off by a crash mid-write.
    Malformed { reason: String },
}

/// The block, exactly as it is written.
fn block_of(hosts: &[&str]) -> String {
    let mut text = String::from(BEGIN);
    text.push('\n');
    for host in hosts {
        text.push_str(TARGET);
        text.push(' ');
        text.push_str(host);
        text.push('\n');
    }
    text.push_str(END);
    text.push('\n');
    text
}

/// The full block, naming every verified host.
pub fn block() -> String {
    block_of(HOSTS)
}

/// The block for a subset of [`HOSTS`] — what is left after a host fails its probe.
///
/// Only names in [`HOSTS`] are accepted, so a caller cannot talk the helper into writing a host
/// that was never verified, and an empty list is refused: a block that names nothing is not a
/// redirect, it is a leftover that would be unplanted instead.
pub fn block_for(hosts: &[&str]) -> Result<String, String> {
    if hosts.is_empty() {
        return Err("a block needs at least one host".to_string());
    }
    for host in hosts {
        if !HOSTS.contains(host) {
            return Err(format!("{host} is not a verified redirect host"));
        }
    }
    Ok(block_of(hosts))
}

/// A line with its own terminator, so joining the survivors cannot change any other byte.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n')
}

fn marker(line: &str) -> Option<bool> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.trim_end() == BEGIN {
        Some(true)
    } else if trimmed.trim_end() == END {
        Some(false)
    } else {
        None
    }
}

/// Reads the markers without changing anything.
pub fn inspect(text: &str) -> Planted {
    let mut blocks = 0usize;
    let mut hosts: Vec<String> = Vec::new();
    let mut inside = false;

    for line in lines(text) {
        match marker(line) {
            Some(true) => {
                if inside {
                    return Planted::Malformed {
                        reason: "a second BEGIN marker appears before the first END".to_string(),
                    };
                }
                inside = true;
                blocks += 1;
                hosts.clear();
            }
            Some(false) => {
                if !inside {
                    return Planted::Malformed {
                        reason: "an END marker appears without a BEGIN marker".to_string(),
                    };
                }
                inside = false;
            }
            None => {
                if inside {
                    let body = line.trim_end_matches(['\r', '\n']).trim();
                    if !body.is_empty() && !body.starts_with('#') {
                        if let Some((_, host)) = body.split_once(char::is_whitespace) {
                            for name in host.split_whitespace() {
                                if !hosts.iter().any(|h| h == name) {
                                    hosts.push(name.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if inside {
        return Planted::Malformed {
            reason: "the BEGIN marker has no END marker".to_string(),
        };
    }
    if blocks == 0 {
        Planted::Absent
    } else {
        Planted::Present {
            hosts,
            duplicates: blocks - 1,
        }
    }
}

/// Every line that is not inside one of our blocks, in order and unchanged.
fn without_blocks(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for line in lines(text) {
        match marker(line) {
            Some(true) => {
                if inside {
                    return Err(
                        "the block markers are out of order; use Repair hosts file".to_string()
                    );
                }
                inside = true;
            }
            Some(false) => {
                if !inside {
                    return Err(
                        "an END marker has no BEGIN marker; use Repair hosts file".to_string()
                    );
                }
                inside = false;
            }
            None => {
                if !inside {
                    out.push_str(line);
                }
            }
        }
    }
    if inside {
        return Err("the block has no END marker; use Repair hosts file".to_string());
    }
    Ok(out)
}

/// Removes every block, ours and any older copy, and nothing else.
pub fn unplant(text: &str) -> Result<String, String> {
    without_blocks(text)
}

/// Replaces whatever block is there with exactly one current block at the end.
///
/// The file's own lines keep their bytes and order. If the file does not end with a newline,
/// one is added so the block starts on a line of its own; that is the only change outside the
/// block, and [`unplant`] leaves that newline in place.
pub fn plant(text: &str) -> Result<String, String> {
    plant_for(text, HOSTS)
}

/// [`plant`], for a checked subset of [`HOSTS`].
pub fn plant_for(text: &str, hosts: &[&str]) -> Result<String, String> {
    let block = block_for(hosts)?;
    let mut out = without_blocks(text)?;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&block);
    Ok(out)
}

/// The hosts named inside the block, or an empty list when there is none.
pub fn redirected_hosts(text: &str) -> Vec<String> {
    match inspect(text) {
        Planted::Present { hosts, .. } => hosts,
        _ => Vec::new(),
    }
}

/// The startup question: a block is there, and nothing answers the port it points at.
///
/// `relay_answers` is the app's loopback probe of the port the block names; this function only
/// decides what the pair means, which is what makes the decision testable without a live proxy.
pub fn stale(text: &str, relay_answers: bool) -> bool {
    matches!(inspect(text), Planted::Present { .. }) && !relay_answers
}

/// Whether a block is present *and* points at this Mac.
pub fn points_at_us(text: &str) -> bool {
    if !matches!(inspect(text), Planted::Present { .. }) {
        return false;
    }
    let mut inside = false;
    for line in lines(text) {
        match marker(line) {
            Some(true) => inside = true,
            Some(false) => inside = false,
            None if inside => {
                let body = line.trim_end();
                if !body.is_empty() && !body.starts_with('#') {
                    let mut parts = body.split_whitespace();
                    let Some(address) = parts.next() else {
                        continue;
                    };
                    if address != TARGET {
                        return false;
                    }
                }
            }
            None => {}
        }
    }
    true
}
