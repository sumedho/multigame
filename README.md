# Multigame

A low-poly sci-fi combined-arms shooter: classes, vehicles and aircraft on big maps, in the
spirit of the early-2000s large-scale team shooters. Everything is Rust:

- **Server:** headless Bevy + [lightyear](https://github.com/cBournhonesque/lightyear), authoritative, 64 Hz tick, 20 Hz snapshots.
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

# 2a. Native client (as many as you like). Opens the start menu: pick a callsign, server, team
#     and class, then Deploy. Your choices are remembered (~/.config/multigame/settings.json).
cargo run -p client
cargo run -p client -- 10.0.0.5:5888                     # pre-fills the server
cargo run -p client -- --play --name Ace --team ember    # skip the menu

# 2b. Browser client
cd crates/client && trunk serve     # then open the URL the server printed:
                                    # http://localhost:8090/#digest=<HEX>
```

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

**Wasp** (flying bike, one seat): fast, fragile and tricky. It skims about 1.5 m over the ground or
water at any speed, but can only climb and stay high while it's going fast (pull the nose up at
speed and it swaps speed for height; slow down up there and it sinks back). W throttle, S air
brake, the nose follows your mouse (it lags, leans into turns and slides through them without
losing speed), Space boosts (to about 260 km/h; 5 s of it, refilling in about 8 s), A/D dodge sideways. Its rapid-fire gun (explosive rounds with a small splash and a little scatter; about 6 s of steady fire overheats it) is fixed forward: aim by pointing the bike
(the orange ring shows where its rounds will land). Its fairing gives the rider some cover (half damage). One rocket downs it; crashing at speed
hurts. You can capture points from the saddle.

A vehicle someone has used and then left empty blows itself up after a minute (and respawns fresh
at its spawn), wherever it is, so abandoned vehicles don't litter the map. Vehicles nobody has used
yet wait in their base or at their spawn. Tank: the driver steers and aims the turret with the mouse, LMB fires the cannon (2.5s
reload, 12 shells; it elevates to about 49 degrees), 2 switches to the coaxial machine gun (for
infantry; it overheats after about 4 s of steady fire, so use bursts) and 1 back, RMB looks through the 3x gun sight; with a gunner in the top hatch. Gunship: W/S/A/D thrust, Space up, Shift down,
it turns to face your view, LMB fires the nose autocannon, which overheats after about 4 s of
steady fire (fire in bursts); there's a door gunner seat. An empty gunship falls out of the sky.
Driving anything with a gun, an orange ring shows where its rounds will actually land (traced
from the gun, with drop), which can differ from the crosshair. **Pads** (hexagons in the bases and by B and D) rearm and slowly repair a vehicle parked on one,
if your team holds the point; an engineer can also load shells by hand.

**Map**: *Highlands*, 400 x 400 m of rolling low-poly terrain (`crates/shared/maps/highlands.json`),
bases about 320 m apart.

**Conquest**: two teams, Cobalt (blue) and Ember (orange), and five control points. A and E are
the teams' bases and can't be captured; B, C (the central tower, ground or roof) and D start
neutral. Stand in a point's ring to capture it (faster with more teammates; equal numbers of both
teams freeze it). An enemy point has to be neutralised first. Every death costs your team a
ticket. Hold two of B, C and D and the enemy bleeds a ticket every 3 s; hold all three and they
bleed one a second. First team to zero loses (rounds run about 8 minutes); a new round starts 10
seconds later (170 tickets each by default). You respawn at any point your team holds,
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
```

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
   - ✅ The Wasp: a single-seat flying bike that has to keep its speed up to stay high.
   - ✅ Minimap (turns with you; M for the whole map) and pings: spot enemies and vehicles, mark
     points to attack or defend, or just "here". Bots spot the enemies they fight.
   - ✅ The engineer's guided launcher (steer the rocket while you hold the trigger), with weapon
     switching. Engineer bots use it on vehicles.
   - Hosting: a public server with a real certificate, and the browser build on the web.
   - Tuning from real play.
