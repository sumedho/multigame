#!/bin/zsh
# Rendering benchmark: a real server with bots and a client that flies the camera round the
# middle of the map for a fixed time, rendering offscreen with no frame cap, recording every frame.
# Prints frame-time stats (average, 50th/95th/99th percentile, worst) and compares them with the
# previous run on this machine.
#
#   scripts/bench.sh [secs] [bots]        # default 20 s, 16 bots
#   PROFILE=release scripts/bench.sh      # an optimised build (what players get); default dev
#   CLIENT=path/to/client scripts/bench.sh  # benchmark a particular client binary
#   CLIENT_ARGS='--script launcher --class engineer' scripts/bench.sh   # the player's own view
#   MAP=atoll scripts/bench.sh               # another map
#   STAGE='...' scripts/bench.sh          # zsh run STAGE_AT seconds (default 8) into the run, e.g.
#                                         # dev API calls on localhost:5985 to set off effects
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
$BIN/server --port 5955 --dev-api-port 5985 --admin-port 0 --bots $BOTS --bots-shoot --exit-after $(( SECS + 30 )) > $D/server.log 2>&1 &
until grep -q READY $D/server.log; do sleep 0.3; done
[ -n "${STAGE:-}" ] && ( sleep ${STAGE_AT:-8}; zsh -c "$STAGE" ) > $D/stage.log 2>&1 &
NO_COLOR=1 ${CLIENT:-$BIN/client} 127.0.0.1:5955 --map ${MAP:-highlands} ${=CLIENT_ARGS:-} --bench $SECS --bench-out $D/latest.json > $D/client.log 2>&1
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
jq -r '"pipelines compiled during the warm-up: \(.warmup_pipelines), after it: \(.late_pipelines | length)" + (if (.late_pipelines | length) > 0 then "\n  " + ([.late_pipelines[] | "\(.[0] * 10 | floor / 10)s \(.[1])"] | join("\n  ")) else "" end)' $D/latest.json
jq -r 'if (.spikes | length) > 0 then "hitches (> 50 ms): " + ([.spikes[] | "\(.[1] | floor) ms at \(.[0] * 10 | floor / 10)s"] | join(", ")) else "no hitches over 50 ms" end' $D/latest.json
exit 0
