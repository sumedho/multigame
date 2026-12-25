"""The soldiers, one per class: a cloth body and armour built from rigid pieces, each attached to a
bone (no skin weights, so there's nothing to paint and the facets stay crisp; ball joints fill the
bends), plus the animations they share.

Sized to the game's player box (1.8 m tall, head hitbox centred 1.57 m up). "Team" and "TeamGlow"
plates are recoloured in the game to the player's team colour.

Named nodes the game uses:
- bones "hips" (yawed towards the direction of travel), "spine" (turned back to face the aim, and
  pitched with it), "head".
- "WeaponSocket" (on the chest): the gun goes here, origin at its grip, pointing forward.

Animations (glTF names): idle, run, sprint, jump, sit, ride, drive, pilot, gunner, death (falling onto the back),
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
# The same for whoever's driving: hands on the buggy's wheel and the Wasp's bars (placed to match
# in vehicles.py), elbows down and out.
CONTROLS = {
    "drive": {"R": ((0.15, 1.06, -0.40), (0.42, 0.95, -0.1)), "L": ((-0.15, 1.06, -0.40), (-0.42, 0.95, -0.1))},
    # At the deck gun, standing: `0.45 - 0.19` m ahead, at the height of the grips.
    "gunner": {"R": ((0.13, 1.225, -0.26), (0.45, 1.05, 0.05)), "L": ((-0.13, 1.225, -0.26), (-0.45, 1.05, 0.05))},
    "pilot": {"R": ((0.19, 1.20, -0.42), (0.45, 1.0, -0.1)), "L": ((-0.19, 1.20, -0.42), (-0.45, 1.0, -0.1))},
}
HAND_REACH = 0.07  # from the wrist to the middle of the palm


# Each class's cloth and armour colours (its shape comes from `_kit`).
CLASSES = {
    "assault": {"cloth": "Fabric", "armor": "Armor"},
    "engineer": {"cloth": "Canvas", "armor": "Armor"},
    "medic": {"cloth": "Fabric", "armor": "White"},
    "recon": {"cloth": "Olive", "armor": "Armor"},
}


def plates(cls):
    """The pieces of a soldier of class `cls`: {bone: Part}. A cloth body with ball joints (so
    bending never opens a gap), armour over it, and what makes the class recognisable at a
    distance: the helmet, the shoulders and what's on its back."""
    cloth, armor = CLASSES[cls]["cloth"], CLASSES[cls]["armor"]
    parts = {}

    def part(bone):
        return parts.setdefault(bone, Part(f"plate_{bone}", bevel=0.007, ao=0.11, grid=0.3))

    hips = part("hips")
    hips.loft_y([(0.83, 0, 0, 0.09, 0.09, 0.03), (0.91, 0, 0, 0.165, 0.118, 0.045), (1.05, 0, 0, 0.15, 0.105, 0.045)], cloth)
    hips.loft_y([(1.015, 0, 0, 0.17, 0.122, 0.045), (1.065, 0, 0, 0.166, 0.118, 0.045)], "Strap")  # belt
    hips.box((0, 1.04, -0.124), (0.07, 0.045, 0.016), "ArmorLight")  # buckle
    hips.loft_y([(0.87, 0, -0.118, 0.035, 0.012, 0.005), (0.98, 0, -0.128, 0.065, 0.014, 0.008), (1.005, 0, -0.126, 0.06, 0.012, 0.008)], armor)
    for x, z in ((0.172, -0.04), (0.175, 0.05), (0.085, 0.125), (-0.085, 0.125)):  # belt pouches
        for s in ((1, -1) if z < 0.1 else (1,)):
            wide = (0.045, 0.085) if z < 0.1 else (0.085, 0.045)
            hips.box((s * x, 0.985, z), (wide[0], 0.09, wide[1]), "Strap", chamfer=0.01)
            hips.box((s * x, 1.022, z), (wide[0] + 0.008, 0.022, wide[1] + 0.008), cloth, chamfer=0.006)

    spine = part("spine")
    spine.loft_y([(1.02, 0, 0, 0.142, 0.1, 0.04), (1.13, 0, 0, 0.13, 0.092, 0.04), (1.27, 0, 0, 0.155, 0.108, 0.04)], cloth)
    for y, w in ((1.095, 0.07), (1.145, 0.078), (1.195, 0.088)):  # stomach plates
        spine.box((0, y, -0.1), (w * 2, 0.042, 0.03), armor, chamfer=0.008)

    chest = part("chest")
    chest.loft_y([(1.2, 0, 0, 0.148, 0.103, 0.04), (1.34, 0, 0, 0.19, 0.125, 0.05), (1.46, 0, 0, 0.19, 0.12, 0.05), (1.53, 0, 0, 0.1, 0.08, 0.03)], cloth)
    # Breastplate and back yoke in the team's colour, with an armoured rib between.
    chest.loft_y([(1.245, 0, -0.08, 0.105, 0.05, 0.03), (1.32, 0, -0.085, 0.165, 0.066, 0.035), (1.44, 0, -0.078, 0.165, 0.064, 0.035), (1.505, 0, -0.055, 0.115, 0.05, 0.03)], "Team")
    chest.loft_y([(1.25, 0, -0.142, 0.022, 0.012, 0.004), (1.33, 0, -0.156, 0.034, 0.014, 0.006), (1.45, 0, -0.148, 0.028, 0.014, 0.006)], armor)
    chest.loft_y([(1.3, 0, 0.075, 0.15, 0.05, 0.03), (1.44, 0, 0.075, 0.165, 0.055, 0.035), (1.515, 0, 0.05, 0.12, 0.05, 0.03)], "Team")
    chest.mirror_x(lambda s: chest.box((s * 0.105, 1.43, -0.147), (0.05, 0.012, 0.008), "Dark"))  # vents
    chest.mirror_x(lambda s: chest.limb([((s * 0.1, 1.515, -0.09), 0.02, 0.006), ((s * 0.105, 1.54, 0.0), 0.02, 0.006), ((s * 0.1, 1.51, 0.1), 0.02, 0.006)], "Strap"))
    chest.loft_y([(1.5, 0, 0.0, 0.1, 0.092, 0.035), (1.56, 0, 0.005, 0.086, 0.084, 0.03)], armor)  # collar

    head = part("head")
    head.loft_y([(1.52, 0, 0, 0.055, 0.055, 0.02), (1.62, 0, 0, 0.055, 0.055, 0.02)], "Rubber")

    for s, side in ((-1, "L"), (1, "R")):
        ua = part(f"upper_arm.{side}")
        ua.ball((s * 0.235, 1.45, 0), 0.07, cloth)
        ua.loft_y([(1.17, s * 0.25, 0, 0.04, 0.044, 0.014), (1.3, s * 0.25, 0, 0.05, 0.054, 0.018), (1.43, s * 0.245, 0, 0.052, 0.058, 0.018)], cloth)
        ua.ball((s * 0.25, 1.15, 0), 0.047, "Rubber")  # elbow
        fa = part(f"forearm.{side}")
        fa.loft_y([(0.92, s * 0.25, 0, 0.034, 0.038, 0.012), (1.03, s * 0.25, 0, 0.044, 0.048, 0.015), (1.12, s * 0.25, 0, 0.04, 0.044, 0.014)], cloth)
        fa.loft_y([(0.925, s * 0.25, 0, 0.042, 0.046, 0.015), (0.94, s * 0.25, 0, 0.045, 0.049, 0.015), (1.06, s * 0.25, 0, 0.054, 0.058, 0.018), (1.075, s * 0.25, 0, 0.05, 0.054, 0.018)], armor)  # gauntlet
        # Glove: the back of the hand and curled fingers.
        fa.loft_y([(0.835, s * 0.25, 0, 0.03, 0.038, 0.012), (0.88, s * 0.25, 0, 0.036, 0.042, 0.012), (0.925, s * 0.25, 0, 0.032, 0.036, 0.012)], "Glove")
        fa.loft_y([(0.8, s * 0.25 - s * 0.008, 0, 0.026, 0.036, 0.012), (0.842, s * 0.25, 0, 0.032, 0.04, 0.012)], "Rubber")
        th = part(f"thigh.{side}")
        x = s * 0.105
        th.ball((x, 0.91, 0), 0.085, cloth)
        th.loft_y([(0.53, s * 0.11, 0, 0.052, 0.058, 0.018), (0.72, s * 0.11, 0, 0.068, 0.078, 0.024), (0.9, x, 0, 0.076, 0.088, 0.026)], cloth)
        th.loft_y([(0.6, s * 0.115, -0.05, 0.042, 0.032, 0.012), (0.73, s * 0.118, -0.062, 0.058, 0.036, 0.016), (0.83, s * 0.12, -0.062, 0.052, 0.034, 0.016)], armor)
        th.loft_y([(0.655, s * 0.11, 0, 0.069, 0.075, 0.024), (0.68, s * 0.11, 0, 0.071, 0.078, 0.024)], "Strap")
        th.ball((s * 0.11, 0.51, 0), 0.058, "Rubber")  # knee
        sh = part(f"shin.{side}")
        sh.loft_y([(0.1, s * 0.11, 0, 0.044, 0.05, 0.015), (0.32, s * 0.11, 0.008, 0.056, 0.068, 0.02), (0.48, s * 0.11, 0, 0.05, 0.056, 0.018)], cloth)
        sh.loft_y([(0.13, s * 0.11, -0.022, 0.046, 0.04, 0.014), (0.33, s * 0.11, -0.026, 0.06, 0.052, 0.018), (0.42, s * 0.11, -0.024, 0.054, 0.046, 0.016)], armor)  # greave
        sh.loft_y([(0.425, s * 0.11, -0.055, 0.036, 0.024, 0.01), (0.49, s * 0.11, -0.066, 0.054, 0.032, 0.014), (0.555, s * 0.11, -0.058, 0.042, 0.022, 0.01)], "Team")  # knee pad
        ft = part(f"foot.{side}")
        ft.ball((s * 0.11, 0.09, 0), 0.05, "Rubber")
        ft.loft([(-0.175, s * 0.11, 0.045, 0.038, 0.022, 0.01), (-0.1, s * 0.11, 0.06, 0.05, 0.036, 0.014), (0.0, s * 0.11, 0.075, 0.05, 0.055, 0.014), (0.08, s * 0.11, 0.065, 0.044, 0.045, 0.014)], "Dark")
        ft.box((s * 0.11, 0.014, -0.045), (0.108, 0.028, 0.275), "Rubber", chamfer=0.006)  # sole
        ft.box((s * 0.11, 0.055, -0.155), (0.082, 0.045, 0.05), armor, chamfer=0.012)  # toe cap
    _kit(cls, part, cloth, armor)
    # Sturdier than the bones suggest: thicker legs, and the head set down into the shoulders.
    for s in (-1, 1):
        for bone in ("thigh", "shin", "foot"):
            part(f"{bone}.{'L' if s < 0 else 'R'}").reshape((s * 0.11, 0, 0), (1.14, 1.0, 1.12 if bone != "foot" else 1.05))
    head.reshape((0, 1.7, 0), (1.05, 1.0, 1.05), (0, -0.035, 0))
    return parts


def _shoulder(ua, s, scale=1.0, mat="Team"):
    """A pauldron over the shoulder."""
    k = scale
    ua.loft_y(
        [(1.45 - 0.09 * k, s * 0.288, 0, 0.032 * k, 0.068 * k, 0.014), (1.45, s * 0.284, 0, 0.056 * k, 0.088 * k, 0.022), (1.45 + 0.05 * k, s * 0.27, 0, 0.055 * k, 0.078 * k, 0.022), (1.45 + 0.08 * k, s * 0.255, 0, 0.028 * k, 0.05 * k, 0.012)],
        mat,
    )


def _shell(head, mat, wide=1.0, top=1.83):
    """The common helmet shell."""
    head.loft_y(
        [
            (1.575, 0, 0.012, 0.075 * wide, 0.092, 0.03),
            (1.63, 0, 0.004, 0.106 * wide, 0.126, 0.042),
            (1.72, 0, 0.008, 0.12 * wide, 0.14, 0.048),
            (top - 0.04, 0, 0.012, 0.1 * wide, 0.118, 0.044),
            (top, 0, 0.018, 0.055 * wide, 0.068, 0.028),
        ],
        mat,
    )


def _visor(head, y, height, out=0.0):
    """A wrap-round visor: a flat front and two swept-back sides, in a dark frame."""
    for grow, back, mat in ((0.014, 0.006, "Dark"), (0.0, 0.0, "Visor")):
        h = height / 2 + grow / 2
        z = -0.139 - out + back
        ring = lambda y: [Vector(p) for p in ((-0.112 - grow / 2, y, z + 0.066), (-0.062, y, z), (0.062, y, z), (0.112 + grow / 2, y, z + 0.066), (0.09, y, z + 0.09), (-0.09, y, z + 0.09))]
        head.ring_strip([ring(y - h), ring(y + h)], mat)


def _cross(p, at, size, axis, mat):
    """A medic's cross lying on a face that looks along `axis` ("x" or "z")."""
    for a, b in ((size, size * 0.32), (size * 0.32, size)):
        p.box(at, (0.008, a, b) if axis == "x" else (a, b, 0.008), mat)


def _kit(cls, part, cloth, armor):
    """What only this class wears."""
    chest, head, hips = part("chest"), part("head"), part("hips")
    arms = {s: part(f"upper_arm.{side}") for s, side in ((-1, "L"), (1, "R"))}
    thighs = {s: part(f"thigh.{side}") for s, side in ((-1, "L"), (1, "R"))}
    if cls == "assault":
        # The heavy: big layered shoulders, a gorget up to the jaw, a T-shaped visor, grenades
        # slung across the chest and a belt of shells.
        for s, ua in arms.items():
            _shoulder(ua, s, 1.22)
            ua.loft_y([(1.27, s * 0.292, 0, 0.02, 0.06, 0.008), (1.37, s * 0.3, 0, 0.03, 0.075, 0.012)], armor)
        chest.loft_y([(1.49, 0, -0.01, 0.135, 0.115, 0.045), (1.58, 0, 0.0, 0.118, 0.115, 0.045)], armor)
        _shell(head, armor, 1.04)
        _visor(head, 1.705, 0.042)
        head.box((0, 1.65, -0.138), (0.034, 0.075, 0.02), "Dark")
        head.box((0, 1.655, -0.147), (0.016, 0.06, 0.012), "Visor")
        head.mirror_x(lambda s: head.loft([(-0.145, s * 0.055, 1.625, 0.03, 0.034, 0.01), (-0.04, s * 0.098, 1.635, 0.022, 0.045, 0.01)], armor))  # cheek guards
        head.box((0, 1.75, -0.135), (0.2, 0.026, 0.045), armor, chamfer=0.008)  # brow
        head.loft([(-0.11, 0, 1.79, 0.024, 0.014, 0.004), (-0.04, 0, 1.835, 0.03, 0.018, 0.005), (0.08, 0, 1.838, 0.03, 0.018, 0.005), (0.15, 0, 1.775, 0.022, 0.014, 0.004)], "Team")
        for i in range(4):  # the bandolier: a strap with grenades
            t = i / 3
            x, y = -0.115 + 0.2 * t, 1.44 - 0.16 * t
            chest.cylinder((x, y - 0.028, -0.172), (x, y + 0.02, -0.172), 0.019, "Olive", sides=8)
            chest.cylinder((x, y + 0.02, -0.172), (x, y + 0.034, -0.172), 0.012, "Hazard", sides=8)
        chest.limb([((-0.16, 1.49, -0.115), 0.022, 0.005), ((-0.1, 1.42, -0.153), 0.022, 0.005), ((0.1, 1.265, -0.143), 0.022, 0.005), ((0.15, 1.22, -0.09), 0.022, 0.005)], "Strap", up=(0, 0, 1))
        _pack(chest, "Armor", 0.29, 0.3, 0.11)
        chest.box((0, 1.5, 0.19), (0.26, 0.07, 0.09), cloth, chamfer=0.02)  # bedroll
    elif cls == "engineer":
        # The sapper: a hard hat with a brim and lamp over round goggles, a tall frame pack with
        # spare rockets standing out of it, and tools. (The hat was hazard yellow once: at a
        # distance that read as the orange team.)
        for s, ua in arms.items():
            _shoulder(ua, s, 1.0)
            fa = part(f"forearm.{'L' if s < 0 else 'R'}")
            fa.loft_y([(0.985, s * 0.25, 0, 0.053, 0.057, 0.017), (1.01, s * 0.25, 0, 0.055, 0.059, 0.017)], "ArmorLight")
        _shell(head, "Team", 1.02, 1.835)
        head.loft_y([(1.57, 0, -0.012, 0.077, 0.092, 0.03), (1.63, 0, -0.006, 0.11, 0.126, 0.042), (1.7, 0, 0.0, 0.124, 0.142, 0.048)], armor)  # face mask
        head.loft_y([(1.735, 0, -0.012, 0.15, 0.18, 0.055), (1.75, 0, -0.008, 0.144, 0.172, 0.055)], "Team")  # brim
        head.mirror_x(lambda s: head.cylinder((s * 0.05, 1.69, -0.12), (s * 0.052, 1.69, -0.165), 0.043, "Dark", sides=10))
        head.mirror_x(lambda s: head.cylinder((s * 0.052, 1.69, -0.163), (s * 0.052, 1.69, -0.167), 0.024, "Visor", sides=10))
        head.box((0, 1.612, -0.12), (0.09, 0.04, 0.05), "Trim", chamfer=0.012)  # breather and its filters
        head.mirror_x(lambda s: head.cylinder((s * 0.05, 1.612, -0.12), (s * 0.1, 1.606, -0.1), 0.026, "Rubber", sides=8))
        head.box((0, 1.695, -0.135), (0.24, 0.026, 0.02), "Strap")  # goggle strap
        head.box((0, 1.79, -0.115), (0.06, 0.045, 0.05), "Dark", chamfer=0.01)
        head.box((0, 1.79, -0.142), (0.042, 0.028, 0.006), "Light")
        head.box((0, 1.835, 0.02), (0.05, 0.02, 0.15), "ArmorLight", chamfer=0.005)
        _pack(chest, cloth, 0.3, 0.38, 0.12)
        for x in (0.07, 0.125):  # spare rockets
            chest.cylinder((x, 1.36, 0.225), (x, 1.68, 0.225), 0.026, "ArmorLight", sides=8)
            chest.cylinder((x, 1.68, 0.225), (x, 1.74, 0.225), 0.026, "Dark", sides=8, radius_b=0.006)
        chest.cylinder((-0.17, 1.2, 0.2), (-0.17, 1.44, 0.2), 0.035, "Trim", sides=8)  # gas bottle
        chest.cylinder((-0.17, 1.44, 0.2), (-0.17, 1.47, 0.2), 0.016, "Dark", sides=8)
        chest.mirror_x(lambda s: chest.box((s * 0.1, 1.29, -0.155), (0.075, 0.07, 0.035), "Strap", chamfer=0.01))
        thighs[1].box((0.19, 0.76, 0.01), (0.03, 0.17, 0.08), "Strap", chamfer=0.008)  # tool roll
        thighs[1].limb([((0.195, 0.72, -0.01), 0.008, 0.012), ((0.195, 0.89, -0.01), 0.008, 0.012)], "Trim", up=(0, 0, 1))
        thighs[1].box((0.195, 0.9, -0.01), (0.02, 0.035, 0.045), "Trim")
    elif cls == "medic":
        # White plate, a smooth round helmet with a tall face shield, and a white case on the back
        # with a glowing cross.
        for s, ua in arms.items():
            _shoulder(ua, s, 0.98)
            ua.loft_y([(1.28, s * 0.292, 0, 0.014, 0.05, 0.006), (1.37, s * 0.3, 0, 0.018, 0.056, 0.008)], "White")
            _cross(ua, (s * 0.318, 1.33, 0), 0.055, "x", "TeamGlow")
        _shell(head, "White", 1.03, 1.835)
        _visor(head, 1.685, 0.085, 0.004)
        head.mirror_x(lambda s: head.cylinder((s * 0.112, 1.69, 0.04), (s * 0.136, 1.69, 0.04), 0.036, "Armor", sides=10))
        head.loft_y([(1.572, 0, -0.03, 0.06, 0.09, 0.025), (1.63, 0, -0.03, 0.085, 0.108, 0.035)], "Armor")
        head.loft([(-0.1, 0, 1.8, 0.03, 0.012, 0.004), (-0.03, 0, 1.838, 0.036, 0.014, 0.005), (0.09, 0, 1.838, 0.036, 0.014, 0.005), (0.15, 0, 1.775, 0.03, 0.012, 0.004)], "Team")
        chest.box((0, 1.34, 0.215), (0.31, 0.32, 0.15), "White", chamfer=0.03)
        chest.box((0, 1.34, 0.215), (0.32, 0.028, 0.158), "Armor", chamfer=0.03)  # the lid's seam
        chest.box((0, 1.505, 0.215), (0.12, 0.03, 0.04), "Dark", chamfer=0.008)  # handle
        _cross(chest, (0, 1.34, 0.297), 0.2, "z", "TeamGlow")
        hips.box((-0.2, 0.93, 0.03), (0.075, 0.16, 0.15), "White", chamfer=0.015)  # satchel
        _cross(hips, (-0.24, 0.93, 0.03), 0.075, "x", "TeamGlow")
        chest.cylinder((0.1, 1.27, -0.165), (0.1, 1.37, -0.165), 0.014, "White", sides=8)  # injectors
        chest.cylinder((0.135, 1.27, -0.155), (0.135, 1.37, -0.155), 0.014, "White", sides=8)
    else:
        # The scout: a hood and scarf round a one-eyed mask, light shoulders, and the jetpack's two
        # thrusters.
        _shoulder(arms[1], 1, 0.85)
        arms[-1].loft_y([(1.33, -0.275, 0, 0.04, 0.066, 0.014), (1.47, -0.268, 0, 0.055, 0.076, 0.02), (1.52, -0.245, 0, 0.03, 0.05, 0.012)], "Team")
        _shell(head, "Armor", 0.92, 1.79)
        # Hood: over the top, sides and back, open in front, peaked.
        hood = lambda z, w, lo, hi: [Vector(p) for p in ((-w, lo, z), (-w * 1.05, (lo + hi) / 2, z), (-w * 0.62, hi - 0.02, z), (0, hi, z), (w * 0.62, hi - 0.02, z), (w * 1.05, (lo + hi) / 2, z), (w, lo, z))]
        head.ring_strip([hood(-0.165, 0.112, 1.62, 1.808), hood(-0.09, 0.135, 1.56, 1.832), hood(0.05, 0.142, 1.53, 1.835), hood(0.14, 0.12, 1.51, 1.785), hood(0.18, 0.075, 1.51, 1.7)], cloth)
        head.loft_y([(1.58, 0, -0.045, 0.062, 0.105, 0.025), (1.65, 0, -0.045, 0.09, 0.12, 0.035), (1.74, 0, -0.045, 0.094, 0.12, 0.035)], "Armor")
        head.cylinder((0.04, 1.69, -0.15), (0.042, 1.69, -0.195), 0.034, "Dark", sides=10)
        head.cylinder((0.042, 1.69, -0.194), (0.042, 1.69, -0.2), 0.025, "Visor", sides=10)
        head.box((-0.045, 1.69, -0.166), (0.055, 0.014, 0.008), "Visor")
        chest.loft_y([(1.45, 0, 0.0, 0.2, 0.155, 0.06), (1.515, 0, -0.005, 0.175, 0.145, 0.06), (1.575, 0, 0.0, 0.115, 0.12, 0.045)], cloth)  # scarf
        chest.loft_y([(1.33, -0.07, -0.165, 0.035, 0.008, 0.004), (1.5, -0.05, -0.14, 0.045, 0.012, 0.005)], cloth)  # its tail
        chest.box((0, 1.36, 0.175), (0.16, 0.26, 0.09), "Armor", chamfer=0.02)
        chest.box((0, 1.37, 0.224), (0.07, 0.16, 0.012), "TeamGlow")
        for s in (-1, 1):  # thrusters
            chest.cylinder((s * 0.115, 1.46, 0.21), (s * 0.115, 1.52, 0.205), 0.05, "ArmorLight", sides=10, radius_b=0.026)
            chest.cylinder((s * 0.115, 1.24, 0.21), (s * 0.115, 1.46, 0.21), 0.052, "ArmorLight", sides=10)
            chest.cylinder((s * 0.115, 1.38, 0.21), (s * 0.115, 1.41, 0.21), 0.056, "Team", sides=10)
            chest.cylinder((s * 0.12, 1.17, 0.215), (s * 0.115, 1.24, 0.21), 0.05, "Dark", sides=10, radius_b=0.036)
            chest.cylinder((s * 0.12, 1.168, 0.215), (s * 0.12, 1.172, 0.215), 0.034, "Glow", sides=10)
            chest.wing((s * 0.16, 1.36, 0.215), (s * 0.235, 1.3, 0.215), 0.1, 0.05, 0.014, "Armor", sweep=0.03)
        chest.cylinder((-0.06, 1.48, 0.19), (-0.06, 1.78, 0.2), 0.005, "Dark", sides=5)  # aerial
        thighs[1].box((0.19, 0.77, 0.0), (0.035, 0.15, 0.07), "Strap", chamfer=0.008)  # holster


def _pack(chest, mat, width, height, depth):
    """A backpack with the team's glowing power cell, straps and a frame."""
    y, z = 1.34, 0.135 + depth / 2
    chest.box((0, y, z), (width, height, depth), mat, chamfer=0.028)
    chest.mirror_x(lambda s: chest.box((s * width * 0.36, y, z + 0.006), (0.026, height * 1.02, depth + 0.004), "Strap"))
    chest.box((0, y - 0.01, z + depth / 2 + 0.006), (width * 0.42, height * 0.56, 0.02), "Dark", chamfer=0.006)
    chest.box((0, y - 0.01, z + depth / 2 + 0.016), (width * 0.3, height * 0.44, 0.012), "TeamGlow")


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
    # The same two seats with the hands on the controls: the Wasp's rider leans into it.
    drive = [(0, seat, {}), (10, seat, {})]
    crouch = {"spine": (-9, 0, 0), "chest": (-7, 0, 0), "head": (13, 0, 0)}
    pilot = [(0, merged(legs_out, crouch), {}), (10, merged(legs_out, crouch), {})]
    # Braced behind the deck gun: one foot forward, knees soft.
    braced = {"thigh.L": (16, 0, 5), "shin.L": (-14, 0, 0), "thigh.R": (-10, 0, -7), "shin.R": (-10, 0, 0), "foot.R": (12, 0, 0), "head": (-5, 0, 0)}
    gunner = [(f, merged(braced, {"chest": (-3 + 1.5 * math.sin(2 * math.pi * f / 60), 0, 0)}), {"hips": (0, -0.02, 0)}) for f in (0, 15, 30, 45, 60)]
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
        ("drive", 10, True, drive),
        ("pilot", 10, True, pilot),
        ("gunner", 60, True, gunner),
        ("death", 24, False, death),
        ("facedown", 24, False, death_front),
    ]


# Frames rendered by `build.py --preview`: (action, frame).
PREVIEWS = [("idle", 0), ("run", 5), ("sprint", 4), ("jump", 0), ("sit", 0), ("ride", 0), ("drive", 0), ("pilot", 0), ("gunner", 0), ("death", 24), ("facedown", 24)]


# ---------------------------------------------------------------------------------------------
# Building
# ---------------------------------------------------------------------------------------------


def build(player_spec, cls):
    """A soldier of one class. Every class has the same skeleton, so the game plays the assault's
    animations on all of them; the others only carry the idle one (which is what gives their
    bones animation targets)."""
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
    for bone_name, part in plates(cls).items():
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
        if cls != "assault" and name != "idle":
            continue
        act = bpy.data.actions.new(name)
        act.use_fake_user = True
        arm.animation_data.action = act
        for frame, rots, locs in keys:
            for pb in arm.pose.bones:
                pb.rotation_euler = Euler([math.radians(a) for a in rots.get(pb.name, (0, 0, 0))], "XYZ")
                pb.location = bone_local_offset(pb, locs.get(pb.name, (0, 0, 0)))
            if not any(b in rots for b in ARM_BONES):
                for side in ("L", "R"):
                    solve_arm(arm, side, CONTROLS.get(name, HAND_TARGETS)[side])
            for pb in arm.pose.bones:
                pb.keyframe_insert("rotation_euler", frame=frame)
                pb.keyframe_insert("location", frame=frame)
        act.frame_range = (0, length)
        act.use_frame_range = True
        act.use_cyclic = loop
    arm.animation_data.action = bpy.data.actions["idle"]
    scene.frame_set(0)
    return arm


def solve_arm(arm, side, reach_for):
    """Two-bone IK: point the upper arm and forearm so the hand reaches its target (and elbow
    hint) on the gun or the controls."""
    bpy.context.view_layer.update()
    upper = arm.pose.bones[f"upper_arm.{side}"]
    fore = arm.pose.bones[f"forearm.{side}"]
    chest = arm.pose.bones["chest"]
    # Targets are given in the chest's rest frame; carry them along with the posed chest.
    chest_move = chest.matrix @ chest.bone.matrix_local.inverted()
    target_game, hint_game = reach_for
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
