# Multigame

A low-poly sci-fi combined-arms shooter: classes, vehicles and aircraft on big maps, in the
spirit of the early-2000s large-scale team shooters. Everything is Rust:

- **Server:** headless Bevy + [lightyear](https://github.com/cBournhonesque/lightyear), authoritative, 64 Hz tick, 30 Hz snapshots.
- **Client:** Bevy. Builds natively (Metal/Vulkan/DX12) and for the browser (WASM + WebGPU).
- **Transport:** WebTransport (QUIC), so browser and native clients both get unreliable datagrams.

## Layout

```
crates/shared   protocol (replicated components, inputs, messages), movement, weapon rules,
                ballistics, hitboxes, level layout, vehicle physics (Avian). Runs on BOTH
                sides, so client prediction matches the server
crates/server   authoritative server: projectiles, lag-compensated hits, damage, respawns, bots,
                vehicle seats / roadkills / destruction
crates/client   renderer, input, prediction/interpolation, tracers, gun model, HUD,
                vehicle models and timeline switching (you predict the vehicle you drive)
```

## Running

```sh
# 1. Server. Prints a browser URL that includes the certificate digest.
cargo run -p server
cargo run -p server -- --map atoll                       # or narrows (highlands by default)
# The admin page opens in your browser (http://127.0.0.1:5890): bots, tickets, map, restart the round.

# 2a. Native client (as many as you like). Opens the start menu: pick a callsign, server, team
#     and class, then Deploy. Your choices are remembered (~/.config/multigame/settings.json).
cargo run -p client
cargo run -p client -- 10.0.0.5:5888                     # pre-fills the server
cargo run -p client -- --play --name Ace --team ember    # skip the menu

# 2b. Browser client
cd crates/client && trunk serve     # then open the URL the server printed:
                                    # http://localhost:8090/#digest=<HEX>
```

To run a game for other people, see [Hosting a game](#hosting-a-game): one program that serves
the browser client too.

Click the window to capture the mouse. Hold Tab for the scoreboard. Controls: WASD to move, Space to jump, Shift to sprint,
left mouse to fire, right mouse to aim down the sights (a slight zoom; about 2x with the plasma
rifle; the marksman rifle's scope zooms further), R to reload, 1 / 2 or the mouse wheel to switch
weapons (assault, engineer, recon), G to use
your gadget, F to set off your charges (engineer), E to
get in or out of a vehicle, Z (or the middle mouse button) to ping what you're aiming at for your
team, M to switch the minimap between close-up and the whole map, T to switch team, Q to pick your next class, 1-5 to choose where to
respawn, Esc to release the mouse.

**Classes** (pick with Q while dead; applies when you respawn):

| Class    | Weapon         | Gadget (G)                                                       |
|----------|----------------|------------------------------------------------------------------|
| Assault  | Plasma rifle + grenade launcher (2) | Grenades (2)                                |
| Engineer | Carbine + guided launcher (2) | Hold by a vehicle to repair it and load shells; otherwise stick a demolition charge (3) on what you're looking at (a wall, a bridge, a vehicle, the ground). F sets them off; on the ground or a wall they also go off under enemy vehicles |
| Medic    | Carbine        | Hold to heal and hand ammo to the nearest teammate who needs it (or heal yourself, slowly) |
| Recon    | Marksman rifle + SMG (2) | Jetpack (hold G); right mouse zooms; one-shot headshots; the SMG is for close quarters only |

**Rifle or carbine**: the carbine fires faster and kills a little sooner up close, but its shots
weaken past 25 m (to 60% by 55 m); the plasma rifle hits the same at any range.

**Grenade launcher** (assault, press 2): lobs a grenade in an arc (48 m/s, real drop, no
spread, so the same shot always lands in the same place). It bursts on impact, but only once it's
flown 12 m: closer than that it's a dud that just knocks the target (35). A direct hit kills; one
at someone's feet nearly does, a couple of metres off hurts, and past 4.5 m nothing. One round, six
in all, 1.5 s to reload. Aim down its sight for the range ladder: marks below the crosshair for
25, 50, 75 and 100 m. Put the mark for the target's range on the target and the grenade comes down
there (on the level; aim a touch higher at someone above you). Lead moving targets: a 50 m shot
takes about a second. No arc is drawn: reading the range is the skill.

**Guided launcher** (engineer, press 2): fires a slow rocket that follows your crosshair for as
long as you hold the trigger; let go and it flies straight on. One rocket wrecks a buggy, two the
gunship, four the tank. One loaded and three spare (crates and medics restock them).

**Lock-on and flares**: hold the launcher on an enemy aircraft (the gunship, or a Wasp flying more
than 10 m up) for about a second to lock on (the box closes in, then flashes red); firing then
launches a fast homing missile instead (three bring a gunship down). Pilots hear a lock warning,
then a missile alarm, and can drop flares (X): they break every lock, shake off missiles already
fired, and block new locks while they burn, then take 20 s to recharge. A hard turn or flying
behind a hill can also shake a missile.

**Ammo and health**: you carry a loaded magazine and four spares (five for the marksman rifle),
shown as `30 / 120`; reloading uses up the spares. Get more from:

- **Ammo crates** (in the bases and in B, C and D's houses): stand by one to refill your spares and
  grenades / charges. A crate only serves the team holding its point (its band glows their colour).
- **Ammo pouches**: everyone who dies on foot drops one (a small glowing box, there for 20 s) with
  two magazines in it, for anyone.
- **Medics**: holding G next to a teammate heals them and hands them magazines.

Health doesn't come back by itself: **health packs** (white, with a green cross) heal 40 when you
walk over one hurt, and come back after 15 s. A big one on C's roof heals 100 (back after 30 s).
There are packs upstairs in B, C and D's houses, in the trenches and in the ruins.

**Vehicles**: each base has a buggy, a hover tank, a VTOL gunship and two Wasps; two more buggies
sit on the flanks.

**Wasp** (a two-seat skimmer: the rider in front, and a passenger behind who fires their own weapon; both sit down in its open hull): fast, fragile and tricky. It skims about 1.5 m over the ground or
water at any speed, but can only climb and stay high while it's going fast (pull the nose up at
speed and it swaps speed for height; slow down up there and it sinks back). W throttle, S air
brake, the nose follows your mouse (it lags, leans into turns and slides through them without
losing speed), Space boosts (to about 260 km/h; 5 s of it, refilling in about 8 s), A/D dodge sideways. Its rapid-fire gun (explosive rounds with a small splash and a little scatter; about 6 s of steady fire overheats it) is fixed forward: aim by pointing the bike
(the orange ring shows where its rounds will land). Its fairing gives the rider some cover (half damage). One rocket downs it; crashing at speed
hurts. You can capture points from the saddle.

A vehicle someone has used and then left empty blows itself up after a minute (and respawns fresh
at its spawn), wherever it is, so abandoned vehicles don't litter the map. Vehicles nobody has used
yet wait in their base or at their spawn. You score points for helping the team as well as for kills (assists, captures, defending a
point, destroying crewed vehicles, healing, resupplying, repairing): they pop up under the
crosshair, and the Tab scoreboard is sorted by score. In any vehicle, C moves you to its other seat if it's
free (not again for a second and a half). Buggy: the second seat is the gun on its rear deck (a
machine gun: fire in bursts, it overheats). Tank: its rear and top are weak spots (direct hits
there do 1.75x and 1.4x); the turret takes a moment to swing round to where you look, and the
ring on the HUD shows where the gun is pointing now. The driver steers and aims the turret with the mouse, LMB fires the cannon (2.5s
reload, 12 shells; it elevates to about 49 degrees), 2 switches to the coaxial machine gun (for
infantry; it overheats after about 4 s of steady fire, so use bursts) and 1 back, RMB looks through the 3x gun sight; with a gunner in the top hatch. Gunship: W/S/A/D thrust, Space up, Shift down,
it turns to face your view, LMB fires the nose autocannon, which overheats after about 4 s of
steady fire (fire in bursts); it has a tandem cockpit, and the second one in takes the gunner's seat in the nose: six wing missiles (LMB fires one; keep it held to steer it to your crosshair; RMB zooms the nose sight), rearmed on a pad or by an engineer. A pilot alone has only the cannon. An empty gunship falls out of the sky.
Driving anything with a gun, an orange ring shows where its rounds will actually land (traced
from the gun, with drop), which can differ from the crosshair. **Pads** (hexagons in the bases and by B and D) rearm and slowly repair a vehicle parked on one,
if your team holds the point; an engineer can also load shells by hand.

**Maps** (the server picks with `--map`; clients follow it, restarting on the server's map if
they started on another):

- *Highlands* (default): 400 x 400 m of rolling low-poly terrain
  (`crates/shared/maps/highlands.json`), bases about 320 m apart. Described below.
- *Atoll*: one long horseshoe of an island round a lagoon, open to the sea at the top. The
  bases are on the two tips (a hangar, a mast, a bunker each), about 280 m apart across the
  mouth and 450 m apart on foot. B and D are villages halfway down each arm, and C is at the
  bottom of the horseshoe between two prefab huts: on foot the points are a line (A, B, C, D,
  E), 140-150 m apart. A shallow reef you can wade crosses the lagoon from B to D, by way of a
  rocky islet, between low grassy banks with gaps: the short way to the other side's village,
  in view of C. Hover vehicles skim the lagoon and the mouth; deep water is a swim. The bases
  are down by the sea (2 m), each behind a 12 m hill on the side facing the other, so neither
  can be seen from the other. The arms climb to the villages (9 m; the reef ramps up out of the
  lagoon to them) and run on as a ridge with bluffs down to the water, round to the big hill at
  the bottom: C is on its lagoon side at 12 m, with the top (14 m) on the headland behind.
  Each base has a tank, two buggies, a gunship and three Wasps; there's a buggy and two Wasps
  at each village and two Wasps at C. Mirrored left to right.
- *Narrows*: a long dumbbell of land in the sea, the two bases on round headlands at the ends
  and a narrow middle cut by two rivers. Built from some multiplayer map design rules: an
  oblong layout so a front line forms (points in a zig-zag line, B and D each a depot, C a
  walled house in the middle under a mast); three lanes (high rocky ground in the north for
  infantry, a road and the town in the centre, open coast with hangars in the south for
  vehicles); the rivers as chokepoints (two bridges and a ford each), with loops round every
  objective. C's town and B's and D's depots stand on hills (C highest, about 6 m up), so
  the rivers are valleys between them: you cross a bridge and climb to the next point.
  Mirrored left to right.

**Conquest**: two teams, Cobalt (blue) and Ember (orange), and five control points. A and E are
the teams' bases and can't be captured; B, C (the central tower, ground or roof) and D start
neutral. Stand in a point's ring to capture it (faster with more teammates; equal numbers of both
teams freeze it). An enemy point has to be neutralised first. Every death costs your team a
ticket. Hold two of B, C and D and the enemy bleeds a ticket every 3.5 s; hold all three and they
bleed one a second. First team to zero loses (rounds run about 8 minutes); a new round starts 18
seconds later, once the loser's flagship has come down and you've seen the results (150 tickets each by default). You respawn at any point your team holds,
unless enemies are in its ring (then the nearest safe one), with two seconds of spawn protection
that ends when you fire. No friendly fire.

**The map** (Highlands): bases at the west and east ends, and three objectives down the middle:
C in the centre, and B and D staggered 25 m towards one team each (B is a little nearer Cobalt,
D nearer Ember), so each side has a point to hold and one to push for. The map is
point-symmetric: turned half round, Cobalt's side is Ember's. Every objective is a two-storey house inside a
walled compound: doorways, windows to shoot through, stairs to the first floor and the roof (the
flag flies up there, and the capture zone covers every floor), and a perimeter wall with gates,
firing slots and collapsed stretches to vault. B and D each sit on a low rise with boulders
round them; C, in the centre, is linked to them by trenches, with a container yard, a hab and
rocks on its approaches for cover. Further out are bigger buildings: a drive-through hangar and a
warehouse with a mezzanine on each team's flank, a comms mast to climb for the best (and most
exposed) view, a pillbox on the rise in front of B and D, a checkpoint on the road into each,
and ruined buildings. A river runs between each base and the middle: on foot you
cross at its bridges (the centre lane and the roads) or wade the shallow fords (north and south
lanes). Fall in and you swim: slowly, gun stowed, with six seconds of air before you drown.
Hover vehicles skim straight over. Ridges split each side into north, centre and south lanes, with gaps to switch
between them, and roads lead from the bases out to the flanks. Edit it with the map editor
(`cargo run -p editor`, see `crates/editor/README.md`).

**The building set** (`shared/src/level.rs`, for any map): house, compound, hab (one-storey
prefab), depot (warehouse: shelving, a mezzanine), hangar (vehicles drive through; catwalks),
containers (a yard of shipping containers, some open-ended, some stacked, with crates to climb
on), gatehouse (a checkpoint over a road), mast (a stair winding up to a lookout), pillbox, plus
the tower, bunker, walls, sandbags, ruins and rocks. Any of them can be turned (`rot`, in quarter
turns) and built `ruined`. They're built to some rules from level-design research (Hullett and
Whitehead's FPS design patterns; Güttler and Johansson on where teams collide; designing for
destruction in Red Faction and Battlefield): at least two ways into anything you can go inside,
short sightlines indoors and long ones outside, height that costs you cover, doors too narrow
for vehicles except where they're meant to go, walls that break down into waist-high stubs
rather than nothing, and one shape and colour per kind so each is a landmark.

**Hover buggy** (four around the map): E near one to drive, or to ride as gunner if someone's
already driving. Driving: W/S throttle, A/D steer, Shift boost, Space hop, mouse orbits the chase
camera. Gunners stand on the back deck and shoot. Buggies can be shot to pieces (killing whoever's
inside) and respawn 12s later; driving into people at speed kills them; you can stand on a
buggy's roof and get carried along.

### Training bots

Nobody to play with? The server can add bots:

```sh
cargo run -p server -- --bots 8 --bots-shoot       # a 4v4 conquest match, mixed classes
cargo run -p server -- --bots 4                    # bots that capture points but don't shoot
cargo run -p server -- --bots 4 --bots-shoot       # ...and shoot back
cargo run -p server -- --bots 3 --bots-move strafe # shooting range: steady side-to-side strafing
cargo run -p server -- --bots 8 --bots-shoot --bot-skill 2   # easier bots (1 to 5; 3 is the default)
```

Bots find their way round the whole level (over bridges, through doors, up stairs to roofs and
catwalks), fight from cover, flank by routes out of the objective's sight, and hold posts by the
points they defend. They make human mistakes: slow to react at low skill, first shots a little
wide, a flinch when hit. Ping "attack" or "defend" on a point and the bots on your team nearby go
there for half a minute; they ping their own objectives too, so you can see what they're up to.

They go about in squads of three, and one or two of them follow you: they keep up, watch your back,
get in when you drive, turn on whoever shoots you, and (medics and engineers) patch you or your
vehicle up. Ping the ground to send them there, an enemy to point it out, or a point to attack or
defend it. Join late and they'll come to you as they respawn; do nothing for 40 seconds and they
get on with the match.

### The admin page

Starting the server from a terminal opens **http://127.0.0.1:5890** in your browser (`--no-open`
not to). It shows the match (tickets, points, players and
their scores) and changes things without a restart: how many bots (added or taken away straight
away, keeping the teams even), their skill, whether they shoot, how they play, the tickets (from
the next round, or restart the round with them). It can restart the round, and switch the map:
the server restarts itself on the new one (same terminal, same settings), and connected players
follow by themselves (the native client restarts on that map, the browser reloads). It also shows
the links to join and the command line that starts the server as it is now.

It only listens on this machine. To manage it from another one, give it a password:
`--admin-bind 0.0.0.0 --admin-token <secret>` (the page asks for it). `--admin-port 0` turns it
off.

### Hosting a game

`scripts/package.sh` builds one program to deploy, `target/package/multigame-server`: the server
with the browser client built into it. Players need nothing else, only a browser with WebGPU
and WebTransport (e.g. a recent Chrome or Edge) or the native client. The page is
served on TCP 8090 (`--web-port`) and the game runs on UDP 5888 (`--port`), so open both on the
firewall or router.

```sh
scripts/package.sh                                        # build it (a few minutes)
TARGET=x86_64-unknown-linux-gnu scripts/package.sh        # for a Linux server (needs that target and linker)

# On a LAN: the server makes its own certificate.
./multigame-server --bots 12 --bots-shoot
#   this machine:  http://localhost:8090/
#   everyone else: https://192.168.1.20:8090/   (it prints its address; the browser warns about
#                  the certificate once: "Advanced", then "Proceed")

# Over the internet: a real certificate for a domain pointing at the server (e.g. Let's Encrypt:
# `certbot certonly --standalone -d game.example.com`), used for the page and the game alike.
./multigame-server --tls-cert /etc/letsencrypt/live/game.example.com/fullchain.pem \
                   --tls-key  /etc/letsencrypt/live/game.example.com/privkey.pem \
                   --public-host game.example.com
#   players: https://game.example.com:8090/
```

Browsers only run the game from `localhost` or an `https://` page, so the server answers both on
one port: plain HTTP for this machine, HTTPS for everyone else (anyone else asking for `http://`
is sent to `https://`). The page fills in how to join (the game port, the certificate's digest if
it's self-signed, the map), so the address is all players need; in the start menu the server is
already filled in. A self-signed certificate lasts 13 days before the server makes a new one (and
players see the warning again); restart the server after renewing a real one. The native client
joins either kind: type the server (`192.168.1.20:5888` or `game.example.com:5888`) in its start
menu, or give its IP and port on the command line.

In development the server only serves the page when given one (`--web-dir dist`, a `trunk
build` output); otherwise `trunk serve` does, as above.

`cargo run -p server -- --help` and `cargo run -p client -- --help` list every option.

### Tests

```sh
cargo test -p shared        # movement, collision, weapon timing, hitboxes
cargo test -p server        # gameplay simulation tests: real server logic, no network, ~1s
scripts/e2e.sh all          # real network + headless scripted clients (hits, vehicle, destroy, heavy)
```

### Developer tools

- **Dev API** (debug server builds, `127.0.0.1:5899`): `GET /state`, `GET /events?since=N`,
  `POST /cmd` to teleport, damage, seat players, spawn bots and vehicles, or drive a bot.
- **Event log**: `--events target/dev/events.jsonl` writes every gameplay event as a JSON line.
- **Headless clients**: `client --headless --script driver|gunner|attacker|autofire`.
- **Screenshots**: `scripts/shot.sh out.png 6 [client args]` (server + bots + client; renders offscreen with the window hidden). Stage scenes through the dev API with `STAGE=...`; see the script header.
- The server prints a `READY ...` line when listening, and `--exit-after <secs>` on both binaries
  makes bounded runs easy.

See CLAUDE.md for how these fit together.

### Notes

- The server's self-signed certificate is kept in `target/dev-cert` and reused for 13 days
  (browsers accept at most 14), so the browser URL stays the same across restarts. Browsers only
  trust it through the `#digest=` in the URL.
- To play from another machine on your LAN, start the server with
  `cargo run -p server -- --sans 192.168.x.y`, then open
  `http://<your-ip>:8090/#digest=...&server=192.168.x.y:5888` (and set `addresses` in
  `crates/client/Trunk.toml` to `0.0.0.0`).
- Auth is dev-only (a zero netcode key with client-chosen ids). It gets replaced with connect
  tokens from a backend before anything goes public.

## Roadmap

1. **Netcode skeleton** ✅ Players walk and jump around a blocky arena, with prediction and interpolation.
2. **One gun, one class** ✅ Plasma rifle with real projectiles (travel time, slight drop), server
   hit registration with lag compensation, headshots, health, a kill feed, respawning away from
   enemies, and training bots.
3. **First vehicle** ✅ Hover buggy on Avian physics: driver and gunner seats, getting in and
   out, the driver predicts it (lightyear timeline switching), riding on roofs, roadkills, damage,
   explosions and respawning.
4. **Conquest** ✅ Two teams, five control points (two uncapturable bases), capturing and
   contesting, tickets and bleed, rounds, choosing where to respawn, team switching, no friendly
   fire, and bots that play the objective.
5. **Classes, heavy vehicles, a real map** ✅
   - 5a: four classes with data-driven weapons; grenades, mines, repairing, healing, jetpack.
   - 5b: hover tank with a turret and cannon (splash damage).
   - 5c: VTOL gunship with an arcade flight model and autocannon; crashes; lag compensation
     for shots at vehicles.
   - 5d: a 400 m heightmap map loaded from a data file, shared by server and client.
6. **Playable with friends** (in progress)
   - ✅ Sound: synthesised effects (no asset files) for guns, explosions, hits, reloads, gadgets,
     captures and rounds, with spatial audio and looping vehicle engines and jetpack.
   - ✅ Start menu (callsign, server, team, class, volume, mouse sensitivity), remembered
     settings, player names everywhere, bot callsigns, Tab scoreboard.
   - ✅ Models: our own low-poly hard-surface vehicles, guns and an animated soldier, made by
     Blender scripts in `art/` (`scripts/build-art.sh`).
   - ✅ Map editor (egui + 3D view): edit points, vehicles, structures and terrain features
     (ridges, trenches, plateaus, roads); sightline-exposure overlay; one-click bot playtests with
     death and traffic heatmaps. Highlands redesigned with it (lanes, loops, safe spawns).
   - ✅ Water: rivers with bridges and fords, ponds, and the sea; swimming, and drowning.
   - ✅ Destruction and blasts: explosions throw people and vehicles about; walls, houses' walls,
     compounds, crates, sandbags and bridges are built from pieces that blasts knock out (a tank
     shell makes a hole, two grenades do, a charge breaches a wall or drops a bridge into the
     river). Everything's rebuilt for the next round.
   - ✅ Limited ammo and resupplying: spare magazines, ammo crates, dropped pouches, medics
     handing out ammo; health packs; tank shells and an overheating autocannon, with rearm pads
     and engineers. Bots go and resupply.
   - ✅ The Wasp: a two-seat skimmer that has to keep its speed up to stay high.
   - ✅ Minimap (turns with you; M for the whole map) and pings: spot enemies and vehicles, mark
     points to attack or defend, or just "here". Bots spot the enemies they fight.
   - ✅ The engineer's guided launcher (steer the rocket while you hold the trigger), with weapon
     switching. Engineer bots use it on vehicles.
   - ✅ A graphics pass without more polygons: sky and ground ambient light and a colour grade;
     detailed terrain (grass patches, damp banks, contact shadows round buildings); panel seams
     and rim light on vehicles, guns and soldiers; shadows and team-coloured glow under vehicles;
     dust, scorch marks and flashes of light; SMAA.
   - ✅ More maps, in other shapes than a square: Atoll (a horseshoe island round a lagoon) and
     Narrows (a dumbbell of land with three lanes and river chokepoints). `--map` on the server.
   - Hosting: a public server with a real certificate, and the browser build on the web.
   - Tuning from real play.
