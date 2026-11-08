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

- `lib.py`: the palette, a `Part` mesh builder (boxes, lofted hulls, cylinders, wings) working in
  **game coordinates** (metres, +Y up, forward is -Z, right is +X), named empties, export.
- `vehicles.py`: gunship, tank, buggy. Built around the real collision boxes, seats, hover pads and
  gun pivots, which `build-art.sh` dumps from the Rust specs (`cargo run -p shared --example
  dump_specs`). Change a spec in `shared/src/vehicle.rs` and rebuild the art.
- `weapons.py`: rifle, carbine, marksman rifle. Origin at the grip; a `Muzzle` empty at the end
  of the barrel (keep `models::muzzle` in the client in step; a test checks).
- `soldier.py`: the trooper. Rigid armour plates attached to bones (no skin weights), a
  `WeaponSocket` on the chest, arms solved by two-bone IK onto the gun, and the animations
  (idle, run, sprint, jump, sit, death) keyframed in code.
- `build.py`: the entry point Blender runs; also renders the previews.

## Style

Grounded near-future military hardware, low-poly and flat-shaded:

- **Shapes**: chamfered, lofted hard-surface hulls; believable parts (intakes, canopies, skids,
  skirts, mantlets, vents, hatches). No cartoon proportions.
- **Palette** (`lib.PALETTE`, no textures): one muted paint per vehicle (grey gunship, olive tank,
  sand buggy), `Trim` and `Dark` for secondary panels and machinery, `Glass`, small `Hazard`
  stripes, and cyan `Glow` for engines, hover pads, energy cells and sensors.
- **Players**: dark `Armor`/`Fabric` with `Team` plates (shoulders, chest, knees, helmet crest)
  and a `TeamGlow` backpack cell; the game recolours those two materials to the team colour.
- **Budget**: a few hundred triangles for a gun, about 800 for the soldier, about 1,000 to
  1,500 for a vehicle; tens of KB per file.

## Names the game relies on

| Model    | Node / material                  | Used for                                     |
|----------|----------------------------------|----------------------------------------------|
| tank, gunship | `Turret`, `Barrel`          | aiming the gun (yaw, pitch about the pivot)  |
| guns     | `Muzzle`                         | where shots and flashes start                |
| soldier  | `hips`, `spine`, `WeaponSocket`  | leg yaw, aim pitch, the held gun             |
| soldier  | animations `idle run sprint jump sit death` | animation state            |
| any      | materials `Team`, `TeamGlow`     | team colours                                 |

`cargo test -p client` checks these are present.
