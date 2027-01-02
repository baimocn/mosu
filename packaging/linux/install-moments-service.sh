#!/usr/bin/env bash
# Run as the desktop user after building both the watcher-aware GUI and worker.
set -euo pipefail
base=$(cd "$(dirname "$0")" && pwd)
build="$base/../../target/release"
if [[ -x "$base/mosu-moments" ]]; then build="$base"; fi
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
bin="$HOME/.local/bin"
units="$HOME/.config/systemd/user"
name=mosu-moments
test -x "$build/$name"
cmp -s "$build/mosu-gui" "$bin/mosu-gui" || { echo "Install the matching Mosu GUI first." >&2; exit 1; }
mkdir -p "$bin" "$units"
tmp=$(mktemp "$bin/.$name.XXXXXXXX")
trap 'rm -f "$tmp"' EXIT
install -m755 "$build/$name" "$tmp"
mv -f "$tmp" "$bin/$name"
install -m644 "$base/$name.service" "$units/$name.service"
systemctl --user daemon-reload
systemctl --user enable "$name.service"
systemctl --user restart "$name.service"
systemctl --user is-active "$name.service"
