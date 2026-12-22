#!/usr/bin/env bash
set -euo pipefail

# Automates multi-platform release builds for OpenPaintR:
#   - Linux: .deb (cargo-deb) and .rpm (cargo-generate-rpm), built in a Debian 12 container
#   - Windows: x64 MinGW cross-compile .zip (openpaintr.exe + openpaintr-console.exe)
#   - macOS: universal x86_64 + aarch64 .dmg built remotely on a macOS host via SSH
#   - Checksums: SHA256SUMS across all generated artifacts

# .github/workflows/release.yml is the preferred CI release workflow. It
# publishes the CI-tested MSVC Windows builds with GitHub build attestations.

usage() {
  cat <<'EOF'
Usage: scripts/release.sh <version> [options]

Example:
  scripts/release.sh 0.6.0-alpha
  scripts/release.sh 0.6.0-alpha --macos-host user@host

Options:
  --macos-host <user@host>  SSH destination for macOS universal build
                            (required unless --skip-macos is passed)
  --out-dir <path>          Output directory for artifacts (default: target/release-artifacts/<version>)
  --skip-linux              Skip Linux .deb/.rpm build
  --skip-windows            Skip Windows x64 cross-compile build
  --skip-macos              Skip macOS universal .dmg build
  --publish                 Create pre-release on GitHub (requires the tag v<version> and docs/releases/<version>.md)
  -h, --help                Show this help text
EOF
}

if [[ $# -lt 1 ]] || [[ "$1" == "-h" ]] || [[ "$1" == "--help" ]]; then
  usage
  exit 0
fi

VERSION="$1"
shift

MACOS_HOST=""
# Any Debian 12 image with a C compiler.
LINUX_IMAGE="${LINUX_IMAGE:-golang:1.26-bookworm}"
OUT_DIR=""
SKIP_LINUX=false
SKIP_WINDOWS=false
SKIP_MACOS=false
PUBLISH=false

while [[ $# -gt 0 ]]; do
  case "$1" in
    --macos-host)
      MACOS_HOST="${2:?--macos-host requires a value}"
      shift 2
      ;;
    --out-dir)
      OUT_DIR="${2:?--out-dir requires a value}"
      shift 2
      ;;
    --skip-linux)
      SKIP_LINUX=true
      shift
      ;;
    --skip-windows)
      SKIP_WINDOWS=true
      shift
      ;;
    --skip-macos)
      SKIP_MACOS=true
      shift
      ;;
    --publish)
      PUBLISH=true
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ "$SKIP_MACOS" == false && -z "$MACOS_HOST" ]]; then
  echo "macOS build requires --macos-host <user@host>; pass it or use --skip-macos." >&2
  exit 2
fi

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"

OUT_DIR="${OUT_DIR:-$ROOT/target/release-artifacts/$VERSION}"
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

ARTIFACTS=()

if ! $SKIP_LINUX; then
  echo "==> Building Linux release binary, .deb, and .rpm"
  # A program runs only on systems whose C library is at least as new as the one
  # it was linked with, so it is built in Debian 12 (glibc 2.36), with this
  # machine's Rust toolchain and crates and without network access.
  linux_target="$ROOT/target/linux-release"
  toolchain="$(rustc --print sysroot)"
  cargo_home="${CARGO_HOME:-$HOME/.cargo}"
  mkdir -p "$linux_target/home"
  cargo fetch --locked
  docker run --rm --network none --user "$(id -u):$(id -g)" \
    -v "$ROOT:$ROOT" -w "$ROOT" \
    -v "$toolchain:$toolchain:ro" \
    -v "$cargo_home/registry:/cargo/registry:ro" \
    -e CARGO_HOME=/cargo -e HOME="$linux_target/home" \
    -e CARGO_TARGET_DIR="$linux_target" -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-}" \
    "$LINUX_IMAGE" \
    sh -c '[ -n "$CARGO_BUILD_JOBS" ] || unset CARGO_BUILD_JOBS
      PATH="$0/bin:$PATH" exec cargo build --release --locked --offline --bin openpaintr' "$toolchain"

  glibc="$(objdump -T "$linux_target/release/openpaintr" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -n 1)"
  echo "The Linux program needs $glibc"
  [[ "$(printf '%s\n' "$glibc" GLIBC_2.36 | sort -V | tail -n 1)" == GLIBC_2.36 ]] \
    || { echo "The Linux program needs a C library newer than 2.36." >&2; exit 1; }

  CARGO_TARGET_DIR="$linux_target" cargo deb --no-build -p openpaintr
  cargo generate-rpm -p crates/openpaintr --target-dir "$linux_target"

  deb_file="$(find "$linux_target/debian" -maxdepth 1 -name "openpaintr_${VERSION}*.deb" | head -n 1)"
  rpm_ver="${VERSION%%-*}"
  rpm_file="$(find "$linux_target/generate-rpm" -maxdepth 1 -name "openpaintr-${rpm_ver}*.rpm" | head -n 1)"
  [[ -n "$deb_file" ]] || { echo "Expected .deb for version $VERSION not found in $linux_target/debian" >&2; exit 1; }
  [[ -n "$rpm_file" ]] || { echo "Expected .rpm for version $VERSION not found in $linux_target/generate-rpm" >&2; exit 1; }

  cp "$deb_file" "$OUT_DIR/"
  cp "$rpm_file" "$OUT_DIR/"
  ARTIFACTS+=("$(basename "$deb_file")" "$(basename "$rpm_file")")
fi

if ! $SKIP_WINDOWS; then
  echo "==> Cross-compiling Windows x64 binaries"
  CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    cargo build --release --locked --target x86_64-pc-windows-gnu --bins

  win_zip="OpenPaintR-${VERSION}-windows-x64.zip"
  win_stage="$(mktemp -d)"
  trap 'rm -rf "$win_stage"' EXIT
  pkg_dir="OpenPaintR-${VERSION}-windows-x64"
  mkdir -p "$win_stage/$pkg_dir"
  cp target/x86_64-pc-windows-gnu/release/openpaintr.exe \
     target/x86_64-pc-windows-gnu/release/openpaintr-console.exe \
     LICENSE THIRD-PARTY-NOTICES.md README.md \
     "$win_stage/$pkg_dir/"
  rm -f "$OUT_DIR/$win_zip"
  (cd "$win_stage" && zip -r "$OUT_DIR/$win_zip" "$pkg_dir")
  rm -rf "$win_stage"
  trap - EXIT
  ARTIFACTS+=("$win_zip")
fi

if ! $SKIP_MACOS; then
  echo "==> Building macOS universal DMG on $MACOS_HOST"
  src_tar="$OUT_DIR/src-${VERSION}.tar.gz"
  dmg_name="OpenPaintR-${VERSION}-macos-universal.dmg"
  git archive --format=tar.gz --prefix="openpaintr-${VERSION}/" HEAD -o "$src_tar"
  ssh -o BatchMode=yes "$MACOS_HOST" 'mkdir -p ~/build'
  scp -o BatchMode=yes "$src_tar" "$MACOS_HOST:~/build/"
  rm -f "$src_tar"

  ssh -o BatchMode=yes "$MACOS_HOST" "VERSION='$VERSION' bash -s" <<'REMOTE'
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd ~/build
rm -rf "openpaintr-${VERSION}" dmg-stage "OpenPaintR-${VERSION}-macos-universal.dmg"
tar xzf "src-${VERSION}.tar.gz"
cd "openpaintr-${VERSION}"

cargo build --release --locked --target x86_64-apple-darwin --bin openpaintr
cargo build --release --locked --target aarch64-apple-darwin --bin openpaintr

app="$HOME/build/dmg-stage/OpenPaintR.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create \
  target/x86_64-apple-darwin/release/openpaintr \
  target/aarch64-apple-darwin/release/openpaintr \
  -output "$app/Contents/MacOS/openpaintr"
chmod +x "$app/Contents/MacOS/openpaintr"
lipo -info "$app/Contents/MacOS/openpaintr"

cp LICENSE THIRD-PARTY-NOTICES.md README.md "$app/Contents/Resources/"

icon_plist=""
mkdir -p "$HOME/build/icon.iconset" "$HOME/build/icon-tmp"
if qlmanage -t -s 1024 -o "$HOME/build/icon-tmp" packaging/openpaintr.svg >/dev/null 2>&1 \
  && [[ -f "$HOME/build/icon-tmp/openpaintr.svg.png" ]]; then
  src_png="$HOME/build/icon-tmp/openpaintr.svg.png"
  for s in 16 32 128 256 512; do
    sips -z "$s" "$s" "$src_png" --out "$HOME/build/icon.iconset/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2))
    sips -z "$d" "$d" "$src_png" --out "$HOME/build/icon.iconset/icon_${s}x${s}@2x.png" >/dev/null
  done
  if iconutil -c icns "$HOME/build/icon.iconset" -o "$app/Contents/Resources/AppIcon.icns"; then
    icon_plist="    <key>CFBundleIconFile</key>
    <string>AppIcon</string>"
  fi
fi
rm -rf "$HOME/build/icon.iconset" "$HOME/build/icon-tmp"

bundle_ver="${VERSION%%-*}"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>OpenPaintR</string>
    <key>CFBundleDisplayName</key>
    <string>OpenPaintR</string>
    <key>CFBundleExecutable</key>
    <string>openpaintr</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.pateixei.openpaintr</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${bundle_ver}</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
${icon_plist}
</dict>
</plist>
PLIST

# Seal the whole bundle with an ad hoc signature, which needs no Apple account.
# The linker signs only the arm64 program, and a bundle without its own seal
# fails verification, which macOS can report as a damaged app.
codesign --force --sign - "$app"
for arch in x86_64 arm64; do
  codesign --verify --strict --arch "$arch" "$app"
done

ln -s /Applications "$HOME/build/dmg-stage/Applications"
hdiutil create \
  -volname "OpenPaintR ${VERSION}" \
  -srcfolder "$HOME/build/dmg-stage" \
  -size 256m \
  -ov \
  -format UDZO \
  "$HOME/build/OpenPaintR-${VERSION}-macos-universal.dmg"
hdiutil verify "$HOME/build/OpenPaintR-${VERSION}-macos-universal.dmg"
REMOTE

  scp -o BatchMode=yes "$MACOS_HOST:~/build/$dmg_name" "$OUT_DIR/"
  ssh -o BatchMode=yes "$MACOS_HOST" "rm -rf ~/build/src-${VERSION}.tar.gz ~/build/dmg-stage ~/build/openpaintr-${VERSION} ~/build/$dmg_name"
  ARTIFACTS+=("$dmg_name")
fi

[[ ${#ARTIFACTS[@]} -gt 0 ]] || { echo "No artifacts built." >&2; exit 1; }

echo "==> Writing SHA256SUMS"
(
  cd "$OUT_DIR"
  rm -f SHA256SUMS
  sha256sum "${ARTIFACTS[@]}" > SHA256SUMS
  cat SHA256SUMS
)

if $PUBLISH; then
  tag="v${VERSION}"
  git rev-parse --verify "refs/tags/${tag}" >/dev/null 2>&1 \
    || { echo "Tag ${tag} does not exist locally; create and push it before --publish." >&2; exit 1; }
  echo "==> Publishing GitHub pre-release ${tag}"
  upload_paths=()
  for name in "${ARTIFACTS[@]}"; do
    upload_paths+=("$OUT_DIR/$name")
  done
  upload_paths+=("$OUT_DIR/SHA256SUMS")
  notes="docs/releases/${VERSION}.md"
  [[ -f "$notes" ]] || { echo "Release notes $notes not found." >&2; exit 1; }
  gh release create "$tag" \
    --prerelease \
    --title "OpenPaintR ${VERSION}" \
    --notes-file "$notes" \
    "${upload_paths[@]}"
fi
