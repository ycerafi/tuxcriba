#!/usr/bin/env bash
set -euo pipefail

# Build a portable Linux tarball for Tuxcriba.
# Run from the repository root on Linux:
#   ./packaging/linux/build-tarball.sh
#
# Outputs:
#   dist/tuxcriba-<version>-linux-x86_64.tar.gz
#   dist/tuxcriba-<version>-linux-x86_64.tar.gz.sha256

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

VERSION="$(python3 - <<'PY'
import tomllib, pathlib
data = tomllib.loads(pathlib.Path('Cargo.toml').read_text(encoding='utf-8'))
print(data['workspace']['package']['version'])
PY
)"
ARCH="$(uname -m)"
case "$ARCH" in
  x86_64|amd64) ARCH_TAG="x86_64" ;;
  aarch64|arm64) ARCH_TAG="aarch64" ;;
  *) ARCH_TAG="$ARCH" ;;
esac

OUT_NAME="tuxcriba-${VERSION}-linux-${ARCH_TAG}"
DIST_DIR="$ROOT_DIR/dist"
STAGE_DIR="$DIST_DIR/$OUT_NAME"

cargo build --release -p tuxcriba-cli

rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR/bin"
mkdir -p "$STAGE_DIR/share/applications"
mkdir -p "$STAGE_DIR/share/mime/packages"
mkdir -p "$STAGE_DIR/share/icons/hicolor"

cp "$ROOT_DIR/target/release/tuxcriba" "$STAGE_DIR/bin/tuxcriba"
chmod 0755 "$STAGE_DIR/bin/tuxcriba"
cp "$ROOT_DIR/README.md" "$STAGE_DIR/README.md"
cp "$ROOT_DIR/packaging/linux/tuxcriba.desktop" "$STAGE_DIR/share/applications/tuxcriba.desktop"
cp "$ROOT_DIR/packaging/linux/application-x-tuxcriba.xml" "$STAGE_DIR/share/mime/packages/tuxcriba.xml"
cp -r "$ROOT_DIR/assets/icons/hicolor/." "$STAGE_DIR/share/icons/hicolor/"

mkdir -p "$DIST_DIR"
tar -C "$DIST_DIR" -czf "$DIST_DIR/$OUT_NAME.tar.gz" "$OUT_NAME"
(
  cd "$DIST_DIR"
  sha256sum "$OUT_NAME.tar.gz" > "$OUT_NAME.tar.gz.sha256"
)

echo "Created $DIST_DIR/$OUT_NAME.tar.gz"
