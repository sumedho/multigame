#!/bin/zsh
# End-to-end tests over the real network: a server plus headless scripted clients (no windows).
# Exits non-zero if the checks fail.
#
#   scripts/e2e.sh hits      # autofire client vs strafing bots: lag-compensated hit registration
#   scripts/e2e.sh vehicle   # driver + gunner: get in, drive, shoot from the back, bail out
#   scripts/e2e.sh destroy   # driver + attacker: shoot a buggy until it explodes and respawns
#   scripts/e2e.sh heavy     # tank driver + gunship pilot: drive, fire, take off, fly
#   scripts/e2e.sh menu      # start menu: type a name, deploy, connect; the server uses the name
#                            # (a windowed client, kept hidden by screenshot mode)
#   scripts/e2e.sh all
#
# Uses ports 5988 (game) and 5998 (dev API), so it doesn't clash with a server you're running.
# The map is big, so scenarios are staged with the dev API (teleporting players into place).
# Logs and the event log go to target/e2e/<mode>/.
#
# For gameplay rules, prefer the in-process simulation tests (`cargo test -p server`): they're
# much faster. These are for things that need the network: prediction, interpolation, lag
# compensation, timeline switching.
set -u
cd "$(dirname "$0")/.." || exit 1
PORT=5988
API=localhost:5998
cargo build -q -p server -p client || exit 1

api() { curl -s -m 2 -XPOST $API/cmd -d "$1"; }
state() { curl -s -m 2 $API/state; }
# Wait (up to $2 seconds) until `jq -e "$1"` holds for /state.
wait_state() {
  local n=0
  until state | jq -e "$1" > /dev/null 2>&1; do
    sleep 0.5; n=$((n+1))
    if [ $n -gt $(( $2 * 2 )) ]; then echo "TIMEOUT waiting for state: $1"; return 1; fi
  done
}

run() { # mode
  local mode=$1 secs dir=target/e2e/$1
  rm -rf $dir; mkdir -p $dir
  local server_args=(--port $PORT --dev-api-port 5998 --admin-port 0 --events $dir/events.jsonl)
  case $mode in
    hits)    secs=30; server_args+=(--bots 3 --bots-move strafe) ;;
    vehicle) secs=45; server_args+=(--bots 2) ;;
    destroy) secs=50; server_args+=(--bots 2) ;;
    heavy)   secs=30; server_args+=(--bots 2) ;;
    menu)    secs=10; server_args+=(--bots 1) ;;
    *) echo "unknown mode $mode"; return 2 ;;
  esac
  ./target/debug/server $server_args --exit-after $((secs + 10)) > $dir/server.log 2>&1 &
  local server=$! n=0
  until grep -q READY $dir/server.log; do
    sleep 0.3; n=$((n+1))
    if [ $n -gt 100 ] || ! kill -0 $server 2>/dev/null; then echo "[$mode] server didn't start"; cat $dir/server.log; return 1; fi
  done

  local client=(./target/debug/client 127.0.0.1:$PORT --map ${MAP:-highlands} --headless --exit-after $secs)
  case $mode in
    hits)
      $client --script autofire --team ember > $dir/client1.log 2>&1 &
      # Put the client on the test range, with the enemy bots strafing 25m in front of it.
      wait_state '[.players[] | select(.bot|not) | select(.team=="Ember" and .alive)] | length == 1' 20
      local tr=$(state | jq -c '.map.test_range')
      local me=$(state | jq '.players[] | select(.bot|not) | select(.team=="Ember") | .id')
      api "{\"cmd\":\"teleport\",\"id\":$me,\"pos\":$tr}" > /dev/null
      local i=0
      for bot in $(state | jq '.players[] | select(.bot and .team=="Cobalt") | .id'); do
        api "{\"cmd\":\"teleport\",\"id\":$bot,\"pos\":$(echo $tr | jq -c ".[0] += $((i * 6 - 3)) | .[2] -= 25")}" > /dev/null
        i=$((i+1))
      done
      # Keep the bots alive (and the client in ammo) for 14 s, so this measures sustained fire at
      # moving targets, not just the two seconds it takes to kill them (they respawn at their
      # base, out of sight). Then let them die, for the kill check.
      local bots=($(state | jq '.players[] | select(.bot and .team=="Cobalt") | .id'))
      ( for n in $(seq 1 45); do
          sleep 0.3
          for bot in $bots; do api "{\"cmd\":\"set_health\",\"id\":$bot,\"hp\":100}" > /dev/null; done
          [ $((n % 10)) = 0 ] && api "{\"cmd\":\"set_ammo\",\"id\":$me,\"reserve\":999}" > /dev/null
        done ) &
      # A second client (on the other side, joining after the setup) checks pings get through.
      $client --script pinger --team cobalt > $dir/client2.log 2>&1 & ;;
    vehicle|destroy)
      # Driver and gunner on the same team; the attacker on the other. One of them will have been
      # auto-assigned the other way, so this also tests switching team over the network.
      $client --script driver --team cobalt > $dir/client1.log 2>&1 &
      sleep 4  # Let the driver pick a buggy first.
      if [ $mode = destroy ]; then
        $client --script attacker --team ember > $dir/client2.log 2>&1 &
        # The attacker spawns at the far base: bring them to within 30m of the driven buggy.
        wait_state '[.players[] | select(.seat.seat=="driver")] | length == 1' 30
        wait_state '[.players[] | select(.bot|not) | select(.team=="Ember" and .alive)] | length == 1' 20
        local buggy=$(state | jq -c '.players[] | select(.seat.seat=="driver") | .seat.vehicle')
        local at=$(state | jq -c ".vehicles[] | select(.id==$buggy) | .pos | .[0] += 30")
        local attacker=$(state | jq '.players[] | select(.bot|not) | select(.team=="Ember") | .id')
        api "{\"cmd\":\"teleport\",\"id\":$attacker,\"pos\":$at}" > /dev/null
        # Ammo is limited, and a moving buggy takes a lot of rounds: keep the attacker supplied.
        ( for i in $(seq 1 20); do
            sleep 2
            api "{\"cmd\":\"set_ammo\",\"id\":$attacker,\"reserve\":999}" > /dev/null
          done ) &
      else
        $client --script gunner --team cobalt > $dir/client2.log 2>&1 &
      fi ;;
    menu)
      ./target/debug/client 127.0.0.1:$PORT --map ${MAP:-highlands} --script menu --screenshot $dir/in-game.png --screenshot-after 7 \
        --exit-after $secs > $dir/client1.log 2>&1 & ;;
    heavy)
      $client --script tank --team cobalt > $dir/client1.log 2>&1 &
      $client --script pilot --team cobalt > $dir/client2.log 2>&1 &
      # Sample the gunship's height and the tank's position while they play.
      ( for i in $(seq 1 26); do
          sleep 1
          state | jq -c '[.vehicles[] | select(.kind=="Gunship" or .kind=="Tank") | {kind, pos}]' 2>/dev/null
        done > $dir/samples.jsonl ) & ;;
  esac
  wait

  local ev=$dir/events.jsonl
  count() { jq -c "select($1)" $ev | wc -l | tr -d ' '; }
  local ok=1 msg=""
  check() { # description actual op expected   (op: eq ge le)
    if [ "$2" -$3 "$4" ]; then msg+="  ok   $1: $2\n"; else msg+="  FAIL $1: $2 (want $3 $4)\n"; ok=0; fi
  }
  case $mode in
    hits)
      # (At full fire rate with reloads that's about 100 in the 14 s the bots are kept alive.)
      check "player hits" $(count '.type=="player_hit"') ge 70
      check "kills" $(count '.type=="player_killed"') ge 1
      check "pings from a client" $(count '.type=="pinged" and (.peer | startswith("client:"))') ge 3 ;;
    vehicle)
      check "switched team on request" $(count '.type=="team_changed" and .team=="Cobalt"') ge 1
      check "got in (driver + gunner)" $(count '.type=="entered_vehicle"') ge 2
      check "got out" $(count '.type=="exited_vehicle"') ge 2
      # Run over within a second (64 ticks) of getting out: the bail-out grace period failed.
      check "run over right after bailing out" $(jq -s '[.[] | select(.type=="exited_vehicle")] as $exits
        | [.[] | select(.type=="player_killed" and .cause=="Roadkill") as $k
           | $exits[] | select(.peer==$k.victim and $k.tick > .tick and $k.tick <= .tick + 64)] | length' $ev) eq 0 ;;
    destroy)
      check "buggy destroyed" $(count '.type=="vehicle_destroyed"') ge 1
      check "driver killed in the explosion" $(count '.type=="player_killed" and .cause=="Explosion"') ge 1
      # 8 vehicles at the start, plus the respawned buggy.
      check "buggy respawned" $(count '.type=="vehicle_spawned"') ge 9 ;;
    menu)
      check "name set from the menu" $(count '.type=="name_set" and .name=="Test Pilot"') eq 1
      check "joined" $(count '.type=="player_joined"') eq 1 ;;
    heavy)
      check "got into tank and gunship" $(count '.type=="entered_vehicle" and .seat=="Driver"') ge 2
      # How far the Cobalt gunship climbed (cm), and how far the Cobalt tank travelled (cm).
      check "gunship climb (cm)" $(jq -s '[.[][] | select(.kind=="Gunship" and .pos[0] < 0) | .pos[1]] | (max - min) * 100 | floor' $dir/samples.jsonl) ge 1500
      check "tank travelled (cm)" $(jq -s '[.[][] | select(.kind=="Tank" and .pos[0] < 0) | .pos] | ((.[-1][0] - .[0][0]) * (.[-1][0] - .[0][0]) + (.[-1][2] - .[0][2]) * (.[-1][2] - .[0][2])) | sqrt * 100 | floor' $dir/samples.jsonl) ge 1000 ;;
  esac
  # A brief burst of late inputs while a client starts up is expected; anything else isn't.
  local late=$(cat $dir/*.log | grep -c "server_late_input_mismatch")
  [ $late -gt 0 ] && msg+="  note late inputs (client start-up): $late\n"
  local errors=$(grep -hE "panicked|ERROR" $dir/*.log 2>/dev/null | grep -vc "server_late_input_mismatch")
  [ $errors -gt 0 ] && { msg+="  FAIL other errors/panics: $errors (see $dir/*.log)\n"; ok=0; }
  [ $late -gt 40 ] && { msg+="  FAIL too many late inputs\n"; ok=0; }
  echo "[$mode] $([ $ok = 1 ] && echo PASS || echo FAIL)"; printf "$msg"
  [ $ok = 1 ]
}

if [ "${1:-all}" = all ]; then
  rc=0
  for m in hits vehicle destroy heavy menu; do run $m || rc=1; done
  exit $rc
fi
run $1
