#!/bin/sh
# Builds Squiggle and installs it for this user. See README.md for what it needs.
set -e
for tool in cargo bun cmake pw-record wl-copy wtype; do
  command -v "$tool" >/dev/null || { echo "missing: $tool (see README.md)" >&2; exit 1; }
done
cd "$(dirname "$0")"
[ "$1" = --no-build ] || { bun install; bunx tauri build --no-bundle; }
install -Dm755 src-tauri/target/release/squiggle "$HOME/.local/bin/squiggle"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm644 src-tauri/icons/icon.png "$data/icons/hicolor/512x512/apps/squiggle.png"
mkdir -p "$data/applications"
cat > "$data/applications/squiggle.desktop" <<D
[Desktop Entry]
Type=Application
Name=Squiggle
Comment=Tap a key, speak, and it's typed
Exec="$HOME/.local/bin/squiggle"
Icon=squiggle
Categories=Utility;
D
id -nG | grep -qw input || echo "One more step, so that Squiggle can see its key: sudo usermod -aG input $USER, then log in again."
echo "installed. Open Squiggle from your launcher, or run: squiggle"
