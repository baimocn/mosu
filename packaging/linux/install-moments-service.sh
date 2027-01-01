#!/usr/bin/env bash
# Run as the desktop user after building both the watcher-aware GUI and worker.
set -euo pipefail
cd "$(dirname "$0")/../.."
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
bin="$HOME/.local/bin"
units="$HOME/.config/systemd/user"
name=mosu-moments
test -x target/release/$name
cmp -s target/release/mosu-gui "$bin/mosu-gui" || { echo "Install the matching Mosu GUI first." >&2; exit 1; }
mkdir -p "$bin" "$units"
tmp=$(mktemp "$bin/.$name.XXXXXXXX")
trap 'rm -f "$tmp"' EXIT
install -m755 target/release/$name "$tmp"
mv -f "$tmp" "$bin/$name"
install -m644 packaging/linux/$name.service "$units/$name.service"
systemctl --user daemon-reload
systemctl --user enable "$name.service"
systemctl --user restart "$name.service"
systemctl --user is-active "$name.service"
