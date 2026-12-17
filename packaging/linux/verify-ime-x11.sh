#!/usr/bin/env bash
# Uses an isolated display, D-Bus session, app archive, and input-method profile.
set -euo pipefail

if [[ ${1:-} != --session ]]; then
    exec dbus-run-session -- bash "$0" --session "$@"
fi
shift
MOSU_IME_BIN=$(realpath "${1:?usage: verify-ime-x11.sh GUI_BINARY [EVIDENCE_DIR]}")
MOSU_IME_DIR=${2:-$(mktemp -d -t mosu-ime.XXXXXXXX)}
mkdir -p "$MOSU_IME_DIR"/{config/fcitx5,data,cache,runtime,archive,screens}
MOSU_IME_DIR=$(cd "$MOSU_IME_DIR" && pwd)
chmod 0700 "$MOSU_IME_DIR/runtime"
export XDG_CONFIG_HOME="$MOSU_IME_DIR/config" XDG_DATA_HOME="$MOSU_IME_DIR/data"
export XDG_CACHE_HOME="$MOSU_IME_DIR/cache" XDG_RUNTIME_DIR="$MOSU_IME_DIR/runtime"
export XMODIFIERS=@im=fcitx XDG_SESSION_TYPE=x11 WINIT_UNIX_BACKEND=x11 ICED_BACKEND=tiny-skia
export MOSU_HOME="$MOSU_IME_DIR/archive" MOSU_DEMO=0 MOSU_GUI_START_TAB=search
export LANG=C.UTF-8 LC_ALL=C.UTF-8 LC_CTYPE=C.UTF-8
unset WAYLAND_DISPLAY

cat > "$XDG_CONFIG_HOME/fcitx5/profile" <<'PROFILE'
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=pinyin

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=pinyin
Layout=

[GroupOrder]
0=Default
PROFILE

MOSU_X_PID= MOSU_FCITX_PID= MOSU_APP_PID=
cleanup() {
    for child in "$MOSU_APP_PID" "$MOSU_FCITX_PID" "$MOSU_X_PID"; do
        if [[ -n $child ]]; then kill "$child" 2>/dev/null || true; fi
    done
}
trap cleanup EXIT
trap 'printf "IME check failed at line %s: %s\n" "$LINENO" "$BASH_COMMAND" >&2; tail -n 40 "$MOSU_IME_DIR"/{xvfb,fcitx,app}.log 2>/dev/null || true' ERR
: > "$MOSU_IME_DIR/display"
Xvfb -displayfd 9 -screen 0 1600x1000x24 -nolisten tcp \
    9>"$MOSU_IME_DIR/display" 2>"$MOSU_IME_DIR/xvfb.log" &
MOSU_X_PID=$!
for _ in {1..600}; do
    [[ -s "$MOSU_IME_DIR/display" ]] && break
    kill -0 "$MOSU_X_PID"
    sleep 0.05
done
[[ -s "$MOSU_IME_DIR/display" ]]
export DISPLAY=":$(cat "$MOSU_IME_DIR/display")"
printf 'Xvfb ready on %s\n' "$DISPLAY"
dbus-update-activation-environment DISPLAY XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME XDG_RUNTIME_DIR LANG LC_ALL LC_CTYPE
fcitx5 -D --disable wayland,waylandim,cloudpinyin,ibusfrontend \
    >"$MOSU_IME_DIR/fcitx.log" 2>&1 &
MOSU_FCITX_PID=$!
for _ in {1..100}; do
    if xprop -root XIM_SERVERS 2>/dev/null | grep -q '@server=fcitx'; then break; fi
    sleep 0.1
done
xprop -root XIM_SERVERS | grep -q '@server=fcitx'
"$MOSU_IME_BIN" >"$MOSU_IME_DIR/app.log" 2>&1 &
MOSU_APP_PID=$!
MOSU_WINDOW=$(timeout 30 xdotool search --sync --onlyvisible --pid "$MOSU_APP_PID" --name Mosu | head -1)
xdotool windowfocus --sync "$MOSU_WINDOW"
sleep 1
xdotool mousemove --window "$MOSU_WINDOW" 650 115 click 1
sleep 0.5
fcitx5-remote -s pinyin
fcitx5-remote -c
# Activate in the focused XIM context even without a window manager.
xdotool key ctrl+space
sleep 0.5

assert_text() {
    local expected=$1 actual
    xdotool key ctrl+a ctrl+c
    sleep 0.3
    actual=$(timeout 5 xclip -selection clipboard -o)
    printf 'Expected <%s>, received <%s>\n' "$expected" "$actual"
    [[ $actual == "$expected" ]]
}

xdotool type --delay 140 nihao
sleep 0.6
import -window root "$MOSU_IME_DIR/screens/pinyin-preedit.png"
xdotool key space
sleep 0.5
assert_text '你好'
import -window "$MOSU_WINDOW" "$MOSU_IME_DIR/screens/chinese-committed.png"

xdotool key BackSpace
xdotool type --delay 110 zhongwen
xdotool key space
sleep 0.5
assert_text '中文'
xdotool key Right ctrl+space
xdotool type --delay 90 ' Rust123'
xdotool key ctrl+space
xdotool type --delay 110 ceshi
xdotool key space
sleep 0.5
assert_text '中文 Rust123测试'

xdotool key ctrl+space ctrl+k
sleep 0.5
xdotool key ctrl+space
xdotool type --delay 130 shezhi
sleep 0.6
import -window root "$MOSU_IME_DIR/screens/command-preedit.png"
xdotool key space
sleep 0.5
assert_text '设置'
import -window "$MOSU_WINDOW" "$MOSU_IME_DIR/screens/command-committed.png"
xdotool key Return
sleep 0.5
xdotool getwindowname "$MOSU_WINDOW" | tee "$MOSU_IME_DIR/navigated-title.txt" | grep -q '系统设置'
printf 'Native X11 IME checks passed. Evidence: %s\n' "$MOSU_IME_DIR"
