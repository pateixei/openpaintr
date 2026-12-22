#!/usr/bin/env bash
# Single source of truth for OpenPaintR's verification checks (rule F4).
# Portable across Linux, macOS (Bash 3.2+), and Windows Git Bash.
#
# Usage:
#   ./scripts/verify.sh                    Run full local checks for this OS
#   ./scripts/verify.sh --workspace        Run workspace checks (fmt, clippy, test, cli-only)
#   ./scripts/verify.sh --plugins          Run plugin SDK, effects, and crate checks
#   ./scripts/verify.sh --step <name>      Run one step (used by CI with separate steps)
#   ./scripts/verify.sh --keep-going       Continue past failures and exit non-zero if any failed
#   ./scripts/verify.sh --b3-base <ref>    Git base ref for the b3-alert step
#
# Steps:
#   fmt | clippy | test | cli-only | metadata | windows-lint |
#   plugins-fmt | plugins-sdk | plugins-packages-clippy |
#   plugins-packages-test | plugins-packages-build | plugins-crate |
#   b3-tool | b3-alert

set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 2

CLI_ONLY_ARGS="-p openpaintr -p openpaintr-cli -p openpaintr-engine -p openpaintr-codecs -p openpaintr-core -p openpaintr-platform"
KEEP_GOING=0
MODE="default"
STEP=""
B3_BASE=""
FAILURES=0

usage() {
    sed -n '2,18p' "$0" | sed 's/^# \{0,1\}//'
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --workspace)
            MODE="workspace"
            ;;
        --plugins)
            MODE="plugins"
            ;;
        --step)
            if [ "$#" -lt 2 ]; then
                echo "error: --step requires a step name" >&2
                exit 2
            fi
            MODE="step"
            STEP="$2"
            shift
            ;;
        --keep-going)
            KEEP_GOING=1
            ;;
        --b3-base)
            if [ "$#" -lt 2 ]; then
                echo "error: --b3-base requires a git ref" >&2
                exit 2
            fi
            B3_BASE="$2"
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
    shift
done

find_python() {
    if command -v python3 >/dev/null 2>&1; then
        echo "python3"
    elif command -v python >/dev/null 2>&1; then
        echo "python"
    else
        echo ""
    fi
}

require_target() {
    target="$1"
    if ! command -v rustup >/dev/null 2>&1; then
        echo "error: rustup is required to verify installed target '$target'" >&2
        return 1
    fi
    if ! rustup target list --installed | grep -Fx "$target" >/dev/null 2>&1; then
        echo "error: Rust target '$target' is not installed." >&2
        echo "       Run: rustup target add $target" >&2
        return 1
    fi
    return 0
}

is_linux() {
    case "$(uname -s)" in
        Linux*) return 0 ;;
        *) return 1 ;;
    esac
}

run_checked() {
    label="$1"
    shift
    echo "==> [$label]"
    "$@"
    rc=$?
    if [ "$rc" -ne 0 ]; then
        echo "FAIL [$label] (exit $rc)" >&2
        FAILURES=$((FAILURES + 1))
        if [ "$KEEP_GOING" -eq 0 ]; then
            exit "$rc"
        fi
    fi
    return "$rc"
}

check_manifests_present() {
    dir_glob="$1"
    count=0
    for manifest in $dir_glob; do
        if [ -f "$manifest" ]; then
            count=$((count + 1))
        fi
    done
    if [ "$count" -eq 0 ]; then
        echo "error: no Cargo.toml manifests matched '$dir_glob'" >&2
        return 1
    fi
    return 0
}

step_fmt() {
    cargo fmt --all --check
}

step_clippy() {
    require_target "wasm32-wasip2" || return 1
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
}

step_test() {
    require_target "wasm32-wasip2" || return 1
    # `openpaintr-plugins` runs in the `plugin-sdk` CI job (Linux) and `--plugins` locally.
    cargo test --locked --workspace --exclude openpaintr-plugins --no-fail-fast
}

step_cli_only() {
    # shellcheck disable=SC2086
    cargo test --locked --no-default-features $CLI_ONLY_ARGS --no-fail-fast
}

step_metadata() {
    strict="$1"
    py="$(find_python)"
    if [ -z "$py" ]; then
        echo "error: python3 (or python) is required to validate packaging/openpaintr.xml" >&2
        return 1
    fi
    "$py" -c "import xml.etree.ElementTree as ET; ET.parse('packaging/openpaintr.xml')" || return 1
    if command -v desktop-file-validate >/dev/null 2>&1; then
        desktop-file-validate packaging/openpaintr.desktop || return 1
    elif [ "$strict" -eq 1 ]; then
        echo "error: desktop-file-validate is not installed" >&2
        return 1
    else
        echo "SKIP [metadata]: desktop-file-validate not installed; XML validated"
    fi
    return 0
}

step_windows_lint() {
    require_target "wasm32-wasip2" || return 1
    require_target "x86_64-pc-windows-gnu" || return 1
    if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
        echo "error: x86_64-w64-mingw32-gcc is required for Windows cross-lint." >&2
        echo "       Install: sudo apt-get install gcc-mingw-w64-x86-64" >&2
        return 1
    fi
    cargo clippy --locked --target x86_64-pc-windows-gnu -p openpaintr-gui -p openpaintr-platform --all-targets --all-features -- -D warnings
}

step_plugins_fmt() {
    check_manifests_present "sdk/test-packages/*/Cargo.toml" || return 1
    check_manifests_present "sdk/effects/*/Cargo.toml" || return 1
    step_rc=0
    cargo fmt --manifest-path sdk/openpdnr-plugin-sdk/Cargo.toml --check || step_rc=1
    for manifest in sdk/test-packages/*/Cargo.toml sdk/effects/*/Cargo.toml; do
        [ -f "$manifest" ] || continue
        cargo fmt --manifest-path "$manifest" --check || step_rc=1
    done
    return "$step_rc"
}

step_plugins_sdk() {
    require_target "wasm32-wasip2" || return 1
    CARGO_TARGET_DIR="$ROOT/target/sdk" cargo test --locked --manifest-path sdk/openpdnr-plugin-sdk/Cargo.toml || return 1
    CARGO_TARGET_DIR="$ROOT/target/sdk" cargo build --locked --release --target wasm32-wasip2 --manifest-path sdk/openpdnr-plugin-sdk/Cargo.toml
}

step_plugins_packages_clippy() {
    check_manifests_present "sdk/effects/*/Cargo.toml" || return 1
    step_rc=0
    for manifest in sdk/effects/*/Cargo.toml; do
        [ -f "$manifest" ] || continue
        echo "  clippy: $manifest"
        CARGO_TARGET_DIR="$ROOT/target/plugin-effects" cargo clippy --locked --all-targets --manifest-path "$manifest" -- -D warnings || step_rc=1
    done
    return "$step_rc"
}

step_plugins_packages_test() {
    check_manifests_present "sdk/test-packages/*/Cargo.toml" || return 1
    check_manifests_present "sdk/effects/*/Cargo.toml" || return 1
    step_rc=0
    for manifest in sdk/test-packages/*/Cargo.toml; do
        [ -f "$manifest" ] || continue
        echo "  test: $manifest"
        CARGO_TARGET_DIR="$ROOT/target/plugin-test-packages" cargo test --locked --manifest-path "$manifest" || step_rc=1
    done
    for manifest in sdk/effects/*/Cargo.toml; do
        [ -f "$manifest" ] || continue
        echo "  test: $manifest"
        CARGO_TARGET_DIR="$ROOT/target/plugin-effects" cargo test --locked --manifest-path "$manifest" || step_rc=1
    done
    return "$step_rc"
}

step_plugins_packages_build() {
    require_target "wasm32-wasip2" || return 1
    check_manifests_present "sdk/test-packages/*/Cargo.toml" || return 1
    check_manifests_present "sdk/effects/*/Cargo.toml" || return 1
    step_rc=0
    for manifest in sdk/test-packages/*/Cargo.toml; do
        [ -f "$manifest" ] || continue
        echo "  build wasm: $manifest"
        CARGO_TARGET_DIR="$ROOT/target/plugin-test-packages" cargo build --locked --release --target wasm32-wasip2 --manifest-path "$manifest" || step_rc=1
    done
    for manifest in sdk/effects/*/Cargo.toml; do
        [ -f "$manifest" ] || continue
        echo "  build wasm: $manifest"
        CARGO_TARGET_DIR="$ROOT/target/plugin-effects" cargo build --locked --release --target wasm32-wasip2 --manifest-path "$manifest" || step_rc=1
    done
    return "$step_rc"
}

step_plugins_crate() {
    require_target "wasm32-wasip2" || return 1
    cargo test --locked -p openpaintr-plugins --no-fail-fast
}

step_b3_tool() {
    cargo fmt --manifest-path tools/b3-check/Cargo.toml --check || return 1
    CARGO_TARGET_DIR="$ROOT/target/tools-b3-check" cargo clippy --locked --manifest-path tools/b3-check/Cargo.toml --all-targets -- -D warnings || return 1
    CARGO_TARGET_DIR="$ROOT/target/tools-b3-check" cargo test --locked --manifest-path tools/b3-check/Cargo.toml
}

resolve_b3_base() {
    if [ -n "$B3_BASE" ]; then
        echo "$B3_BASE"
        return 0
    fi
    if [ -n "${GITHUB_BASE_REF:-}" ]; then
        if git rev-parse --verify --quiet "origin/${GITHUB_BASE_REF}" >/dev/null 2>&1; then
            git merge-base "origin/${GITHUB_BASE_REF}" HEAD 2>/dev/null && return 0
        fi
    fi
    if [ -n "${GITHUB_EVENT_BEFORE:-}" ] && [ "$GITHUB_EVENT_BEFORE" != "0000000000000000000000000000000000000000" ]; then
        if git rev-parse --verify --quiet "$GITHUB_EVENT_BEFORE" >/dev/null 2>&1; then
            echo "$GITHUB_EVENT_BEFORE"
            return 0
        fi
    fi
    if git rev-parse --verify --quiet origin/main >/dev/null 2>&1; then
        mb="$(git merge-base origin/main HEAD 2>/dev/null || true)"
        head_sha="$(git rev-parse HEAD 2>/dev/null || true)"
        if [ -n "$mb" ] && [ "$mb" != "$head_sha" ]; then
            echo "$mb"
            return 0
        fi
    fi
    echo ""
    return 0
}

step_b3_alert() {
    base="$(resolve_b3_base)"
    if [ -n "$base" ]; then
        echo "  B3 base: $base"
        CARGO_TARGET_DIR="$ROOT/target/tools-b3-check" cargo run --locked --quiet --manifest-path tools/b3-check/Cargo.toml -- --base "$base"
    else
        echo "  B3 base: none resolved; scanning all shipped sources (historical items included)"
        CARGO_TARGET_DIR="$ROOT/target/tools-b3-check" cargo run --locked --quiet --manifest-path tools/b3-check/Cargo.toml -- --all
    fi
}

dispatch_step() {
    name="$1"
    strict_meta="$2"
    case "$name" in
        fmt) run_checked "fmt" step_fmt ;;
        clippy) run_checked "clippy" step_clippy ;;
        test) run_checked "test" step_test ;;
        cli-only) run_checked "cli-only" step_cli_only ;;
        metadata) run_checked "metadata" step_metadata "$strict_meta" ;;
        windows-lint) run_checked "windows-lint" step_windows_lint ;;
        plugins-fmt) run_checked "plugins-fmt" step_plugins_fmt ;;
        plugins-sdk) run_checked "plugins-sdk" step_plugins_sdk ;;
        plugins-packages-clippy) run_checked "plugins-packages-clippy" step_plugins_packages_clippy ;;
        plugins-packages-test) run_checked "plugins-packages-test" step_plugins_packages_test ;;
        plugins-packages-build) run_checked "plugins-packages-build" step_plugins_packages_build ;;
        plugins-crate) run_checked "plugins-crate" step_plugins_crate ;;
        b3-tool) run_checked "b3-tool" step_b3_tool ;;
        b3-alert) run_checked "b3-alert" step_b3_alert ;;
        *)
            echo "error: unknown step '$name'" >&2
            usage >&2
            exit 2
            ;;
    esac
}

case "$MODE" in
    step)
        dispatch_step "$STEP" 1
        ;;
    workspace)
        for s in fmt clippy test cli-only; do
            dispatch_step "$s" 0 || true
        done
        ;;
    plugins)
        for s in plugins-fmt plugins-sdk plugins-packages-clippy plugins-packages-test plugins-packages-build plugins-crate; do
            dispatch_step "$s" 0 || true
        done
        ;;
    default)
        for s in fmt clippy test cli-only; do
            dispatch_step "$s" 0 || true
        done
        if is_linux; then
            for s in metadata windows-lint plugins-fmt plugins-sdk plugins-packages-clippy plugins-packages-test plugins-packages-build plugins-crate b3-tool b3-alert; do
                dispatch_step "$s" 0 || true
            done
        else
            echo "INFO: running workspace checks on $(uname -s); plugin SDK and windows-lint steps run on Linux."
        fi
        ;;
esac

if [ "$FAILURES" -ne 0 ]; then
    echo "Verification finished with $FAILURES failing step(s)." >&2
    exit 1
fi
echo "Verification passed."
exit 0
