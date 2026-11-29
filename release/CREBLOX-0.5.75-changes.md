## What changed

- macOS updates install a finished app built on GitHub's Mac runners: no Rust toolchain, no compile step, and the launcher reopens in a few seconds instead of after a several-minute build.
- A release without the prebuilt app still updates exactly as before: the launcher falls back to the source archive and builds it locally.
- Either download is checked against its published SHA-256 before anything is replaced. The new app is then made executable, cleared of quarantine and re-signed ad hoc.
- `Update CREBLOX.command` uses the same prebuilt app when it is sitting beside the update or in the launcher's update folder, and only builds from source when it is not.

Settings, logins and user data in `~/Library/Application Support/CREBLOX` are untouched.
