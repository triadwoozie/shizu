#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APPS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICONS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps"

mkdir -p "$APPS_DIR" "$ICONS_DIR"
install -m 0644 "$REPO_ROOT/assets/shizu.desktop" "$APPS_DIR/shizu.desktop"
if [[ -f "$REPO_ROOT/assets/shizu.png" ]]; then
    install -m 0644 "$REPO_ROOT/assets/shizu.png" "$ICONS_DIR/shizu.png"
fi

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPS_DIR" || true
fi

echo "Installed Shizu desktop entry to $APPS_DIR/shizu.desktop"
echo "To set as default browser: xdg-settings set default-web-browser shizu.desktop"
