#!/usr/bin/env bash
# Screenshots and persistence checks use a private display and sample archive.
set -euo pipefail
MOSU_VERIFY_BIN=$(realpath "${1:?usage: verify-workbench-x11.sh GUI_BINARY EVIDENCE_DIR}")
MOSU_VERIFY_DIR=$(realpath -m "${2:?provide an evidence directory}")
mkdir -p "$MOSU_VERIFY_DIR"/{screens,config,cache,runtime}
MOSU_HOME=$(mktemp -d "$MOSU_VERIFY_DIR/archive.XXXXXXXX")
printf '%s\n' "$MOSU_HOME" >"$MOSU_VERIFY_DIR/archive-path.txt"
chmod 0700 "$MOSU_VERIFY_DIR/runtime"
export MOSU_HOME MOSU_DEMO=0
export XDG_CONFIG_HOME="$MOSU_VERIFY_DIR/config" XDG_CACHE_HOME="$MOSU_VERIFY_DIR/cache"
export XDG_RUNTIME_DIR="$MOSU_VERIFY_DIR/runtime"
export ICED_BACKEND=tiny-skia WINIT_UNIX_BACKEND=x11
unset WAYLAND_DISPLAY
MOSU_VERIFY_X_PID= MOSU_VERIFY_APP_PID=
cleanup() {
    for child in "$MOSU_VERIFY_APP_PID" "$MOSU_VERIFY_X_PID"; do
        if [[ -n "$child" ]]; then kill "$child" 2>/dev/null || true; fi
    done
}
trap cleanup EXIT
: >"$MOSU_VERIFY_DIR/display"
Xvfb -displayfd 9 -screen 0 1600x1120x24 -nolisten tcp \
    9>"$MOSU_VERIFY_DIR/display" 2>"$MOSU_VERIFY_DIR/xvfb.log" &
MOSU_VERIFY_X_PID=$!
for _ in {1..80}; do
    [[ -s "$MOSU_VERIFY_DIR/display" ]] && break
    kill -0 "$MOSU_VERIFY_X_PID"
    sleep 0.1
done
[[ -s "$MOSU_VERIFY_DIR/display" ]]
export DISPLAY=":$(cat "$MOSU_VERIFY_DIR/display")"

start_preview() {
    MOSU_GUI_START_TAB=$1 MOSU_GUI_START_THEME=$2 "$MOSU_VERIFY_BIN" \
        >"$MOSU_VERIFY_DIR/screens/$2-$1.log" 2>&1 &
    MOSU_VERIFY_APP_PID=$!
    MOSU_VERIFY_WINDOW=
    for _ in {1..80}; do
        MOSU_VERIFY_WINDOW=$(xdotool search --onlyvisible --pid "$MOSU_VERIFY_APP_PID" 2>/dev/null | head -1 || true)
        [[ -n "$MOSU_VERIFY_WINDOW" ]] && break
        kill -0 "$MOSU_VERIFY_APP_PID"
        sleep 0.1
    done
    [[ -n "$MOSU_VERIFY_WINDOW" ]]
    sleep 0.6
    xdotool windowfocus --sync "$MOSU_VERIFY_WINDOW"
}
stop_preview() {
    kill "$MOSU_VERIFY_APP_PID"
    wait "$MOSU_VERIFY_APP_PID" 2>/dev/null || true
    MOSU_VERIFY_APP_PID=
}
capture_preview() {
    import -window "$MOSU_VERIFY_WINDOW" "$MOSU_VERIFY_DIR/screens/$1.png"
}
click_preview() {
    xdotool mousemove --window "$MOSU_VERIFY_WINDOW" "$1" "$2" click 1
    sleep 0.4
}
navigate_preview() {
    xdotool key --delay 90 ctrl+k
    sleep 0.2
    xdotool key ctrl+a
    xdotool type --clearmodifiers --delay 50 "$1"
    xdotool key Return
    sleep 0.5
}
assert_page_title() {
    xdotool getwindowname "$MOSU_VERIFY_WINDOW" | tee -a "$MOSU_VERIFY_DIR/navigation.txt" | grep -q "$1"
}

for appearance in light dark; do
    for tab in home browse search moments diary analytics agent bot companion export data mcp settings; do
        start_preview "$tab" "$appearance"
        capture_preview "$appearance-$tab"
        xdotool windowsize "$MOSU_VERIFY_WINDOW" 720 520
        sleep 0.7
        capture_preview "$appearance-$tab-small"
        stop_preview
        echo "$appearance $tab opened at both sizes"
    done
done

start_preview home light
click_preview 580 184
python3 - "$MOSU_HOME" <<'PY'
import pathlib,sys,json
book=json.loads((pathlib.Path(sys.argv[1])/'notebook-sample.json').read_text())
assert len(book['clips']) == 1
print('Home excerpt was persisted')
PY
navigate_preview browse
click_preview 1065 69
assert_page_title 全文检索
capture_preview session-search
navigate_preview browse
click_preview 1112 69
assert_page_title 'IM 管家'
python3 - "$MOSU_HOME" <<'PY'
import pathlib,sys,sqlite3,json
db=sqlite3.connect(pathlib.Path(sys.argv[1])/'ai.db')
scopes=[(json.loads(s),draft) for s,draft in db.execute("SELECT scope_json,draft FROM conversations")]
assert any(s.get('source')=='wechat' and s.get('session_id')=='wxid_alice' and '原文' in draft for s,draft in scopes)
assert db.execute("SELECT COUNT(*) FROM turns").fetchone()[0] == 0
print('Conversation scope and unsent draft were persisted')
PY
capture_preview session-agent
navigate_preview diary
click_preview 453 431
capture_preview journal-draft
click_preview 689 388
capture_preview journal-svg
# The status banner adds a row after exporting.
click_preview 450 418
python3 - "$MOSU_HOME" <<'PY'
import pathlib,sys,json,xml.etree.ElementTree as ET
base=pathlib.Path(sys.argv[1])
book=json.loads((base/'notebook-sample.json').read_text())
note=book['notes']['2026-03-16']
svg,=(base/'exports').glob('*.svg')
root=ET.parse(svg).getroot()
assert 'Iced' in note and 'Iced' in ''.join(root.itertext())
assert root.tag.endswith('svg')
assert not (base/'notebook.json').exists()
print('Journal and SVG contain the same sample text')
PY

navigate_preview companion
click_preview 568 24
sleep 0.4
MOSU_VERIFY_FLOAT=$(xdotool search --onlyvisible --pid "$MOSU_VERIFY_APP_PID" | grep -v "^$MOSU_VERIFY_WINDOW$" |head -1)
[[ -n "$MOSU_VERIFY_FLOAT" ]]
import -window "$MOSU_VERIFY_FLOAT" "$MOSU_VERIFY_DIR/screens/reminder-window.png"
xdotool windowfocus "$MOSU_VERIFY_FLOAT" key ctrl+l
sleep 0.3
[[ "$(xdotool getwindowname "$MOSU_VERIFY_WINDOW")" == Mosu ]]
[[ "$(xdotool getwindowname "$MOSU_VERIFY_FLOAT")" == Mosu ]]
capture_preview curtain-main
import -window "$MOSU_VERIFY_FLOAT" "$MOSU_VERIFY_DIR/screens/curtain-reminder.png"
xdotool key ctrl+l
xdotool windowmove "$MOSU_VERIFY_FLOAT" 1280 0
xdotool windowfocus "$MOSU_VERIFY_WINDOW"
navigate_preview settings
click_preview 613 86
capture_preview appearance
click_preview 472 300
xdotool windowsize "$MOSU_VERIFY_WINDOW" 720 520
sleep 0.7
capture_preview dock-small
stop_preview
python3 - "$MOSU_HOME" <<'PY'
import pathlib,sys,json
book=json.loads((pathlib.Path(sys.argv[1])/'notebook-sample.json').read_text())
assert book['dock'] and len(book['clips'])==1 and book['notes']['2026-03-16']
print('Dock setting, excerpt and journal survived the UI session')
PY
echo "Workbench UI checks passed. Evidence saved in $MOSU_VERIFY_DIR"
