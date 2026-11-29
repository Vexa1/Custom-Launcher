## What changed

- macOS updates keep the prebuilt app as the fast path, and the source fallback now always downloads the small in-place update archive instead of the larger full build when both are attached to a release.
- Nothing else changes: either archive is still checked against its published SHA-256 before it is installed.

Settings, logins and user data in `~/Library/Application Support/CREBLOX` are untouched.
