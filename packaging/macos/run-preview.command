#!/bin/sh
set -eu
MOSU_BUNDLE_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
if [ -z "${MOSU_HOME:-}" ]; then MOSU_HOME="$MOSU_BUNDLE_DIR/preview-data"; fi
export MOSU_HOME
mkdir -p "$MOSU_HOME"
exec "$MOSU_BUNDLE_DIR/Mosu.app/Contents/MacOS/mosu-gui" "$@"
