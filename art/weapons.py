"""The guns (and the engineer's launcher): one model each, used both as the first-person viewmodel and in third-person hands.

Origin: the middle of the receiver, where the hand grips it. Forward is -Z. A "Muzzle" node marks
the end of the barrel (shots and muzzle flashes start there).

The game relies on a few measurements, so keep them when reshaping a gun:
- the "Muzzle" nodes (`models::muzzle` in the client; a test checks);
- each gun's sight line (`models::sight_eye`): nothing behind the sight may stand above it;
- the pistol grip at the origin and something to hold about 0.32 m ahead of it (the soldier's
  hands are placed there: `soldier.HAND_TARGETS`).

Built from a few shared pieces (`_receiver`, `_fire_group`, `_cell`, `_rail`, `_barrel`): a
two-tone receiver (machined `GunMetal` upper, `Polymer` lower and furniture), a slotted rail, a
trigger and guard, and an energy cell for a magazine with a glowing window.
"""

from mathutils import Vector

from lib import Part, empty, rot_x

METAL, POLY = "GunMetal", "Polymer"


def _gun(name):
    return Part(name, bevel=0.0022, ao=0.035, grid=0.12)


def _receiver(p, front, back, height=0.11, width=0.075):
    """The body, from `front` ahead of the grip to `back` behind it, its flat top at height / 2:
    a metal upper with a narrowed nose and a sloped tail over a shorter polymer lower, with an
    ejection port on the right, a charging handle on the left, a seam line and charge pips."""
    top, w = height / 2, width / 2
    uh = height * 0.3  # the upper's half height
    p.loft(
        [
            (-front, 0, top - uh, w * 0.84, uh - 0.003, 0.012),
            (-front + 0.035, 0, top - uh, w, uh, 0.014),
            (back - 0.06, 0, top - uh, w, uh, 0.014),
            (back, 0, top - uh - 0.008, w * 0.9, uh - 0.008, 0.012),
        ],
        METAL,
    )
    lh = height * 0.22
    low = -height / 2 + lh
    p.loft(
        [
            (-front * 0.82, 0, low + 0.012, w - 0.006, lh - 0.008, 0.008),
            (-front * 0.82 + 0.04, 0, low, w - 0.004, lh + 0.004, 0.01),
            (back * 0.8 - 0.03, 0, low, w - 0.004, lh + 0.004, 0.01),
            (back * 0.8, 0, low + 0.01, w - 0.008, lh - 0.006, 0.008),
        ],
        POLY,
    )
    p.box((w + 0.0005, top - uh * 0.75, -0.035), (0.003, uh * 0.8, 0.075), "Dark")  # ejection port
    p.box((-w - 0.006, top - uh * 0.7, 0.03), (0.014, 0.012, 0.022), "Dark")  # charging handle
    p.box((-w - 0.0005, top - uh * 0.7, -0.03), (0.003, 0.006, 0.1), "Dark")  # ...and its slot
    seam = top - uh * 2 + 0.004
    p.mirror_x(lambda s: p.box((s * (w + 0.0005), seam, (back - front) / 2), (0.003, 0.004, (front + back) * 0.8), "Trim"))
    # Charge pips along both flanks, and a selector mark.
    for i in range(3):
        p.mirror_x(lambda s, i=i: p.box((s * (w + 0.001), seam + 0.016, back * 0.5 - i * 0.022), (0.003, 0.008, 0.014), "Glow"))
    p.box((-w - 0.001, seam + 0.014, back * 0.5 + 0.03), (0.003, 0.01, 0.01), "Hazard")


def _fire_group(p, height=0.11):
    """Pistol grip (the origin's hand), trigger and trigger guard."""
    bottom = -height / 2
    p.box((0, -0.11, 0.06), (0.05, 0.13, 0.06), "Rubber", chamfer=0.012, xform=rot_x(-15))
    p.box((0, -0.178, 0.078), (0.054, 0.012, 0.066), POLY, xform=rot_x(-15))  # grip cap
    p.box((0, bottom - 0.05, -0.005), (0.014, 0.006, 0.085), POLY)  # guard, underneath
    p.box((0, bottom - 0.022, 0.006), (0.008, 0.032, 0.008), "Dark", xform=rot_x(18))  # trigger


def _cell(p, height=0.11, length=0.08, z=-0.08):
    """The magazine: a well under the receiver and an energy cell in it (`length` showing below
    the well), with a glowing window each side and a base plate."""
    bottom = -height / 2
    p.box((0, bottom - 0.035, z), (0.058, 0.074, 0.076), POLY, chamfer=0.008)  # well
    top = bottom - 0.065
    mid = top - length / 2
    lean = rot_x(6)
    pivot = (0, top, z)
    p.box((0, mid, z), (0.044, length, 0.06), "Dark", xform=lean, pivot=pivot)
    p.mirror_x(lambda s: p.box((s * 0.0225, mid, z), (0.002, length * 0.7, 0.03), "Glow", xform=lean, pivot=pivot))
    p.box((0, top - length - 0.005, z), (0.05, 0.012, 0.066), "Trim", xform=lean, pivot=pivot)


def _rail(p, top, z0, z1, width=0.03):
    """A slotted accessory rail from z0 to z1 (z0 < z1) whose teeth end at height `top`."""
    p.box((0, top - 0.015, (z0 + z1) / 2), (width, 0.014, z1 - z0), "Trim")
    n = max(2, round((z1 - z0) / 0.034))
    step = (z1 - z0) / n
    for i in range(n):
        p.box((0, top - 0.004, z0 + (i + 0.5) * step), (width, 0.008, step * 0.55), "Dark")


def _barrel(p, y, z0, z1, radius=0.013, fins=(), device=0.045, device_radius=0.019):
    """A barrel from z0 forward to the muzzle at z1, with cooling fins round it at the given z
    and a muzzle device (a fatter collar with a glowing emitter in its face) over the last
    `device` metres."""
    p.cylinder((0, y, z0), (0, y, z1 + device * 0.5), radius, METAL, sides=8)
    for z in fins:
        p.cylinder((0, y, z + 0.004), (0, y, z - 0.004), radius + 0.008, "Trim", sides=8)
    p.cylinder((0, y, z1 + device), (0, y, z1 + device - 0.008), radius + 0.002, "Dark", sides=8, radius_b=device_radius)
    p.cylinder((0, y, z1 + device - 0.008), (0, y, z1 + 0.001), device_radius, "Dark", sides=8)
    p.cylinder((0, y, z1 + 0.001), (0, y, z1), radius * 0.8, "Glow", sides=8)


def _handguard(p, y, z0, z1, half_w, half_h, vents=3, mat="Trim"):
    """An eight-sided handguard from z0 (at the receiver) forward to z1, a little slimmer at the
    front, with dark vent slots along both sides."""
    p.loft([(z0, 0, y, half_w, half_h, half_w * 0.5), (z1, 0, y, half_w * 0.88, half_h * 0.86, half_w * 0.45)], mat)
    span = z0 - z1
    for i in range(vents):
        z = z0 - span * (i + 0.5) / vents
        p.mirror_x(lambda s, z=z: p.box((s * half_w * 0.93, y + half_h * 0.2, z), (0.006, half_h * 0.34, span / vents * 0.55), "Dark"))
    p.box((0, y - half_h * 0.93, (z0 + z1) / 2), (half_w * 0.7, 0.008, span * 0.8), POLY)  # underside grip strip


def _rifle_body(p, muzzle):
    """The plasma rifle (the grenade launcher is one too) without its sights: a slim receiver
    under painted side covers, an open-framed stock, and a heat-shielded handguard with the
    glowing accelerator coil showing between them. Ends at z = muzzle."""
    # Upper: a narrow machined spine the rail sits on, stepping down behind the sight.
    p.loft(
        [
            (-0.3, 0, 0.022, 0.024, 0.026, 0.008),
            (-0.26, 0, 0.022, 0.03, 0.032, 0.01),
            (0.1, 0, 0.022, 0.03, 0.032, 0.01),
            (0.16, 0, 0.016, 0.026, 0.028, 0.009),
            (0.225, 0, 0.008, 0.02, 0.024, 0.008),
        ],
        METAL,
    )
    # Lower, in polymer.
    p.loft([(-0.23, 0, -0.03, 0.026, 0.014, 0.006), (-0.19, 0, -0.034, 0.03, 0.021, 0.008), (0.1, 0, -0.034, 0.03, 0.021, 0.008), (0.15, 0, -0.026, 0.024, 0.014, 0.006)], POLY)
    # Painted covers along both flanks, raked at the ends, each with a slot and bolts.
    for s in (-1, 1):
        p.loft([(-0.215, s * 0.031, 0.026, 0.006, 0.01, 0.003), (-0.17, s * 0.034, 0.02, 0.008, 0.022, 0.004), (0.035, s * 0.034, 0.02, 0.008, 0.022, 0.004), (0.09, s * 0.031, 0.012, 0.006, 0.011, 0.003)], "GunPanel")
        for z in (-0.16, 0.025):
            p.cylinder((s * 0.041, 0.031, z), (s * 0.0435, 0.031, z), 0.0045, "Dark", sides=6)
        p.box((s * 0.0415, 0.013, -0.15), (0.003, 0.007, 0.034), "Hazard")
        for i in range(3):  # charge pips
            p.box((s * 0.0425, 0.013, -0.02 + i * 0.02), (0.002, 0.007, 0.013), "Glow")
        p.box((s * 0.0415, 0.013, 0.0), (0.0025, 0.013, 0.062), "Dark")
    p.box((0.0425, 0.028, -0.075), (0.004, 0.02, 0.07), "Dark")  # ejection port
    p.box((-0.0425, 0.03, -0.085), (0.003, 0.007, 0.09), "Dark")  # charging handle's slot
    p.box((-0.049, 0.03, -0.06), (0.016, 0.011, 0.018), "Dark", chamfer=0.003)
    # The cocking piece at the back, and a little ammo screen turned towards the shooter.
    p.box((0, 0.043, 0.135), (0.05, 0.012, 0.018), "Dark", chamfer=0.004)
    p.box((0, 0.043, 0.115), (0.018, 0.01, 0.04), "Dark")
    screen, at = rot_x(-38), (-0.021, 0.056, 0.078)
    p.box((-0.021, 0.056, 0.074), (0.026, 0.02, 0.008), "Dark", chamfer=0.003, xform=screen, pivot=at)
    for i in range(3):
        p.box((-0.0275 + i * 0.0065, 0.056, 0.0785), (0.004, 0.011, 0.002), "Glow", xform=screen, pivot=at)
    _fire_group(p)
    _cell(p)
    _rail(p, 0.072, -0.25, 0.05)
    # The accelerator: a dark core and three glowing rings between receiver and handguard.
    p.cylinder((0, 0.012, -0.28), (0, 0.012, -0.34), 0.021, "Dark", sides=10)
    for z in (-0.303, -0.314, -0.325):
        p.cylinder((0, 0.012, z), (0, 0.012, z - 0.005), 0.0245, "Glow", sides=10)
    p.loft([(-0.27, 0, 0.044, 0.016, 0.007, 0.003), (-0.345, 0, 0.044, 0.016, 0.007, 0.003)], METAL)  # bridge over it
    p.box((0, -0.03, -0.31), (0.036, 0.018, 0.09), POLY, chamfer=0.005)  # and under
    # Handguard: a polymer grip below, a painted heat shield above with slanted slots.
    p.loft([(-0.335, 0, -0.018, 0.032, 0.026, 0.012), (-0.35, 0, -0.018, 0.035, 0.029, 0.013), (-0.43, 0, -0.012, 0.031, 0.024, 0.012), (-0.45, 0, -0.006, 0.025, 0.017, 0.008)], POLY)
    p.loft([(-0.34, 0, 0.026, 0.028, 0.022, 0.013), (-0.44, 0, 0.026, 0.026, 0.02, 0.012), (-0.475, 0, 0.018, 0.019, 0.011, 0.007)], "GunPanel")
    for z in (-0.365, -0.39, -0.415):
        p.mirror_x(lambda s, z=z: p.box((s * 0.0265, 0.027, z), (0.005, 0.02, 0.009), "Dark", xform=rot_x(24)))
        p.box((0, 0.0465, z), (0.024, 0.004, 0.009), "Dark")
    _barrel(p, 0.01, -0.43, muzzle, radius=0.0125, fins=(-0.485, -0.497), device=0.05, device_radius=0.02)
    # Stock: a buffer tube over an open frame, a cheek piece and a rubber butt.
    p.limb([((0, 0.004, 0.2), 0.0165, 0.0165), ((0, 0.0, 0.345), 0.0165, 0.0165)], METAL)
    p.limb([((0, -0.036, 0.13), 0.013, 0.012), ((0, -0.05, 0.24), 0.0125, 0.01), ((0, -0.066, 0.345), 0.0125, 0.012)], POLY)
    p.limb([((0, -0.052, 0.25), 0.0115, 0.008), ((0, -0.008, 0.292), 0.0115, 0.008)], POLY)
    p.loft([(0.222, 0, 0.022, 0.012, 0.007, 0.003), (0.24, 0, 0.026, 0.018, 0.011, 0.005), (0.325, 0, 0.022, 0.018, 0.012, 0.005)], "GunPanel")  # cheek piece
    p.loft([(0.335, 0, -0.026, 0.021, 0.056, 0.008), (0.352, 0, -0.028, 0.023, 0.062, 0.009)], POLY)
    p.loft([(0.352, 0, -0.028, 0.0225, 0.061, 0.009), (0.372, 0, -0.03, 0.02, 0.056, 0.009)], "Rubber")


def rifle():
    p = _gun("Rifle")
    _rifle_body(p, -0.56)
    # Reflex sight: a hooded frame you look through (the game draws the dot). Sight line y = 0.09.
    p.box((0, 0.069, -0.055), (0.04, 0.008, 0.075), "Dark", chamfer=0.002)  # base
    p.mirror_x(lambda s: p.box((s * 0.0205, 0.071, -0.03), (0.007, 0.01, 0.016), "Trim"))  # clamp
    for s in (-1, 1):  # sides, raked forward
        p.limb([((s * 0.0195, 0.07, -0.062), 0.0025, 0.017), ((s * 0.0195, 0.099, -0.072), 0.0025, 0.015), ((s * 0.0145, 0.109, -0.075), 0.0025, 0.014)], "Dark", up=(0, 0, 1), chamfer=0)
    p.box((0, 0.1095, -0.076), (0.032, 0.004, 0.036), "GunPanel")  # hood
    p.box((0.0235, 0.084, -0.066), (0.004, 0.012, 0.012), "Hazard")  # brightness dial
    obj = p.to_object()
    empty("Muzzle", (0, 0.01, -0.56), parent=obj)
    return obj


def hands_rifle():
    """Your own hands and forearms on the rifle, for first person: the right on the grip, the left
    under the handguard. In the gun's own frame, so they move with it."""
    p = Part("Hands", bevel=0.003, ao=0.04, grid=0.12)
    # Left: palm under the handguard, fingers curling up its far side, thumb along the near one.
    p.limb([((-0.022, -0.083, -0.318), 0.03, 0.017), ((-0.008, -0.066, -0.36), 0.036, 0.015), ((-0.004, -0.06, -0.41), 0.034, 0.012)], "Glove")
    p.limb([((-0.02, -0.098, -0.33), 0.024, 0.006), ((-0.006, -0.08, -0.4), 0.026, 0.006)], "Armor")  # back plate
    for i in range(4):
        z = -0.343 - i * 0.0215
        p.limb([((0.018, -0.064, z), 0.0098, 0.0095), ((0.043, -0.046, z - 0.002), 0.0098, 0.0095)], "Glove", up=(0.6, -1, 0))
        p.limb([((0.041, -0.05, z - 0.002), 0.0092, 0.0085), ((0.047, -0.02, z - 0.001), 0.009, 0.008), ((0.039, 0.0, z + 0.002), 0.008, 0.007)], "Rubber", up=(1, 0.2, 0))
    p.limb([((-0.036, -0.074, -0.33), 0.0125, 0.012), ((-0.046, -0.04, -0.355), 0.0115, 0.011), ((-0.041, -0.012, -0.385), 0.0095, 0.009)], "Glove", up=(1, 0, 0))
    _sleeve(p, (-0.026, -0.09, -0.312), (-0.2, -0.27, -0.06))
    # Right: palm behind the grip, fingers round its front, one along the trigger, thumb across.
    p.limb([((0.026, -0.058, 0.088), 0.019, 0.028), ((0.026, -0.12, 0.1), 0.019, 0.03)], "Glove", up=(0, 0, 1))
    p.limb([((0.004, -0.05, 0.1), 0.026, 0.012), ((0.006, -0.12, 0.117), 0.024, 0.011)], "Glove", up=(0, 0, 1))
    for i in range(3):
        y, z = -0.082 - i * 0.021, 0.024 + i * 0.006
        p.limb([((0.036, y, z + 0.04), 0.0095, 0.01), ((0.03, y, z + 0.002), 0.0095, 0.009), ((0.0, y, z - 0.004), 0.0095, 0.009), ((-0.03, y, z + 0.012), 0.009, 0.008)], "Glove", up=(0, 1, 0))
    p.limb([((0.039, -0.06, 0.07), 0.0095, 0.0095), ((0.038, -0.056, 0.02), 0.009, 0.009), ((0.026, -0.066, -0.004), 0.008, 0.008)], "Glove")
    p.limb([((0.0, -0.046, 0.1), 0.011, 0.011), ((-0.034, -0.052, 0.075), 0.01, 0.01), ((-0.037, -0.058, 0.035), 0.009, 0.009)], "Glove")
    _sleeve(p, (0.022, -0.105, 0.12), (0.1, -0.24, 0.38))
    return p.to_object()


def _sleeve(p, wrist, elbow):
    """A forearm from the wrist to the elbow: glove cuff, armoured gauntlet with a team-coloured
    band, sleeve."""
    w, e = Vector(wrist), Vector(elbow)
    at = lambda t: tuple(w.lerp(e, t))
    p.limb([(at(-0.02), 0.027, 0.025), (at(0.12), 0.034, 0.032)], "Glove")
    p.limb([(at(0.1), 0.037, 0.035), (at(0.14), 0.041, 0.039), (at(0.62), 0.05, 0.047), (at(0.66), 0.046, 0.043)], "Armor")
    p.limb([(at(0.2), 0.044, 0.042), (at(0.28), 0.0455, 0.0435)], "Team")
    p.limb([(at(0.36), 0.026, 0.052), (at(0.56), 0.03, 0.056)], "ArmorLight")
    p.limb([(at(0.6), 0.042, 0.04), (at(1.0), 0.05, 0.048)], "Fabric")


def carbine():
    p = _gun("Carbine")
    _receiver(p, 0.22, 0.16, height=0.1)
    _fire_group(p, height=0.1)
    _cell(p, height=0.1)
    _rail(p, 0.072, -0.17, 0.07)
    _handguard(p, -0.008, -0.215, -0.33, 0.031, 0.037, vents=2)
    p.box((0, -0.09, -0.27), (0.035, 0.1, 0.035), "Rubber", chamfer=0.008, xform=rot_x(8))  # foregrip
    p.box((0, -0.143, -0.262), (0.039, 0.01, 0.039), POLY, xform=rot_x(8))
    _barrel(p, 0.0, -0.33, -0.44, radius=0.014, fins=(-0.35,), device=0.05, device_radius=0.021)
    # Folding stock: a hinge, two struts and a butt plate.
    p.box((0, -0.005, 0.17), (0.04, 0.05, 0.024), "Dark", chamfer=0.006)
    p.box((0, 0.012, 0.225), (0.014, 0.014, 0.1), METAL)
    p.box((0, -0.03, 0.225), (0.012, 0.012, 0.105), METAL, xform=rot_x(-14))
    p.box((0, -0.012, 0.277), (0.036, 0.104, 0.014), "Rubber", chamfer=0.006)
    # Iron sights on the rail: a rear aperture (two ears) and a front post. Sight line y = 0.085.
    p.mirror_x(lambda s: p.box((s * 0.008, 0.08, 0.0), (0.005, 0.02, 0.012), "Dark"))
    p.box((0, 0.05, -0.25), (0.012, 0.052, 0.012), "Dark")  # front post, down onto the handguard
    p.box((0, 0.081, -0.25), (0.003, 0.01, 0.004), "Glow")  # its glowing tip
    obj = p.to_object()
    empty("Muzzle", (0, 0.0, -0.44), parent=obj)
    return obj


def marksman():
    p = _gun("Marksman")
    _receiver(p, 0.36, 0.28, height=0.115)
    _fire_group(p, height=0.115)
    _cell(p, height=0.115, length=0.06)
    _rail(p, 0.0795, -0.2, 0.08)
    _handguard(p, 0.0, -0.35, -0.55, 0.031, 0.04, vents=4)
    # A heavy barrel stepping down to the muzzle brake (two baffles with glowing gaps).
    p.cylinder((0, 0.01, -0.55), (0, 0.01, -0.68), 0.018, METAL, sides=8)
    p.cylinder((0, 0.01, -0.68), (0, 0.01, -0.78), 0.014, METAL, sides=8)
    for z in (-0.785, -0.805, -0.825):
        p.box((0, 0.01, z), (0.044, 0.04, 0.012), "Dark", chamfer=0.008)
    for z in (-0.795, -0.815):
        p.box((0, 0.01, z), (0.03, 0.026, 0.008), "Glow")
    p.cylinder((0, 0.01, -0.831), (0, 0.01, -0.84), 0.012, "Dark", sides=8)
    # Bipod, folded forward under the handguard.
    p.box((0, -0.045, -0.5), (0.04, 0.016, 0.03), "Dark")
    p.mirror_x(lambda s: p.box((s * 0.02, -0.052, -0.6), (0.01, 0.01, 0.2), METAL))
    p.mirror_x(lambda s: p.box((s * 0.02, -0.052, -0.705), (0.014, 0.014, 0.02), "Rubber"))
    # Precision stock: a strut, an adjustable cheek rest on two posts, a butt pad and a rear spike.
    p.loft([(0.27, 0, 0.0, 0.024, 0.04, 0.008), (0.36, 0, -0.008, 0.024, 0.052, 0.008), (0.425, 0, -0.012, 0.026, 0.066, 0.008)], POLY)
    p.box((0, 0.062, 0.3), (0.04, 0.024, 0.13), "Rubber", chamfer=0.008)  # cheek rest
    p.mirror_x(lambda s: p.box((s * 0.0, 0.045, 0.3 + s * 0.04), (0.01, 0.02, 0.01), METAL))
    p.box((0, -0.012, 0.44), (0.056, 0.146, 0.028), "Rubber", chamfer=0.012)
    p.box((0, -0.085, 0.39), (0.014, 0.05, 0.014), METAL)  # rear monopod
    p.mirror_x(lambda s: p.box((s * 0.0255, -0.012, 0.36), (0.002, 0.034, 0.07), "Dark"))
    # Scope: tube, objective bell with a glowing lens, eyepiece, two mount rings and turrets.
    p.cylinder((0, 0.105, 0.07), (0, 0.105, -0.2), 0.028, "Dark", sides=8)
    p.cylinder((0, 0.105, -0.2), (0, 0.105, -0.25), 0.036, "Dark", sides=8)
    p.cylinder((0, 0.105, -0.251), (0, 0.105, -0.254), 0.03, "Glow", sides=8)
    p.cylinder((0, 0.105, 0.1), (0, 0.105, 0.065), 0.033, "Rubber", sides=8)  # eyepiece
    for z in (0.02, -0.13):
        p.box((0, 0.09, z), (0.066, 0.05, 0.022), "Trim", chamfer=0.012)  # mount ring
    p.cylinder((0, 0.13, -0.055), (0, 0.15, -0.055), 0.014, "Trim", sides=8)  # elevation turret
    p.cylinder((0.026, 0.105, -0.055), (0.046, 0.105, -0.055), 0.014, "Trim", sides=8)  # windage turret
    obj = p.to_object()
    empty("Muzzle", (0, 0.01, -0.84), parent=obj)
    return obj


def launcher():
    """The engineer's guided launcher: a shoulder tube over a pistol grip, with a guidance optic
    on top (sight line y = 0.175) and a glowing seeker ring round the muzzle."""
    p = _gun("Launcher")
    y = 0.06  # tube axis
    p.cylinder((0, y, 0.44), (0, y, -0.62), 0.072, "Trim", sides=10)
    # The back: a venturi flaring out behind a collar, dark inside.
    p.cylinder((0, y, 0.36), (0, y, 0.4), 0.08, "Dark", sides=10)
    p.cylinder((0, y, 0.4), (0, y, 0.47), 0.076, METAL, sides=10, radius_b=0.094)
    p.cylinder((0, y, 0.471), (0, y, 0.472), 0.08, "Rubber", sides=10)
    # The front: a collar, the seeker ring, and a warning band behind them.
    p.cylinder((0, y, -0.5), (0, y, -0.64), 0.084, "Dark", sides=10)
    p.cylinder((0, y, -0.56), (0, y, -0.575), 0.088, METAL, sides=10)
    p.cylinder((0, y, -0.64), (0, y, -0.645), 0.07, "Glow", sides=10)
    p.cylinder((0, y, -0.38), (0, y, -0.42), 0.075, "Hazard", sides=10)
    for z in (0.3, 0.1, -0.2):
        p.cylinder((0, y, z), (0, y, z - 0.018), 0.076, METAL, sides=10)  # reinforcing bands
    p.mirror_x(lambda s: p.box((s * 0.074, y, -0.05), (0.004, 0.02, 0.5), "Glow"))  # status strips
    # Fire-control box on the left, with a little screen.
    p.box((-0.085, y + 0.01, -0.1), (0.03, 0.07, 0.14), "Dark", chamfer=0.008)
    p.box((-0.101, y + 0.015, -0.1), (0.002, 0.04, 0.08), "Glow")
    p.box((-0.101, y - 0.018, -0.07), (0.003, 0.01, 0.014), "Hazard")
    # Grip, trigger and guard; foregrip; shoulder rest.
    p.box((0, -0.07, 0.02), (0.05, 0.14, 0.06), "Rubber", chamfer=0.012, xform=rot_x(-12))
    p.box((0, -0.035, -0.06), (0.04, 0.03, 0.12), "Dark", chamfer=0.006)  # trigger housing
    p.box((0, -0.082, -0.045), (0.012, 0.006, 0.075), POLY)  # guard
    p.box((0, -0.062, -0.035), (0.008, 0.03, 0.008), "Dark", xform=rot_x(18))  # trigger
    p.box((0, -0.07, -0.3), (0.04, 0.11, 0.045), "Rubber", chamfer=0.01, xform=rot_x(6))
    p.box((0, -0.018, -0.3), (0.05, 0.02, 0.07), "Dark")  # foregrip clamp
    p.box((0, -0.005, 0.25), (0.066, 0.085, 0.13), "Rubber", chamfer=0.016)
    p.box((0, -0.05, 0.27), (0.05, 0.02, 0.08), POLY)
    # Guidance optic on a riser: a hooded housing with a lens in front and an eyecup behind.
    p.box((0, 0.14, -0.06), (0.03, 0.03, 0.06), "Dark")
    p.box((0, 0.175, -0.06), (0.06, 0.05, 0.16), "Dark", chamfer=0.01)
    p.box((0, 0.175, -0.141), (0.045, 0.035, 0.003), "Glow")  # front lens
    p.box((0, 0.203, -0.125), (0.064, 0.006, 0.05), "Trim")  # hood
    p.box((0, 0.175, 0.03), (0.046, 0.04, 0.03), "Rubber", chamfer=0.008)  # eyecup
    p.box((0.032, 0.175, -0.05), (0.006, 0.02, 0.05), "Trim")  # focus slider
    obj = p.to_object()
    empty("Muzzle", (0, y, -0.645), parent=obj)
    return obj


def smg():
    """The recon's submachine gun: stubby, with a vented barrel shroud, a long energy cell, a
    foregrip and a wire stock. Iron sights, sight line y = 0.08."""
    p = _gun("Smg")
    _receiver(p, 0.16, 0.1, height=0.095, width=0.07)
    _fire_group(p, height=0.095)
    _cell(p, height=0.095, length=0.13)
    _rail(p, 0.0695, -0.14, 0.06)
    # Barrel shroud: eight-sided, with glowing vents, and a stub of barrel with a flash hider.
    p.loft([(-0.155, 0, -0.005, 0.031, 0.036, 0.014), (-0.3, 0, -0.005, 0.029, 0.033, 0.013)], "Trim")
    for z in (-0.19, -0.23, -0.27):
        p.mirror_x(lambda s, z=z: p.box((s * 0.0305, 0.0, z), (0.003, 0.03, 0.018), "Glow"))  # vents
    p.box((0, 0.027, -0.23), (0.02, 0.008, 0.12), "Dark")  # top strap
    _barrel(p, 0.0, -0.3, -0.36, radius=0.012, device=0.04, device_radius=0.018)
    p.box((0, -0.085, -0.2), (0.032, 0.09, 0.032), "Rubber", chamfer=0.008, xform=rot_x(6))  # foregrip
    p.box((0, -0.132, -0.195), (0.036, 0.008, 0.036), POLY, xform=rot_x(6))
    # Wire stock: a hinge block, two rails and a butt plate.
    p.box((0, 0.0, 0.1), (0.056, 0.04, 0.02), "Dark", chamfer=0.006)
    p.mirror_x(lambda s: p.box((s * 0.022, 0.0, 0.17), (0.008, 0.012, 0.16), METAL))
    p.box((0, -0.02, 0.25), (0.05, 0.09, 0.012), "Rubber", chamfer=0.005)
    p.box((0, -0.02, 0.243), (0.056, 0.03, 0.006), METAL)
    # Iron sights: rear aperture ears, front post with a glowing tip.
    p.mirror_x(lambda s: p.box((s * 0.008, 0.075, 0.02), (0.005, 0.018, 0.012), "Dark"))
    p.box((0, 0.05, -0.2), (0.012, 0.042, 0.012), "Dark")  # front post, down onto the shroud
    p.box((0, 0.076, -0.2), (0.003, 0.009, 0.004), "Glow")
    obj = p.to_object()
    empty("Muzzle", (0, 0.0, -0.36), parent=obj)
    return obj


def grenade_launcher():
    """The assault's grenade launcher, M203 style: the plasma rifle with a fat launcher tube slung
    under its barrel (its own trigger housing behind it), and a flip-up leaf sight standing on the
    handguard with a rear aperture on the rail (sight line y = 0.13; the game draws the range
    marks). Grenades leave from the tube."""
    p = _gun("GrenadeLauncher")
    _rifle_body(p, -0.58)
    # The launcher: a ribbed tube under the barrel, a ring at its muzzle, a band, and the breech
    # and trigger housing behind it, in front of the magazine.
    y = -0.07
    p.cylinder((0, y, -0.14), (0, y, -0.5), 0.04, "Trim", sides=10)
    p.cylinder((0, y, -0.48), (0, y, -0.51), 0.045, "Dark", sides=10)
    p.cylinder((0, y, -0.51), (0, y, -0.513), 0.034, "Glow", sides=10)
    p.cylinder((0, y, -0.3), (0, y, -0.33), 0.043, "Hazard", sides=10)
    for z in (-0.37, -0.4, -0.43):
        p.cylinder((0, y, z), (0, y, z - 0.012), 0.043, METAL, sides=10)  # grip ribs
    p.box((0, y + 0.005, -0.15), (0.06, 0.07, 0.06), "Dark", chamfer=0.01)  # breech
    p.box((0.032, y + 0.01, -0.15), (0.006, 0.02, 0.03), "Hazard")  # breech latch
    p.box((0, y - 0.06, -0.16), (0.03, 0.05, 0.05), "Rubber", xform=rot_x(-10))  # its trigger guard
    p.mirror_x(lambda s: p.box((s * 0.02, -0.03, -0.25), (0.006, 0.03, 0.12), "Dark"))  # mounting rails
    # Leaf sight on the handguard: a slim frame of uprights and rungs below the sight line, with
    # a glowing tip, and a rear aperture on the rail.
    p.box((0, 0.05, -0.33), (0.05, 0.012, 0.03), "Dark")  # base
    p.mirror_x(lambda s: p.box((s * 0.022, 0.085, -0.33), (0.003, 0.06, 0.006), "Dark"))
    for rung in (0.075, 0.095, 0.112):
        p.box((0, rung, -0.33), (0.044, 0.002, 0.004), "Dark")
    p.box((0, 0.126, -0.33), (0.004, 0.006, 0.004), "Glow")  # front post tip
    p.box((0, 0.093, 0.0), (0.03, 0.06, 0.012), "Dark")  # rear aperture post
    p.mirror_x(lambda s: p.box((s * 0.011, 0.128, 0.0), (0.006, 0.012, 0.012), "Dark"))  # aperture ears
    obj = p.to_object()
    empty("Muzzle", (0, y, -0.513), parent=obj)
    return obj


BUILDERS = {"rifle": rifle, "hands_rifle": hands_rifle, "carbine": carbine, "marksman": marksman, "launcher": launcher, "smg": smg, "grenade_launcher": grenade_launcher}
