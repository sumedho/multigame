# Helpers for staging screenshots (scripts/shot.sh STAGE='source scripts/shot-lib.sh; ...').
API=localhost:5997
api() { curl -s -m 2 -XPOST $API/cmd -d "$1"; }
st() { curl -s -m 2 $API/state; }
# The (one) real client's player id.
me() { st | jq '.players[] | select(.bot|not) | .id'; }
# Id of the Cobalt-side (west) vehicle of a kind: Buggy, Tank, Gunship.
vid() { st | jq "[.vehicles[] | select(.kind==\"$1\" and .pos[0] < 0)][0].id"; }
# Wait until the client is alive on Cobalt (a --team switch respawns it, undoing earlier teleports).
# Gives up after 30 s (e.g. the client crashed: see target/shot/client.log).
ready() {
  local n=0
  until st | jq -e '.players[] | select(.bot|not) | select(.team=="Cobalt" and .alive)' >/dev/null 2>&1; do
    sleep 0.3; n=$((n+1)); [ $n -gt 100 ] && { echo "client never became ready" >&2; return 1; }
  done
  sleep 0.5
}
# A point d metres along +X (the way a player spawned at base A looks) from the test range centre,
# s metres to the side (+Z). Teleporting doesn't change where the camera looks.
fwd() { st | jq -c --argjson d $1 --argjson s $2 '.map.test_range | [.[0] + $d, .[1] + 1, .[2] + $s]'; }
