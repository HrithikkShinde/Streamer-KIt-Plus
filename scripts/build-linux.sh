#!/usr/bin/env bash
# Build Streamer Kit Linux packages (.deb / .AppImage / .rpm).
#
# Usage:
#   scripts/build-linux.sh                # default: deb,appimage
#   scripts/build-linux.sh deb rpm       # custom bundle list
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

APT_HINT="sudo apt-get update && sudo apt-get install -y build-essential pkg-config libssl-dev libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libasound2-dev libpulse-dev libdbus-1-dev patchelf rpm nodejs npm"

# Prefer a user-local cargo install if cargo is not on PATH.
if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  PATH="$HOME/.cargo/bin:$PATH"
fi

missing=()
for tool in node npm cargo pkg-config; do
  command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
done

if [ "${#missing[@]}" -gt 0 ]; then
  echo "ERROR: missing required tools: ${missing[*]}" >&2
  echo "Install them on Ubuntu/Debian with:" >&2
  echo "  $APT_HINT" >&2
  echo "(Rust via https://rustup.rs if cargo is still missing.)" >&2
  exit 1
fi

# Verify the Tauri Linux build libraries are visible to pkg-config.
for lib in "gtk+-3.0" "glib-2.0" "webkit2gtk-4.1"; do
  if ! pkg-config --exists "$lib"; then
    echo "ERROR: missing Tauri build library: $lib (not found by pkg-config)" >&2
    echo "Install the Linux dev packages with:" >&2
    echo "  $APT_HINT" >&2
    exit 1
  fi
done

BUNDLES="${*:-deb,appimage}"

echo "==> Building frontend (npm run build)"
npm run build

echo "==> Building Tauri Linux bundles: $BUNDLES"
npx tauri build --bundles "$BUNDLES"

echo "==> Bundle output:"
for dir in deb appimage rpm; do
  bundle_dir="src-tauri/target/release/bundle/$dir"
  if [ -d "$bundle_dir" ]; then
    find "$bundle_dir" -maxdepth 1 -type f | sort | sed "s|^|  |"
  fi
done

echo "Done."
