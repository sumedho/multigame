# Multigame: notes for agents

A low-poly sci-fi combined-arms shooter (classes, vehicles, conquest). All Rust: Bevy 0.20 +
lightyear 0.31 (networking) + Avian 0.8 (vehicle physics). Server-authoritative; the client builds
natively and for the browser (WASM + WebGPU). Solo hobby project. See README.md for the roadmap.

## Layout

- `crates/shared`: everything both sides simulate: protocol (`protocol.rs`), character movement
  (`movement.rs`), weapon/ballistics/hitboxes (`weapon.rs`), vehicles (`vehicle.rs`), level
  (`level.rs`), conquest rules (`conquest.rs`), classes and gadgets (`classes.rs`), resupply
  rules and the map's crates / health packs / pads (`supply.rs`), the map file
  loader (`map.rs`, data in `crates/shared/maps/*.json`: Highlands, Atoll, Narrows) and the terrain heightfield
  (`terrain.rs`). Weapons and vehicles are data: `WeaponKind::spec`, `ShotKind::spec`,
  `Vehicle::spec`. Client prediction only works if this code is identical on both sides, so gameplay
  rules that affect movement or firing go here, never only in the client or server.
- `crates/editor`: the map editor (egui + Bevy 3D view); see `crates/editor/README.md`. It builds
  maps with the game's own code via the `*_in` / `Grid::build` / `build_blocks` functions, which
  take a `MapDef` (the game uses the cached globals: `terrain::grid()`, `level::blocks()`,
  `conquest::points()`). `shared::analysis` has the sightline-exposure calculation.
- `crates/server`: library `game_server` (gameplay: `combat.rs` (projectiles in flight, explosions, damage),
  `shots.rs` (`Shots::fire`: the one way anything fires a projectile), `vehicles.rs`, `conquest.rs`,
  `gadgets.rs`, `supplies.rs`, `bots/`, `events.rs`,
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
  example), so rebuild the art after changing a vehicle's size, seats or gun pivot. Each class has its
  own soldier model on one skeleton (`Models::soldier`; `soldier::change_class` swaps the body), all
  playing the assault's animations. Colour, crevice shading and edge wear are vertex colours. Your
  own hands are a separate model beside the gun (`Models::hands`, one per gun). Grenades, charges,
  rockets, pouches, supplies and flags are `Models::prop`; a `TeamTint` colours their team parts. Remote players
  are animated in `soldier.rs` from their movement, look, seat and health. Every vehicle's
  light lines (`TeamGlow` material) take the colour of the team crewing them and dim when empty
  (`vehicles.rs`, `tint_vehicles`).
- **HUD** (`client/src/hud/`): `style.rs` has the look (Rajdhani font embedded from `fonts/`,
  colours, `plate`/`bar`/`keycap` helpers, `UiScale` from window height); one module per panel
  (`vitals`, `weapon`, `vehicle`, `reticle` arcs drawn with conic `BorderGradient`s, `conquest`,
  `screens`, `markers`, `minimap` (a picture of the map drawn at startup), `pings`). Several
  systems mutate `Node`/`BackgroundColor`/`UiTransform`: overlapping queries panic at startup
  (B0001), so use `Without<>` filters or a `ParamSet`. `hud::tests` builds every HUD system, so
  `cargo test -p client` catches that.
- **Navigation** (`shared/src/nav.rs`): a 1 m grid of everywhere you can stand (ground, floors,
  roofs, catwalks, steps, crate tops), linked by walk / step / jump / drop, built once from the
  intact level (~0.3 s); spots are nudged within their cell to where a whole player fits, and
  doorways are flagged so routes aim through them. Flow fields per control point (plain and
  covered), A* (`NavGrid::path`), a block index for fast line-of-sight, cover spots, posts, and
  a vehicle grid. Its tests are the map checks: everything meant to be reachable is, rooms have
  two ways in (except the pillbox), fields reach every point, posts exist, vehicles get
  everywhere. `sim.rs` walks some routes with the real movement code. Any new building with
  upper floors or narrow ways in should be added to those tests.
- **Pings**: the client works out what's under the crosshair (`hud/pings.rs`) and sends a
  `PingRequest`; the server (`pings.rs`) rate-limits it and sends `PingPlaced` to that team's
  players only. Bots queue spots in `PingQueue`. Events: `pinged`.
- **Scenery look** (client, cosmetic only): `sky.rs` (a sky dome with its own shader `sky.wesl`
  following the camera: gradient, sun where the `DirectionalLight` is (`Look::sun`), clouds; and
  three rings of low-poly mountains beyond the map edge; the fog is the sky's `horizon` colour),
  `block.rs` (the blocks' material: `block.wesl` adds worn edges, grime and panels / bands / rock
  per palette entry, worked out per pixel from each box face's 0..1 UVs and world position),
  `chunks.rs` (the blocks, trim and dressing merged into one mesh per look per 64 m square, about
  200 entities instead of 5,000; `world::show_rubble` rebuilds the chunks a destroyed block was in.
  It didn't change the frame time on an M-series Mac: a profile shows the frame is Bevy's
  scheduling, extraction and the GPU driver, not our code),
  `dressing.rs` (boulder meshes for rock blocks; caps, rebar, masts and rubble on structures; door
  and window frames from `level::openings()`). (Ground cover, grass then pebbles and shrubs, was
  tried and taken out: it didn't look good; `ground.rs` does it per pixel instead.) Anything drawn
  over a block must stay inside its box (or a few cm proud): collision and shots use the boxes.
  **Building details** (`details.rs`): plinths, bands, ribs, downpipes, louvres, lamps, building
  numbers, containers' doors. Each is a thin box on a `Face` of a building (at most `MAX_PROUD`
  off it), belongs to the block it's on so it goes when that does, and keeps clear of openings (a
  test checks all three). One vertex-coloured mesh per square (`Look::Detail`; lamps `Look::Light`).
  A new building kind needs a branch in `building`.
  Don't use Bevy's `VisibilityRange` on these: with it the meshes only reached the depth prepass.
  **Shaders and the browser**: take derivatives (`fwidth`, `dpdx`, implicit-derivative
  `textureSample`) at the top of a fragment shader, never inside a branch on a per-pixel value
  (or in a helper called from one): Chrome's WebGPU rejects them in non-uniform control flow,
  native (naga) doesn't, and one bad shader quits the whole game in the browser. Test a shader
  change in the browser (`scripts/package.sh` then the served page, or `trunk serve`).
- **Each map's look** (`look.rs`): the colours of ground, sky, clouds, sun, ambient light, grade
  and far mountains, picked by map (`of_map`: `SUNSET` on Highlands, `TROPICAL`, a blazing day, on
  Atoll (wide `beach`es, `bare` sandy ground, `clear_water` coloured by its real depth, `islands`
  for mountains), `STORM` on Narrows). Change scenery colours there, not where they're used. Keep the grade's
  contrast low: it works per channel, and too much turned shaded grass emerald and ceilings black.
  What a map has: `glow` (a second horizon colour on the sun's side; `sky.wesl` and
  `sky::horizon_towards` must agree), `planet` (ringed, drawn in the sky shader), `cumulus`
  (`clouds.rs`: modelled clouds, light baked into vertex colours, one mesh), `cloud_shadows`
  (drifting, on the ground only: `ground.wesl`), `craggy` mountains, `haze` (how much distant
  scenery takes the horizon's colour), and one `landmark` on the skyline with a gap in the
  mountains for it (`Landmark::gap`): a crashed ship to the south (`wreck.rs`), a volcano that
  erupts now and then (`volcano.rs`), an orbital tether going up into the clouds (`tether.rs`).
  They're built with `wreck::Hull` / `clouds::Facets`, light baked in.
  **Storm** (`Look::storm`, `storm.rs`): storm clouds in `sky.wesl`, rain (`rain.wesl`: one mesh
  wrapped round the camera by the vertex shader, kept out of buildings by a height picture of the
  roofs), and lightning (`flash`: at most two soft pulses, seconds apart; keep it that way) whose
  thunder the mixer delays by its distance.
  With a low sun keep `flatness` low, or grazing light flips ground triangles between lit and dark.
  Keep the ground clear of the team colours, and a low sun to the north or south (a test checks).
- **Light and materials** (cosmetic, no extra geometry): the camera (`world::grade_camera`) has
  an environment map made in code (`sky_light`: sky blue above, ground below) as its ambient
  light, so shaded sides keep their colour (the `GlobalAmbientLight` is only a little fill), plus
  a colour grade and a light vignette. The terrain's material (`ground.rs` +
  `ground.wesl`) is painted like Battlefield 1942's: a soft picture of the whole map baked at
  startup (contact shadow, nearness to water, worn earth round buildings / flags / vehicle spots,
  roads; not updated as blocks fall) with a fine repeating grain texture over it, made in code
  with mipmaps. Roads come from the map's `road` features, so the paint follows the map file.
  The terrain mesh's normals are part flat, part smooth (`world::terrain_mesh`).
  Models (vehicles, guns, soldiers) get `model_material.rs` + `model.wesl` (panel seams in the
  mesh's own space, mottling, a rim of sky light), swapped in for the glTF's materials in
  `models::on_model_ready` (glowing and see-through parts keep theirs; team paint is one too).
  It's **bindless** like `StandardMaterial` (`#[data]` + `#[bindless]`, `@if(BINDLESS)` in the
  shader): a non-bindless model material broke batching and cost 1.6 ms a frame. The browser has
  no bindless, so the shader's `@else` path is what runs there (checked natively by disabling the
  binding-array wgpu features). `effects.rs`: contact blobs under vehicles and soldiers and the
  team-coloured hover glow (Bevy forward decals, laid on the terrain's actual facet,
  `effects::facet`, since the mesh's flat triangles differ from `terrain::height`), dust from
  hover vehicles and low aircraft, scorch marks, and short-lived point lights (`effects::flash`)
  for explosions, heavy guns and your muzzle. Decals need `Msaa::Off` and the depth prepass.
- **Trees** (`StructureKind::Tree`, all maps; `Look::flora` says which kind: plum, palm or pine): the trunk is a real destructible block
  (`PALETTE_TRUNK`); its look, the crown and the undergrowth are drawn by the client
  (`plants.rs`, merged in `chunks.rs`). Leaves and undergrowth can't be shot, so they mustn't hide
  anyone: crowns stay 4.5 m clear of the ground and undergrowth under 0.55 m (a test checks).
  `Look::flora` also picks the birds and drifting motes (`wildlife.rs`).
- **Who's winning, in the scenery**: a held point has a beam of its owner's colour
  (`conquest::pulse_beams`), and the light bands, lamps and lights indoors nearest it take that
  colour (`PointLights` / `light_up`; `details::light_line` puts the bands on buildings). Crewed
  vehicles get stripes of their team's colour (`models::Livery`, `ModelDetail::paint`,
  `model.wesl`). `Look::fleets` (where they hang): two fleets fight in the northern sky, harder as tickets run out
  (`fleet.rs`).
- **The match's story** (`story.rs`, cosmetic): the `Story` resource (tension, last push, who lost and
  how long ago, all from `MatchState`) drives the fleets, storm, volcano, music, announcer and
  results. The last push is `MatchState::last_push` (a team at 20% of its tickets). When a round's
  won (`ROUND_RESTART_SECS`, 18 s) the camera goes up to watch the loser's flagship break in two
  (`fleet::break_up`, a function of the time since, so a new round finds it whole), the rest of the
  HUD goes (`hud/results.rs`: every root node without `Stays`), then the results come up (`Score`
  keeps assists, objective and support points for them). When you die the camera stands back from
  your body and turns to where the killer *was* (`KillFeed::killer_at`; never follow them live, it
  would give them away); moving the mouse takes it back. The camera's moved in
  `AfterCameraPlacement`, but its field of view has to change in `Update` (Bevy works out the
  projection early in `PostUpdate`; change it later and things are culled by the wrong view).
  The announcer (`hud/announce.rs`): `calls` compares two moments and says what's worth saying.
  Music (`sound/music.rs`): four layers in D minor that loop together (`Loop::in_time`; all the same
  length), brought in by `music::levels`; its own volume is `Settings::music`.
- **Combat effects**: bolts take the shooter's *team's* colour, and up to 6 at a time carry a light
  (`combat::light_bolts`); hits flash a shield round whoever's hit, blasts send out a ring (both
  `effects::Fading`, additive, stepping through premade materials so they batch), walls give
  sparks. A destroyed vehicle leaves a burning heap under a tall smoke column (`hulks.rs`, which
  matches the despawn with the `Exploded` near it; `explosions::Burning`). The heap stays below
  waist height, since shots go through it.
- **Explosions' look** (`explosions.rs` + `puff.wesl`, cosmetic): a burst of small lumps (core,
  fire, smoke, sparks, and dirt or spray depending on the `Surface`), sized by the radius.
  One material for all; each piece's heat, how far it's broken up, seed and stuff are packed in
  its `MeshTag`, so they batch. They fade by dropping pixels (no blending, no prepass). `burst`
  decides the pieces; `MAX_PUFFS` caps them. To judge a change, `explode` a row of them a quarter
  of a second apart with the dev API and take one screenshot: it shows every stage.
- **Graphics setting** (`settings::Graphics`, the menu's Graphics button, `--graphics
  low|medium|high`): `world::apply_graphics` sets the sun's shadow cascades (4 / 2 / none), bloom
  and SMAA (medium and high; never MSAA, which the decals can't have) at startup and when it
  changes. Shadows are the dear part (about a quarter of a frame); most of a frame is fixed work
  that doesn't depend on the setting or resolution. `CLIENT_ARGS='--graphics low'
  scripts/bench.sh` measures a level. (SSAO was tried: without TAA it leaves speckle on shadows
  and the gun, so it's out.)
- **Pipeline warm-up** (`warmup.rs`): on macOS and in the browser Bevy compiles GPU pipelines
  synchronously the first time they're needed, which hitches badly with a cold shader cache. So
  every new material (each material type has a `warm::<M>` line; decals use their own quad)
  gets an invisible speck in front of the camera for a few frames, and the UI
  gradient pipeline is used once at startup. A new kind of thing drawn (a new vertex layout, a new
  material type, a new UI feature) may need adding there; `bench.sh` shows late pipelines.
- **Score** (`server/src/score.rs`, `protocol::ScoreReason`): points for kills, assists, defence
  kills, vehicle kills, captures, neutralising, healing, resupplying and repairing. Systems push
  to the `score::Awards` queue; `grant_awards` adds them to `Score::points` and sends the player
  a `ScoreAwarded` (the "+100 KILL" line: `hud/score.rs`). Events: `scored`. The scoreboard sorts
  by points. Add new awards by pushing to `Awards`, not by touching `Score`.
- **Feel**: camera shake is the `player::Shake` resource (`add`, or `blast` for explosions): the
  systems that already read `Exploded` / `Damaged` / local shots bump it (a lightyear message can
  only be read by one system), and `shake_camera` applies it after the camera's placed. It can
  be turned off in the menu. Footsteps (`sound::footsteps`, one per stride from position changes, by what's underfoot; and landings)
  and near misses (`Sfx::Whizz`, from other people's tracers passing the camera in
  `combat::fly_tracers`) are client-side only.
- **Sound** (`sound.rs`, `sound/mixer.rs`, `sound/synth.rs`): write a `sound::PlaySfx` message
  (`PlaySfx::at(Sfx::X, pos)` from a place, `PlaySfx::local` for "about you"); for a loop, insert
  it into `Loops` every frame it should play. Everything goes through our own mixer (one stereo
  stream that Bevy plays), not Bevy's spatial audio, which only turned things down. With distance
  a sound gets quieter (`Sfx::reach`: half as loud there), duller, later (343 m/s) and more echo
  (`Sfx::echo`); direction is level, timing and brightness between the ears; `muffled` checks for
  walls; a roof overhead changes the echo. **Keep it dynamic**: quieter sounds make room for the
  loudest (`Voice::mix`, `top`), and `HEADROOM` keeps all but big blasts out of the limiter; a
  firefight that sits on the limiter is a flat roar with no punch. Sounds are synthesised, in
  several `takes` each, with their weight at 90-400 Hz (small speakers can't play lower; tests
  check). Tests listen to the mixer (`mixer::listen`); `cargo test -p client write_sounds --
  --ignored --nocapture` writes every sound at 3, 30 and 120 m, and some scenes, to
  `target/sounds/`. `sound::weather` adds rain and the sea on the nearest shore. Screenshot mode is
  muted. The volume setting is the output's
  (`follow_volume`).
- **Names**: `PlayerName` is replicated; the client sends `SetName` once joined, and the server
  (`names.rs`) sanitises it (`shared::protocol::sanitize_name`) and makes it unique. Bots get
  callsigns like "Kestrel (bot)". Events still identify players by `peer` ("client:N"/"bot:N").

## Testing: pick the fastest that covers the change

1. `cargo test -p shared`: pure movement/weapon/geometry functions. Milliseconds.
2. `cargo test -p server`: **simulation tests** (`crates/server/tests/sim.rs`) on the real server
   game logic and physics, no network, one `sim.step()` = one 64 Hz tick, ~1s for the whole file.
   Use `Sim` for any gameplay rule: spawn players, `set_input`/`hold`/`interact`, `aim_at`, assert on
   components or `sim.events_where(...)`. Add a test here for every gameplay change.
3. `scripts/e2e.sh [hits|vehicle|destroy|heavy|menu|all]` (`hits` keeps its strafing targets alive
   for 14 s with the dev API and expects nearly every shot to land): real server + headless scripted clients over the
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
   balance changes. Output and logs (for the editor's heatmaps) in `target/balance/`, with
   `map.png` (deaths in red, bots stuck in yellow) and the places bots stood stuck most.
   `--check` fails (exit 1) if wins, finished rounds, round length, spawn deaths, stuck bots or
   kill rate leave their healthy ranges: run it after changing the map, bots or rules.
   `--bot-skill 1..5` for bot skill.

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
   `MULTIGAME_RES=2560x1440` sets the offscreen size for benchmarks and screenshots (default
   1280x720).

Run `cargo clippy --workspace --all-targets` (should be clean) and
`cargo build -p client --target wasm32-unknown-unknown` (the browser build) before finishing.

## Running and poking a live server

```sh
cargo run -p server -- --bots 3 --events target/dev/events.jsonl   # --help for all flags
cargo run -p client -- --headless --script autofire --exit-after 20
```

- The server prints one line `READY port=... dev_api=... admin=... digest=... map=... protocol=... url=...` when it's listening.
  Wait for that instead of sleeping. `--exit-after <secs>` for bounded runs; `--port` to avoid
  clashing with a server the user is running (default 5888).
- **Dev API** (debug builds, 127.0.0.1:5899): `curl localhost:5899/state` (players, vehicles,
  clients), `curl 'localhost:5899/events?since=N'`, and `curl -XPOST localhost:5899/cmd -d '{"cmd":...}'`
  with `teleport`, `set_health`, `kill`, `set_hull`, `seat`, `unseat`, `spawn_bot`, `spawn_vehicle`,
  `despawn`, `input` (drive a bot), `clear_input`, `set_team`, `set_class`, `set_tickets`, `explode`,
  `set_point`, `set_ammo`. `/state` also has `map.test_range`. Ids are the `id` fields from `/state`. See the
  doc comment on `run_command` in `devapi.rs`.
- **Admin page** (`server/src/admin.rs` + `admin.html`, embedded; all builds, 127.0.0.1:5890,
  `--admin-port 0` off, `--admin-bind` other than loopback needs `--admin-token`; opened in the
  browser at startup when stdout is a terminal, unless `--no-open` or restarting itself): status, live
  bot count / skill / shoot / move and tickets, restart the round (`conquest::NewRoundNow`), and
  switch map. Map switching sets `MapName` (clients restart on it, `mapsync.rs`), refuses new
  players for 1.5 s (`PendingMapChange`: clients connect but get no player), then `exec`s the
  server with the current settings as flags (`restart_args`; `MULTIGAME_RESTARTED` makes the
  events log append). The client retries connecting (fresh client entity, stale replicated
  entities despawned) until it's been given a player once (`net::retry_connect`). The scripts
  pass `--admin-port 0` so they don't clash with the user's server.
- **Hosting** (`server/src/web.rs`, `scripts/package.sh`): a release server built with
  `--features bundle-client` embeds the browser client (`build.rs` lists `MULTIGAME_WEB_DIR`,
  default `target/package/web`, which `package.sh` fills with a `trunk build --release` plus
  `.gz` copies) and serves it on `--web-port` (8090; or from `--web-dir`). One port: a TLS
  handshake gets HTTPS (the game's certificate: `--tls-cert`/`--tls-key`, else the self-signed
  one), plain HTTP is served to `localhost` only and redirected elsewhere (browsers only run the
  game from localhost or https). `index.html` gets a script putting `port=`, `digest=` (self-
  signed only) and `map=` into the URL's `#`. The browser client connects to a named host by
  name (`net::ServerTarget`, lightyear's `WebTransportClientIo::target`), since there's no DNS in
  WASM and a real certificate only matches its name; the menu takes `host:port`. The netcode
  server runs with `server_addr_check: false` (with it on, tokens naming a LAN address or domain
  never matched the 0.0.0.0 bind). Dev builds without the feature serve nothing, so the scripts
  and `trunk serve` on 8090 don't clash.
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
- **`PROTOCOL_ID` is a hash** of `shared`'s source, the maps and `Cargo.lock` (`shared/build.rs`):
  any change there means rebuilding both the server and the clients. A mismatched client is
  ignored, so it just keeps saying it's connecting; the READY line's `protocol=` and the client's
  "Couldn't connect" log line show each side's.
- **lightyear's API changes between versions.** Its source and examples (`examples/`,
  `simple_box`, `fps`, `avian_3d`, `timeline_switch`) are the docs for 0.31; check them, don't trust
  memory. The library crate is named `game_server` because `server` clashes with
  `lightyear::prelude::server`.
- **Timelines.** The local player is predicted; other players are interpolated (a little over one 33 ms send interval, plus latency, in the
  past). A vehicle is interpolated except on its driver's client, which switches it to predicted
  with `TimelineSwitch` (`client/src/vehicles.rs`). Code in `FixedUpdate` on the client must only
  touch predicted entities, and must cope with rollback (re-running ticks). Spawn cosmetic
  effects only when `Option<Res<Rollback>>` is `None`.
- **Server-driven players.** Bots, simulation-test players and dev API `input` players have an
  `ActionState<PlayerInput>` but no input buffer, so lightyear leaves it alone and our code writes
  it (`bots/mod.rs`, `ScriptedInput`).
- **Unfocused windows.** The client uses `WinitSettings::continuous()`. Without it, unfocused
  windows are throttled and the server logs `server_late_input_mismatch`.
- **The ground isn't at y = 0.** Use `shared::terrain::height(x, z)` / `height_at(p)`; never assume
  a flat floor. In tests use `shared::map::test_range()` (flat, empty, ~35 m radius) and positions
  relative to `points()` (on Highlands there's a house and sandbags at point C). The terrain only uses arithmetic so
  native and WASM agree exactly; keep it that way (no trig in anything prediction depends on).
- **Yaw convention**: forward is `(-sin yaw, 0, -cos yaw)` (yaw 0 faces -Z), so the yaw towards
  direction `d` is `(-d.x).atan2(-d.z)`. `level::yaw_towards_center` has a test for it.
- **Stairs**: movement steps you up onto anything at most `movement::STEP_UP` (0.55 m) high, so
  houses' 0.4 m stairs are walked, not jumped. Higher ledges (1.1 m sandbags) need a jump.
- **Water**: `river` / `lake` features and the terrain's `sea_level` give the grid a water surface
  (`Grid::water_level`, `terrain::is_swimming`). Deeper than `SWIM_DEPTH` you swim (movement.rs:
  float, slow, no shooting) and the server's `Breath` runs down (6 s) until you drown
  (`KillCause::Drowned`). Shots and sight stop at the surface (`level_hit`, `can_see`). Jumping
  while swimming against a ledge at most 1.5 m above the water climbs out onto it
  (`movement::climb_out`; Narrows' low bridges shut you in under a hole without it). Hover pads
  push off water. Bots path round deep water with a flow field (`bots/route.rs`), lining up
  with bridges before stepping on. Drawing: `terrain::water_surface` is one continuous sheet (shared with the editor);
  the client renders it with a custom material (`water.rs` + `water.wesl`: GPU waves, flat
  facets, colour and foam from the depth prepass, which the game camera has for this).
- **Maps** (`crates/shared/maps/*.json`): terrain settings (with `symmetry` so both teams get the
  same hills), `features` (ridge / trench / plateau / road / river / lake), points, vehicles, structures
  (`map::StructureKind`, so a typo fails when the map is read; the building set: house / compound / hab / depot / hangar / containers / gatehouse / mast /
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
- **Several maps** (`map::MAPS`: `highlands` (the default), `atoll`, `narrows`). The map is
  chosen once per process before anything builds from it: `map::select`, from `--map` on the
  server (or `MAP=`), the client (`#map=` in the browser) and the balance tool (`--map atoll`,
  output in `target/balance-atoll/`; `--picture` just draws `map.png`). The server replicates
  `MapName` on the match entity; a client on another map disconnects and starts again on the
  server's (`client/src/mapsync.rs`). The scripts (`shot`, `playtest`, `bench`, `e2e`) take
  `MAP=` and pass `--map` to their clients. Unit tests (`sim.rs`, `level::tests`, nav) run on
  Highlands (sim tests needing another map go in their own file, like `tests/sim_narrows.rs`); each other map has `crates/shared/tests/maps_<id>.rs` (one process per file, so
  it can select its map), running `nav::checks` (reachable on foot from both bases, including
  every crate and health pack (bots walk straight at one they can't path to), two ways
  into rooms, flow fields, posts, vehicles) and `tests/common` (everything on dry land, mirror
  symmetry, land clear of the edge, reefs wadeable, reefs have cover from the side). A new map needs a `MAPS` entry and such a
  file. Shapes other than a square come from the sea: a negative `terrain.base` puts the sea floor
  down and `land` features (paths with a width, height and beach) raise the land out of it, in any
  shape (overlapping lands take the highest; a low one is a reef you can wade). Sea maps get open
  ocean to the horizon instead of the near mountains. Atoll and Narrows are `mirror_x`: a
  structure's mirror image is at (-x, z) with the same seed and `rot` (4 - r) % 4. Don't put a
  flag inside a depot (its shelves hide it from every post), and check reefs stay shallow when
  changing the terrain noise (a 1.3 m deep stretch sent one team the long way round).
  On an island, set the terrain's `dry_hills`: ridges and hills then only lift dry land (and
  reefs), ending in bluffs at the shore; without it a big hill near the coast raises the sea
  bed and fills in the water (Atoll uses it; Narrows doesn't).
  **Hills**: a `plateau` with a `ramp` (metres; default 8, a steep mesa edge) is a hill vehicles
  can drive up (keep `height / ramp` under about 0.2). Everything within 45 m of a point is
  levelled to the point's height *except* for hills: a building on a hill's slope near a point
  sits at its own place on the slope (`terrain::build_grid`, `shaped_with`), not on a step cut
  to the flag's height. Atoll and Narrows raise their points on hills;
  `cargo run -p shared --example relief -- <map>` prints height profiles between the points.
  **Timings**: `cargo run --release -p shared --example routes -- <map>` prints each team's walk to
  every point and how far you can see across the map. Both teams must be as far from the middle
  point (a map check): on an earlier, lopsided Atoll a one-second head start there decided 56%
  of bot matches, and so did one team's vehicles parking 10-14 m nearer it. A point that links
  the others (that Atoll's C, with arms to B and D) decides the round: whoever held it reached
  both first, and 38% of rounds were walkovers. Today's Atoll is a horseshoe with the points in
  a line and a reef from B to D (12-23%). Win rates from 48 matches are only good to about +-7%.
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
- **The gunship's two seats** are a tandem cockpit: the pilot (`Seat::Driver`, behind and above)
  flies and has the chin cannon; the gunner (`Seat::Weapons`, in the nose; the second one in)
  fires the wing missiles (`vehicle::MissileRack` on the vehicle, six, server-side and
  replicated for the HUD; `combat::fire_missiles`). One `ShotKind::WingMissile` per pull of the
  trigger, steered to the gunner's crosshair while it's held, like the engineer's rocket
  (`guide_rockets`); the gunner looks from the nose sensor (`vehicle::weapons_eye`), not their
  seat. No gunner, no missiles. Rearmed on a pad or by an engineer. `Seat::Gunner` (buggy, tank)
  is still "rides exposed, fires their own weapon". The crew
  are seen through the canopies (the `Canopy` material is see-through; blended, so it's the standard
  material). For show only (`client/src/vehicles.rs`): the engine pods (`EngineL`/`EngineR` nodes) tilt with its
  forward speed, and `Missile<k>` is hidden once `k` or fewer missiles are left. Bots:
  one may walk to a gunship that has (or is about to get) a pilot and take the front seat
  (`pick_gunship_seat`, `man_missiles`); the pilot waits a few seconds for them. Bot pilots
  don't land to rearm missiles. Dev API: `seat ... "weapons"`, `set_ammo {missiles}`.
- **Crash damage is for aircraft only** (gunship and Wasp); ground vehicles bump off walls. It's
  the change in velocity per tick, so tests that place a moving vehicle also set its
  `vehicles::LastVelocity`.
- **The Wasp** (`Vehicle::Bike`): two seats, one behind the other, down in an open hull (the rider, and a `Seat::Gunner` passenger who fires their own weapon; they play the
  soldier's `pilot` and `ride` animations, legs out under the deck: the seat positions are 1.05 m below the
  centre because a sitting soldier's hips are 0.95 m above its origin), a fixed
  forward gun (`GunSpec::fixed`), and its own flight model (`vehicle::fly_bike`): a cushion over
  ground/water, lift that needs forward speed, a "wing" that swings its motion round to the nose
  at speed, low sideways grip, and boost / dodge in the predicted `BikeState`. Steering turns the
  heading about the vertical separately from pitch and bank (one rotation from nose to view tips
  the nose on big turns). `--script biker` flies one for screenshots.
- **Seats**: `Seat::Driver`; `Seat::Gunner` rides exposed and fires their own weapon (the tank's
  hatch, the Wasp's passenger); `Seat::Weapons` works one of the vehicle's weapons instead (the
  gunship's missiles, the buggy's deck gun: `VehicleSpec::mount` + `vehicle::MountedGun`,
  `vehicles::fire_mounted_guns`, server-side and replicated, shots drawn from `ShotFired` even
  for the gunner). C (`PlayerInput::switch_seat`, `vehicles::switch_seats`) moves you to the next
  free seat, at most every `SEAT_SWITCH_TICKS`. Someone sitting (`Vehicle::seat_sits`) has only
  an upper-body hitbox (`weapon::player_hit_in`): the sitting poses keep the hips 0.95 m above
  the origin, so seat positions are well below the body.
- **Turrets trail the view** (`GunSpec::traverse`, `vehicle::step_turret`): `VehicleWeapon` holds
  where the gun points (`aim_yaw` / `aim_pitch`, predicted), it swings towards the driver's look
  each tick, and shots, the HUD's landing ring and the model use that (`turret_look`), never the
  look itself. Bots hold fire until it has come round. The Wasp's fixed gun instead follows the
  view within `GunSpec::gimbal` of the nose (`vehicle::within_cone`).
- **The buggy's deck gun is on a ring** (`GunSpec::ring`, `GunSpec::pivot_towards`): its pivot runs
  round a rail with the gunner in the middle, so it's always 0.45 m in front of them and the
  `gunner` pose's hands stay on its grips. Use `pivot_towards`, not `pivot`, for where it is.
- **Armour** (`vehicle::armor_factor`, `VehicleSpec::rear_armor` / `top_armor`): direct hits into
  the tank's rear do 1.75x, down onto its top 1.4x; splash is unaffected. Tests that shoot a tank
  need to know which way it's facing.
- **Boarding** (`vehicles::handle_interact`): E takes a vehicle in reach that nobody is driving
  before a passenger seat in a nearer one (two Wasps park side by side).
- **Corpses** (`soldier.rs`, cosmetic): when a remote player dies on foot their body is detached
  as a `Corpse` (the player gets a fresh, hidden body for the next life). It falls away from the
  shot (`KillFeed::from`, noted in `KillShots` by the HUD's reader since a message has one
  reader; `fall` picks `death` (onto the back) or `facedown` and a twist of at most a quarter
  turn), lies 10 s, then fades over 2.5 s on its own see-through copies of its materials. A
  speck-sized corpse is faded at startup so those pipelines are warm. Only the run plays
  backwards when backpedalling: the death clip once did too, and bodies stood until respawn.
  Dev API: `kill {id, from?}`.
- **Your own body** (`soldier.rs`, `add_own_body`): the local player has one too, shown only while
  driving the buggy or Wasp (`own_body_shows`: the camera's behind them), with the gun stowed.
  People sitting (`Vehicle::seat_sits`) take the vehicle's rotation (`place_remote_players`) and
  only twist their upper body to look (`seated_twist`).
- **Soldier animations** (`soldier.rs`): the first clip a body plays starts before it has
  `AnimationTransitions`, which then don't know about it; it's stopped by hand at the first
  change (`Rig::untracked`). Without that every later pose is half-blended with standing.
- **Spawning**: you can't spawn at a point with enemies in its zone (`PointState::attacked`,
  `shared::conquest::spawnable`; `spawn_point` picks for the server and the death screen alike) or within `SPAWN_CLEAR_RADIUS` (40 m; at 25 m defenders kept reappearing on a point under attack and three
  times as many died as they spawned) of it (`spawn_position`: people
  waiting behind cover just outside Atoll's C caught spawners); a choice you can't have falls
  back to your nearest spawnable point.
  Respawning gives a `SpawnShield` (2 s, ends when you fire). In sim tests that kill the same
  player twice, step past `SPAWN_SHIELD_TICKS` in between.
- **Bots** (`bots/`: `mod.rs` the `Bot` and each tick's thinking, `world.rs` what they know and see,
  `goals.rs` objectives and errands, `route.rs` finding the way, `foot.rs`, `vehicles.rs`,
  `aim.rs`). A bot's state is grouped (`Combat`, `Walk`, `Route`, `Cover`, `Driving`, `Gunner`) and
  `Bot::new_life` resets the lot, so new state belongs in one of those. Where one is off to is a
  `Goal` (a control point or an errand): never tell them apart by position, since maps put crates
  and health packs right on flags. To check a refactor, run the balance tool before and after with
  the same seeds: every event but entity ids should match. Roles rotate every 45 s (assault / flank / defend), field of view, a
  sight range that depends on the class's weapon (`sight_range`: marksman 120 m, rifle 80,
  carbine 60; when everyone saw 45 m the balance tool was blind to long sightlines) and a
  reaction delay, turn-rate-limited aim, per-weapon lead, gadgets, and driving/flying vehicles.
  `/state` shows each bot's `brain` (role, goal, engaged, ride) for debugging. On foot they head
  straight for the goal and detour at an angle when not getting closer; after a few detours
  without progress (boxed in a building) they back out and go round. They find their way with
  `shared::nav` (below): flow fields to the points (flankers take the covered one, out of the
  objective's sight), A* paths to posts and errands, Killzone-style scored positions for cover
  in a fight and for defenders' posts, and a vehicle grid for drivers (plus feelers,
  `steer_clear`). Vehicles are picked by worth, not just distance (`pick_vehicle`:
  the Wasps park nearest the spawn, and the tank never got taken). Vehicle routes keep clear of
  walls and steep banks; a buggy drops off on the open ground round a point and a tank parks
  there once it's run into something; a stall is no 3 m of progress in 4 s (a speed check missed
  hover bikes bobbing in a corner). Waypoints never cut a corner (`nav::walk_clear`): a bridge
  railing's end once held bots for half a minute. `BotSettings::skill` (1-5, `--bot-skill`) scales reaction, aim, turn rate,
  lead and field of view and turns tactics on; bots fluff their opening shots, flinch when hit,
  follow human players' pings (`Orders`) and ping their own objectives.
  Of two points about as far away, a bot prefers the one nearer home (`home_bias`): picking the
  first in the list once sent both teams to B. Bots alternate
  teams by index, so anything about how one plays (which way it dodges or goes round, where it
  starts) comes from `Bot::mate` (`index / 2`), never the index's parity: that once made Cobalt
  win twice as often. Which way it goes *first* (sidesteps, weaving, detours) is also multiplied by
  `Bot::hand`, which is -1 for Ember on `mirror_x` maps: the teams' bots have to be each other's
  mirror image there. To find a lean like that, compare the two teams' average positions over the
  first 20 s in the balance tool's `samples.jsonl`, and who takes which vehicle.
  A buggy's driver gets out at the objective; its gunner stays to cover them (`man_gun`).
  **Enemies out of sight** (`bots/aware.rs`, on foot only): a `Contact` is where a bot last saw
  someone (or was shot from: `bots::Hits`, filled by `resolve_damage`; blasts don't count). `hunt`
  watches it 1-2 s (stepping back to where it could see from), may throw a grenade, goes to look and
  gives up; `fall_back` runs to a hiding place (`pick_hiding`: a short way *by path*) when badly
  hurt, outnumbered or reloading; gunfire within 50 m draws a glance. They never know where an
  enemy has got to since. `share_out_humans` lets only `MAX_ON_HUMAN` (2) bots shoot straight at one
  human on foot, the rest fire wide; bots get no such courtesy, so the balance tool doesn't see it.
  `/state`'s `brain.mood` says what one's doing (fight / hold / search / retreat / reload /
  regroup). Tests: `tests/sim_bots.rs`.
  **Squads** (`bots/squad.rs`): threes (by `mate`) share a role and objective (`Plan`, one per
  squad, `make_plans`), and those in front walk or wait for the rest on the way in (`pace`); a team
  of three or fewer bots each go their own way. Each person (`Lead`) gets up to `MAX_ESCORTS` (2)
  bots as `Bot::following` (`assign_escorts`: the nearest on foot, or ones about to respawn near
  them; never over half the team's bots; dropped after 40 s of the person doing nothing). A
  follower's goal is `Goal::Beside` a slot by them (`escort_goal`, `keep_beside`); it heals /
  rearms / repairs for them, takes a seat with them (`ride_with`), turns on whoever hits them, and
  does what they ping (`Orders::ping`: attack / defend / here / enemy). Attack and defend pings also
  go to the nearest squad. The balance tool has no people in it, so it never exercises following.
  `/state`: `brain.following`. Tests: `tests/sim_squads.rs`.
  **Progress on foot** is distance left along the route (`distance_left`), never to the next
  waypoint, which is always just ahead (that once had bots detouring 72% of the time).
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
  debris (`world.rs`). Bots' routes are rebuilt when a bridge deck goes
  (`bots::FieldsCache`: on another thread, taken up a fixed 128 ticks later so seeded matches replay). A new round clears it.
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
  `combat.rs`, capped at 32 ticks (half a second). Explosions aren't rewound.
- Bevy 0.20 specifics that differ from older docs: `On<Add<T>>` observers, `Message`/`MessageWriter`
  (not `Event`/`EventWriter` for buffered events), `BorderRadius` is a `Node` field, `FontSize::Px`.
- **Read network messages in `Update`, not `FixedUpdate`.** Lightyear drops unread messages at the
  end of every frame, and not every frame runs a fixed tick, so a `FixedUpdate` reader silently
  loses some (the log says `Unhandled messages ... Clearing`).


<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:1105d646 -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` to see full workflow context and commands.

### Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work
bd close <id>         # Complete work
```

### Rules

- Use `bd` for ALL task tracking — do NOT use TodoWrite, TaskCreate, or markdown TODO lists
- Run `bd prime` for detailed command reference and session close protocol
- Use `bd remember` for persistent knowledge — do NOT use MEMORY.md files

**Architecture in one line:** issues live in a local Dolt DB; sync uses `refs/dolt/data` on your git remote; `.beads/issues.jsonl` is a passive export. See https://github.com/gastownhall/beads/blob/main/docs/core-concepts/sync-concepts.md for details and anti-patterns.

## Agent Context Profiles

The managed Beads block is task-tracking guidance, not permission to override repository, user, or orchestrator instructions.

- **Conservative (default)**: Use `bd` for task tracking. Do not run git commits, git pushes, or Dolt remote sync unless explicitly asked. At handoff, report changed files, validation, and suggested next commands.
- **Minimal**: Keep tool instruction files as pointers to `bd prime`; use the same conservative git policy unless active instructions say otherwise.
- **Team-maintainer**: Only when the repository explicitly opts in, agents may close beads, run quality gates, commit, and push as part of session close. A current "do not commit" or "do not push" instruction still wins.

## Session Completion

This protocol applies when ending a Beads implementation workflow. It is subordinate to explicit user, repository, and orchestrator instructions.

1. **File issues for remaining work** - Create beads for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **Handle git/sync by active profile**:
   ```bash
   # Conservative/minimal/default: report status and proposed commands; wait for approval.
   git status

   # Team-maintainer opt-in only, unless current instructions forbid it:
   git pull --rebase
   git push
   git status
   ```
5. **Hand off** - Summarize changes, validation, issue status, and any blocked sync/commit/push step

**Critical rules:**
- Explicit user or orchestrator instructions override this Beads block.
- Do not commit or push without clear authority from the active profile or the current user request.
- If a required sync or push is blocked, stop and report the exact command and error.
<!-- END BEADS INTEGRATION -->
