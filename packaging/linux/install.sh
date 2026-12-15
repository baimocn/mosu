#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PREFIX=${PREFIX:-"$HOME/.local"}
BIN_DIR="$PREFIX/bin"
APP_DIR="$PREFIX/share/applications"
ICON_DIR="$PREFIX/share/icons/hicolor/scalable/apps"

install -d "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
install -m 0755 "$ROOT/mosu-gui" "$BIN_DIR/mosu-gui"
install -m 0755 "$ROOT/mosu-cli" "$BIN_DIR/mosu-cli"
install -m 0644 "$ROOT/mosu.svg" "$ICON_DIR/mosu.svg"

cat > "$APP_DIR/mosu.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Mosu
Name[zh_CN]=墨溯
Comment=Cross-platform IM archive and AI workbench
Exec="$BIN_DIR/mosu-gui"
Icon=mosu
Terminal=false
Categories=Office;
StartupNotify=true
EOF

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

printf 'Mosu installed to %s\n' "$BIN_DIR"
printf 'Run: %s/mosu-gui\n' "$BIN_DIR"
