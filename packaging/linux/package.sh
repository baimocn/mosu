#!/usr/bin/env bash
set -euo pipefail

MOSU_REPO=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$MOSU_REPO"
MOSU_VERSION=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml)
MOSU_PACKAGE="mosu-v${MOSU_VERSION}-linux-x86_64"
MOSU_OUTPUT=${1:-"$MOSU_REPO/dist"}
mkdir -p "$MOSU_OUTPUT"
MOSU_OUTPUT=$(cd "$MOSU_OUTPUT" && pwd)
MOSU_STAGE=$(mktemp -d "$MOSU_OUTPUT/.mosu-package.XXXXXX")
MOSU_ROOT="$MOSU_STAGE/$MOSU_PACKAGE"
MOSU_TARGET=${CARGO_TARGET_DIR:-"$MOSU_REPO/target"}

mkdir -p "$MOSU_ROOT/docs/verification"
install -m 0755 "$MOSU_TARGET/release/mosu-gui" "$MOSU_ROOT/mosu-gui"
install -m 0755 "$MOSU_TARGET/release/mosu-cli" "$MOSU_ROOT/mosu-cli"
install -m 0755 packaging/linux/install.sh "$MOSU_ROOT/install.sh"
install -m 0644 crates/mosu-gui/assets/mosu.svg "$MOSU_ROOT/mosu.svg"
install -m 0644 README.md CHANGELOG.md LICENSE "$MOSU_ROOT/"
install -m 0644 crates/mosu-gui/assets/lucide/LICENSE "$MOSU_ROOT/LICENSE.lucide"
install -m 0644 docs/gui.md docs/v2-rust-architecture.md docs/agent-wechat.md "$MOSU_ROOT/docs/"
install -m 0644 packaging/linux/mosu-agent-wechat.service "$MOSU_ROOT/"
install -m 0644 docs/verification/2026-12-17-ime-release.md "$MOSU_ROOT/docs/verification/"
printf 'version=%s\ncommit=%s\ntarget=linux-x86_64\n' \
    "$MOSU_VERSION" "$(git rev-parse HEAD)" > "$MOSU_ROOT/BUILD-INFO.txt"
tar -czf "$MOSU_OUTPUT/$MOSU_PACKAGE.tar.gz" -C "$MOSU_STAGE" "$MOSU_PACKAGE"
(cd "$MOSU_OUTPUT" && sha256sum "$MOSU_PACKAGE.tar.gz" > "$MOSU_PACKAGE.tar.gz.sha256")
printf 'Package: %s/%s.tar.gz\n' "$MOSU_OUTPUT" "$MOSU_PACKAGE"
