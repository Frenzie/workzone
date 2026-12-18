#!/usr/bin/env bash
# Cross-compiles Workshop for e-readers and packages it for Kindle as a KUAL extension:
#
#   $DIST/workshop-<version>-kindle.zip
#
# The archive is extracted at the top of the reader's storage, which adds
# extensions/workshop/. The program is the same statically linked file as for Kobo.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
VERSION="${WORKSHOP_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)}"
DIST="${DIST:-$ROOT/dist}"
TARGET=armv7-unknown-linux-musleabihf

(
  cd "$ROOT"
  CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld \
    cargo build --release --locked --target "$TARGET"
)

STAGE="$ROOT/target/kindle-package"
APP="$STAGE/extensions/workshop"
rm -rf "$STAGE"
install -Dm755 "$ROOT/target/$TARGET/release/workshop" "$APP/workshop"
install -Dm755 "$HERE/workshop.sh" "$APP/workshop.sh"
install -m644 "$HERE/config.xml" "$HERE/menu.json" "$APP"
cp -r "$ROOT/README.md" "$ROOT/examples" "$APP"

mkdir -p "$DIST"
OUT="$DIST/workshop-$VERSION-kindle.zip"
rm -f "$OUT"
(cd "$STAGE" && zip -qrX "$OUT" extensions)
echo "==> $OUT"
