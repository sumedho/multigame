#!/bin/zsh
# Screenshot the game: starts a server (with bots) and a windowed client that renders offscreen
# (its window stays hidden), waits, saves a PNG and exits. Look at the result with an image viewer
# (or an agent's Read tool).
#
#   scripts/shot.sh <out.png> <after-secs> [client args...]
#   scripts/shot.sh target/dev/spawn.png 6 --team cobalt
#
# Environment:
#   MAP=atoll         which map (default highlands)
#   BOTS=6            how many bots
#   SHOOT=            (empty) bots don't shoot; default is --bots-shoot
#   BOTS_MOVE=strafe  bots strafe in place instead of playing (server env var)
#   STAGE='...'       zsh run STAGE_AT seconds (default 4) after the client starts, to set the scene
#                     through the dev API. It can `source scripts/shot-lib.sh` for helpers.
#
# Uses ports 5977 (game) and 5997 (dev API). Logs: target/shot/{server,client}.log.
set -u
cd "$(dirname "$0")/.." || exit 1
out=$1; after=$2; shift 2
mkdir -p target/shot "$(dirname $out)"
cargo build -q -p server -p client || exit 1
./target/debug/server --port 5977 --dev-api-port 5997 --admin-port 0 --bots ${BOTS:-6} ${SHOOT---bots-shoot} \
  --exit-after $(( ${after%.*} + 20 )) > target/shot/server.log 2>&1 &
until grep -q READY target/shot/server.log; do sleep 0.3; done
NO_COLOR=1 ./target/debug/client 127.0.0.1:5977 --map ${MAP:-highlands} --screenshot $out --screenshot-after $after "$@" > target/shot/client.log 2>&1 &
client=$!
[ -n "${STAGE:-}" ] && { sleep ${STAGE_AT:-4}; zsh -c "$STAGE"; }
wait $client
kill %1 2>/dev/null
grep -hE "ERROR|panicked" target/shot/*.log | head -5
grep -q "Screenshot saved" target/shot/client.log && echo "saved $out" || { echo "no screenshot (see target/shot/client.log)"; exit 1; }
