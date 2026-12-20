#!/bin/sh
set -eu
MOSU_PREVIEW_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# An explicit MOSU_HOME can select another archive. The default is a local sample.
MOSU_HOME="${MOSU_HOME:-$MOSU_PREVIEW_ROOT/preview-data}"
export MOSU_HOME
mkdir -p "$MOSU_HOME"
exec "$MOSU_PREVIEW_ROOT/mosu-gui" "$@"
