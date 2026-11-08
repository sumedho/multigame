#!/bin/zsh
# Rendering benchmark: a real server with bots and a client that flies the camera round the
# middle of the map for a fixed time, rendering offscreen with no frame cap, recording every frame.
# Prints frame-time stats (average, 50th/95th/99th percentile, worst) and compares them with the
# previous run on this machine.
#
#   scripts/bench.sh [secs] [bots]        # default 20 s, 16 bots
#   PROFILE=release scripts/bench.sh      # an optimised build (what players get); default dev
#
# Results: target/bench/latest.json (and previous.json, the run before). Uses ports 5955 (game)
# and 5985 (dev API). Run it on an idle machine: anything else using the GPU skews the numbers.
set -u
cd "$(dirname "$0")/.." || exit 1
SECS=${1:-20}
BOTS=${2:-16}
PROFILE=${PROFILE:-dev}
D=target/bench
mkdir -p $D
if [ "$PROFILE" = release ]; then
  cargo build -q --release -p server -p client || exit 1
  BIN=target/release
else
  cargo build -q -p server -p client || exit 1
  BIN=target/debug
fi
[ -f $D/latest.json ] && mv $D/latest.json $D/previous.json
$BIN/server --port 5955 --dev-api-port 5985 --bots $BOTS --bots-shoot --exit-after $(( SECS + 30 )) > $D/server.log 2>&1 &
until grep -q READY $D/server.log; do sleep 0.3; done
NO_COLOR=1 $BIN/client 127.0.0.1:5955 --bench $SECS --bench-out $D/latest.json > $D/client.log 2>&1
kill %1 2>/dev/null
wait 2>/dev/null
if [ ! -f $D/latest.json ]; then
  echo "benchmark failed (see $D/client.log)"; grep -E "ERROR|panicked" $D/client.log | head -5; exit 1
fi
echo "== $SECS s, $BOTS bots, $PROFILE build"
jq -r '"\(.adapter)  \(.resolution[0])x\(.resolution[1])  \(.frames) frames  \(.entities) entities"' $D/latest.json
show() { jq -r '"avg \(.fps_avg | floor) fps   frame ms: avg \(.frame_ms_avg*100|floor/100)  p50 \(.frame_ms_p50*100|floor/100)  p95 \(.frame_ms_p95*100|floor/100)  p99 \(.frame_ms_p99*100|floor/100)  max \(.frame_ms_max*100|floor/100)"' $1; }
echo "now:      $(show $D/latest.json)"
[ -f $D/previous.json ] && echo "previous: $(show $D/previous.json)"
exit 0
