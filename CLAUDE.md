# Multigame: notes for agents

A low-poly sci-fi combined-arms shooter (classes, vehicles, conquest). All Rust: Bevy 0.20 +
lightyear 0.31 (networking) + Avian 0.8 (vehicle physics). Server-authoritative; the client builds
natively and for the browser (WASM + WebGPU). Solo hobby project. See README.md for the roadmap.

## Layout

- `crates/shared`: everything both sides simulate: protocol (`protocol.rs`), character movement
  (`movement.rs`), weapon/ballistics/hitboxes (`weapon.rs`), vehicles (`vehicle.rs`), level
  (`level.rs`), conquest rules (`conquest.rs`), classes and gadgets (`classes.rs`), resupply
  rules and the map's crates / health packs / pads (`supply.rs`), the map file
  loader (`map.rs`, data in `crates/shared/maps/highlands.json`) and the terrain heightfield
  (`terrain.rs`). Weapons and vehicles are data: `WeaponKind::spec`, `ShotKind::spec`,
  `Vehicle::spec`. Client prediction only works if this code is identical on both sides, so gameplay
  rules that affect movement or firing go here, never only in the client or server.
- `crates/editor`: the map editor (egui + Bevy 3D view); see `crates/editor/README.md`. It builds
  maps with the game's own code via the `*_in` / `Grid::build` / `build_blocks` functions, which
  take a `MapDef` (the game uses the cached globals: `terrain::grid()`, `level::blocks()`,
  `conquest::points()`). `shared::analysis` has the sightline-exposure calculation.
- `crates/server`: library `game_server` (gameplay: `combat.rs` (shots, explosions, damage),
  `vehicles.rs`, `conquest.rs`, `gadgets.rs`, `supplies.rs`, `bots.rs`, `events.rs`,
  plus `sim.rs` test harness and `devapi.rs`) and the `server` binary (`main.rs`: networking, flags).
- `crates/client`: simulation plugins (`net.rs`, `player::PlayerPlugin`, `vehicles::VehiclesPlugin`,
  `testing.rs`) and presentation plugins (`world.rs`, `hud.rs`, `combat.rs`, `sound.rs`, `menu.rs`,
  `*ViewPlugin`). Headless mode uses only the first group, so anything needing assets, meshes,
  audio or a window must stay in a view plugin. `settings.rs` is the player's saved settings.
- **Client states**: `GameState::Menu` (start menu; not connected) then `Playing` (connects on
  entering it; the HUD spawns then). `--headless`, `--script`, `--screenshot` and `--play` skip the
  menu; `--menu` forces it; `--script menu` fills it in and deploys. Gameplay input systems run
  only in `Playing`.
- **Models**: made by Blender Python scripts in `art/` (see `art/README.md`), built with
  `scripts/build-art.sh` (`PREVIEW=1` renders PNGs to `target/art-preview/` to check the look
  without the game). The `.glb`s are committed in `crates/client/src/models/` and embedded
  (`models.rs`). Vehicle models are built from the Rust specs (dumped by `shared`'s `dump_specs`
  example), so rebuild the art after changing a vehicle's size, seats or gun pivot. Remote players
  are animated in `soldier.rs` from their movement, look, seat and health.
- **HUD** (`client/src/hud/`): `style.rs` has the look (Rajdhani font embedded from `fonts/`,
  colours, `plate`/`bar`/`keycap` helpers, `UiScale` from window height); one module per panel
  (`vitals`, `weapon`, `vehicle`, `reticle` arcs drawn with conic `BorderGradient`s, `conquest`,
  `screens`, `markers`, `minimap` (a picture of the map drawn at startup), `pings`). Several
  systems mutate `Node`/`BackgroundColor`/`UiTransform`: overlapping queries panic at startup
  (B0001), so use `Without<>` filters or a `ParamSet`. `hud::tests` builds every HUD system, so
  `cargo test -p client` catches that.
- **Pings**: the client works out what's under the crosshair (`hud/pings.rs`) and sends a
  `PingRequest`; the server (`pings.rs`) rate-limits it and sends `PingPlaced` to that team's
  players only. Bots queue spots in `PingQueue`. Events: `pinged`.
- **Scenery look** (client, cosmetic only): `sky.rs` (a sky dome with its own shader `sky.wesl`
  following the camera: gradient, sun where the `DirectionalLight` is (`world::SUN`), clouds; and
  three rings of low-poly mountains beyond the map edge; the fog is the sky's `HORIZON` colour),
  `block.rs` (the blocks' material: `block.wesl` adds worn edges, grime and panels / bands / rock
  per palette entry, worked out from the cube's UVs per pixel so all blocks share one mesh),
  `dressing.rs` (boulder meshes for rock blocks; caps, rebar, masts and rubble on structures; door
  and window frames from `level::openings()`). (Ground cover, grass then pebbles and shrubs, was
  tried and taken out: it didn't look good.) Anything drawn
  over a block must stay inside its box (or a few cm proud): collision and shots use the boxes.
  Don't use Bevy's `VisibilityRange` on these: with it the meshes only reached the depth prepass.
- **Pipeline warm-up** (`warmup.rs`): on macOS and in the browser Bevy compiles GPU pipelines
  synchronously the first time they're needed, which hitches badly with a cold shader cache. So
  every new material gets an invisible speck in front of the camera for a few frames, and the UI
  gradient pipeline is used once at startup. A new kind of thing drawn (a new vertex layout, a new
  material type, a new UI feature) may need adding there; `bench.sh` shows late pipelines.
- **Sound**: write a `sound::PlaySfx` message (`PlaySfx::at(Sfx::X, pos)` for spatial,
  `PlaySfx::local` for "about you"). All sounds are synthesised in `sound.rs` (tests check they're
  audible, don't clip, decode, and that loops are seamless). Screenshot mode is muted. Spatial
  falloff is inverse-square beyond `Sfx::range()`.
- **Names**: `PlayerName` is replicated; the client sends `SetName` once joined, and the server
  (`names.rs`) sanitises it (`shared::protocol::sanitize_name`) and makes it unique. Bots get
  callsigns like "Kestrel (bot)". Events still identify players by `peer` ("client:N"/"bot:N").

## Testing: pick the fastest that covers the change

1. `cargo test -p shared`: pure movement/weapon/geometry functions. Milliseconds.
2. `cargo test -p server`: **simulation tests** (`crates/server/tests/sim.rs`) on the real server
   game logic and physics, no network, one `sim.step()` = one 64 Hz tick, ~1s for the whole file.
   Use `Sim` for any gameplay rule: spawn players, `set_input`/`hold`/`interact`, `aim_at`, assert on
   components or `sim.events_where(...)`. Add a test here for every gameplay change.
3. `scripts/e2e.sh [hits|vehicle|destroy|heavy|menu|all]`: real server + headless scripted clients over the
   network (~30-50s each, no windows, port 5988). Needed only for prediction, interpolation,
   lag compensation, timeline switching. Exits non-zero on failure; logs and `events.jsonl` in
   `target/e2e/<mode>/`.

4. `cargo run -p server --bin balance [-- --matches N --tune key=value ...]`: balance runs. Many
   bot matches simulated in-process (the real server logic, no network, ~200x real time: 24
   matches in about a minute), reported as averages with error bars and compared with the
   previous run (`*` marks changes bigger than the noise). Per class K/D, per weapon kill share
   and range, vehicle use and losses, win rates. Matches are seeded (`--seed`), so a run with a
   `--tune` override (e.g. `shot.smg.body_damage=10`, `weapon.marksman.fire_interval=28`; see
   `shared::tuning`) plays the same matches as the baseline until the change matters. Use it for
   balance changes. Output and logs (for the editor's heatmaps) in `target/balance/`.

5. `scripts/playtest.sh [secs] [bots]`: a real bot match over the network (default 5 min, 16
   bots) with a report: kills by cause and distance, captures over time, life lengths and spawn
   deaths, vehicle use, tick rate. Slower and one sample, but it includes the clients.

6. `scripts/bench.sh [secs] [bots]` (`PROFILE=release` for an optimised build): rendering
   benchmark. The client (`--bench`) flies a fixed loop round the middle of the map, offscreen
   and uncapped, against a server full of bots, and reports frame times (avg, p50/p95/p99, max),
   compared with the previous run. Use it before and after rendering changes. It also lists
   hitches (> 50 ms frames) and "late pipelines" (GPU pipelines first compiled after loading).
   `CLIENT_ARGS='--script launcher --class engineer'` measures a first-person view instead;
   `STAGE='...'` runs dev API calls mid-run (dev builds only: release has no dev API).

Run `cargo clippy --workspace --all-targets` (should be clean) and
`cargo build -p client --target wasm32-unknown-unknown` (the browser build) before finishing.

## Running and poking a live server

```sh
cargo run -p server -- --bots 3 --events target/dev/events.jsonl   # --help for all flags
cargo run -p client -- --headless --script autofire --exit-after 20
```

- The server prints one line `READY port=... dev_api=... digest=... url=...` when it's listening.
  Wait for that instead of sleeping. `--exit-after <secs>` for bounded runs; `--port` to avoid
  clashing with a server the user is running (default 5888).
- **Dev API** (debug builds, 127.0.0.1:5899): `curl localhost:5899/state` (players, vehicles,
  clients), `curl 'localhost:5899/events?since=N'`, and `curl -XPOST localhost:5899/cmd -d '{"cmd":...}'`
  with `teleport`, `set_health`, `kill`, `set_hull`, `seat`, `unseat`, `spawn_bot`, `spawn_vehicle`,
  `despawn`, `input` (drive a bot), `clear_input`, `set_team`, `set_class`, `set_tickets`, `explode`,
  `set_point`, `set_ammo`. `/state` also has `map.test_range`. Ids are the `id` fields from `/state`. See the
  doc comment on `run_command` in `devapi.rs`.
- **Events**: `--events <file>` writes JSON lines (`{"seq","tick","type",...}`; types in
  `events.rs`). Prefer asserting on these (with `jq`) over grepping logs. Logs have no colour codes
  when not on a terminal.
- **Client test scripts** (debug builds): `--script driver|gunner|attacker|tank|pilot|biker|autofire|launcher|lobber|pinger|menu`
  and `--class <name>`, with or
  without `--headless`. `--team cobalt|ember` asks for a team (otherwise auto-balanced). The
  scripts' navigation is naive (straight lines, sidestep when stuck); the compounds round the objectives
  (walls, houses) are the usual obstacle.
- **Saved settings**: a real client saves to `~/.config/multigame/settings.json` on Deploy.
  Scripted and headless runs never read or write it, so tests don't clobber the player's settings.
- **Screenshots** (works from the agent shell): `scripts/shot.sh <out.png> <secs> [client args]`
  starts a server with bots and a client, saves a PNG and exits; then look at it with the Read
  tool. `--look yaw,pitch` (degrees; 90,0 faces -X) holds the camera on a view. Stage a scene with `STAGE='source scripts/shot-lib.sh; ready; api ...'` (helpers: `me`,
  `vid Tank`, `ready`, `fwd d side`; see the script headers). `--screenshot` renders the camera and
  HUD into an offscreen image with the window hidden: capturing the window itself gives black
  images whenever macOS considers it occluded (another app in front, display asleep). Judge
  screenshots by looking at them, not by reading raw PNG bytes (rows are filtered, so naive pixel
  reads come out as zeros).
- Browser client: `cd crates/client && trunk serve` (port 8090; the user has something else on
  8080), then the `url=` from the READY line. The dev certificate is kept in `target/dev-cert` and
  reused for 13 days, so that URL is stable across server restarts.

## Gotchas

- **Two `Position` types.** `shared::protocol::Position` is a player's feet position (our own
  character controller). Avian's `Position`/`Rotation` are rigid bodies (vehicles). Import Avian as
  `use avian3d::prelude as av;` and write `av::Position`.
- **lightyear's API changes between versions.** Its source and examples (`examples/`,
  `simple_box`, `fps`, `avian_3d`, `timeline_switch`) are the docs for 0.31; check them, don't trust
  memory. The library crate is named `game_server` because `server` clashes with
  `lightyear::prelude::server`.
- **Timelines.** The local player is predicted; other players are interpolated (~135 ms in the
  past). A vehicle is interpolated except on its driver's client, which switches it to predicted
  with `TimelineSwitch` (`client/src/vehicles.rs`). Code in `FixedUpdate` on the client must only
  touch predicted entities, and must cope with rollback (re-running ticks). Spawn cosmetic
  effects only when `Option<Res<Rollback>>` is `None`.
- **Server-driven players.** Bots, simulation-test players and dev API `input` players have an
  `ActionState<PlayerInput>` but no input buffer, so lightyear leaves it alone and our code writes
  it (`bots.rs`, `ScriptedInput`).
- **Unfocused windows.** The client uses `WinitSettings::continuous()`. Without it, unfocused
  windows are throttled and the server logs `server_late_input_mismatch`.
- **The ground isn't at y = 0.** Use `shared::terrain::height(x, z)` / `height_at(p)`; never assume
  a flat floor. In tests use `shared::map::test_range()` (flat, empty, ~35 m radius) and positions
  relative to `points()` (e.g. the tower is at point C). The terrain only uses arithmetic so
  native and WASM agree exactly; keep it that way (no trig in anything prediction depends on).
- **Yaw convention**: forward is `(-sin yaw, 0, -cos yaw)` (yaw 0 faces -Z), so the yaw towards
  direction `d` is `(-d.x).atan2(-d.z)`. `level::yaw_towards_center` has a test for it.
- **Stairs**: movement steps you up onto anything at most `movement::STEP_UP` (0.55 m) high, so
  houses' 0.4 m stairs are walked, not jumped. Higher ledges (1.1 m sandbags) need a jump.
- **Water**: `river` / `lake` features and the terrain's `sea_level` give the grid a water surface
  (`Grid::water_level`, `terrain::is_swimming`). Deeper than `SWIM_DEPTH` you swim (movement.rs:
  float, slow, no shooting) and the server's `Breath` runs down (6 s) until you drown
  (`KillCause::Drowned`). Shots and sight stop at the surface (`level_hit`, `can_see`). Hover pads
  push off water. Bots path round deep water with a flow field (`bots.rs`, `nav()`), lining up
  with bridges before stepping on. Drawing: `terrain::water_surface` is one continuous sheet (shared with the editor);
  the client renders it with a custom material (`water.rs` + `water.wesl`: GPU waves, flat
  facets, colour and foam from the depth prepass, which the game camera has for this).
- **Maps** (`crates/shared/maps/*.json`): terrain settings (with `symmetry` so both teams get the
  same hills), `features` (ridge / trench / plateau / road / river / lake), points, vehicles, structures
  (the building set: house / compound / hab / depot / hangar / containers / gatehouse / mast /
  pillbox / tower / bunker / wall / sandbags; and ruin / rocks / bridge), crates, test range.
  Buildings are built about the origin with the `Kit` in `level.rs` (walls with openings, steps,
  slabs), then turned (`rot`, quarter turns: a mirror image is `rot + 2`) and put in place;
  `ruined` wrecks them (`wreck`). Default sizes are `StructureJson::size`; `extent()` is the
  turned size. `level::tests` walks a player up the mast, catwalks and roofs: keep those passing
  when changing a building's stairs. Edit with the editor, or
  by hand (one entry per line); `map::parse` validates. After changing the map, run the sim tests
  (they use the test range, and the house and sandbags at point C) and `scripts/playtest.sh` or the
  balance tool. Keep Highlands point-symmetric ((x, z) -> (-x, -z) swaps the teams): every
  structure, feature, supply and vehicle has its mirror (only the test range doesn't), and a
  mirrored structure has the same `seed` and `rot + 2` (ruins and rocks too).
  `level::tests::the_level_is_point_symmetric` checks every block (a copy with a different seed,
  or not turned, once made Ember win three times as often). Beyond the
  test range the ground isn't flat: place things there at `terrain::height_at`.
- **The map is big (400 m).** End-to-end scenarios are staged with the dev API (teleporting
  players into place) rather than having scripted clients walk across it.
- **Scripted clients press E once, then wait** a second: seating comes back from the server a few
  ticks later, and a second press undoes the first.
- **Explosions** go through `combat::Explosions` (falloff damage with a line-of-sight check, plus the
  client effect). Direct hits are separate `Damage`s, and the hit thing is excluded from the splash.
- **Abandoned vehicles** (`vehicles::self_destruct_abandoned`): once used, a vehicle left empty
  for `ABANDONED_SECS` (60) blows up (through the normal damage path, so it respawns), wherever it
  is. Untouched ones wait in a base (`BASE_RADIUS`) or at their spawn. Long sim tests that seat
  and then unseat someone will see it.
- **Crash damage is for aircraft only** (gunship and Wasp); ground vehicles bump off walls. It's
  the change in velocity per tick, so tests that place a moving vehicle also set its
  `vehicles::LastVelocity`.
- **The Wasp** (`Vehicle::Bike`): one seat (`VehicleSpec::seats` is a list; `has_seat`), a fixed
  forward gun (`GunSpec::fixed`), and its own flight model (`vehicle::fly_bike`): a cushion over
  ground/water, lift that needs forward speed, a "wing" that swings its motion round to the nose
  at speed, low sideways grip, and boost / dodge in the predicted `BikeState`. Steering turns the
  heading about the vertical separately from pitch and bank (one rotation from nose to view tips
  the nose on big turns). `--script biker` flies one for screenshots.
- **Spawning**: you can't spawn at a point with enemies in its zone (`PointState::attacked`,
  `conquest::spawnable`); a choice you can't have falls back to your nearest spawnable point.
  Respawning gives a `SpawnShield` (2 s, ends when you fire). In sim tests that kill the same
  player twice, step past `SPAWN_SHIELD_TICKS` in between.
- **Bots** (`bots.rs`): roles rotate every 45 s (assault / flank / defend), field of view and a
  reaction delay, turn-rate-limited aim, per-weapon lead, gadgets, and driving/flying vehicles.
  `/state` shows each bot's `brain` (role, goal, engaged, ride) for debugging. On foot they head
  straight for the goal and detour at an angle when not getting closer; after a few detours
  without progress (boxed in a building) they back out and go round. Flankers route via a
  building beside their line (`flank_via`); half the defenders hold a post in a pillbox or hab
  near a quiet point (`defend_post`); drivers steer round blocks with feelers (`steer_clear`).
  Of two points about as far away, a bot prefers the one nearer home (`home_bias`): picking the
  first in the list once sent both teams to B. Bots alternate
  teams by index, so anything about how one plays (which way it dodges or goes round, where it
  starts) comes from `Bot::mate` (`index / 2`), never the index's parity: that once made Cobalt
  win twice as often.
- **Teams everywhere.** Every player has a `Team`. Damage, roadkills and vehicle boarding check
  it (no friendly fire, no boarding enemy-occupied vehicles). In sim tests use
  `spawn_player_on(team, pos)` when it matters who's on which side.
- **Destruction**: destructible blocks (walls, house walls, compounds, crates, sandbags, ruins,
  bridges; not towers, bunkers, rocks or house floors) are chopped into pieces of at most 3 m with
  a `toughness`. What's been destroyed is `level::Rubble` (a bitset on the match entity,
  replicated): pass it to `step_player`, `level_hit` and `collides_with_level` (`NO_RUBBLE` where
  it doesn't matter, e.g. spawn spots or the editor). The server wears blocks down in
  `combat::wreck` (with `BlockHealth`); pieces resting only on a destroyed one come down too.
  Colliders follow it (`vehicle::sync_level_colliders`), and the client hides pieces and throws
  debris (`world.rs`). Bots' water nav is rebuilt when a bridge deck goes. A new round clears it.
  Dev API: `explode {at, wreck?, push?, damage?, by?}`; `/state` has `rubble` (pieces down).
- **Blasts push**: `Explosion::push` shoves players (velocity, with some lift) and vehicles (an
  impulse at the nearest point, so they tip). In the air with no keys held you keep your momentum.
- **Charges** (engineer, `gadgets.rs`): G sticks one on what you look at within reach (ground,
  block or vehicle; it rides along on a vehicle and is lost with its block), F (`detonate`) sets
  off your armed ones, and ones not on a vehicle also go off under enemy-crewed vehicles.
- **Ammo is limited.** `Weapon` has `ammo` (magazine) and `reserve` (spares, `spec.spare`
  magazines at most); a reload only draws on `reserve`. Tank shells are `VehicleWeapon::ammo`
  (`GunSpec::magazine`, 0 = unlimited); the autocannon overheats instead (`heat_per_shot`,
  `HEAT_MAX`). Resupply (`shared::supply` rules, server `supplies.rs`): ammo crates and pads from
  the map's `supplies` serve the team holding the nearest point; health packs are for anyone
  (taken ones are bits in the replicated `SupplyState` on the match entity); dropped `AmmoPouch`es;
  medics hand out magazines and engineers load shells (`gadgets.rs`). In sim tests that fire a
  lot, top the shooter up (`Weapon::reserve`) or use the dev API's `set_ammo` in e2e scripts.
  Events: `resupplied` (crate / medic magazines), `picked_up` (health packs, pouches).
- **Two weapons** (assault: grenade launcher; engineer: guided launcher; recon: SMG):
  `Weapon` is always the one in your hands; `Loadout` holds the
  other. `PlayerInput::slot` asks for one, `weapon::step_loadout` swaps them (predicted, takes
  `SWITCH_TICKS`). Resupply goes through `Loadout::give_magazines` so both get refilled.
- **Launched grenades** (`ShotKind::Grenade`): an ordinary projectile with drop, plus
  `ShotSpec::arm_distance` (no explosion and `DUD_DAMAGE` before it). The sight's range marks
  (`hud/reticle.rs`) use `weapon::lob_angle`, which is exact for the tick-by-tick flight (a
  smooth-arc formula lands short); `weapon::tests` checks the marks against a flown grenade.
- **Guided rockets**: a `Projectile` with `guided` set turns towards where its shooter is aiming
  (`combat::guide_rockets`, `weapon::steer_rocket`) while they hold the trigger with the launcher
  out. Being steered, they can't be extrapolated like other shots, so they're replicated
  (`RocketMarker` + `Position`) and the client draws those (`combat.rs`), not a tracer.
  `--script launcher` fires and steers them, for screenshots (or, with an enemy aircraft about,
  locks onto it and fires missiles).
- **Lock-on and flares** (`shared::lockon`): the server builds each launcher player's `LockOn`
  (`combat::update_locks`: enemy-crewed, `lockable`, in range and view, not flaring); firing with
  a full lock spawns a `ShotKind::Missile` with `Projectile::homing` and a `MissileMarker`
  (removed when it loses the target: flares, a turn past `MISSILE_SEEKER_CONE`). Aircraft have
  `Flares` (X, `PlayerInput::flares`; `vehicles::drop_flares`). All server-side and replicated for
  the HUD (`hud/lockon.rs`). Events: `missile_fired`, `missile_lost`, `flares_dropped`.
- **Lag compensation** rewinds players (`PositionHistory`) and vehicles (`PoseHistory`) in
  `combat.rs`, capped at 20 ticks. Explosions aren't rewound.
- Bevy 0.20 specifics that differ from older docs: `On<Add<T>>` observers, `Message`/`MessageWriter`
  (not `Event`/`EventWriter` for buffered events), `BorderRadius` is a `Node` field, `FontSize::Px`.
- **Read network messages in `Update`, not `FixedUpdate`.** Lightyear drops unread messages at the
  end of every frame, and not every frame runs a fixed tick, so a `FixedUpdate` reader silently
  loses some (the log says `Unhandled messages ... Clearing`).
