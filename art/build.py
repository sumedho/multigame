"""Builds every model and exports it as GLB. Run through scripts/build-art.sh, which passes the
game's specs and the output directory:

    blender --background --factory-startup --python art/build.py -- \
        --specs specs.json --out crates/client/src/models [--only gunship] [--preview dir]

`--preview` also renders each model from a few angles to PNGs, for checking the look without
running the game.
"""

import argparse
import json
import math
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))

import bpy  # noqa: E402
from mathutils import Vector  # noqa: E402

import lib  # noqa: E402
import vehicles  # noqa: E402

try:
    import weapons  # noqa: E402
except ImportError:
    weapons = None
try:
    import soldier  # noqa: E402
except ImportError:
    soldier = None


def models(specs):
    out = {name: (lambda f=f, name=name: f(specs["vehicles"][name]), False) for name, f in vehicles.BUILDERS.items()}
    if weapons:
        out.update({name: (f, False) for name, f in weapons.BUILDERS.items()})
    if soldier:
        out["soldier"] = (lambda: soldier.build(specs["player"]), True)
    return out


def preview(name, out_dir):
    """Render the model from three angles with Blender's flat Workbench renderer."""
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.display.shading.light = "STUDIO"
    scene.display.shading.color_type = "MATERIAL"
    scene.display.shading.show_shadows = True
    scene.render.resolution_x, scene.render.resolution_y = 900, 600
    scene.render.film_transparent = False
    world = bpy.data.worlds.new("World")
    world.color = (0.55, 0.62, 0.7)
    scene.world = world
    # The team-coloured parts are white in the file (the game tints them): show a team's colour.
    for mat in ("Team", "TeamGlow"):
        if name in vehicles.BUILDERS and bpy.data.materials.get(mat):
            bpy.data.materials[mat].diffuse_color = (0.05, 0.27, 1.0, 1.0)
    bpy.context.view_layer.update()
    meshes = [o for o in scene.objects if o.type == "MESH"]
    lo = Vector((min(min((o.matrix_world @ Vector(c))[i] for c in o.bound_box) for o in meshes) for i in range(3)))
    hi = Vector((max(max((o.matrix_world @ Vector(c))[i] for c in o.bound_box) for o in meshes) for i in range(3)))
    centre, size = (lo + hi) / 2, (hi - lo).length
    cam_data = bpy.data.cameras.new("PreviewCam")
    cam_data.lens = 50
    cam = bpy.data.objects.new("PreviewCam", cam_data)
    scene.collection.objects.link(cam)
    scene.camera = cam
    # Blender +Y is the model's front.
    views = {"front": (35, 20), "back": (215, 25), "side": (90, 8)}
    shots = [(view, angles, None) for view, angles in views.items()]
    if name == "soldier" and soldier:
        # One shot per animation pose, from the front-side.
        shots = [(label, (40, 12), None) for label in soldier.preview_poses()]
        shots += [("idle0_side", (90, 5), None), ("idle0_front", (0, 5), None), ("ride0_side", (90, 0), None)]
    for view, (yaw, pitch), _ in shots:
        if name == "soldier" and soldier:
            soldier.set_preview_pose(view.split("_")[0])
        d = Vector((math.sin(math.radians(yaw)) * math.cos(math.radians(pitch)), math.cos(math.radians(yaw)) * math.cos(math.radians(pitch)), math.sin(math.radians(pitch))))
        cam.location = centre + d * size * (1.6 if name == "soldier" else 1.25)
        cam.rotation_euler = (centre - cam.location).to_track_quat("-Z", "Y").to_euler()
        scene.render.filepath = os.path.join(out_dir, f"{name}_{view}.png")
        bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(cam)


def main():
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    p = argparse.ArgumentParser()
    p.add_argument("--specs", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--only")
    p.add_argument("--preview")
    args = p.parse_args(argv)
    with open(args.specs) as f:
        specs = json.load(f)
    os.makedirs(args.out, exist_ok=True)
    for name, (build, animated) in models(specs).items():
        if args.only and name not in args.only.split(","):
            continue
        lib.reset()
        build()
        lib.export(os.path.join(args.out, f"{name}.glb"), animations=animated)
        if args.preview and name == "soldier" and weapons:
            # Previews only: put a rifle in its hands to check the grip and aim.
            gun = weapons.rifle()
            gun.parent = bpy.data.objects["WeaponSocket"]
        if args.preview:
            os.makedirs(args.preview, exist_ok=True)
            preview(name, args.preview)


main()
