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
  `strip`s, cylinders, open `tube`s, wings, upright `loft_y`s, `limb`s in any direction, `ball` joints) working in
  **game coordinates** (metres, +Y up, forward is -Z, right is +X), named empties, export.
- `vehicles.py`: gunship, tank, buggy, Wasp. Built around the real collision boxes, seats, hover pads and
  gun pivots, which `build-art.sh` dumps from the Rust specs (`cargo run -p shared --example
  dump_specs`). Change a spec in `shared/src/vehicle.rs` and rebuild the art.
- `weapons.py`: rifle, carbine, marksman rifle, SMG, grenade launcher and the guided launcher,
  each with its own outline, sharing small pieces (slotted rail, trigger group, energy-cell
  magazine, finned barrel). Origin at the grip; a `Muzzle` empty at the end of the
  barrel (keep `models::muzzle` in the client in step; a test checks). Keep each gun's sight
  line (`models::sight_eye`) clear and something to hold 0.32 m ahead of the grip.
  `hands_<gun>` is your own hands and forearms for first person, in the gun's frame
  (`Models::hands`; the grips are in `HANDS`).
- `props.py`: grenade, charge, rocket, ammo pouch, ammo crate, health pack, vehicle pad, and the
  control points' mast and banner (`Models::prop`). The top of the file says where each one's
  origin is. `POLE_HEIGHT` must match the one in `client/src/conquest.rs`.
- `soldier.py`: the soldiers, one model per class (`soldier_<class>`) on one skeleton: a shared
  body (`plates`) plus each class's helmet, shoulders and kit (`_kit`). The assault's file has
  the animations everyone plays; the others only need `idle`. Rigid pieces attached to bones (no
  skin weights; ball joints fill the bends), a
  `WeaponSocket` on the chest, arms solved by two-bone IK onto the gun, and the animations
  (idle, run, sprint, jump, sit, ride, drive, pilot, gunner, death, facedown) keyframed in code. `ride` is sitting on the floor
  with the legs out in front, for the Wasp. `drive` and `pilot` are the same two seats with the
  hands on the controls, and `gunner` stands at the buggy's deck gun (`CONTROLS`; the wheel and bars in `vehicles.py` are placed to match).
- `build.py`: the entry point Blender runs; also renders the previews.

## Style

Near-future sci-fi hardware, low-poly with flat faces and soft bevelled edges:

- **Edges, crevices and wear** (`Part.to_object`): every piece's sharp edges get a narrow bevel
  whose normals blend between the flat faces, so edges catch the light; crevices are darkened by
  casting rays against the rest of the part; worn edges are lighter. It's all in vertex colours,
  as is the colour itself, so surfaces share three materials (`FINISHES`: Painted, Metal, Matte)
  and a model is few draws. `bevel`, `ao` and `grid` on `Part` set the scale. Cloth and rubber
  (`SOFT`) aren't bevelled. Colours look paler in the game than their numbers suggest: judge them
  in a screenshot.
- **Shapes**: chamfered, lofted hard-surface hulls; believable parts (intakes, canopies, skids,
  vents, hatches). No cartoon proportions.
- **The Wasp**: a slim faceted fuselage climbing from a dropped nose to an engine hump behind the
  crew and drawing in to a sting; two turbine pods on short wings, canted fins, canards and swept
  wingtips ending in blades. Two open cockpits in tandem behind a wraparound screen, placed from
  the seat positions in the spec. Keep the light lines broken up and the rim rising to the back:
  one level lit gunwale made it look like a boat.
- **The buggy**: a hover jeep. A lift fan under a mudguard at each corner (over the hover pads), a
  sloping bonnet with a bull bar, a cut-down cab with a real footwell, low roll hoops the deck gun
  fires over, and a pickup bed for the gunner. (It was once a tub between two long nacelles, and
  looked like a raft.)
- **The tank**: a hover version of a modern battle tank. Four lift units a side, half hidden behind
  segmented skirts, do what road wheels would; a thick sloped front of armour blocks, a broad
  turret with arrowhead cheeks and a stowage basket, a sleeved cannon with a heavy brake. The rear
  is its weak spot (`rear_armor`) and looks it: `Hot` louvres and slot exhausts. (Round, pale
  exhausts either side of a grille looked like a truck's face.)
- **The gunship**: a heavy attack craft with a cockpit after the Mi-24 Hind's: one
  painted shell with windows let into it (not glass domes on a hull, which looked wrong), the
  gunner's roof running up into the foot of the pilot's windscreen so the pilot sees over it, a
  sill climbing from the blunt nose, two round engine housings behind the pilot. The crew
  show through the glass (`Canopy`, see-through: `lib.CLEAR`). Two tilting turbine pods at the
  wingtips, missiles on racks (at `MISSILE_PYLONS`), a short twin tail.
- On both, team light is in short accents: long level light lines make a hull look like a boat.
- **Palette** (`lib.SURFACES` and `lib.MATERIALS`, no textures): dark paint (graphite tank and gunship, slate
  buggy and Wasp), `Trim` and `Dark` for secondary panels and machinery, `Glass`, small `Hazard`
  stripes, and cyan `Glow` for engines, energy cells and displays.
- **Vehicle team colour**: `TeamGlow` parts on a vehicle take the colour of the team crewing it
  and dim to grey when it's empty (`client/src/vehicles.rs`, `tint_vehicles`). The previews show
  them in blue.
- **Players**: cloth and armour in the class's colours with `Team` plates (chest, back, shoulders,
  knees, helmet) and a `TeamGlow` cell or cross on the back; the game recolours those two
  materials. Each class has its own outline: the assault is broad, with a T-visor; the engineer
  has a brimmed helmet, goggles and rockets on their pack; the medic is white, with crosses; the
  recon has a hood and a jetpack. Keep big areas of orange, yellow or blue out of the class
  colours: they read as a team (a yellow helmet did).
- **Guns**: `GunMetal` (receivers, barrels) and `Polymer` (lower receivers, stocks) with `Dark`
  and `Trim` details, `Glow` charge pips, cell windows and muzzle emitters, a `Hazard` selector mark.
- **Budget**: about 2,000 to 5,000 triangles for a gun, 5,000 for a soldier, 5,000 to 15,500
  for a vehicle, 600 to 3,000 for a prop. Check `scripts/bench.sh` when adding much.

## Names the game relies on

| Model    | Node / material                  | Used for                                     |
|----------|----------------------------------|----------------------------------------------|
| tank, gunship, buggy | `Turret`, `Barrel`   | aiming the gun (yaw, pitch about the pivot)  |
| gunship  | `EngineL`, `EngineR`, `Missile0`..`Missile5` | tilting the engines; hiding missiles as they're fired |
| guns     | `Muzzle`                         | where shots and flashes start                |
| soldier  | `hips`, `spine`, `WeaponSocket`  | leg yaw, aim pitch, the held gun             |
| soldier_assault | animations `idle run sprint jump sit ride drive pilot gunner death facedown` | animation state       |
| any      | materials `Team`, `TeamGlow`     | team colours (players; vehicles' light lines; props) |

`cargo test -p client` checks these are present.
