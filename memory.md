# memory.md — how CREBLOX is released

This is the written-down memory of the release process for **`Vexa1/Custom-Launcher`** (the
CREBLOX launcher). It exists so that a human or another AI agent can cut a release without
re-deriving any of it. Read this before touching `Cargo.toml`, `release/`, or a GitHub release.

`README.md` and `scripts/package-release-macos.sh` used to call the release contract
`RELEASING.md`; that file was never written. **This file is now that contract.**

- Project: native Rust + eframe/egui macOS launcher (GPL-3.0-only), crate and binary `creblox`.
- Branch that ships: `main`. Releases are tagged `v<version>` directly on `main`.
- Current version: read it from `Cargo.toml:3` and `README.md:3` (0.5.98 when this runbook was reconciled against the published release).

---

## 1. The shape of a CREBLOX release (read this first)

While Windows is paused a release attaches **exactly one GitHub release asset**, `CREBLOX-<ver>-macos-x64.zip` (the prebuilt Intel app); the two source zips are raw links on `main`, not assets, and no Windows asset exists. What actually ships is:

| Piece | Where it lives | Who reads it |
|---|---|---|
| `release/CREBLOX-<ver>-update.zip` | committed to this repo, served over raw | The **in-app updater** (`src/updater.rs`) and the "quick update" path |
| `release/CREBLOX-<ver>-full.zip` | committed to this repo, served over raw | People doing a fresh install |
| Release body | GitHub release for tag `v<ver>` | The updater **parses it**; users read it |
| `CREBLOX-<ver>-macos-x64.zip` | GitHub release asset, built by `.github/workflows/release-macos-prebuilt.yml` | The macOS updater's **fast path**: a finished app, installed in seconds. The **only** asset while Windows is paused. |

Download URLs therefore look like this and must be used verbatim:

```
https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-<ver>-update.zip
https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-<ver>-full.zip
```

"Uploading a release" = **commit the two zips to `release/`, push `main`, then create/update the
GitHub release whose body links them and prints their byte size and SHA-256.** The zips are
tracked on purpose — `release/*.zip` is deliberately *not* in `.gitignore`, and the comment at the
bottom of `.gitignore` says so. Do not "fix" that.

Because the downloads are raw URLs on `main`, **the pushed commit is what users download**. Never
force-push, amend, or delete a published `release/*.zip`; if a bad archive shipped, publish a new
version instead.

The prebuilt macOS app is the one download that is a release **asset**, not a tracked file: it
cannot be built on a host without Apple's toolchain, so CI builds it on `macos-latest` and
attaches it to the draft. It is required, not optional: the workflow attaches the zip, appends
its size + SHA-256 line, and only then publishes. A published release always has both; a release
without them is a failed draft gate, not the old "macOS can compile the overlay instead" path.

---

## 2. Golden rules

1. **Never touch user data.** Everything CREBLOX owns lives in
   `~/Library/Application Support/CREBLOX/` (`session.dat`, `session.key`, `accounts.dat`,
   `settings.json`, `fastflags.json`, `playtime.json`, `log.txt`). No release step may read, move,
   delete or migrate it. The 0.4.15 folder rename is the only sanctioned migration and it is
   one-way.
2. **Version == tag.** `Cargo.toml` `version` and the release tag must match exactly
   (`0.4.29` ↔ `v0.4.29`). The updater only offers releases whose semver is newer
   (`src/updater.rs:157`), and the in-app installer compares `Cargo.toml` versions.
3. **Never re-upload or move a published archive.** Publish a new version instead.
4. **The update link comes first.** The updater takes the *first* `.zip` link it finds in the body
   (`src/updater.rs:186`). See §5 for the exact selection rules.
5. **Never publish an archive from a check-only tree** — see §7, the real link gate exists because
   0.4.25 shipped an undefined symbol.
6. **No secrets, ever.** No `.ROBLOSECURITY` values, `rbx-authentication-ticket`, `session.key`,
   `accounts.dat`, private-server links, IP addresses, personal paths (`/Users/...`) or tokens in
   the repo, the archives or the notes. This was audited and cleaned; keep it that way — details
   in §9.
7. **Only the newest release is `make_latest: true`.** Older releases are updated with
   `make_latest: "false"` so the updater can never latch onto an old tag.

---

## 3. Release runbook (step by step)

Run from the repository root.

### 3.1 Bump the version

```bash
# Cargo.toml:3  version = "0.4.29"  ->  "0.4.30"
# README.md:3   **Version:** 0.4.29 ->  0.4.30
cargo check            # refreshes the creblox entry in Cargo.lock
git diff --stat Cargo.toml Cargo.lock README.md
```

`Cargo.lock` must be committed with the bump: `scripts/package-release.sh` copies `Cargo.lock`
into both archives, and `Update CREBLOX.command` rebuilds from it.

### 3.2 Write the release notes

Follow the format contract in §5. The quick update line is the **first zip in the body**, the
full build second, each line carrying its size and SHA-256; the change sections follow them.

### 3.3 Package the archives

On a **Mac with Xcode Command Line Tools** (the normal path):

```bash
scripts/package-release.sh
```

It refuses to run anywhere else, because it first calls `scripts/verify-release-link.sh`, which
runs a real `cargo build --release --target x86_64-apple-darwin` (linker included) and exits
non-zero on failure. It writes the two zips into the **repository root**, prints both SHA-256s and
byte sizes, and reminds you the update URL goes first.

On a **host with no macOS SDK** (Linux CI, cloud sandbox) the link cannot be proven. The only
sanctioned way past the gate is:

```bash
CREBLOX_SKIP_LINK_GATE=1 scripts/package-release.sh
```

That prints a loud warning on stderr every time: *"the x86_64 Catalina link was NOT verified"*.
Archives made this way are **source-only and unverified** — they must be rebuilt once on macOS
before being published, or the release must state plainly that it was not link-verified. Never
remove the warning, never make the gate silent, and never present a skipped gate as verified.

What the script produces (`scripts/package-release.sh`). The names it writes in the repo root
are **not** the published names; the next step renames them into `release/`:

| Published file | Script output (repo root) | Contents | Must **not** contain |
|---|---|---|---|
| `release/CREBLOX-<ver>-full.zip` | `creblox-<ver>-macos-full.zip`, folder `CREBLOX <ver>` | `assets/ scripts/ src/ Cargo.toml Cargo.lock build.rs README.md LICENSE .gitignore`, both `.command` files, `creblox-update-remove.txt` | build output, `dist/`, `.DS_Store` |
| `release/CREBLOX-<ver>-update.zip` | `creblox-update-<ver>-macos.zip`, folder `CREBLOX <ver> update` | `scripts/ src/ Cargo.toml Cargo.lock`, `assets/icons/` (the SVGs `src/ui/icons.rs` embeds), `Update CREBLOX.command`, `creblox-update-remove.txt` | `build.rs`, the rest of `assets/`, build output, `dist/`, `.DS_Store` |

`build.rs` is the marker `Update CREBLOX.command` uses to tell a complete project from an overlay,
so an update must never carry it — the script hard-fails if it does.

Rename to the published convention and move into `release/`:

```bash
mv creblox-<ver>-macos-full.zip   release/CREBLOX-<ver>-full.zip
mv creblox-update-<ver>-macos.zip release/CREBLOX-<ver>-update.zip
shasum -a 256 release/CREBLOX-<ver>-{update,full}.zip
wc -c        release/CREBLOX-<ver>-{update,full}.zip
```

The SHA-256 and the size printed here are the two numbers that go into the notes. Copy them
exactly; the updater verifies the downloaded archive against the hash on the same line.

### 3.4 Commit and push (this is the actual "upload")

```bash
git add Cargo.toml Cargo.lock README.md \
    release/CREBLOX-<ver>-update.zip release/CREBLOX-<ver>-full.zip \
    release/CREBLOX-<ver>-notes.md
# release/CREBLOX-<ver>-changes.md too, when you wrote one
git commit -m "release: <ver> archives"
```

Commit-message style already in the history: `release: 0.4.28 archives`,
`release: 0.4.28 - macOS sessions keep their server, stats on by default`,
`release: gate packaging on a real x86_64 Catalina link`.

Pushing is what makes the raw URLs live. **In the cloud sandbox, plain `git push` fails auth** —
use the `cloud_git` push operation, and fetch/pull with `cloud_git` too.

```bash
# sanity before pushing: nothing sensitive, nothing large and unexpected
git status --short
git ls-files -s release | wc -l
```

### 3.5 Create the GitHub release

Tag `v<ver>`, target `main`, title `CREBLOX <ver> — <short human summary>`. Create it as a
**draft** - the prebuilt macOS asset must be attached before clients can see it.

Via the GitHub integration tool (`GITHUB_UPDATE_A_RELEASE` updates an existing one):

- `owner: Vexa1`, `repo: Custom-Launcher`
- `tag_name: v<ver>`, `target_commitish: main`
- `name: CREBLOX <ver> — …`
- `body:` the notes from §3.2
- `draft: true`
- leave `make_latest` unset: the prebuilt workflow publishes with `--latest`

Then dispatch `.github/workflows/release-macos-prebuilt.yml` with
`GITHUB_CREATE_A_WORKFLOW_DISPATCH_EVENT` (`ref: main`, `inputs: {"release_tag": "v<ver>",
"ref": "main"}`) and wait for it to finish. GitHub Actions does not fire `release: created` for
draft releases, so this dispatch is the normal trigger. The job builds
`CREBLOX-<ver>-macos-x64.zip`, uploads it to the draft, replaces its notes line, and only then
un-drafts with `gh release edit "$tag" --draft=false --latest`. Do not un-draft by hand, and do
not call the release done while the job is running or failed: fix and re-dispatch it while the
release is still a draft.

After the run is green, verify the asset, the single prebuilt line, and `/releases/latest` (see
§3.6). A draft left unpublished is not a release.

**Windows is paused (see `AGENTS.md`).** Do not dispatch `build-windows`, do not wait for it, and
do not attach or mention `CREBLOX-<ver>-windows-x64.zip`. The two macOS archives from §3.4 are the
whole release; on Windows the updater reads that as "no update", which is the accepted behaviour
while the platform is parked.

What the job does when Windows is turned back on:

- **Assets are used, but only the job attaches them.** `.github/workflows/build-windows.yml`
  builds `CREBLOX-<ver>-windows-x64.zip`, then uploads `release/CREBLOX-<ver>-update.zip` (the
  macOS overlay from §3.4, which must already be committed) followed by the Windows zip, and
  appends this to the end of the notes:

  ```text
  macOS update (release asset): https://github.com/Vexa1/Custom-Launcher/releases/download/v<ver>/CREBLOX-<ver>-update.zip
  sha256 <hash>
  Windows x64: https://github.com/Vexa1/Custom-Launcher/releases/download/v<ver>/CREBLOX-<ver>-windows-x64.zip
  sha256 <hash>
  ```

  The full archive is not attached; it stays a `release/` link on `main`. The job refuses a tag
  that does not match `Cargo.toml`, and skips the notes edit when the Windows URL is already
  listed, so a re-dispatch is safe.
- **macOS assets must be uploaded first, Windows last.** Clients that shipped before 0.5.5
  install the first zip *asset* they see. Current clients ignore a foreign zip by name
  (`release_links::pick_zip_asset`), but the workflow's upload order is what protects the older
  ones — keep macOS first.
- Dispatch the job after tagging with `GITHUB_CREATE_A_WORKFLOW_DISPATCH_EVENT` (`ref: main`, `inputs: {"release_tag": "v<ver>"}`), and wait for it to finish: the Windows asset does not exist until the run succeeds.
- Only the dispatched run attaches anything: pushing the tag builds and tests but never
  uploads (`if: inputs.release_tag != ''`). Do not re-enable tag-push attaching — in 0.5.7 a
  tag-push run and the dispatched run both uploaded with `--clobber`, so the notes ended up
  quoting the hash of bytes the other upload had already replaced. After every release,
  compare the hash on the `Windows x64:` line with the asset's `digest` in the API response.
- Up to 8 release updates per request; batch them.
- `GITHUB_UPLOAD_RELEASE_ASSET` rejects local paths ("file key does not belong to this project or
  session"); the workflow's own token is the only thing that attaches an asset. Do not try to
  upload one by hand.
- Markdown links inside the body are fine — the updater strips trailing punctuation.

### 3.6 Verify the release (do not skip)

```bash
V=0.4.30
# 1. the raw downloads resolve, with the exact byte size you printed into the notes
for k in update full; do
  curl -s -o /dev/null -w "%{http_code} %{size_download}  $k\n" -L \
    "https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-$V-$k.zip"
done

# 2. the newest release is the one you just made, and it is not a draft
curl -s https://api.github.com/repos/Vexa1/Custom-Launcher/releases/latest \
  | python3 -c "import json,sys;d=json.load(sys.stdin);print(d['tag_name'],d['draft'],repr(d['name']))"

# 3. an in-app update would pick the small archive and the right hash
curl -s https://api.github.com/repos/Vexa1/Custom-Launcher/releases/latest \
  | python3 -c "
import json,sys,re
b=json.load(sys.stdin)['body']
u=re.search(r'https://\S+?\.zip', b).group(0)
print('first zip:', u)
print('hash on that line:', re.search(r'[0-9a-f]{64}', b.split(u)[1].split(chr(10))[0]).group(0))"

# 4. the release's assets: exactly one, the prebuilt macOS app (the two source archives are
#    raw links on main, not assets; there is no Windows asset while Windows is paused)
curl -s https://api.github.com/repos/Vexa1/Custom-Launcher/releases/latest \
  | python3 -c "
import json,sys
d=json.load(sys.stdin)
for a in d['assets']:
    print(a['size'], a['name'], a['browser_download_url'])
print('assets:', len(d['assets']))"

# 5. the asset list: the macOS prebuilt must be here, Windows must not be. The source
#    fallback is a raw main link, so it is not an asset and prints None.
curl -s https://api.github.com/repos/Vexa1/Custom-Launcher/releases/latest \
  | python3 -c "
import json,sys
d=json.load(sys.stdin)
for a in d['assets']:
    print(a['size'], a['name'], a.get('digest'))
mac=[a['name'] for a in d['assets']
     if a['name'].lower().endswith('.zip') and 'windows' not in a['name'].lower()
     and 'creblox' in a['name'].lower()]
print('macOS prebuilt:', next((n for n in mac if 'macos' in n.lower() and 'x64' in n.lower()), None))
print('macOS source fallback:', next((n for n in mac if 'update' in n.lower() and 'full' not in n.lower()), None))
print('windows:', next((a['name'] for a in d['assets']
                        if 'windows' in a['name'].lower() and a['name'].lower().endswith('.zip')), None))"
```

When the prebuilt job has finished, `macOS prebuilt (release asset):` is the last line of the
body and its size + SHA-256 must equal the attached asset's size and `digest`. A **published**
release must have both the asset and that line: the draft is un-drafted by the workflow only
after both are in place. If they are missing, the job failed and the release should still be a
draft. The Windows pick must stay `None`.

The third check must show `...-update.zip` first and the hash printed for *that* file. Its
pattern matches a Markdown link as well as a bare URL, exactly as the updater does (`find("https://")`
inside each whitespace token). The fifth must show exactly one asset, the prebuilt
`CREBLOX-<ver>-macos-x64.zip`, with a non-zero size and a `sha256:` digest; `macOS source
fallback: None` is expected because the update overlay is a raw `main` link, not an asset, and
`windows: None` is required while Windows is paused: a Windows build finds no Windows zip in the
notes either and reports no update instead of installing the macOS one. After the prebuilt job
runs, its line's size and SHA-256 must equal the attached asset's `size` and `digest`. A
published release with no asset or no line is a failed draft gate, not the old fallback path. Do
not look for, download or verify a Windows asset - there is none to check.

Also confirm the release is public: the repository `Vexa1/Custom-Launcher` is **public**
(flipped during the audit), so anonymous `curl`/raw downloads must return `200` without a token.
If they 404, the repo went private again and every in-app update silently breaks.

---

## 4. Where the moving parts are

| Path | Role |
|---|---|
| `Cargo.toml:3` | Version — must equal the tag |
| `README.md:3` | Version line shown to users |
| `scripts/package-release.sh` | Builds both archives; link gate; prints sizes + hashes |
| `scripts/verify-release-link.sh` | Fail-closed real Catalina link (`cc`/`ld`), x86_64 slice check |
| `scripts/package-release-macos.sh` | Optional: packages `dist/CREBLOX.app` as `dist/creblox-<ver>-macos-app.zip` with `ditto` |
| `scripts/build-macos-app.sh` | Builds `dist/CREBLOX.app`; icon, `Info.plist`, `LSMinimumSystemVersion 10.15` |
| `scripts/update-macos.sh` | The build-and-install-over-the-old-copy path used by `Update CREBLOX.command` |
| `Update CREBLOX.command` | Finds the user's source folder (pointer in `~/Library/Application Support/CREBLOX/source-folder`), copies changed files, honours `creblox-update-remove.txt`, rebuilds |
| `Build CREBLOX.command` | Fresh install from the full archive |
| `creblox-update-remove.txt` | One repo-relative path per line: files an update deletes from the user's folder |
| `src/updater.rs` | Release parsing, archive selection, SHA-256 verification, installer launch |
| `release/*.zip` | Published archives, tracked on purpose |
| `.github/workflows/release-macos-prebuilt.yml` | Builds and attaches `CREBLOX-<ver>-macos-x64.zip`, then appends its size + SHA-256 line to the notes |
| `scripts/build-macos-app.sh` | `CREBLOX_BUILD_TARGET=x86_64-apple-darwin` builds the Intel slice the workflow packages |

---

## 5. Release-notes contract (the updater parses these — do not improvise)

Format, in this order:

```markdown
## Quick update (existing installs)

- **CREBLOX-<ver>-update.zip** — <bytes> bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-<ver>-update.zip — SHA-256 `<hash>`

## Full build (fresh installs)

- **CREBLOX-<ver>-full.zip** — <bytes> bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-<ver>-full.zip — SHA-256 `<hash>`

### Added        (omit when empty)
- …
### Fixed
- …
### Improved
- …
### Needs testing on a real Mac
- … (say explicitly when there is nothing to test)

<short manual install/update instruction, ending with: user data in ~/Library/Application Support/CREBLOX is never touched>
```

**While Windows is paused the body has no `Windows x64:` line** — no `windows-x64.zip` URL and no
hash for one. The macOS prebuilt job appends one line before it publishes the draft:

```text
macOS prebuilt (release asset): https://github.com/Vexa1/Custom-Launcher/releases/download/v<ver>/CREBLOX-<ver>-macos-x64.zip — <bytes> B — sha256 <hash>
```

That line is written by the workflow from the bytes it built, never by hand. It is added to the
draft body before the workflow publishes; a published release always carries it. When Windows is turned back on, the Windows job appends
its own `macOS update (release asset):` / `Windows x64:` lines with the `sha256` on the following
line (§3.5). Those are appended, not substituted: the `### Downloads` block above stays the one
you write, and the asset lines only add the identical archives under their release URLs, which
the parser prefers on both platforms.

How the parser reads it (`src/updater.rs`, platform rules in `src/release_links.rs`):

- **Assets first, notes second.** `release_links::pick_zip_asset` takes this platform's build
  (`is_windows_zip`: ends `.zip` and contains `windows`; `is_macos_zip`: ends `.zip`, contains
  `creblox`/`macos`, not `windows`). On macOS it prefers the `...-update.zip` overlay over a
  full project zip if one is ever attached, whatever order GitHub lists them in.
  Every other zip is ignored, not installed, so the Windows asset cannot break a Mac. The
  prebuilt `-macos-x64.zip` is chosen separately and is never treated as a source archive. No
  usable asset means the notes are scanned instead.

- **The two platforms never borrow each other's link.** The parser picks its platform through
  `#[cfg(target_os = …)]` (`WINDOWS_BUILD` in `src/updater.rs`), and `pick_zip_url` skips a link
  for the other OS instead of falling back to it: a body with only the Windows zip gives macOS
  nothing (`None`), and vice versa. The notes' `...-update.zip` stays first for pre-0.5.5 macOS
  installs, which read the first zip they see.
- **Windows without an archive is "no update".** On Windows a release with neither a platform zip
  nor an `.exe` makes `parse_github_release_update` return `None`, so the window says the build is
  current instead of offering a download that cannot work.
- `release_links::pick_zip_url` (the notes fallback): first `https://` token whose path ends in
  `.zip`, trailing `) ] } > . , ; \` " '` stripped. It **prefers a filename containing `update`**
  (and not `full`), otherwise the first zip found. Notes may use bare URLs or Markdown links.
- `release_links::zip_checksum`: an asset zip is verified only against a 64-hex token in the
  bullet that names its file, else near its URL (the same line, else the text after it), and stays
  unverified when the notes do not print its hash; a body link may print its hash anywhere.
  Pairing by file name is what makes a wrapped link safe: the notes may print the checksum before
  the URL or after it on one line, and the archive never borrows the next download's hash (which
  is exactly what made 0.5.39 update zip fail verification: hash above the link, and the
  link-relative search took the full build's hash). Prefer `— <url> — SHA-256 <hash>` on one line
  for older installs, whose parser only looks after the URL.
- **macOS installs the prebuilt app first.** `CREBLOX-<ver>-macos-x64.zip` is picked by its exact
  name from the assets (else its one-line link from the notes) and kept beside the source overlay.
  `download_update_zip` fetches it when it exists, `install_macos_update_in_app` extracts
  `CREBLOX.app`, fixes its mode bits, runs `xattr -cr`, re-signs it ad-hoc, and swaps the bundle
  in; there is no source folder, cargo or compiler in that path. No prebuilt zip means the
  overlay is downloaded and built exactly as before. A prebuilt archive is never treated as a
  source overlay (it has no `Cargo.toml`) and the overlay is never treated as an app.
- `parse_github_release_update`: drafts ignored; tag must be semver-newer than the running
  version; body is the notes; `assets` are scanned for a hotfix JSON, the platform zip above and,
  on Windows only, a `.exe` fallback.
- `install_update_zip` / `find_update_root`: the extracted folder is located by its contents (a
  `Cargo.toml` plus `scripts/update-macos.sh`), not by an assumed folder name. On Windows the zip
  is read by `src/zip_update.rs`, which pulls out `creblox.exe` and checks it is an x64 GUI PE.

Writing rules:

- User-facing, past tense, no internals: no file:line, no "I/we", no "as requested", no apology,
  no test-run narration. The one allowed exception is the §3.3 skipped-gate disclosure: when the
  link gate was skipped, the notes must say plainly that these exact bytes were not link-verified.
- Say what changed *for the user*; keep at most one line of root cause where it changes their
  behaviour.
- Never edit a published hash or URL. Keep the quick update line first: pre-0.5.5 installs take the first zip they see.
- Title shape: `CREBLOX <ver> — <what is different now>`. All 31 releases follow this.
- Releases older than the newest get `make_latest: false`; their bodies are historical, not
  rewritten on every release.

---

## 6. macOS / Catalina constraints

- **Target: macOS 10.15 Catalina, Intel.** `x86_64-apple-darwin`, `MACOSX_DEPLOYMENT_TARGET=10.15`.
  The app must contain an x86_64 slice; an Apple Silicon host build is arm64-only even when the
  cross target links, which is why `package-release-macos.sh` re-checks `lipo -archs` on the
  packaged binary.
- **OpenGL renderer (`glow`), not wgpu.** `eframe` is pinned with `default-features = false` +
  `glow` deliberately; do not add wgpu "for speed".
- **`-C target-cpu=native`** is used for local builds (`build-macos-app.sh`); set
  `CREBLOX_PORTABLE=1` for a generic binary. The gate script unsets `RUSTFLAGS` before its probe
  build because `native` is invalid for a cross target.
- `cargo check`/`clippy` never run the linker. A check-only tree can hide a missing symbol
  (0.4.25: `_dispatch_get_main_queue`, a C macro used as a function). That is the entire reason
  `verify-release-link.sh` exists — never weaken it.
- If you ever attach the `.app` bundle itself as an asset, it must be created with
  `ditto -c -k --sequesterRsrc --keepParent`; a Finder/`zip` archive drops resource forks and
  xattrs and breaks the ad-hoc signature.

Typical cross-check command when no Mac is available (type-check only, **not** a release proof):

```bash
export PATH="$HOME/.cargo/bin:$PATH"
export CC_x86_64_apple_darwin=/tmp/cc-darwin \
       AR_x86_64_apple_darwin="/tmp/zig-linux-x86_64-0.13.0/zig ar" \
       CFLAGS_x86_64_apple_darwin="-I/tmp/cc-include" \
       CARGO_TARGET_DIR=/tmp/tgt MACOSX_DEPLOYMENT_TARGET=10.15
cargo check --target x86_64-apple-darwin --all-targets
cargo clippy --target x86_64-apple-darwin --all-targets
```

---

## 7. Security and privacy rules for releases (audited 2026-11-26)

The repository was audited end to end; it came back clean and must stay that way.

- **Never** commit or print: `.ROBLOSECURITY` values, `rbx-authentication-ticket` values,
  `session.dat`/`session.key`, `accounts.dat`, private-server link codes, GitHub/AWS/OpenAI
  tokens, private keys, `.pem`/`.p12`, Discord webhooks, or `/Users/<name>` paths.
  The cookie/ticket *names* may appear in code (`src/api.rs`, `src/avatar_3d.rs:436`,
  `src/roblox_process.rs:1445`) — the values may not.
- **`log.txt` must never contain an IP address, cookie or ticket.** It is regularly pasted into bug
  reports. Two lines were fixed for this: `src/game_overlay.rs` (~`:919`, logs
  `job … place …`) and `src/roblox_process.rs` (~`:1304`, logs `server place …`). Do not
  reintroduce `s.ip`/`s.server_ip` into a log format string.
- `src/auth.rs:125` is the only writer of `log.txt` (400 KB rotation). Keep it free of secrets.
- `.gitignore` blocks `*.log`, `*.dat`, `*.key`, `session.dat`, `settings.json`,
  `fastflags.json`, `*.pem`, `*.p12`, `.env*`, `dist/`, OS/editor artifacts and the local scratch
  paths (`/files/`, `/work-*/`, `/portcheck.sh`, `/freebuff-saved-files.zip`, `/*.patch`).
  `release/*.zip` stays tracked. Verify with:
  `git check-ignore -v release/CREBLOX-<ver>-full.zip` (must print nothing).
- History is clean: no credential or personal path was ever committed on the available history, so
  **no `git filter-repo`/BFG run is needed**. The clone used for the audit had 27 commits; if you
  need a full-history claim, clone the real thing with full depth first.
`freebuff-saved-files.zip` and `creblox-0.4.18.patch` were untracked on purpose and are now
  ignored local files: still on disk for whoever has the checkout, still reachable in history,
  but no longer part of the tree. The zip is a 3.6 MB snapshot of the predecessor project with
  no sessions, settings, accounts, cookies or user paths; the other three `creblox-*.patch`
  files were never tracked. Never `git add -f` any of them back.

---

## 8. Known traps and oddities

- **`RELEASING.md` does not exist** although `README.md:699` and `scripts/package-release-macos.sh`
  referenced it. This file replaces it. If you see another reference, point it here.
- **0.4.8–0.4.17 archives are hosted externally** on `files.catbox.moe`. Those links must stay
  exactly as published; they are historical notes and not reproducible from this repo.
- **0.4.0 and 0.4.0-full are two separate releases.** `v0.4.0` is the rename release (update
  package, SHA `3a31e7b6…`, data migration from `Aurora`); `v0.4.0-full` is the complete project.
  Both are historical and must keep `make_latest: false`.
- **The 0.4.14–0.4.17 bodies no longer contain the old "private repository / add a read-only
  token" instructions** — the repository is public. Do not reintroduce token setup steps.
- `release/` holds every archive from 0.4.18 onwards, so the repo grows ~1 MB per release. That is
  accepted; do not prune published archives.
- `Update CREBLOX.command` treats a folder without `build.rs` as an overlay. If an update ever
  ships `build.rs` it will be mistaken for a full project and the in-place update misbehaves.
- The dormant in-app update subsystem in `src/updater.rs` is live again as of 0.4.28/0.4.29 — it
  picks the compact archive. Treat changes there as release-critical and re-run the §3.6 parser
  check afterwards.

---

## 9. Agent-specific notes (cloud / other chatbots)

- GitHub is reachable through integration tools: `GITHUB_GET_A_REPOSITORY`,
  `GITHUB_UPDATE_A_REPOSITORY`, `GITHUB_UPDATE_A_RELEASE` (≤8 per request),
  `GITHUB_DELETE_A_RELEASE`, `GITHUB_UPLOAD_RELEASE_ASSET` (unusable here — rejects local paths).
  Release ids differ per release; fetch them instead of remembering them:
  `curl -s "https://api.github.com/repos/Vexa1/Custom-Launcher/releases?per_page=100"`.
- Pushing: `cloud_git` (operation `push`, branch `main`) in the Freebuff cloud sandbox; plain
  `git push`/`git fetch` there fails authentication. Never force-push; never rewrite published
  history.
- No macOS SDK in the cloud sandbox: you can `cargo check`/`clippy` for `x86_64-apple-darwin`
  (zig as `cc`/`ar`, see §6) but you cannot link, run, or screenshot the app. Say so plainly
  instead of implying the app was tested.
- Release work must end with the §3.6 checks actually run, and with the exact commands and their
  output reported — a release that "looks right" is not a verified release.

---

## 10. One-page checklist

```
[ ] Cargo.toml version bumped; Cargo.lock refreshed; README.md:3 bumped
[ ] notes written: quick update line first, full build second, change sections after,
    size + SHA-256 on each download's own line
[ ] archives built; link gate NOT skipped (or the notes say plainly they are not link-verified)
[ ] zips moved to release/CREBLOX-<ver>-{update,full}.zip; hashes and sizes recorded
[ ] committed "release: <ver> archives" and pushed to main via cloud_git
[ ] GitHub release v<ver> created as a draft on main
[ ] release-macos-prebuilt dispatched and green; CREBLOX-<ver>-macos-x64.zip attached
[ ] its "macOS prebuilt (release asset):" line's size and SHA-256 equal the asset's size and digest
[ ] release then published by the workflow and marked latest (not un-drafted by hand)
[ ] assets[] is exactly that one macOS zip; "macOS source fallback: None", "windows: None"
[ ] no Windows job dispatched, no Windows zip attached or mentioned (Windows is paused)
[ ] both raw URLs return 200 with the exact byte sizes
[ ] /releases/latest returns v<ver>, draft false
[ ] first zip in the body is the update archive, hash on the same line matches
[ ] notes include a "Needs testing on a real Mac" list
[ ] older releases untouched except make_latest: false
[ ] no secret, no IP, no personal path in the tree or the notes
```

## 11. Roblox bundle edits (policy from 0.5.101)

The old "never modify files inside Roblox.app" rule is replaced. A bundle edit is allowed only
when all of these hold:

1. **Opt-in.** Every feature that writes into `Roblox.app` is off by default, and Settings says
   plainly that it can break Roblox's signature and that a Roblox update undoes the edit.
2. **Back up first.** Copy each changed file to
   `~/Library/Application Support/CREBLOX/roblox-backup/<roblox-version>/` and keep a manifest.
3. **One-click restore.** Restore the backups from Settings and automatically when the feature
   is switched off. A failed restore is reported, never reported as success.
4. **Re-sign.** `codesign --force --deep -s -` the bundle and clear quarantine, as the macOS
   updater does; surface every failure.
5. **Roblox updates.** Detect the version from `Info.plist`/`Versions`, drop stale backups, and
   re-apply only if the feature is still on.
6. **Scope.** Touch only the Roblox bundle and its `Versions` folders; never account data or
   cookies.
7. **No UI blocking.** All of it runs in a worker.
8. Release notes list every edit that could not be verified on a real Mac.

Phase 4 (local certificate + system proxy) is **not approved**: do not add certificate-generation
or system-proxy code until the user says so. The bundle-level alternative **is** approved
(local content cache with preview, opt-in content overrides, telemetry blocking through the
existing FastFlags), and **0.5.102** ships its first piece:

- `src/roblox_bundle.rs` is the only writer: per-file backup + manifest under
  `~/Library/Application Support/CREBLOX/roblox-backup/<roblox-version>/`, integrity verify,
  manifest-only restore, stale-version pruning, `codesign --force --deep -s -` and quarantine
  clearing. It refuses absolute paths, `..` and symlinks, and never reads account data.
- **Settings → Assets → Roblox bundle safety** is its surface, the last row of the Settings rail.
  Keep the Assets section as the home for the content browser and every override toggle.
- 0.5.102 contains **no bundle edit**. The local content browser and the first opt-in overrides
  land in later releases and must call `BackupStore::backup` before writing and `resign` after,
  and restore automatically when a toggle is switched off. The user's go-ahead for the first
  real edit is still required.

## 12. Asset proxy and telemetry (policy from 0.5.103)

Phase 4 is approved in full: an AssetWarp-style local asset proxy plus telemetry blocking, in
four releases. The old "no proxy, certificate or system-proxy code" rule is superseded by this
section; the Catalina floor, glow-only rendering, non-blocking UI, no-`unwrap`-on-I/O,
theme-token, frozen-identifier, no-secrets and zero-cost-when-off rules all still hold.

1. **Routing.** Fleasion v2.4's macOS default is a loopback proxy plus `open --env`; CREBLOX
   does the same on port **58444** (not 58443, so both can run). System proxy through
   `networksetup` is the selectable fallback. A hosts-file redirect is deliberately not offered:
   it needs port 443 and administrator rights and can leave the Mac without HTTPS.
2. **Certificate.** Per-machine root in `asset-proxy/`, key 0600, leaves on demand. Trust only
   after the card's warning and the macOS administrator prompt (`-p ssl`, System keychain).
   Removal runs on disable and on request; a failed removal leaves the card saying "Trusted".
3. **Scope.** Only asset and telemetry hosts are decrypted; everything else is tunnelled. The
   upstream handshake is completed first, and a failure is tunnelled once, never retried.
4. **Restore.** A system-proxy route writes every previous value to disk before changing
   anything, and is restored on Roblox exit, disable, quit, the next start after a crash, and by
   the watchdog if the listener stops answering. `Repair network settings` also clears a dead
   loopback proxy left by another tool.
5. **No secrets.** Cookies, tickets and tokens are never copied, logged or stored; diagnostics
   redact addresses and query strings; `log.txt` never gets an IP.
6. **Releases.** 0.5.103 routing + certificate + watchdog + diagnostics (passthrough only);
   0.5.104 telemetry blocking + capture list under **Settings → Assets → Traffic and capture**
   (below the Asset proxy card); 0.5.105 replace and strip under **Settings → Assets →
   Replacements and strips** (below Traffic and capture); 0.5.106 Fleasion coexistence and
   polish; 0.5.107 opt-in **Trust CA in Roblox** under **Settings → Assets → Asset proxy**
   (backup, append, re-sign, automatic restore and version re-apply). Each release states the
   exact Settings location and what could not be verified on a real Mac. Switches apply to a running listener through `Action::Reconfigure`, so turning
   capture or telemetry off never restarts it.
7. **Fleasion.** When its process is present, CREBLOX leaves Roblox's routing alone and says so
   instead of fighting over it. `Controller::tick` restores any system proxy CREBLOX had changed
   as soon as Fleasion appears, and the next launch after it quits uses CREBLOX's routing again.
   Forwarding through Fleasion was rejected: chaining two intercepting proxies would need its
   port and CA and could break TLS for the game.
8. **CA in Roblox.** Roblox validates against its own `cacert.pem` files, not the keychain, so
   0.5.107 appends the CREBLOX root to the two files under `Contents/Resources/ssl/` and
   `Contents/MacOS/RobloxPlayerInstaller.app/Contents/Resources/ssl/` only. It backs each up,
   appends inside marked lines, and re-signs ad hoc with quarantine cleared. Removal restores
   from backup, checks SHA-256 and re-signs; it runs when the proxy is disabled, and the UI says
   the CA is still in the bundle when that fails. `roblox-ca.json` records the edited version so
   a Roblox update is re-applied only while the feature is on. Test connection is a real TLS
   handshake (SAN, serverAuth, chain, 90-day leaves). 0.5.108 clears the switch whenever the
   generic bundle restore succeeds, so restoring backups cannot be undone by the next check.
   **0.5.109** is the real-Mac repair: Roblox ships a **binary** `Info.plist`, and the old
   UTF-8-only read made `detect()` fail, so the add stopped before its first backup and left no
   `roblox-backup/` folder at all. The version is now read with `plutil` (binary fallback: a
   dotted token after the key), and an unknown version uses the non-prunable `unversioned` key
   instead of refusing. Every CA file gets its own outcome with path/reason/errno and a read-back
   of the marker, shown next to the buttons and kept in `roblox-ca.json` as the last step. A
   click during a status check is queued, not dropped. The launch bundle is built from Roblox's
   own `Contents/Resources/ssl/cacert.pem` plus the root, not the Mac's list; Roblox 0.660 does
   not honour `CURL_CA_BUNDLE`/`SSL_CERT_FILE` (intercepted connections still reset), so those
   remain a fallback and the marked block is the mechanism. Diagnostics add source/count/root
   for the built bundle and each Roblox file, the last CA step, and each host's TLS alert.

9. **0.5.110 proxy launch join.** The proxy launch path now hands the `roblox-player:` URI to
   LaunchServices exactly like a normal launch: one `/usr/bin/open -a Roblox.app <uri>`, with the
   proxy variables supplied by `open --env` or, where that is unavailable, a temporary
   `launchctl setenv` session environment restored after the handoff. The direct
   `RobloxPlayer <uri>` fallback is removed: it started the client but never delivered the URI,
   so Roblox showed its home page and the watcher closed it. While the CREBLOX CA is not in both
   of Roblox's CA files every `CONNECT` is a blind tunnel (passthrough), and startup hosts
   (`auth`, `login`, `www`, settings, games, users, thumbnails...) are never decrypted even when
   interception is on; an intercepted handshake that fails is tunnelled once instead of retried.
   The watcher and companion never close Roblox during the first 60 s of a proxied launch or
   while a CREBLOX Play has neither reached `Playing` nor returned `AppAfterPlay`, and every close
   logs its reason and state to `log.txt`. Game Details gains **Launch without proxy** (one
   launch, keyed by place id, two-minute expiry) and diagnostics gained the launch method, place
   id, in-game flag, close reason and interception mode.    Real-Mac verification is still required.

10. **0.5.111 the chain Roblox accepts.** The leaf repeated the authority's subject
    (`CN=CREBLOX Asset Proxy CA`), which OpenSSL reads as a self-signed depth-zero certificate
    (error 18) before it builds the chain; interception ended with *peer closed connection
    without sending TLS close_notify* while 110 connections had already been counted. Leaves are
    now named after the host, every key is RSA-2048 (`rsa` generates, ring signs; `aws-lc-rs` is
    not an option because it compiles C for the macOS target), and the client-facing listener is
    capped at TLS 1.2 (`proxy_tls_max` in `settings.json` raises it to `1.3`; Copy diagnostics
    prints the value in force) and offers ALPN `http/1.1` only. The asset allowlist gained
    `contentdelivery.roblox.com` and an explicit `fts.rbxcdn.com` entry (the `rbxcdn.com` suffix
    already covered it); every startup host stays a blind tunnel. The profile is the one a working local proxy uses: ten-year root with
    `CA:TRUE`, keyCertSign/cRLSign/digitalSignature and a subject key identifier; 825-day leaves
    with `CA:FALSE`, digitalSignature/keyEncipherment, serverAuth, a subject key identifier and
    an authority key identifier naming the root; both backdated five minutes. The CA metadata is version 2, so a 0.5.110 root is replaced on the next
    start: the old root's keychain trust is dropped before the new one is written, trusting the
    new certificate removes any CREBLOX certificate already in the keychain, the user approves it
    once, and the block inside Roblox's CA files is refreshed on the next start while the switch
    is on (always exactly one CREBLOX block per file).
    Trust is compared by certificate bytes rather than by common name, a CREBLOX block from an
    older root is replaced instead of reported as present, `intercept_ready` requires the current
    root in both files, and `Test connection` prints the negotiated version.
    Interception is now observable in Copy diagnostics. A per-connection log keeps the last 20
    sessions, newest last: the allowlisted `CONNECT` host and SNI (`(not allowlisted)` stands in
    for anything else, so no address is ever written), the handshake result with rustls' error
    and alert, the TLS version, ALPN, requests served, the plaintext bytes that moved *after*
    the handshake in each direction, and who closed first (`client`, `upstream`, `timeout`,
    `proxy`). The same block prints a built-in self-test: a rustls client trusting only this
    machine's root opens the listener, handshakes and sends one `GET /`, so `Self-test: passed —
    HTTP 200 from assetdelivery.roblox.com over TLSv1_2, ALPN http/1.1, N bytes back` is evidence
    about the whole path. Both are reset when the proxy starts, and the self-test runs on its own
    thread so enabling the proxy never waits on the network. A Linux `cargo check --target
    x86_64-apple-darwin` also needs an Apple SDK header: a two-declaration `CommonCrypto` stub on
    the include path plus zig's clang is enough for the type-check.

11. **0.5.112 proxy evidence and the Roblox cache.** On a real Mac 0.5.111's certificate is
    accepted and the handshake completes, but every intercepted connection ends
    `requests=0 in=0 out=0 closed=client` (259 of them across `assetdelivery`, `tr.rbxcdn.com`
    and `ecsv2`): the `CONNECT` is answered and the client then sends nothing. This release is
    diagnosis, not a fix. `Stats::intercepted` now counts a connection only when its first
    request is read, and `handshake_no_request` counts the sessions that stop after the
    handshake; the traffic line and Copy diagnostics print both. The Diagnostics card itself
    lists the last 20 connection records (newest first) with the handshake result, TLS version,
    bytes each way and who closed. The self-test's request carries `x-creblox-self-test: 1` so
    its capture row is labelled `self-test`. Settings → Assets → Asset proxy gained **Clear
    Roblox cache** and **Restore cache**: `rbx-storage`, `rbx-storage-sc`, `rbx-storage.db`,
    `rbx-storage.db-shm`, `rbx-storage.db-wal` and `rbx-storage.id` are **renamed** out of
    `~/Library/Roblox` into `<data>/roblox-cache-backup/<YYYY-MM-DD-HHMMSS>/` and back; nothing
    is deleted, `InExperience_cache` and `UniversalApp_cache` are never touched, both buttons
    refuse while Roblox runs, and a restore never overwrites a file Roblox has recreated.
    `src/roblox_cache.rs` holds the move logic with `clear_in`/`restore_from` taking explicit
    folders so `vm-tests/tests/roblox_cache.rs` can prove the rules on temp dirs.

12. **0.5.113 the privileged helper's control channel.** The next routing mode needs root, so
    this release is only the privileged part's plumbing and is safe to review: Settings →
    Assets → Asset proxy → **Hosts redirect helper** → **Install helper...** → **Install
    helper** installs a launchd daemon after macOS's administrator prompt. One prompt runs one
    script: copy the running binary to `/Library/PrivilegedHelperTools/com.creblox.helper`,
    write `/Library/LaunchDaemons/com.creblox.helper.plist` (root:wheel, 644, `RunAtLoad`,
    `KeepAlive`, `UserName root`, `CREBLOX_HELPER_UID`), then `launchctl load -w` — the
    Catalina spelling; `bootstrap`/`bootout` are 11.0+ and must not appear. `creblox
    --helper-daemon` (handled in `main.rs` before the GUI, the data folder or `log.txt`)
    refuses to run unless euid is 0 and `CREBLOX_HELPER_UID` is set and non-zero, then serves
    `/var/run/com.creblox.helper.sock`: mode 0600 before it accepts, and every connection
    checked against that uid with `LOCAL_PEERCRED` (Darwin) or `SO_PEERCRED` (test hosts).
    Commands are `ping`, `status`, `hosts add/remove`, `relay start/stop`; the last four are
    **stubbed** and answer `stubbed` — nothing edits `/etc/hosts` and nothing binds 443 yet.
    **Remove helper** unloads the job and deletes the plist, binary and socket, then verifies
    all three. Status is two `exists()` checks plus, only when installed, one socket ping on
    the status worker; Copy diagnostics prints `Helper:` and `Helper version:`. The protocol
    and the uid check live in `src/helper/control.rs`, which `vm-tests/tests/helper_control.rs`
    drives directly. Real-Mac verification of launchd, the admin prompt and the root daemon is
    still required.

13. **0.5.114 the `/etc/hosts` redirect and its recovery.** Settings → Assets → Asset proxy →
    **Hosts redirect**: `Enable hosts redirect...`, `Remove redirect`, `Repair hosts file`, and a
    `Redirect:` state line. Enable does five things in order and any unfinished step leaves the
    file untouched: proxy listening → resolve the three asset hosts first (afterwards they answer
    127.0.0.1, so a lazy lookup would dial ourselves; the pick prefers global IPv4, accepts global
    IPv6, never loopback/link-local/unspecified, and the addresses are handed to the listener as
    its next hop and never printed) → probe 127.0.0.1:443 (the relay is a later step, so enable
    refuses in this build) → save `asset-proxy/hosts-backup/hosts` once, read back, never
    overwrite, refuse a copy containing a block → helper plants, then the app reads the file back;
    only that read counts as success. The block is `src/helper/hosts.rs` (BEGIN/END markers, the
    three hosts, `plant` strips every old block first so duplicates collapse and a stale block is
    replaced, `unplant` returns the file byte for byte, a marker without its pair is malformed and
    every edit refuses). `src/helper/apply.rs` writes temp-file + rename + read-back and restores
    the file's mode; the daemon's `DaemonActions` is the real backend with a watchdog that removes
    the block after `HEARTBEAT_GAP` (12 s) without a `ping`. Recovery paths: Remove redirect,
    feature off (inside `Action::Disable`), Roblox exit and relay-gone (keeper thread in
    `src/netproxy/redirect.rs`, three quiet checks), CREBLOX quit (`Controller::shutdown` →
    `redirect::remove_quiet`), crash (watchdog), next start (`redirect::sweep` from
    `startup_recovery`; without the helper the state is `stale` and Repair is the way out).
    Repair restores the saved copy via `helper::restore_hosts_copy` (one admin prompt, `cp` + mode
    + re-read + byte comparison) or, without a copy, the helper's block removal, verified. States:
    `active`/`removed`/`stale`/`damaged`; Copy diagnostics prints state, the hosts in the block and
    the saved-copy path. Tests: `vm-tests/tests/helper_hosts.rs` (8) and `helper_apply.rs` (7) on
    temp files, plus 5 resolver unit tests. **No real `/etc/hosts` edit has been made on a Mac by
    this work — the user must give the go-ahead before one is attempted.**

14. **0.5.115 the Hosts redirect routing mode, end to end.** `RoutingMethod::HostsRedirect`
    (`key "hosts"`) is the third radio in Settings → Assets → Asset proxy → Routing;
    `prepare_launch` enables the redirect and launches Roblox with no proxy variable (plain
    `open -a`, log line `open -a, hosts redirect`). **The relay** is `src/helper/relay.rs`: the
    helper binds `127.0.0.1:443` and forwards each connection untouched to the proxy port — no
    TLS in the relay, the RSA-2048 leaf / TLS 1.2 cap / ALPN http/1.1 stay the proxy's; loopback
    only, 24 connections, 90 s idle. Protocol is now **2**: `Relay { action, port }`, and
    `Actions::relay(action, port)`. The app calls `helper::relay_start(proxy_port)` and
    `relay_stop()`; `redirect::enable` starts the relay and proves 443 answers before the copy
    and the plant, and every later refusal stops it again. `redirect::disable` = `withdraw()` +
    `relay_stop()`, and the quit path and startup sweep do the same, so the block never outlives
    the listener. Diagnostics add `Routing mode:`, `Traffic: gamejoin N connection(s), B bytes
    tunnelled`, `Traffic: asset plaintext after handshake: B in, B out` (Stats gained
    `gamejoin_connections`/`gamejoin_bytes`, counted in `pass_through`; `tunnel` returns
    `(sent, received)`). Capture: `Entry.asset_id`; `src/netproxy/assetmap.rs` learns
    `requestId -> location` from `/v1/assets/batch` answers (numeric or quoted ids, `data`
    wrapper, cap 512, **path only, never a query**), matched to the CDN request's path and shown
    as `asset #<id>`. Tests: `vm-tests/tests/helper_relay.rs` (4: both-way copy, loopback-only
    address, stop closes the port, refusing a target on its own port), 5 assetmap unit tests,
    2 routing-mode tests. Real 443 binding, the helper's root relay and a real launch still need
    a Mac. Replace/strip rules come next.

15. **0.5.116 the crash path and old helpers.** The helper watchdog (`DaemonActions::arm`) now
    calls `helper::stand_down(&file, &relay_slot)` when the app has been silent for
    `HEARTBEAT_GAP`: it unplants the block **and** takes the relay out of
    `Arc<Mutex<Option<Relay>>>`, so a crashed CREBLOX closes `127.0.0.1:443` as well. `relay
    start/stop` use the same `take_relay` slot, so the two paths cannot leak a listener, and the
    watchdog keeps ticking until the file reads back absent. `helper::status` is
    `State::from_ping`; a `ping` answered with another `PROTOCOL_VERSION` becomes
    `State::Outdated { version, protocol }` (label ends "reinstall it") instead of Stopped, while
    `ask` still refuses every command from a mismatched helper. `helper::upgrade_if_outdated()`
    runs the normal `install()` and verifies the new answer; `redirect::enable` calls it and
    prefixes its note, so an app update replaces the root helper instead of the redirect
    refusing. The Settings card says "Reinstall helper..." and allows Enable while outdated; the
    quit path never installs anything. Tests: `vm-tests/tests/helper_watchdog.rs` (stand-down
    removes the block and stops a port-0 relay, idempotent) and the `from_ping` case in
    `helper_control.rs` (6 tests there). Watching the real 12-second watchdog, the launchd reload
    after a reinstall and the administrator prompt still need a Mac. Replace/strip rules come
    next.

16. **0.5.117 the helper socket belongs to the user.** 0.5.115 on a real Mac gave
    `Permission denied (os error 13)` on `/var/run/com.creblox.helper.sock`: root bound it
    `srw------- root`, so uid 501 could not connect at all. `helper::install` already writes the
    app's `getuid()` into the launchd job's `CREBLOX_HELPER_UID`; it now refuses uid 0. After
    `control::listen`, `run_daemon` checks `/var/run` is other-traversable and calls
    `control::own_socket(path, uid)` (`chown(2)` with group `-1`, then mode 0600; Catalina-safe).
    `handle` accepts the recorded uid **or root** and records any other peer in
    `/var/log/com.creblox.helper.log` (0644, uid + reason only), then answers `denied`.
    `install_script` now unloads (`launchctl unload -w`), `launchctl remove`s, and deletes plist,
    binary and socket **before** copying and loading; `remove()` does the same and then checks
    the files are gone and launchd no longer lists the job (`launchd_job_loaded`). New
    `helper::report()` (socket path, owner uid, mode, recorded uid, version, protocol, launchd
    pid/no pid, exact connect error) feeds both the Settings card and Copy diagnostics;
    `netproxy::Status.helper_report` carries it, built on the status worker. The Hosts redirect
    radio refuses a switch when the helper is not answering and says why in the status bar. The
    card text no longer mentions "stubbed". Tests: `helper_control.rs` now 8 (socket owner+mode
    after `own_socket`, `runtime_reachable` 0700 vs 0755, accept/refuse), `helper_watchdog` 1,
    `cargo check --target x86_64-apple-darwin` clean. The launchd reload, the administrator
    prompt and the real `/var/run` socket still need a Mac. Replace/strip rules come next.

17. **0.5.118 the Hosts-redirect backend is a direct TLS server.** 0.5.116's relay forwarded raw
    bytes to the proxy's loopback port, which is the CONNECT listener: `server::handle` read
    `CONNECT` from a ClientHello and never served TLS, so requests stayed 0 and textures were
    missing. New `src/netproxy/direct.rs`: `Direct::start` binds an ephemeral loopback port and
    accepts; `handle` reads the ClientHello with `rustls::server::Acceptor`, refuses any SNI
    outside `rules::intercepts`, issues a leaf via `server::tls_config` (RSA-2048, TLS 1.2 cap,
    ALPN http/1.1), completes TLS and calls `server::serve` for HTTP/1.1 with rules, capture and
    upstream TLS (`server::{ClientStream, serve, loggable}` are now `pub(crate)`).
    `redirect::enable` starts it and passes its port to `helper::relay_start`; all failure
    paths, `disable`, `remove_quiet`, the sweep and `Controller::stop` stop it
    (`Controller::{start_direct,stop_direct}`). Copy diagnostics adds `Hosts redirect self-test:`
    (`direct::self_test`: TLS to 127.0.0.1:443 with SNI plus a real GET, reporting version/ALPN,
    HTTP status, bytes or the exact error; gated on the mode and `relay_ready`, root from
    `ca::root_der`). The report is built on a worker (`App::spawn` → `Msg::Diagnostics`, text copied
    with a cloned `egui::Context`) so the UI never waits on the socket. Every connection logs one
    `log.txt` line: SNI, handshake, requests, bytes in/out via `direct::log_line`. Tests: two new in `vm-tests/tests/netproxy.rs` (direct TLS
    without CONNECT reaches a local upstream; a non-allowlisted SNI is refused) and two stale
    test repairs (the capture test's missing `asset_id` argument and the test dialer's loopback
    fallback that the tunnel tests rely on). Full netproxy suite 30/30, darwin check clean. The
    real relay hop and Roblox's own ClientHello still need a Mac. Replace/strip rules come next.

18. **0.5.119 hosts redirect names one verified host at a time.** `helper::hosts::HOSTS` is now
    `&["assetdelivery.roblox.com"]` (was three hosts), and it is the only place a host is named:
    `hosts::block`, `redirect::enable`'s `Upstreams::resolve` and `missing`, the relay target and
    the diagnostics all read it, so adding `fts.rbxcdn.com` or `contentdelivery.roblox.com` later
    is one line. `redirect::State::label` pluralizes (`active — 1 host points at this Mac`), the
    Settings description and confirm box build their host text from `HOSTS`, and the helper's
    install message names them. Copy diagnostics adds one `Hosts redirect flow:` line per
    redirected host, aggregated from `status.connections` by SNI: connections, handshakes ok,
    requests, bytes in/out, and a verdict — `bytes flow` only when a handshake completed,
    requests > 0 and bytes_out > 0; otherwise `no handshake completed`, `TLS completed but no
    request arrived`, `requests arrived but no bytes went back out`, or `no connection recorded`.
    Tests: `helper_hosts::only_verified_asset_hosts_are_named_one_at_a_time` asserts the list and
    that the unverified hosts never enter the block. darwin check + helper_hosts + helper_apply
    + netproxy 30/30. The real /etc/hosts edit and live flow counters still need a Mac.

19. **0.5.120 a failed intercept bypasses instead of removing assets.** The hosts redirect now
    confirms the real address with a direct DNS query before writing anything: new
    `src/netproxy/dns.rs` builds its own A query and asks `1.1.1.1`, then `8.8.8.8`, over UDP
    (loopback/link-local answers refused), `Upstreams::recheck_public` replaces the system answer
    and drops hosts it could not confirm, and `redirect::enable` refuses to start when any host is
    unconfirmed. That address becomes the relay's fallback route. `src/helper/relay.rs` now peeks
    the ClientHello with `src/netproxy/tlshello.rs` (record framing, handshake split across
    records, `server_name` extension), forwards every byte it read, and routes per SNI; when the
    proxy reports a host it cannot serve (`Shared::note_host_failure` →
    `helper::relay_fail`), the relay splices that host's new connections raw to `<ip>:443` for
    `FAIL_WINDOW` = 60 s, with no TLS termination, falling back to the proxy if that connect
    fails. `direct::handle` reports every failure: leaf, `into_connection`, `complete_io`, and
    `server::serve` errors; `Controller::start_direct` installs the hook. After planting,
    `redirect::probe_hosts` runs `direct::self_test` per host through the relay; a failure calls
    `helper::plant_only` for the remaining verified hosts (helper validates against `HOSTS`),
    `helper::flush_dns` (`dscacheutil -flushcache`, `HUP mDNSResponder`), and records
    `redirect::last_probe()` — shown as `Last redirect check:` in the Settings card and
    `Hosts redirect probe:` in diagnostics. All hosts failing removes the block, stops the relay
    and backend and returns the reason. Protocol 3: `Request::{Hosts{hosts},
    Relay{routes}, RelayFail, FlushDns}`, `Actions::{hosts(action, wanted), relay(action, port,
    routes), relay_fail, flush_dns}`, and `control::serve_until` polls a SIGTERM/SIGINT flag so
    `run_daemon` calls `stand_down` on the way out (repair, quit and the watchdog already did).
    Tests: `helper_control` 9 (new shapes routed, subset/fail/flush recorded), `helper_relay` 7
    (raw splice for a marked host only when a real address exists, hello forwarded, others to the
    proxy), `helper_hosts` 9 (subset builder refuses unknown/empty), tlshello and dns unit tests.
    darwin check clean. The real /etc/hosts edit, live DNS, the 60 s bypass and Roblox's own
    traffic still need a Mac.

20. **0.5.121 what Roblox's CA files actually hold.** Diagnostics-only release; Copy diagnostics
    now explains a `TlsVerificationFail` + `self-signed certificate in certificate chain (19)`
    that `curl` with the same `cacert.pem` accepts. New `src/netproxy/ca_report.rs`, registered
    in `netproxy/mod.rs` so the vm suite compiles it: `fingerprint(der)` is a colon-separated
    uppercase SHA-256 from `src/sha256.rs`; `block_certificate_der` decodes the first certificate
    inside the marked CREBLOX block; `block_bytes` escapes and hex-dumps 24 bytes on each side of
    that block. `check_pem` is the strict OpenSSL-shaped parse: CR bytes, `BEGIN`/`END` lines with
    bytes around the marker, no newline after `END`, stray bytes outside a block (the two
    CREBLOX marker comment lines are allowed), `=` kept in the body so length/padding are checked
    by `base64_strict` (multiple of 4, at most two `=`, canonical trailing bits), then
    `der_problem` compares the DER length header with the body. `ca_file_lines(path, label,
    root)` emits `CA root fingerprint:` (match / DOES NOT match / no CREBLOX certificate),
    `CA PEM:` and `CA block bytes:`. `newest_player_log` picks the most recently written
    `is_player_log_name` file (crash-handler logs excluded), `scan_log` reads at most 16 MB and
    counts `TlsVerificationFail` and `self-signed certificate in certificate chain` lines
    case-insensitively and keeps up to four CAINFO / `cacert.pem` / `SSL_CERT_FILE` /
    `CURL_CA_BUNDLE` lines; `log_lines` names the file and prints the counts. `logs_dir()` is
    local to the module (macOS `~/Library/Logs/Roblox`, Windows `%LOCALAPPDATA%\Roblox\logs`) so
    the vm build needs no extra stub. Wired into `Controller::diagnostics` after `Last CA step:`,
    read-only. Tests: `vm-tests/tests/ca_report.rs` 12/12; netproxy 30/30; darwin check clean.
    Roblox's real CA files, its player log and the pasted report still need a Mac.
