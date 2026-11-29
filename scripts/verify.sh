#!/usr/bin/env bash
# Developer self-check. Run before calling any change done.
#
#   0. `vm-tests/` renders every UI page to a PNG with a real egui and checks the layout.
#   1. `vm-tests/` executes the real party and server-hop code on the build host, which is
#      where the logic can actually run without a window or a Roblox session.
#   2. The macOS target check proves the whole GUI crate still compiles for the release
#      target after a change, including every `#[cfg(test)]` module and `#[cfg(macos)]` path.
#   3. The Windows target check does the same for the x64 build, with warnings denied: every
#      `#[cfg(windows)]` path is compiled on every developer machine, not only on Windows.
#
# Neither step is part of the shipped app: `vm-tests/` is a separate package that the launcher
# does not depend on, and `scripts/package-release.sh` copies an explicit file list that does
# not include it. Nothing here adds flags, threads or logging to a release build.
set -euo pipefail

cd "$(dirname "$0")/.."

# A Linux sandbox has no Apple toolchain; the C parts of the macOS build (ring, mimalloc) are
# compiled through the zig-based cc shim this project's VM uses. On a real Mac these variables
# are unset, the paths do not exist, and this block does nothing.
if [[ -z "${CC_x86_64_apple_darwin:-}" && -x /tmp/cc-darwin ]]; then
    export CC_x86_64_apple_darwin=/tmp/cc-darwin
    export CFLAGS_x86_64_apple_darwin="-I/tmp/cc-include"
    export CARGO_TARGET_X86_64_APPLE_DARWIN_LINKER=/tmp/cc-darwin
    if [[ -x /tmp/zig-linux-x86_64-0.13.0/zig ]]; then
        export AR_x86_64_apple_darwin="/tmp/zig-linux-x86_64-0.13.0/zig ar"
    fi
fi

# cc-rs hands the zig shim `--target=<rust triple>`, which zig's own target query cannot
# parse ("unable to parse target query 'x86_64-pc-windows-gnu'"), so the Windows C parts
# build through a shim that drops that flag and pins zig's mingw target instead. Created
# here, once, so a fresh sandbox does not fail the Windows check on a shim detail.
CC_WIN_SHIM=/tmp/creblox-cc-win
if [[ -z "${CC_x86_64_pc_windows_gnu:-}" && -x /tmp/zig-linux-x86_64-0.13.0/zig && -x /tmp/cc-win ]]; then
    if [[ ! -x "$CC_WIN_SHIM" ]]; then
        cat > "$CC_WIN_SHIM" <<'SHIM' || true
#!/usr/bin/env bash
out=()
for a in "$@"; do
  case "$a" in
    --target=*) ;;
    *) out+=("$a") ;;
  esac
done
exec /tmp/zig-linux-x86_64-0.13.0/zig cc -target x86_64-windows-gnu "${out[@]}"
SHIM
        chmod +x "$CC_WIN_SHIM" 2>/dev/null || true
    fi
    if [[ -x "$CC_WIN_SHIM" ]]; then
        export CC_x86_64_pc_windows_gnu="$CC_WIN_SHIM"
        export CXX_x86_64_pc_windows_gnu="$CC_WIN_SHIM"
        export AR_x86_64_pc_windows_gnu="/tmp/zig-linux-x86_64-0.13.0/zig ar"
    else
        export CC_x86_64_pc_windows_gnu=/tmp/cc-win
        export CXX_x86_64_pc_windows_gnu=/tmp/cc-win
        if [[ -x /tmp/zig-linux-x86_64-0.13.0/zig ]]; then
            export AR_x86_64_pc_windows_gnu="/tmp/zig-linux-x86_64-0.13.0/zig ar"
        fi
    fi
fi

# Fail fast and unambiguously if a stand-in no longer matches the real declaration, before the
# rest of the suite can pass against a stale shape.
echo "== vm-tests: stand-ins still match the launcher's types and signatures"
cargo test --locked --manifest-path vm-tests/Cargo.toml --test stub_drift

# Both shipping platforms in one room: a macOS-tagged client and a Windows-tagged client host,
# join, sync HUD statuses and launch games over loopback. A change that only breaks one OS
# fails here by name instead of inside the full run below.
echo "== vm-tests: macOS <-> Windows party interoperability"
cargo test --locked --manifest-path vm-tests/Cargo.toml --test party_cross_platform

echo "== vm-tests: real party + server-hop code on this host"
cargo test --locked --manifest-path vm-tests/Cargo.toml

# End-to-end overlay + ping pipeline: a replayed Roblox log, mock UDMUX/UDMUX-style relays on
# loopback, the shipping probe chain, the real panels JSON written atomically, and the HUD
# rendered from those bytes to vm-tests/artifacts/overlay_live_ping.png.
echo "== vm-tests: overlay + ping pipeline end to end (mock UDMUX relay, panels file, PNG)"
cargo test --locked --manifest-path vm-tests/Cargo.toml --test overlay_ping_e2e

# Headless UI screenshots: real egui, a software rasterizer, PNGs in vm-tests/artifacts/.
# The same test is the layout check (clipping, overlap, text fit, hit targets, contrast).
# A UI change is not done until these images have been looked at - see AGENTS.md.
echo "== vm-tests: UI screenshots rendered to vm-tests/artifacts/"
cargo test --locked --manifest-path vm-tests/Cargo.toml --test shots

# `dispatch_get_main_queue()` is a C macro in <dispatch/queue.h>, not an exported function.
# Declaring it as `extern "C" { fn ... }` passes `cargo check` and fails Apple's `ld` with
# "_dispatch_get_main_queue, referenced from ..."; the symbol to use is the queue object
# `_dispatch_main_q`. 0.5.69 shipped that mistake, so refuse it before anything else.
echo "== creblox: no dispatch_get_main_queue() function declaration"
if grep -rn 'fn dispatch_get_main_queue' src/; then
    echo "error: macOS dispatch_get_main_queue is a C macro, not a function symbol." >&2
    echo "       Use the exported _dispatch_main_q queue object instead." >&2
    exit 1
fi

# `--all-targets` is deliberate: the app binary, its test target and every extra binary are
# checked for the release OS. A plain `cargo check` hid a macOS-only error behind
# CREBLOX_SKIP_LINK_GATE once (the 0.5.63 build failure users hit while installing).
echo "== creblox: every target compiles for the macOS release target"
cargo check --locked --target x86_64-apple-darwin --all-targets

# The Windows C cross cc (ring, mimalloc) is set up at the top of this script. On a Windows
# host these variables are unset, the paths do not exist, and the native build is what counts.
WINDOWS_STD="$(rustc --print sysroot)/lib/rustlib/x86_64-pc-windows-gnu"
if [[ -d "$WINDOWS_STD" ]]; then
    echo "== creblox: compiles for the Windows x64 target (warnings denied)"
    # `-D warnings`: a warning on this target is a Windows-only path that nobody on a Mac
    # would otherwise compile, so it fails here instead of in the Windows CI job.
    RUSTFLAGS="-D warnings" cargo check --locked --target x86_64-pc-windows-gnu
else
    echo "== creblox: Windows target skipped (x86_64-pc-windows-gnu std not installed)"
fi

echo
echo "All checks passed. On macOS, also run 'cargo test --locked' to execute the in-crate"
echo "#[cfg(test)] suites (layout, updater, auth, theme, log parsing) - they need the"
echo "window/OS APIs that only exist there and cannot run in this VM."
