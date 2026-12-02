# CREBLOX 0.5.121 — what Roblox's CA files actually hold

## Quick update (existing installs)

- **CREBLOX-0.5.121-update.zip** — 869079 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.121-update.zip — SHA-256 `c2f91ec2ef329f1b3aff3afa0f4a313431f27efb81ab5a10d57854316cd1e2cd`

## Full build (fresh installs)

- **CREBLOX-0.5.121-full.zip** — 1234051 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.121-full.zip — SHA-256 `0854d5ff7d173491a3bb3c47093e8eef6e0cad36264a6857e6e9e3358364d893`

**Needs testing on a real Mac.**

Roblox's own log recorded `TlsVerificationFail` with `self-signed certificate in certificate
chain (19)` for `assetdelivery.roblox.com`, while `curl` with the same Roblox `cacert.pem`
verified the chain. This release makes **Copy diagnostics** answer that from the files
themselves.

**Diagnostics only.** No behaviour change: nothing is written, planted, repaired or removed.
This release only reads.

## What Copy diagnostics now prints

**Settings → Assets → Asset proxy → Copy diagnostics** (under **Hosts redirect helper**) adds:

- `CA root fingerprint: this build's CREBLOX root SHA-256 …` — the root this build signs leaves
  with.
- `CA root fingerprint: player CA file SHA-256 … — matches the CREBLOX root this build signs
  leaves with` (or `DOES NOT match …`) — the certificate inside the CREBLOX block of each of
  Roblox's two `cacert.pem` files, with the path.
- `CA PEM: player CA file — N certificate(s), strict PEM parse …` — a strict OpenSSL-shaped
  parse of the whole file: LF line endings, a `BEGIN` line that is exactly the marker, a newline
  after `END`, nothing but whitespace outside a certificate block (the two CREBLOX marker
  comment lines are allowed), a base64 body whose length and padding decode, and a DER length
  that matches its bytes. Each problem carries its line number, for example `line 1412: no
  newline after END (the file ends right after the marker)`.
- `CA block bytes: …` — up to 24 bytes on each side of the CREBLOX block, escaped and in hex, so
  a missing newline before the block or a stray carriage return after it is visible.
- `Roblox log: <name> (newest player log, N KB) — X TlsVerificationFail line(s), Y "self-signed
  certificate in certificate chain" line(s)` — the newest player log in `~/Library/Logs/Roblox`,
  read up to 16 MB; crash-handler logs are skipped.
- `Roblox CA path in log: …` — every log line naming a CA file (`CAINFO`, `cacert.pem`,
  `SSL_CERT_FILE`, `CURL_CA_BUNDLE`), up to four.

## What to do

1. Launch a game with the proxy on until assets load, then quit Roblox.
2. Open **Settings → Assets → Asset proxy** and press **Copy diagnostics** (under **Hosts
   redirect helper**).
3. Paste the report. The lines that matter are `CA root fingerprint:`, `CA PEM:`, `CA block
   bytes:`, `Roblox log:` and `Roblox CA path in log:`.

If a fingerprint says `DOES NOT match`, the CA file holds a root this build no longer signs
with. If a PEM line names a problem, that is the exact byte the file has that a strict reader
objects to. If the log names a CA path outside the Roblox bundle, that path is what the client
actually opened.

## Not verified here

The two zips were packaged on a Linux host, so the **x86_64 Catalina link was not verified**
here (`CREBLOX_SKIP_LINK_GATE=1`); the published **macOS prebuilt** is built by CI on a real
macOS runner.

No Mac in this build environment. `cargo check --target x86_64-apple-darwin` is clean, the new
`vm-tests/tests/ca_report.rs` passes (12 tests: clean file, CRLF, missing final newline, stray
bytes, truncated DER, matching and mismatching roots, block bytes, log counts, CA-path lines),
and the existing netproxy suite is 30/30. Roblox's real CA files, its real player log and the
Copy diagnostics text on a Mac were not read here.
