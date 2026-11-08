# Map editor

```sh
cargo run -p editor                      # edits the game's map (crates/shared/maps/highlands.json)
cargo run -p editor -- other-map.json
```

egui panels around a 3D view rendered by Bevy (wgpu: Metal / Vulkan / DX12). The map is built with
the game's own code (`shared::terrain::Grid::build`, `shared::level::build_blocks`,
`shared::conquest::points_in`), so what you see is what you play.

## Using it

- **View**: right-drag orbits, middle-drag (or Shift + right-drag) pans, scroll zooms, WASD pans,
  T looks straight down, F focuses on the selection.
- **Select and move**: click anything (control points, vehicle spawns, structures, terrain
  features and their path corners) in the view or the lists on the left, then drag it across the
  ground. Its properties are on the right.
- **Add**: the buttons at the bottom left add vehicles, structures, supplies and terrain features at the
  middle of the view. Ctrl-click adds a corner to the selected ridge / trench / road.
- **Delete** / Backspace removes the selection; Ctrl+Z / Ctrl+Shift+Z undo and redo; Ctrl+S saves.
  The game needs exactly five control points (two of them bases), so those can be moved but not
  deleted.

## Map building blocks

- **Terrain**: seeded noise hills (height, size, detail), a rise at the edge, and `symmetry`
  (`point` or `mirror_x`) so both teams get the same ground.
- **Features**: `ridge` (raised along a path: splits lanes, blocks sightlines), `trench` (sunken
  path: covered routes), `plateau` (raised or sunk level area), `road` (levelled track for
  vehicles), `river` (water too deep to wade along a path, with shallow `fords`), `lake` (a pond).
  Deep water funnels infantry to bridges and fords: swimmers are slow, can't shoot, and drown
  after 6 s. Hover vehicles skim over it.
- **Sea**: the terrain's `sea level` floods everything below it; a negative `edge rise` sinks the
  map's edge into it, making an island.
- **Destruction**: in the game, walls, house walls, compounds, crates, sandbags, ruins and bridges
  can be blown apart (towers, bunkers, rocks and house floors can't), so a bridge is also a
  crossing that can be cut.
- **Structures**: `bridge` (a deck over water, `w` x `d`, spanning the longer side, with railings
  and steps down at a lower end), `house` (two storeys, `w` x `d`: doorways, windows you can shoot through, stairs
  up to the first floor and the roof), `compound` (a wall round a `w` x `d` yard: a gate in each
  side, firing slots, a collapsed stretch or two to vault), `tower`, `bunker`, `wall`,
  `sandbags`, `ruin` (broken walls with gaps), `rocks` (a boulder cluster: radius `w`, size `h`,
  count `d`). `seed` varies the generated ones.
- **Supplies**: `ammo` crates and vehicle `pad`s serve the team holding the nearest control point;
  `medkit` and `big_medkit` health packs are for anyone. `h` lifts one onto an upper floor (3.2
  for a house's first floor, 6.4 for its roof): it rests on whatever floor is below that. The
  warnings list flags any buried in a block. Bots only use supplies on the ground.
- Control points, vehicle spawns, scattered crates and the test range (a flat empty circle the
  automated tests use; keep it clear).

## Checking a design

- **Exposure overlay**: for every 8 m square, how much of the ground within 60 m can see a person
  standing there. Red is open killing ground, blue is cover. Aim for covered routes between
  objectives and a mix of ranges, not one big red field. Takes a fraction of a second.
- **Save and playtest**: saves, builds the game with the map and plays a 3-minute bot match
  (`scripts/playtest.sh`), then shows the report and the match heatmaps. Useful numbers:
  captures over time (does the front move?), lives ending within 5 s of spawning (spawn
  safety), time to contact (aim for 15-20 s), kill distances.
- **Save and simulate**: the same, but 12 simulated matches (the server's `balance` tool; about a
  minute), so far more data for the heatmaps, plus a balance report compared with the last run.
- **Match heatmaps** (from the last playtest or balance run): **deaths** (where people died),
  **kills** (where the killers stood), **advantage** (kills made from a spot minus deaths there:
  green spots are strong positions, red ones death traps; look for red lanes with green either
  side) and **traffic** (where people spent their time).
- **Checks** (right panel): vehicles spawning inside blocks or on the edge slope, points too close
  together.

Design notes behind all this: lanes and loops (several routes between objectives so no single
chokepoint decides the game), sightline control, separate infantry and vehicle spaces, safe
spawns and 15-20 s time to contact. See the git history of `highlands.json` for a worked example.

For agents: `--screenshot out.png` saves the window after a few seconds and exits (input is
ignored and the window doesn't take focus); `--overlay exposure|deaths|kills|advantage|traffic`
(with `--balance` to load the last balance run rather than the last playtest) and `--top` set
the view.
