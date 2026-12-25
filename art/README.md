# Models

All the game's 3D models are made by the Blender Python scripts in this folder: no hand-edited
`.blend` files. Edit a script, rebuild, look at the previews, repeat.

```sh
scripts/build-art.sh                    # rebuild every model into crates/client/src/models/*.glb
scripts/build-art.sh tank,gunship       # just these
PREVIEW=1 scripts/build-art.sh soldier  # also render previews to target/art-preview/*.png
```

Needs Blender 5.x (`/Applications/Blender.app`, or set `BLENDER`). The `.glb` files are committed
and embedded in the client binary (`crates/client/src/models.rs`), so building or running the
game doesn't need Blender.

## Files

- `lib.py`: the palette, a `Part` mesh builder (boxes, lofted hulls, faceted `hull` profiles, light
  `strip`s, cylinders, wings) working in
  **game coordinates** (metres, +Y up, forward is -Z, right is +X), named empties, export.
- `vehicles.py`: gunship, tank, buggy, Wasp. Built around the real collision boxes, seats, hover pads and
  gun pivots, which `build-art.sh` dumps from the Rust specs (`cargo run -p shared --example
  dump_specs`). Change a spec in `shared/src/vehicle.rs` and rebuild the art.
- `weapons.py`: rifle, carbine, marksman rifle, SMG, grenade launcher and the guided launcher,
  built from shared pieces (two-tone receiver, slotted rail, trigger group, energy-cell magazine,
  finned barrel, vented handguard). Origin at the grip; a `Muzzle` empty at the end of the
  barrel (keep `models::muzzle` in the client in step; a test checks). Keep each gun's sight
  line (`models::sight_eye`) clear and something to hold 0.32 m ahead of the grip.
- `soldier.py`: the trooper. Rigid armour plates attached to bones (no skin weights), a
  `WeaponSocket` on the chest, arms solved by two-bone IK onto the gun, and the animations
  (idle, run, sprint, jump, sit, ride, death, facedown) keyframed in code. `ride` is sitting on the floor
  with the legs out in front, for the Wasp.
- `build.py`: the entry point Blender runs; also renders the previews.

## Style

Near-future sci-fi hardware, low-poly and flat-shaded:

- **Shapes**: chamfered, lofted hard-surface hulls; believable parts (intakes, canopies, skids,
  vents, hatches). No cartoon proportions.
- **The Wasp**: an open canoe-like hull with two cockpits in tandem on a ground-effect wing
  (straight leading edge, trailing edges running back to the tail, tips drooped to hover
  skids), no tail. The cockpit openings are placed from the seat positions in the spec.
- **Hover vehicles** (tank, buggy): low and sleek. One faceted wedge hull (`Part.hull`) slung
  between two full-length hover nacelles (`vehicles.nacelle`), dark paint, and thin light lines
  (`TeamGlow`) tracing the edges, the nacelles' undersides and the tail. No skirts, grilles or
  other tracked-tank furniture. The gunship shares the paint and light lines, with an attack
  helicopter's tandem stepped cockpit (gunner's canopy low in the nose, pilot's behind and
  above), a nose sensor, and missile racks under the stub wings (at `MISSILE_PYLONS`).
- **Palette** (`lib.PALETTE`, no textures): dark paint (graphite tank and gunship, slate
  buggy and Wasp), `Trim` and `Dark` for secondary panels and machinery, `Glass`, small `Hazard`
  stripes, and cyan `Glow` for engines, energy cells and displays.
- **Vehicle team colour**: `TeamGlow` parts on a vehicle take the colour of the team crewing it
  and dim to grey when it's empty (`client/src/vehicles.rs`, `tint_vehicles`). The previews show
  them in blue.
- **Players**: dark `Armor`/`Fabric` with `Team` plates (shoulders, chest, knees, helmet crest)
  and a `TeamGlow` backpack cell; the game recolours those two materials to the team colour.
- **Guns**: `GunMetal` (receivers, barrels) and `Polymer` (lower receivers, stocks) with `Dark`
  and `Trim` details, `Glow` charge pips, cell windows and muzzle emitters, a `Hazard` selector mark.
- **Budget**: about 700 to 1,400 triangles for a gun, about 800 for the soldier, about 1,000 to
  1,500 for a vehicle; tens of KB per file.

## Names the game relies on

| Model    | Node / material                  | Used for                                     |
|----------|----------------------------------|----------------------------------------------|
| tank, gunship, buggy | `Turret`, `Barrel`   | aiming the gun (yaw, pitch about the pivot)  |
| guns     | `Muzzle`                         | where shots and flashes start                |
| soldier  | `hips`, `spine`, `WeaponSocket`  | leg yaw, aim pitch, the held gun             |
| soldier  | animations `idle run sprint jump sit ride death facedown` | animation state       |
| any      | materials `Team`, `TeamGlow`     | team colours (players; vehicles' light lines) |

`cargo test -p client` checks these are present.
