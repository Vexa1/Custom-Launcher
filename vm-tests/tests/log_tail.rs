//! The background watcher must cost only the bytes Roblox appended, not another full tail
//! scan, and it must keep the session/server state those earlier bytes established.

use creblox_vm_tests::game_log::{
    extract_active_place_id_from_log, extract_server_info_from_log, inspect_player_log_text,
    LogSessionState,
};
use creblox_vm_tests::log_tail::{LogScanner, TailFollower};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_log(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "creblox-log-tail-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir.join(name)
}

/// The scanner must produce the same state/place/server as the full-text parser for every
/// spelling the Roblox client has shipped. This is the regression net around replacing the
/// old 512 KB rescan.
#[test]
fn scanner_matches_the_full_parser_for_known_logs() {
    let logs = [
        "2026-11-27T09:00:00.000Z,1.000000,0a01,6 [FLog::Output] ! Joining game 'job' place 1818 at [10.12.2.219]:63976\n2026-11-27T09:00:00.100Z,1.100000,0a01,7 [FLog::Network] UDMUX Address = 128.116.45.33, Port = 63976\n",
        "2023-08-14T08:41:23.677Z,13.677849,387c,6 [FLog::Output] Connecting to UDMUX server 128.116.4.33:62570, and RCC server 10.196.3.213:62570\n",
        "2022-04-17T10:37:38.354Z,3.354337,0360,7 [FLog::Network] serverId: 128.116.86.85|55874\n",
        "2026-11-27T09:00:00.000Z,1.000000,0001,6 [FLog::Output] Joining game 'job' place 1818 at [10.12.2.219]:63976\n2026-11-27T09:00:00.100Z,1.100000,0001,7 [FLog::Network] UDMUX Address = 127.0.0.1, Port = 53640\n2026-11-27T09:00:00.200Z,1.200000,0001,6 [FLog::Output] Connecting to 127.0.0.1:53640\n",
        "2026-11-27T09:00:00.000Z,1.000000,0001,6 [FLog::Output] Joining game 'job' place 1818 at [10.12.2.219]:63976\n2026-11-27T09:00:00.100Z,1.100000,0001,7 [FLog::Network] UDMUX Address = 127.0.0.1, Port = 53640\n2026-11-27T09:00:00.200Z,1.200000,0001,7 [FLog::Network] UDMUX Address = 128.116.45.33, Port = 63976\n",
        "2026-02-03T04:05:06.000Z,2.000000,0001,6 [FLog::Output] Joining game 'job' place 920587237 at [10.12.2.219]:63976\n[FLog::SessionTransitionFSM] Entered app session.\n",
        "[FLog::SessionTransitionFSM] Entered play session.\n[FLog::SessionTransitionFSM] Entered app session.\n",
        "[FLog::Output] AppState/TrayMode started\n",
    ];
    for log in logs {
        let mut scanner = LogScanner::new();
        scanner.feed(log.as_bytes());
        let got = scanner.snapshot(log.len() as u64);
        let (state, handoff) = inspect_player_log_text(log, log.len() as u64);
        assert_eq!(got.state, state, "state for {log:?}");
        assert_eq!(got.is_handoff, handoff, "handoff for {log:?}");
        let left = matches!(
            state,
            LogSessionState::AppAfterPlay | LogSessionState::AppOnly | LogSessionState::TrayOnly
        );
        let place = (!left).then(|| extract_active_place_id_from_log(log)).flatten();
        let server = (!left).then(|| extract_server_info_from_log(log)).flatten();
        assert_eq!(got.place_id, place, "place for {log:?}");
        assert_eq!(got.server, server, "server for {log:?}");
    }
}

fn append(path: &PathBuf, text: &str) {
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open log for append");
    file.write_all(text.as_bytes()).expect("append log");
}

#[test]
fn only_appended_bytes_are_read_and_parsed() {
    let path = temp_log("player_last.log");
    let initial = "\
2026-11-27T09:00:00.000Z,1.000000,0a01,6 [FLog::Output] ! Joining game 'job-1' place 1818 at [10.12.2.219]:63976
2026-11-27T09:00:00.100Z,1.100000,0a01,7 [FLog::Network] UDMUX Address = 128.116.45.33, Port = 63976
2026-11-27T09:00:00.200Z,1.200000,0a01,6 [FLog::Output] placeholder
";
    fs::write(&path, initial).expect("write initial log");
    let len = initial.len() as u64;

    let mut follower = TailFollower::new();
    follower.refresh(&path, len).expect("seed follower");
    let first = follower.snapshot(len);
    assert_eq!(first.state, LogSessionState::Playing);
    assert_eq!(first.place_id, Some(1818));
    let server = first.server.expect("the banner's server");
    assert_eq!(server.ip, "128.116.45.33");
    assert_eq!(server.port, 63976);
    assert_eq!(server.job_id, "job-1");
    assert_eq!(server.place_id, 1818);

    let lines_before = follower.scanner().lines_scanned();
    assert!(lines_before >= 3, "the seed parsed the existing lines");

    let appended = "2026-11-27T09:00:02.000Z,3.000000,0a01,6 [FLog::Network] UDMUX Address = 128.116.50.9, Port = 49152\n";
    append(&path, appended);
    follower
        .refresh(&path, len + appended.len() as u64)
        .expect("read append");

    assert_eq!(
        follower.last_read_bytes(),
        appended.len() as u64,
        "a refresh copies only the newly appended bytes"
    );
    assert_eq!(
        follower.scanner().lines_scanned(),
        lines_before + 1,
        "only the appended line is parsed; the old lines are not scanned again"
    );
    let second = follower.snapshot(len + appended.len() as u64);
    assert_eq!(second.state, LogSessionState::Playing, "old join still applies");
    assert_eq!(second.place_id, Some(1818), "old banner still applies");
    let server = second.server.expect("the updated network line");
    assert_eq!(
        server.ip, "128.116.50.9",
        "the new line updates the server without a full rescan"
    );
    assert_eq!(server.port, 49152);
    assert_eq!(server.job_id, "job-1", "the remembered banner is kept");

    // A write that stops mid-line is held until its newline arrives; then exactly one line
    // is parsed and the state moves to the leave marker.
    let leave = "2026-11-27T09:00:03.000Z,4.000000,0a01,6 [FLog::SessionTransitionFSM] Entered app session.\n";
    let (head, tail) = leave.split_at(30);
    append(&path, head);
    follower
        .refresh(&path, len + appended.len() as u64 + head.len() as u64)
        .expect("read partial line");
    assert_eq!(
        follower.scanner().lines_scanned(),
        lines_before + 1,
        "an incomplete line is not parsed"
    );
    append(&path, tail);
    follower
        .refresh(
            &path,
            len + appended.len() as u64 + leave.len() as u64,
        )
        .expect("read line tail");
    assert_eq!(
        follower.scanner().lines_scanned(),
        lines_before + 2,
        "the completed line is parsed exactly once"
    );
    let third = follower.snapshot(len + appended.len() as u64 + leave.len() as u64);
    assert_eq!(
        third.state,
        LogSessionState::AppAfterPlay,
        "the leave marker is seen even though the join was parsed earlier"
    );
    assert_eq!(third.server, None, "leaving clears the server");
    assert_eq!(third.place_id, None);

    let _ = fs::remove_dir_all(path.parent().unwrap());
}
