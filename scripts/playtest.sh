#!/bin/zsh
# Play a bot match and report how it went: what killed people and from how far, how often the
# map changed hands, how long lives lasted, vehicle and gadget use, server tick rate.
#
#   scripts/playtest.sh [seconds=300] [bots=16]
#
# Real server and network: two headless scripted clients join too. The state is sampled every
# 5 s. Everything lands in target/playtest/ (events.jsonl, samples.jsonl, logs).
# MAP=atoll plays another map (target/playtest-atoll/).
set -u
cd "$(dirname "$0")/.."
SECS=${1:-300}; BOTS=${2:-16}
D=target/playtest${MAP:+-$MAP}; rm -rf $D; mkdir -p $D
cargo build -q -p server -p client || exit 1
./target/debug/server --port 5966 --dev-api-port 5996 --admin-port 0 --bots $BOTS --bots-shoot --events $D/events.jsonl \
  --exit-after $((SECS + 10)) > $D/server.log 2>&1 &
until grep -q READY $D/server.log; do sleep 0.3; done
./target/debug/client 127.0.0.1:5966 --headless --script autofire --map ${MAP:-highlands} --exit-after $SECS > $D/client1.log 2>&1 &
./target/debug/client 127.0.0.1:5966 --headless --script autofire --map ${MAP:-highlands} --exit-after $SECS > $D/client2.log 2>&1 &
start=$(date +%s)
while [ $(( $(date +%s) - start )) -lt $SECS ]; do
  sleep 5
  curl -s -m 2 localhost:5996/state | jq -c --argjson t $(( $(date +%s) - start )) \
    '{t: $t, tick, match, players: [.players[] | {name, team, class, pos, alive, seat: (.seat.seat // null), rounds: (.ammo + .reserve)}], tanks: [.vehicles[] | select(.kind=="Tank") | .gun.ammo]}' \
    >> $D/samples.jsonl 2>/dev/null
done
wait

E=$D/events.jsonl
n() { jq -c "select($1)" $E | wc -l | tr -d ' '; }
echo "== ${MAP:-highlands}: $SECS s, $BOTS bots"
echo "kills: $(n '.type=="player_killed"')   captures: $(n '.type=="point_captured"')   neutralised: $(n '.type=="point_neutralized"')   rounds won: $(n '.type=="round_ended"')"
echo "vehicles entered: $(n '.type=="entered_vehicle"')   destroyed: $(n '.type=="vehicle_destroyed"')"
echo "-- kills by cause"
jq -r 'select(.type=="player_killed") | .cause' $E | sort | uniq -c | sort -rn
echo "-- kill distance (m)"
jq -s '[.[] | select(.type=="player_killed" and .distance > 0) | .distance] | sort
  | if length == 0 then "none" else {n: length, p25: .[length/4|floor], median: .[length/2|floor], p75: .[length*3/4|floor], max: .[-1]} end' $E -c
echo "-- captures over time (s)"
jq -r 'select(.type=="point_captured" or .type=="point_neutralized") | "\(.tick/64|floor)s \(.type|sub("point_";"")) \(.point) \(.team // .lost_by)"' $E | tr '\n' ',' ; echo
echo "-- lives"
jq -s '[.[] | select(.type=="player_respawned" or .type=="player_killed")]
  | group_by(if .type=="player_killed" then .victim else .peer end)
  | map(. as $ev | [range(0; length-1) as $i | select($ev[$i].type=="player_respawned" and $ev[$i+1].type=="player_killed") | ($ev[$i+1].tick - $ev[$i].tick)/64])
  | flatten | sort | {n: length, median: (.[length/2|floor] // 0 | floor), "died within 5 s": (map(select(. < 5)) | length)}' $E -c
echo "-- time to contact (s from spawning to first being shot at or shooting someone)"
jq -s '[.[] | select(.type=="player_respawned" or .type=="player_hit")] as $ev
  | [$ev[] | select(.type=="player_respawned")] as $spawns
  | [$spawns[] as $s | ([$ev[] | select(.type=="player_hit" and .tick > $s.tick and (.victim==$s.peer or .attacker==$s.peer))][0].tick) as $t
     | select($t != null) | (($t - $s.tick) / 64)] | sort
  | if length == 0 then "none" else {n: length, median: (.[length/2|floor] | . * 10 | floor / 10), p75: (.[length*3/4|floor] | . * 10 | floor / 10)} end' $E -c
echo "-- resupply (magazines from crates / medics, pickups, and how often people were out of ammo)"
jq -r 'select(.type=="resupplied") | "from \(.from)"' $E | sort | uniq -c
jq -r 'select(.type=="picked_up") | .item' $E | sort | uniq -c
jq -s '{alive_samples_out_of_ammo: ([.[].players[] | select(.alive and .seat == null)] | (map(select(.rounds == 0)) | length) as $dry | "\($dry) of \(length)"),
  tank_samples_out_of_shells: ([.[].tanks[]] | "\(map(select(. == 0)) | length) of \(length)")}' $D/samples.jsonl -c
echo "-- tick rate"
jq -s '{rate: ((.[-1].tick - .[0].tick) / ((.[-1].t - .[0].t) | if . == 0 then 1 else . end) | floor)}' $D/samples.jsonl -c
echo "-- errors: $(cat $D/*.log | grep -E 'ERROR|panicked' | grep -vc server_late_input_mismatch) (plus $(cat $D/*.log | grep -c server_late_input_mismatch) late inputs)"
