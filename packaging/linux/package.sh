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
trap 'rm -rf "$MOSU_STAGE"' EXIT
MOSU_TARGET=${CARGO_TARGET_DIR:-"$MOSU_REPO/target"}

mkdir -p "$MOSU_ROOT/docs/verification"
install -m 0755 "$MOSU_TARGET/release/mosu-gui" "$MOSU_ROOT/mosu-gui"
install -m 0755 "$MOSU_TARGET/release/mosu-cli" "$MOSU_ROOT/mosu-cli"
install -m 0755 "$MOSU_TARGET/release/mosu-moments" "$MOSU_ROOT/mosu-moments"
install -m 0755 packaging/linux/install-moments-{reader,service}.sh "$MOSU_ROOT/"
install -m 0644 packaging/linux/mosu-moments.service "$MOSU_ROOT/"
install -m 0644 docs/moments-service.md "$MOSU_ROOT/docs/"
install -m 0755 packaging/linux/install.sh "$MOSU_ROOT/install.sh"
install -m 0755 packaging/linux/run-preview.sh "$MOSU_ROOT/run-preview.sh"
install -m 0644 crates/mosu-gui/assets/mosu.svg "$MOSU_ROOT/mosu.svg"
install -m 0644 crates/mosu-gui/assets/mosu-*.png "$MOSU_ROOT/"
install -m 0644 README.md CHANGELOG.md LICENSE "$MOSU_ROOT/"
install -m 0644 crates/mosu-gui/web/public/pi-LICENSE.txt "$MOSU_ROOT/LICENSE.pi"
install -m 0644 crates/mosu-gui/web/public/typebox-LICENSE.txt "$MOSU_ROOT/LICENSE.typebox"
install -m 0644 crates/mosu-gui/assets/lucide/LICENSE "$MOSU_ROOT/LICENSE.lucide"
install -m 0644 docs/gui.md docs/cross-platform-release.md docs/desktop-workbench.md docs/v2-rust-architecture.md docs/agent-wechat.md docs/im-pi-kernel.md "$MOSU_ROOT/docs/"
install -m 0644 packaging/linux/mosu-agent-wechat.service "$MOSU_ROOT/"
install -m 0644 docs/verification/2026-12-17-ime-release.md docs/verification/2026-12-20-frontend-workbench.md "$MOSU_ROOT/docs/verification/"
install -m 0644 PRODUCT.md DESIGN.md "$MOSU_ROOT/"
install -d "$MOSU_ROOT/docs/verification/screenshots/frontend-2026-12-20"
install -m 0644 docs/verification/screenshots/frontend-2026-12-20/*.png "$MOSU_ROOT/docs/verification/screenshots/frontend-2026-12-20/"
printf 'version=%s\ncommit=%s\ntarget=linux-x86_64\n' \
    "$MOSU_VERSION" "$(git rev-parse HEAD)" > "$MOSU_ROOT/BUILD-INFO.txt"
tar -czf "$MOSU_OUTPUT/$MOSU_PACKAGE.tar.gz" -C "$MOSU_STAGE" "$MOSU_PACKAGE"
(cd "$MOSU_OUTPUT" && sha256sum "$MOSU_PACKAGE.tar.gz" > "$MOSU_PACKAGE.tar.gz.sha256")
printf 'Package: %s/%s.tar.gz\n' "$MOSU_OUTPUT" "$MOSU_PACKAGE"
