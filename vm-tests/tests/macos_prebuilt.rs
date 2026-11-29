//! The macOS updater's fast path: a CI-built `CREBLOX-<version>-macos-x64.zip` is installed
//! ahead of the source overlay, and a release without it falls back to the overlay.
//!
//! The archive-selection rules are the real `src/release_links.rs`, which the shipping parser
//! calls, so this suite runs the same decisions on a Linux host where the GUI crate does not
//! build. The install itself only exists behind `#[cfg(target_os = "macos")]`.

use creblox_vm_tests::release_links;

const VERSION: &str = "0.5.75";
const APP_NAME: &str = "CREBLOX-0.5.75-macos-x64.zip";
const APP_URL: &str = "https://github.com/Vexa1/Custom-Launcher/releases/download/v0.5.75/CREBLOX-0.5.75-macos-x64.zip";
const UPDATE_NAME: &str = "CREBLOX-0.5.75-update.zip";
const UPDATE_URL: &str =
    "https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.75-update.zip";
const FULL_URL: &str =
    "https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.75-full.zip";

const APP_HASH: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const UPDATE_HASH: &str = "2222222222222222222222222222222222222222222222222222222222222222";

/// The notes a release carries once the prebuilt workflow has appended its line: the source
/// downloads first (older installs read the first zip link), then the prebuilt asset.
fn notes_with_prebuilt() -> String {
    format!(
        "## Quick update (existing installs)\n\n\
         - **{UPDATE_NAME}** — 412345 bytes — {UPDATE_URL} — SHA-256 `{UPDATE_HASH}`\n\n\
         ## Full build (fresh installs)\n\n\
         - **CREBLOX-{VERSION}-full.zip** — 730944 bytes — {FULL_URL} — SHA-256 `{UPDATE_HASH}`\n\n\
         macOS prebuilt (release asset): {APP_URL} — 3400000 B — sha256 {APP_HASH}"
    )
}

/// The same notes before that job ran: only the two source archives.
fn notes_without_prebuilt() -> String {
    format!(
        "## Quick update (existing installs)\n\n\
         - **{UPDATE_NAME}** — 412345 bytes — {UPDATE_URL} — SHA-256 `{UPDATE_HASH}`\n\n\
         ## Full build (fresh installs)\n\n\
         - **CREBLOX-{VERSION}-full.zip** — 730944 bytes — {FULL_URL} — SHA-256 `{UPDATE_HASH}`"
    )
}

#[test]
fn a_fresh_release_without_the_prebuilt_app_waits_before_falling_back() {
    // GitHub publishes the release object before the macOS CI job finishes uploading. A Mac
    // that checks during those minutes must wait instead of compiling the source overlay.
    let published = "2026-11-29T15:05:00Z";
    let published_epoch = release_links::github_timestamp_epoch(published).expect("GitHub time");

    assert_eq!(
        release_links::github_timestamp_epoch("1970-01-01T00:00:00Z"),
        Some(0),
        "the timestamp parser uses Unix seconds"
    );
    assert!(release_links::waits_for_macos_prebuilt(
        None,
        Some(published),
        published_epoch
    ));
    assert!(release_links::waits_for_macos_prebuilt(
        None,
        Some(published),
        published_epoch + 9 * 60 + 59
    ));
    assert!(
        !release_links::waits_for_macos_prebuilt(
            None,
            Some(published),
            published_epoch + release_links::MACOS_PREBUILT_WAIT_SECS
        ),
        "after ten minutes an old release must still be able to fall back"
    );

    // A listed prebuilt app never waits; nor does a release with no usable publish time, which
    // is how older release JSON stays on the source-overlay path.
    assert!(!release_links::waits_for_macos_prebuilt(
        Some(APP_URL),
        Some(published),
        published_epoch + 30
    ));
    assert!(!release_links::waits_for_macos_prebuilt(
        None,
        None,
        published_epoch
    ));
    assert!(!release_links::waits_for_macos_prebuilt(
        None,
        Some("not-a-timestamp"),
        published_epoch
    ));
}

#[test]
fn the_prebuilt_name_is_the_one_the_workflow_publishes() {
    assert_eq!(release_links::macos_app_zip_name(VERSION), APP_NAME);
    assert!(release_links::is_macos_app_zip_for(APP_NAME, VERSION));
    assert!(release_links::is_macos_app_zip_for(
        &APP_NAME.to_ascii_lowercase(),
        VERSION
    ));
    assert!(!release_links::is_macos_app_zip_for(APP_NAME, "0.5.74"));
}

#[test]
fn a_prebuilt_app_is_not_a_source_overlay() {
    // Both names contain "creblox" and "macos"; the overlay installer looks for Cargo.toml
    // inside, so the two kinds must never be confused.
    assert!(release_links::is_macos_app_zip(APP_NAME));
    assert!(!release_links::is_macos_zip(APP_NAME));
    assert!(release_links::is_macos_zip(UPDATE_NAME));
    assert!(!release_links::is_macos_app_zip(UPDATE_NAME));
    assert!(
        !release_links::is_macos_zip("CREBLOX-0.5.75-windows-x64.zip"),
        "the Windows build is still foreign"
    );
}

#[test]
fn the_prebuilt_zip_is_preferred_when_the_notes_list_it() {
    let notes = notes_with_prebuilt();

    let (app_url, app_sum) = release_links::macos_app_zip(&notes).expect("the prebuilt app");
    assert_eq!(app_url, APP_URL);
    assert_eq!(app_sum.as_deref(), Some(APP_HASH));

    // The parser installs the app first and keeps the overlay as its clean fallback.
    let (source_url, source_sum) = release_links::notes_zip(&notes, false).expect("the overlay");
    assert_eq!(source_url, UPDATE_URL);
    assert_eq!(source_sum.as_deref(), Some(UPDATE_HASH));
    assert_ne!(source_url, app_url);
}

#[test]
fn without_a_prebuilt_app_the_source_overlay_is_the_only_candidate() {
    let notes = notes_without_prebuilt();

    assert_eq!(
        release_links::macos_app_zip(&notes),
        None,
        "a release with no CI build has no fast path"
    );
    let (url, sum) = release_links::notes_zip(&notes, false).expect("the overlay is the fallback");
    assert_eq!(url, UPDATE_URL);
    assert_eq!(sum.as_deref(), Some(UPDATE_HASH));
}

#[test]
fn the_source_fallback_is_the_small_update_zip_not_the_full_build() {
    // GitHub lists release assets alphabetically, so `-full.zip` comes before `-update.zip`.
    // Both are source trees; only the overlay is the in-app update's fallback.
    let full_name = format!("CREBLOX-{VERSION}-full.zip");
    let assets = [
        release_links::ZipAsset {
            name: &full_name,
            url: FULL_URL,
            size: 730_944,
        },
        release_links::ZipAsset {
            name: UPDATE_NAME,
            url: UPDATE_URL,
            size: 412_345,
        },
        release_links::ZipAsset {
            name: APP_NAME,
            url: APP_URL,
            size: 3_400_000,
        },
    ];

    let picked =
        release_links::pick_zip_asset(&assets, false, Some(VERSION)).expect("the source fallback");
    assert_eq!(picked.name, UPDATE_NAME);
    assert_eq!(picked.url, UPDATE_URL);
    assert_ne!(picked.name, full_name.as_str());
}

#[test]
fn the_source_link_never_becomes_the_prebuilt_one() {
    let notes = notes_with_prebuilt();

    // Even with the app listed first, the source selector takes the overlay.
    let app_first = format!("{APP_URL}\n{UPDATE_URL}");
    assert_eq!(
        release_links::pick_zip_url(&app_first, false).as_deref(),
        Some(UPDATE_URL)
    );
    assert_eq!(
        release_links::notes_zip(&notes, false)
            .map(|(url, _)| url)
            .as_deref(),
        Some(UPDATE_URL),
        "installing the prebuilt zip as a source overlay would fail on the missing Cargo.toml"
    );
}

#[test]
fn a_prebuilt_asset_is_picked_by_its_exact_version() {
    let assets = [
        release_links::ZipAsset {
            name: UPDATE_NAME,
            url: UPDATE_URL,
            size: 412_345,
        },
        release_links::ZipAsset {
            name: APP_NAME,
            url: APP_URL,
            size: 3_400_000,
        },
    ];

    // The parser asks for the app separately, so an update asset listed first cannot hide it.
    let picked = release_links::pick_macos_app_asset(&assets, Some(VERSION))
        .expect("this release attached a prebuilt app");
    assert_eq!(picked.name, APP_NAME);
    assert_eq!(picked.url, APP_URL);
    assert_eq!(picked.size, 3_400_000);

    // The source selector still picks the overlay, never the app.
    let source = release_links::pick_zip_asset(&assets, false, Some(VERSION))
        .expect("a macOS source archive");
    assert_eq!(source.name, UPDATE_NAME);

    // A zip built for another version is not this update.
    assert_eq!(
        release_links::pick_macos_app_asset(&assets, Some("0.5.76")),
        None
    );
}

#[test]
fn a_release_without_a_prebuilt_asset_yields_no_fast_path() {
    let assets = [release_links::ZipAsset {
        name: UPDATE_NAME,
        url: UPDATE_URL,
        size: 412_345,
    }];

    assert_eq!(
        release_links::pick_macos_app_asset(&assets, Some(VERSION)),
        None
    );
    assert_eq!(release_links::pick_macos_app_asset(&[], None), None);
}

#[test]
fn the_app_hash_is_the_one_printed_for_the_app() {
    let notes = notes_with_prebuilt();

    assert_eq!(
        release_links::find_sha256_near(&notes, APP_URL).as_deref(),
        Some(APP_HASH)
    );
    assert_eq!(
        release_links::find_sha256_near(&notes, UPDATE_URL).as_deref(),
        Some(UPDATE_HASH)
    );
    // An asset URL the body does not name has no checksum: the updater refuses to borrow the
    // overlay's hash for bytes it never verified.
    assert_eq!(
        release_links::zip_checksum(&notes, "https://example.com/other.zip", true),
        None
    );
}

#[test]
fn a_macos_only_body_still_offers_windows_nothing() {
    let notes = notes_with_prebuilt();

    assert_eq!(release_links::notes_zip(&notes, true), None);
    assert_eq!(release_links::pick_zip_url(&notes, true), None);
    assert_eq!(
        release_links::pick_macos_app_asset(
            &[release_links::ZipAsset {
                name: "CREBLOX-0.5.75-windows-x64.zip",
                url: "https://example.com/windows.zip",
                size: 8_900_000,
            }],
            Some(VERSION)
        ),
        None
    );
}
