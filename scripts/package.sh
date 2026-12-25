#!/bin/zsh
# Package the game for deployment: one server program with the browser client built into it.
# Players open the address it prints; there's nothing else to install or serve.
#
#   scripts/package.sh                                   # -> target/package/multigame-server
#   TARGET=x86_64-unknown-linux-gnu scripts/package.sh   # for another platform (needs its
#                                                        # target and linker installed)
#
# Steps: the browser client's release build (trunk, size-optimised, wasm-opt) into
# target/package/web, gzipped copies of the big files (served to browsers that take gzip), then the
# server's release build with `--features bundle-client`, which embeds that directory.
#
# Running it (see README "Hosting a game"):
#   ./multigame-server --bots 12 --bots-shoot              # LAN: self-signed certificate
#   ./multigame-server --tls-cert fullchain.pem --tls-key privkey.pem \
#       --public-host game.example.com                     # internet: a real certificate
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
OUT=target/package
WEB=$OUT/web
TARGET=${TARGET:-}

command -v trunk > /dev/null || { echo "needs trunk: cargo install trunk" >&2; exit 1; }

echo "== Browser client (release)"
rm -rf "$WEB"
mkdir -p "$WEB"
(cd crates/client && trunk build --release --cargo-profile wasm-release --dist "$ROOT/$WEB")
for f in "$WEB"/*.wasm(N) "$WEB"/*.js(N); do
  gzip -9 -k -f "$f"
done

echo "== Server (release, with the client)"
MULTIGAME_WEB_DIR="$ROOT/$WEB" cargo build --release -p server --bin server --features bundle-client \
  ${TARGET:+--target $TARGET}
BIN=target/${TARGET:+$TARGET/}release/server
cp "$BIN" "$OUT/multigame-server"

echo
echo "== Done: $OUT/multigame-server ($(du -h "$OUT/multigame-server" | cut -f1))"
for f in "$WEB"/*.wasm(N); do
  echo "   client: $(du -h "$f" | cut -f1) ($(du -h "$f.gz" | cut -f1) gzipped, what browsers download)"
done
echo "   Run it, then open http://localhost:8090/ here, or the https:// address it prints elsewhere."
echo "   Open TCP 8090 (the page) and UDP 5888 (the game) to players."
