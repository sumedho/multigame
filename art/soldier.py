"""The soldier: an armoured trooper built from rigid low-poly plates, each attached to a bone (no
skin weights, so there's nothing to paint and the facets stay crisp), plus its animations.

Sized to the game's player box (1.8 m tall, head hitbox centred 1.57 m up). "Team" and "TeamGlow"
plates are recoloured in the game to the player's team colour.

Named nodes the game uses:
- bones "hips" (yawed towards the direction of travel), "spine" (turned back to face the aim, and
  pitched with it), "head".
- "WeaponSocket" (on the chest): the gun goes here, origin at its grip, pointing forward.

Animations (glTF names): idle, run, sprint, jump, sit, ride, death (falling onto the back),
facedown (falling face down). The game plays run/sprint faster or
slower with speed, and backwards when backpedalling.
"""

import math

import bpy
from mathutils import Euler, Matrix, Vector

from lib import Part, to_blender

FPS = 30

# (name, head, tail, parent) in game coordinates; forward is -Z.
BONES = [
    ("hips", (0, 0.95, 0), (0, 1.10, 0), None),
    ("spine", (0, 1.10, 0), (0, 1.30, 0), "hips"),
    ("chest", (0, 1.30, 0), (0, 1.50, 0), "spine"),
    ("head", (0, 1.52, 0), (0, 1.80, 0), "chest"),
]
for s, side in ((-1, "L"), (1, "R")):
    BONES += [
        (f"upper_arm.{side}", (s * 0.24, 1.45, 0), (s * 0.25, 1.15, 0), "chest"),
        (f"forearm.{side}", (s * 0.25, 1.15, 0), (s * 0.25, 0.88, 0), f"upper_arm.{side}"),
        (f"thigh.{side}", (s * 0.11, 0.93, 0), (s * 0.11, 0.51, 0), "hips"),
        (f"shin.{side}", (s * 0.11, 0.51, 0), (s * 0.11, 0.09, 0), f"thigh.{side}"),
        (f"foot.{side}", (s * 0.11, 0.09, 0), (s * 0.11, 0.05, -0.15), f"shin.{side}"),
    ]

# Where the gun's grip sits, on the chest (its stock then rests against the right shoulder).
WEAPON_SOCKET = (0.16, 1.3, -0.2)
# Where the hands go (in the chest's rest frame): right on the grip, left on the handguard. The
# elbow hints say which way each elbow bends. Arms are solved to these by two-bone IK for every
# keyframe, so the hands stay on the gun whatever the body does.
HAND_TARGETS = {
    "R": ((0.16, 1.25, -0.2), (0.38, 1.0, 0.0)),
    "L": ((0.12, 1.29, -0.52), (-0.25, 1.0, -0.35)),
}
HAND_REACH = 0.07  # from the wrist to the middle of the palm


def plates():
    """The armour pieces: {bone: Part}."""
    parts = {}

    def part(bone):
        parts.setdefault(bone, Part(f"plate_{bone}"))
        return parts[bone]

    hips = part("hips")
    hips.box((0, 0.97, 0), (0.36, 0.2, 0.24), "Armor", chamfer=0.04)
    hips.box((0, 1.07, 0), (0.38, 0.05, 0.26), "Dark")  # belt
    hips.box((0, 1.0, -0.13), (0.14, 0.12, 0.03), "Team")  # front plate
    hips.mirror_x(lambda s: hips.box((s * 0.2, 1.02, 0.02), (0.05, 0.1, 0.12), "Trim"))  # pouches

    spine = part("spine")
    spine.box((0, 1.2, 0), (0.32, 0.22, 0.21), "Fabric", chamfer=0.03)

    chest = part("chest")
    chest.loft(
        [(-0.15, 0, 1.38, 0.2, 0.13, 0.05), (-0.12, 0, 1.40, 0.24, 0.15, 0.06), (0.12, 0, 1.40, 0.24, 0.15, 0.06), (0.14, 0, 1.38, 0.21, 0.13, 0.05)],
        "Team",
    )
    chest.box((0, 1.38, -0.155), (0.32, 0.2, 0.03), "Armor", chamfer=0.02)  # front plate
    chest.box((0, 1.52, 0.0), (0.26, 0.05, 0.2), "Fabric")  # collar
    # Backpack with a glowing team-coloured power cell.
    chest.box((0, 1.33, 0.22), (0.3, 0.36, 0.14), "Armor", chamfer=0.03)
    chest.box((0, 1.33, 0.295), (0.18, 0.22, 0.02), "TeamGlow")
    chest.mirror_x(lambda s: chest.cylinder((s * 0.11, 1.53, 0.2), (s * 0.11, 1.62, 0.2), 0.012, "Dark", sides=4))

    head = part("head")
    head.box((0, 1.55, 0), (0.1, 0.08, 0.1), "Fabric")  # neck
    head.loft(
        [(-0.15, 0, 1.68, 0.12, 0.1, 0.04), (-0.1, 0, 1.69, 0.14, 0.13, 0.05), (0.13, 0, 1.70, 0.14, 0.14, 0.05), (0.16, 0, 1.70, 0.11, 0.11, 0.04)],
        "Armor",
    )
    head.box((0, 1.69, -0.152), (0.22, 0.06, 0.02), "Visor")
    head.box((0, 1.82, 0.0), (0.06, 0.03, 0.22), "Team")  # crest stripe
    head.box((0.15, 1.7, 0.03), (0.03, 0.06, 0.08), "Trim")  # comms

    for s, side in ((-1, "L"), (1, "R")):
        ua = part(f"upper_arm.{side}")
        ua.box((s * 0.265, 1.44, 0), (0.15, 0.1, 0.17), "Team", chamfer=0.03)  # shoulder pad
        ua.box((s * 0.25, 1.29, 0), (0.1, 0.26, 0.1), "Fabric", chamfer=0.02)
        fa = part(f"forearm.{side}")
        fa.box((s * 0.25, 1.03, 0), (0.1, 0.22, 0.1), "Armor", chamfer=0.02)
        fa.box((s * 0.25, 0.85, 0), (0.08, 0.1, 0.08), "Dark")  # glove
        th = part(f"thigh.{side}")
        th.box((s * 0.11, 0.73, 0), (0.15, 0.38, 0.16), "Fabric", chamfer=0.03)
        th.box((s * 0.11, 0.76, -0.085), (0.12, 0.22, 0.03), "Armor")
        sh = part(f"shin.{side}")
        sh.box((s * 0.11, 0.5, -0.08), (0.12, 0.1, 0.05), "Team")  # knee pad
        sh.box((s * 0.11, 0.29, 0), (0.12, 0.36, 0.13), "Armor", chamfer=0.025)
        ft = part(f"foot.{side}")
        ft.box((s * 0.11, 0.05, -0.04), (0.12, 0.1, 0.26), "Dark", chamfer=0.02)
    return parts


# ---------------------------------------------------------------------------------------------
# Poses. Rotations are Euler XYZ degrees in each bone's own frame: for the limbs (which point
# down), +X swings the limb forward; for bones pointing up (hips, spine, chest, head), +X tips
# them backwards.
# ---------------------------------------------------------------------------------------------

# Arms are placed by IK (see HAND_TARGETS); poses that list arm bones (death) override that.
AIM = {}
ARM_BONES = ("upper_arm.L", "forearm.L", "upper_arm.R", "forearm.R")


def merged(*poses):
    out = {}
    for p in poses:
        out.update(p)
    return out


def stride(f, big=1.0):
    """Leg angles for a running stride at phase f (0..1)."""
    a = 2 * math.pi * f
    out = {}
    for side, phase in (("L", 0.0), ("R", math.pi)):
        swing = math.sin(a + phase)
        # Thigh swings forward and back; the knee bends most while the leg swings through.
        out[f"thigh.{side}"] = (35 * big * swing, 0, 0)
        out[f"shin.{side}"] = (-(20 + 55 * big * max(0.0, -math.cos(a + phase))), 0, 0)
        out[f"foot.{side}"] = (10 * swing, 0, 0)
    return out


def actions():
    """(name, length in frames, loop, keys) with keys = [(frame, {bone: rot}, {bone: game offset})]."""
    idle = [(f, merged(AIM, {"chest": (2 * math.sin(2 * math.pi * f / 60), 0, 0)}), {}) for f in (0, 15, 30, 45, 60)]
    run = []
    for f in range(0, 21, 5):
        k = f / 20
        bob = -0.04 * abs(math.cos(2 * math.pi * k))
        run.append((f, merged(AIM, stride(k), {"chest": (-6, 6 * math.sin(2 * math.pi * k), 0)}), {"hips": (0, bob, 0)}))
    sprint = []
    for f in range(0, 17, 4):
        k = f / 16
        bob = -0.06 * abs(math.cos(2 * math.pi * k))
        lean = {"chest": (-16, 8 * math.sin(2 * math.pi * k), 0), "head": (10, 0, 0)}
        sprint.append((f, merged(AIM, stride(k, 1.35), lean), {"hips": (0, bob, 0)}))
    tuck = {"thigh.L": (55, 0, 0), "shin.L": (-85, 0, 0), "thigh.R": (15, 0, 0), "shin.R": (-45, 0, 0)}
    jump = [(0, merged(AIM, tuck), {}), (10, merged(AIM, tuck), {})]
    seat = {"thigh.L": (88, 0, 4), "shin.L": (-88, 0, 0), "thigh.R": (88, 0, -4), "shin.R": (-88, 0, 0)}
    sit = [(0, merged(AIM, seat), {}), (10, merged(AIM, seat), {})]
    # Sitting on the floor with the legs out in front, as in a canoe (the Wasp).
    # Knees a little up, feet forward and just below the hips (under the deck ahead).
    legs_out = {"thigh.L": (100, 0, 4), "shin.L": (-25, 0, 0), "thigh.R": (100, 0, -4), "shin.R": (-25, 0, 0)}
    ride = [(0, merged(AIM, legs_out), {}), (10, merged(AIM, legs_out), {})]
    fallen = {
        "hips": (85, 0, 0),
        "spine": (8, 0, 0),
        "head": (25, 15, 0),
        "upper_arm.L": (-20, 0, 55),
        "upper_arm.R": (-35, 0, -50),
        "forearm.L": (20, 0, 0),
        "forearm.R": (35, 0, 0),
        "thigh.L": (15, 0, 10),
        "thigh.R": (35, 0, -8),
        "shin.R": (-40, 0, 0),
    }
    death = [
        (0, AIM, {}),
        (6, merged(AIM, {"hips": (15, 0, 0), "head": (20, 0, 0), "shin.L": (-30, 0, 0), "shin.R": (-35, 0, 0)}), {"hips": (0, -0.1, 0.1)}),
        (18, fallen, {"hips": (0, -0.72, 0.45)}),
        (24, fallen, {"hips": (0, -0.76, 0.5)}),
    ]
    # Face down, arms flung out ahead: shot from behind.
    fallen_front = {
        "hips": (-86, 0, 0),
        "spine": (-6, 0, 0),
        "head": (-18, 25, 0),
        "upper_arm.L": (150, 0, 30),
        "upper_arm.R": (115, 0, -45),
        "forearm.L": (25, 0, 0),
        "forearm.R": (50, 0, 0),
        "thigh.L": (-6, 0, 10),
        "thigh.R": (-14, 0, -8),
        "shin.R": (-22, 0, 0),
    }
    death_front = [
        (0, AIM, {}),
        (6, merged(AIM, {"hips": (-18, 0, 0), "head": (-15, 0, 0), "shin.L": (-30, 0, 0), "shin.R": (-35, 0, 0)}), {"hips": (0, -0.1, -0.1)}),
        (18, fallen_front, {"hips": (0, -0.74, -0.45)}),
        (24, fallen_front, {"hips": (0, -0.78, -0.5)}),
    ]
    return [
        ("idle", 60, True, idle),
        ("run", 20, True, run),
        ("sprint", 16, True, sprint),
        ("jump", 10, True, jump),
        ("sit", 10, True, sit),
        ("ride", 10, True, ride),
        ("death", 24, False, death),
        ("facedown", 24, False, death_front),
    ]


# Frames rendered by `build.py --preview`: (action, frame).
PREVIEWS = [("idle", 0), ("run", 5), ("sprint", 4), ("jump", 0), ("sit", 0), ("ride", 0), ("death", 24), ("facedown", 24)]


# ---------------------------------------------------------------------------------------------
# Building
# ---------------------------------------------------------------------------------------------


def build(player_spec):
    scene = bpy.context.scene
    scene.render.fps = FPS
    arm_data = bpy.data.armatures.new("SoldierRig")
    arm = bpy.data.objects.new("Soldier", arm_data)
    scene.collection.objects.link(arm)
    bpy.context.view_layer.objects.active = arm
    arm.select_set(True)

    bpy.ops.object.mode_set(mode="EDIT")
    for name, head, tail, parent in BONES:
        b = arm_data.edit_bones.new(name)
        b.head, b.tail = to_blender(head), to_blender(tail)
        b.roll = 0.0
        if parent:
            b.parent = arm_data.edit_bones[parent]
            b.use_connect = False
    bpy.ops.object.mode_set(mode="OBJECT")

    # Attach each plate to its bone, keeping it where it was built.
    for bone_name, part in plates().items():
        obj = part.to_object()
        attach(obj, arm, bone_name)
    socket = bpy.data.objects.new("WeaponSocket", None)
    scene.collection.objects.link(socket)
    socket.location = to_blender(WEAPON_SOCKET)
    attach(socket, arm, "chest", keep_location=True)

    for pb in arm.pose.bones:
        pb.rotation_mode = "XYZ"
    arm.animation_data_create()
    for name, length, loop, keys in actions():
        act = bpy.data.actions.new(name)
        act.use_fake_user = True
        arm.animation_data.action = act
        for frame, rots, locs in keys:
            for pb in arm.pose.bones:
                pb.rotation_euler = Euler([math.radians(a) for a in rots.get(pb.name, (0, 0, 0))], "XYZ")
                pb.location = bone_local_offset(pb, locs.get(pb.name, (0, 0, 0)))
            if not any(b in rots for b in ARM_BONES):
                for side in ("L", "R"):
                    solve_arm(arm, side)
            for pb in arm.pose.bones:
                pb.keyframe_insert("rotation_euler", frame=frame)
                pb.keyframe_insert("location", frame=frame)
        act.frame_range = (0, length)
        act.use_frame_range = True
        act.use_cyclic = loop
    arm.animation_data.action = bpy.data.actions["idle"]
    scene.frame_set(0)
    return arm


def solve_arm(arm, side):
    """Two-bone IK: point the upper arm and forearm so the hand reaches its target on the gun."""
    bpy.context.view_layer.update()
    upper = arm.pose.bones[f"upper_arm.{side}"]
    fore = arm.pose.bones[f"forearm.{side}"]
    chest = arm.pose.bones["chest"]
    # Targets are given in the chest's rest frame; carry them along with the posed chest.
    chest_move = chest.matrix @ chest.bone.matrix_local.inverted()
    target_game, hint_game = HAND_TARGETS[side]
    target = chest_move @ to_blender(target_game)
    hint = chest_move @ to_blender(hint_game)
    shoulder = upper.head.copy()
    l1, l2 = upper.bone.length, fore.bone.length + HAND_REACH
    to_target = target - shoulder
    d = min(to_target.length, (l1 + l2) * 0.999)
    direction = to_target.normalized()
    # Elbow: on the circle of points l1 from the shoulder and l2 from the hand, towards the hint.
    a = (l1 * l1 - l2 * l2 + d * d) / (2 * d)
    h = math.sqrt(max(l1 * l1 - a * a, 0.0))
    bend = (hint - shoulder) - direction * (hint - shoulder).dot(direction)
    bend = bend.normalized() if bend.length > 1e-6 else Vector((0, 0, -1))
    elbow = shoulder + direction * a + bend * h
    hand = shoulder + direction * d
    point_bone(upper, elbow - shoulder, bend)
    bpy.context.view_layer.update()
    point_bone(fore, hand - elbow, bend)
    bpy.context.view_layer.update()


def point_bone(pb, direction, up_hint):
    """Pose a bone (in armature space) so it points along `direction`."""
    y = direction.normalized()
    x = up_hint.cross(y)
    x = x.normalized() if x.length > 1e-6 else Vector((1, 0, 0))
    z = x.cross(y)
    m = Matrix((x, y, z)).transposed().to_4x4()
    m.translation = pb.head
    pb.matrix = m


def attach(obj, arm, bone_name, keep_location=False):
    """Parent obj to a bone without moving it."""
    bone = arm.data.bones[bone_name]
    world = obj.matrix_world.copy() if keep_location else Matrix.Identity(4)
    if keep_location:
        world = Matrix.Translation(obj.location)
    obj.parent = arm
    obj.parent_type = "BONE"
    obj.parent_bone = bone_name
    # A bone parent's frame is at the bone's tail.
    parent_frame = arm.matrix_world @ bone.matrix_local @ Matrix.Translation((0, bone.length, 0))
    obj.matrix_parent_inverse = parent_frame.inverted()
    obj.matrix_basis = world


def bone_local_offset(pb, game_offset):
    """A translation given in game space, as the bone's own location channel."""
    if game_offset == (0, 0, 0):
        return Vector((0, 0, 0))
    rest = pb.bone.matrix_local.to_3x3()
    return rest.inverted() @ to_blender(game_offset)


def preview_poses():
    """Labels for the preview poses, e.g. "run5"."""
    return [f"{name}{frame}" for name, frame in PREVIEWS]


def set_preview_pose(label):
    arm = bpy.data.objects["Soldier"]
    name, frame = next((n, f) for n, f in PREVIEWS if f"{n}{f}" == label)
    arm.animation_data.action = bpy.data.actions[name]
    bpy.context.scene.frame_set(frame)
