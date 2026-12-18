#!/usr/bin/env bash
# Cross-compiles Workshop for e-readers and packages it for Kobo:
#
#   $DIST/workshop-<version>-kobo.zip
#
# The archive is extracted at the top of the reader's storage. It holds the program in
# .adds/workshop/ and a NickelMenu entry in .adds/nm/workshop.
#
# The program is one statically linked file, so Rust's own linker is all it takes:
# rustup target add armv7-unknown-linux-musleabihf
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

STAGE="$ROOT/target/kobo-package"
APP="$STAGE/.adds/workshop"
rm -rf "$STAGE"
install -Dm755 "$ROOT/target/$TARGET/release/workshop" "$APP/workshop"
install -Dm755 "$HERE/workshop.sh" "$APP/workshop.sh"
install -Dm644 "$HERE/nickelmenu" "$STAGE/.adds/nm/workshop"
cp -r "$ROOT/README.md" "$ROOT/examples" "$APP"

mkdir -p "$DIST"
OUT="$DIST/workshop-$VERSION-kobo.zip"
rm -f "$OUT"
(cd "$STAGE" && zip -qrX "$OUT" .adds)
echo "==> $OUT"
