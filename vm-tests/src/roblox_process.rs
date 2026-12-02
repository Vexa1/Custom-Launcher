//! Stand-in for `src/roblox_process.rs`: nothing is launched or killed in the VM, so the
//! tests can drive `server_hop::run_hop` and the party launch handler without a client.

use std::sync::Mutex;

static LAUNCHES: Mutex<Vec<(u64, Option<String>, String)>> = Mutex::new(Vec::new());

pub fn kill_all_roblox_processes() -> usize {
    0
}

pub fn kill_all_roblox_processes_reason(_reason: &str) -> usize {
    0
}

/// Same rule as the app: the place id inside a `roblox-player:` URI, 0 when absent.
pub fn place_id_from_uri(uri: &str) -> u64 {
    let lower = uri.to_ascii_lowercase();
    for needle in ["placeid%3d", "placeid="] {
        let mut from = 0;
        while let Some(offset) = lower[from..].find(needle) {
            let start = from + offset + needle.len();
            let digits: String = lower[start..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(place_id) = digits.parse::<u64>() {
                if place_id > 0 {
                    return place_id;
                }
            }
            from = start;
        }
    }
    0
}

pub fn launch_authenticated_server(
    place_id: u64,
    job_id: Option<&str>,
    cookie: &str,
) -> Result<String, String> {
    if let Ok(mut launches) = LAUNCHES.lock() {
        launches.push((place_id, job_id.map(str::to_string), cookie.to_string()));
    }
    Ok("joined the new server".to_string())
}

/// Every launch recorded since the last call, in order: `(place id, job id, cookie)`.
pub fn take_launches() -> Vec<(u64, Option<String>, String)> {
    LAUNCHES
        .lock()
        .map(|mut launches| std::mem::take(&mut *launches))
        .unwrap_or_default()
}

/// The proxy watchdog asks whether a player is running; the harness has no Roblox.
pub fn roblox_running_quick() -> bool {
    false
}
