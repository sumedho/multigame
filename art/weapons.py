"""The guns (and the engineer's launcher): one model each, used both as the first-person viewmodel and in third-person hands.

Origin: the middle of the receiver, where the hand grips it. Forward is -Z. A "Muzzle" node marks
the end of the barrel (shots and muzzle flashes start there).

The game relies on a few measurements, so keep them when reshaping a gun:
- the "Muzzle" nodes (`models::muzzle` in the client; a test checks);
- each gun's sight line (`models::sight_eye`): nothing behind the sight may stand above it;
- the pistol grip at the origin and something to hold about 0.32 m ahead of it (the soldier's
  hands are placed there: `soldier.HAND_TARGETS`).

Built from a few shared pieces (`_fire_group`, `_cell`, `_rail`, `_barrel`): painted covers
over a machined `GunMetal` core, `Polymer` furniture, a slotted rail, a trigger and guard, and an
energy cell for a magazine with a glowing window. `HANDS` are your own hands on each, for first
person.
"""

from mathutils import Vector

from lib import Part, empty, rot_x

METAL, POLY = "GunMetal", "Polymer"


def _gun(name):
    return Part(name, bevel=0.0022, ao=0.035, grid=0.12)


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


def _hands(left, grip=(0, 0, 0)):
    """Your own hands and forearms on a gun, for first person, in the gun's own frame so they move
    with it. The right is on the pistol grip (moved by `grip` from its usual place). `left` is
    ("under", y, half_w, z): cradling a handguard whose underside is at y, at z; or
    ("fist", y, z): round an upright foregrip centred there."""
    def new():
        return Part("Hands", bevel=0.003, ao=0.04, grid=0.12)

    p = new()

    def add(q, scale=(1, 1, 1), shift=(0, 0, 0), about=(0, 0, 0)):
        q.reshape(about, scale, shift)
        p.shells += q.shells

    if left[0] == "under":
        _, y, half_w, z = left
        shift = (0, y + 0.047, z + 0.375)
        q = new()
        _cradle(q)
        add(q, scale=(half_w / 0.035, 1, 1), shift=shift)
        wrist = (-0.026 * half_w / 0.035, -0.09 + shift[1], -0.312 + shift[2])
    else:
        _, y, z = left
        q = new()
        _fist(q, trigger=False)
        # The right hand's, mirrored, a little tighter, and moved onto the foregrip.
        add(q, scale=(-0.85, 0.95, 0.85), shift=(0, y + 0.11, z - 0.06), about=(0, -0.11, 0.06))
        wrist = (-0.02, y + 0.0, z + 0.055)
    _sleeve(p, wrist, (wrist[0] - 0.174, wrist[1] - 0.18, wrist[2] + 0.252))
    q = new()
    _fist(q, trigger=True)
    _sleeve(q, (0.022, -0.105, 0.12), (0.1, -0.24, 0.38))
    add(q, shift=grip)
    return p.to_object()


def _cradle(p):
    """The left hand's palm under the rifle's handguard, fingers curling up its far side, thumb
    along the near one."""
    p.limb([((-0.022, -0.083, -0.318), 0.03, 0.017), ((-0.008, -0.066, -0.36), 0.036, 0.015), ((-0.004, -0.06, -0.41), 0.034, 0.012)], "Glove")
    p.limb([((-0.02, -0.098, -0.33), 0.024, 0.006), ((-0.006, -0.08, -0.4), 0.026, 0.006)], "Armor")  # back plate
    for i in range(4):
        z = -0.343 - i * 0.0215
        p.limb([((0.018, -0.064, z), 0.0098, 0.0095), ((0.043, -0.046, z - 0.002), 0.0098, 0.0095)], "Glove", up=(0.6, -1, 0))
        p.limb([((0.041, -0.05, z - 0.002), 0.0092, 0.0085), ((0.047, -0.02, z - 0.001), 0.009, 0.008), ((0.039, 0.0, z + 0.002), 0.008, 0.007)], "Rubber", up=(1, 0.2, 0))
    p.limb([((-0.036, -0.074, -0.33), 0.0125, 0.012), ((-0.046, -0.04, -0.355), 0.0115, 0.011), ((-0.041, -0.012, -0.385), 0.0095, 0.009)], "Glove", up=(1, 0, 0))


def _fist(p, trigger):
    """The right hand round the pistol grip: palm behind it, fingers round its front, thumb across,
    and the first finger along the `trigger` (or round the grip with the others)."""
    p.limb([((0.026, -0.058, 0.088), 0.019, 0.028), ((0.026, -0.12, 0.1), 0.019, 0.03)], "Glove", up=(0, 0, 1))
    p.limb([((0.004, -0.05, 0.1), 0.026, 0.012), ((0.006, -0.12, 0.117), 0.024, 0.011)], "Glove", up=(0, 0, 1))
    p.limb([((0.047, -0.062, 0.088), 0.004, 0.02), ((0.047, -0.112, 0.098), 0.004, 0.021)], "Armor", up=(0, 0, 1))  # back plate
    for i in range(3 if trigger else 4):
        y, z = -0.082 - i * 0.021 + (0 if trigger else 0.021), 0.024 + i * 0.006
        p.limb([((0.036, y, z + 0.04), 0.0095, 0.01), ((0.03, y, z + 0.002), 0.0095, 0.009), ((0.0, y, z - 0.004), 0.0095, 0.009), ((-0.03, y, z + 0.012), 0.009, 0.008)], "Glove", up=(0, 1, 0))
    if trigger:
        p.limb([((0.039, -0.06, 0.07), 0.0095, 0.0095), ((0.038, -0.056, 0.02), 0.009, 0.009), ((0.026, -0.066, -0.004), 0.008, 0.008)], "Glove")
    p.limb([((0.0, -0.046, 0.1), 0.011, 0.011), ((-0.034, -0.052, 0.075), 0.01, 0.01), ((-0.037, -0.058, 0.035), 0.009, 0.009)], "Glove")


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
    """The medic's and engineer's carbine: a bullpup, its magazine behind the grip, so it's short
    and all of a piece: one smooth painted shell from the butt to the foregrip. Iron sights,
    sight line y = 0.085."""
    p = _gun("Carbine")
    p.loft(
        [
            (-0.205, 0, 0.0, 0.023, 0.028, 0.009),
            (-0.165, 0, 0.0, 0.032, 0.044, 0.014),
            (0.05, 0, 0.0, 0.034, 0.047, 0.015),
            (0.17, 0, -0.008, 0.033, 0.05, 0.015),
            (0.262, 0, -0.018, 0.026, 0.046, 0.012),
        ],
        "GunPanel",
    )
    p.loft([(0.258, 0, -0.018, 0.027, 0.05, 0.012), (0.285, 0, -0.02, 0.024, 0.046, 0.012)], "Rubber")  # butt
    p.loft([(-0.19, 0, 0.05, 0.014, 0.007, 0.003), (0.08, 0, 0.05, 0.016, 0.008, 0.003), (0.1, 0, 0.046, 0.014, 0.006, 0.003)], METAL)  # spine
    p.loft([(0.105, 0, 0.044, 0.019, 0.007, 0.004), (0.125, 0, 0.045, 0.024, 0.011, 0.005), (0.24, 0, 0.032, 0.021, 0.01, 0.005)], POLY)  # cheek pad
    for s in (-1, 1):
        # A dark polymer flash raked across each flank, with the charge pips; bolts at the seams.
        p.limb([((s * 0.0325, 0.018, -0.15), 0.0035, 0.014), ((s * 0.034, 0.006, 0.0), 0.0035, 0.017), ((s * 0.034, -0.016, 0.11), 0.0035, 0.013)], POLY)
        for i in range(3):
            p.box((s * 0.038, 0.014 - i * 0.0022, -0.045 + i * 0.02), (0.002, 0.008, 0.013), "Glow")
        for y, z in ((0.027, 0.06), (0.024, 0.19), (-0.045, 0.225)):
            p.cylinder((s * 0.028, y, z), (s * 0.0345, y, z), 0.0045, "Dark", sides=6)
        p.box((s * 0.034, 0.012, 0.03), (0.007, 0.007, 0.02), "Hazard")
    p.box((0.034, 0.012, 0.145), (0.004, 0.022, 0.06), "Dark")  # ejection port, at the back
    p.box((-0.022, 0.05, -0.1), (0.026, 0.01, 0.022), "Dark", chamfer=0.003)  # cocking handle
    _fire_group(p, height=0.1)
    _cell(p, height=0.1, z=0.168)
    _rail(p, 0.07, -0.185, 0.04)
    _handguard(p, -0.008, -0.2, -0.33, 0.031, 0.037, vents=2, mat=POLY)
    p.mirror_x(lambda s: p.box((s * 0.0275, -0.03, -0.265), (0.006, 0.006, 0.09), "Glow"))
    p.box((0, -0.09, -0.27), (0.035, 0.1, 0.035), "Rubber", chamfer=0.008, xform=rot_x(8))  # foregrip
    p.box((0, -0.143, -0.262), (0.039, 0.01, 0.039), POLY, xform=rot_x(8))
    _barrel(p, 0.0, -0.33, -0.44, radius=0.014, fins=(-0.345, -0.357), device=0.05, device_radius=0.021)
    # Iron sights on the rail: a rear aperture (two ears) and a front post.
    p.mirror_x(lambda s: p.box((s * 0.008, 0.08, 0.0), (0.005, 0.02, 0.012), "Dark"))
    p.box((0, 0.05, -0.25), (0.012, 0.052, 0.012), "Dark")  # front post, down onto the handguard
    p.box((0, 0.081, -0.25), (0.003, 0.01, 0.004), "Glow")  # its glowing tip
    obj = p.to_object()
    empty("Muzzle", (0, 0.0, -0.44), parent=obj)
    return obj


def marksman():
    """The recon's marksman rifle: a long olive chassis under a bare fluted barrel, a big scope, and
    an open thumbhole stock. Sight line y = 0.105, through the scope."""
    p = _gun("Marksman")
    p.loft([(-0.37, 0, 0.014, 0.021, 0.026, 0.008), (-0.32, 0, 0.014, 0.027, 0.034, 0.01), (0.11, 0, 0.014, 0.027, 0.034, 0.01), (0.2, 0, 0.006, 0.02, 0.024, 0.008)], METAL)
    p.loft(  # the chassis
        [
            (-0.55, 0, -0.018, 0.018, 0.012, 0.006),
            (-0.5, 0, -0.02, 0.029, 0.023, 0.01),
            (-0.22, 0, -0.026, 0.031, 0.024, 0.01),
            (0.1, 0, -0.032, 0.03, 0.022, 0.009),
            (0.15, 0, -0.03, 0.022, 0.014, 0.006),
        ],
        "GunOlive",
    )
    for s in (-1, 1):
        for z in (-0.47, -0.43, -0.39):  # lightening slots
            p.box((s * 0.0295, -0.018, z), (0.004, 0.014, 0.024), "Dark", xform=rot_x(20))
        for z in (-0.27, 0.07):
            p.cylinder((s * 0.028, -0.024, z), (s * 0.0335, -0.024, z), 0.005, "Dark", sides=6)
        for i in range(3):
            p.box((s * 0.0275, 0.012, 0.03 + i * 0.02), (0.002, 0.007, 0.013), "Glow")
        p.box((s * 0.0275, 0.012, -0.29), (0.002, 0.007, 0.03), "Hazard")
    p.box((0.0275, 0.022, -0.09), (0.003, 0.022, 0.09), "Dark")  # ejection port
    p.cylinder((0.024, 0.006, 0.045), (0.066, -0.012, 0.055), 0.006, METAL, sides=8)  # bolt handle
    p.ball((0.068, -0.013, 0.055), 0.011, "Dark")
    _fire_group(p, height=0.115)
    _cell(p, height=0.115, length=0.06)
    _rail(p, 0.0665, -0.3, 0.09)
    # A heavy barrel in a slotted sleeve, fluted, stepping down to a brake with glowing gaps.
    p.cylinder((0, 0.014, -0.36), (0, 0.012, -0.5), 0.024, "Trim", sides=8)
    for z in (-0.4, -0.43, -0.46):
        p.mirror_x(lambda s, z=z: p.box((s * 0.022, 0.018, z), (0.006, 0.01, 0.018), "Dark"))
    p.cylinder((0, 0.01, -0.5), (0, 0.01, -0.68), 0.0165, METAL, sides=8)
    for x, y in ((0.0155, 0.01), (-0.0155, 0.01), (0, 0.0255)):  # flutes
        p.box((x, y, -0.59), (0.004, 0.004, 0.14), "Dark")
    p.cylinder((0, 0.01, -0.68), (0, 0.01, -0.78), 0.0135, METAL, sides=8)
    for z in (-0.785, -0.805, -0.825):
        p.box((0, 0.01, z), (0.044, 0.04, 0.012), "Dark", chamfer=0.008)
    for z in (-0.795, -0.815):
        p.box((0, 0.01, z), (0.03, 0.026, 0.008), "Glow")
    p.cylinder((0, 0.01, -0.831), (0, 0.01, -0.84), 0.012, "Dark", sides=8)
    # Bipod, folded forward.
    p.box((0, -0.042, -0.51), (0.044, 0.018, 0.03), "Dark", chamfer=0.004)
    p.mirror_x(lambda s: p.limb([((s * 0.02, -0.045, -0.51), 0.005, 0.005), ((s * 0.023, -0.038, -0.7), 0.004, 0.004)], METAL))
    p.mirror_x(lambda s: p.box((s * 0.023, -0.038, -0.705), (0.013, 0.013, 0.022), "Rubber"))
    # Thumbhole stock: a tube above, the chassis' tail sweeping up below, an adjustable cheek rest.
    p.limb([((0, 0.004, 0.18), 0.0145, 0.0145), ((0, 0.0, 0.41), 0.0145, 0.0145)], METAL)
    p.limb([((0, -0.03, 0.13), 0.019, 0.013), ((0, -0.062, 0.2), 0.017, 0.012), ((0, -0.074, 0.3), 0.017, 0.014), ((0, -0.066, 0.41), 0.019, 0.022)], "GunOlive")
    p.limb([((0, -0.066, 0.315), 0.013, 0.012), ((0, -0.004, 0.36), 0.013, 0.012)], "GunOlive")
    p.loft([(0.225, 0, 0.034, 0.014, 0.008, 0.004), (0.245, 0, 0.038, 0.021, 0.013, 0.006), (0.35, 0, 0.036, 0.021, 0.013, 0.006), (0.365, 0, 0.032, 0.016, 0.008, 0.004)], POLY)  # cheek rest
    p.mirror_x(lambda s: p.cylinder((0, 0.01, 0.297 + s * 0.035), (0, 0.03, 0.297 + s * 0.035), 0.005, "Trim", sides=6))
    p.loft([(0.4, 0, -0.03, 0.023, 0.062, 0.009), (0.42, 0, -0.032, 0.025, 0.07, 0.01)], "GunOlive")
    p.loft([(0.42, 0, -0.032, 0.0245, 0.069, 0.01), (0.447, 0, -0.034, 0.021, 0.063, 0.01)], "Rubber")
    p.box((0, -0.105, 0.38), (0.012, 0.05, 0.012), METAL)  # rear monopod
    # Scope: tube, objective bell, turrets, mount rings, and an eyepiece you can see into.
    y = 0.105
    p.cylinder((0, y, 0.05), (0, y, -0.17), 0.0205, "Dark", sides=12)
    p.cylinder((0, y, -0.17), (0, y, -0.205), 0.0205, "Dark", sides=12, radius_b=0.034)
    p.tube((0, y, -0.205), (0, y, -0.265), 0.034, 0.029, "Dark", sides=12)
    p.cylinder((0, y, -0.225), (0, y, -0.228), 0.03, "Glow", sides=12)
    p.cylinder((0, y, 0.05), (0, y, 0.075), 0.0205, "Dark", sides=12, radius_b=0.029)
    p.tube((0, y, 0.075), (0, y, 0.108), 0.029, 0.022, "Rubber", sides=12)
    p.tube((0, y, 0.078), (0, y, 0.088), 0.0235, 0.018, "Trim", sides=12)
    p.cylinder((0, y, 0.076), (0, y, 0.079), 0.0225, "Glass", sides=12)
    for z in (0.015, -0.125):
        p.box((0, 0.088, z), (0.05, 0.046, 0.022), "Trim", chamfer=0.01)  # mount ring
        p.cylinder((0.024, 0.075, z), (0.03, 0.075, z), 0.005, "Dark", sides=6)
    p.cylinder((0, y + 0.018, -0.055), (0, y + 0.04, -0.055), 0.013, "Trim", sides=10)  # elevation turret
    p.cylinder((0, y + 0.04, -0.055), (0, y + 0.043, -0.055), 0.009, "Hazard", sides=10)
    p.cylinder((0.018, y, -0.055), (0.04, y, -0.055), 0.013, "Trim", sides=10)  # windage turret
    p.box((0, y, -0.055), (0.046, 0.046, 0.034), "Dark", chamfer=0.011)
    obj = p.to_object()
    empty("Muzzle", (0, 0.01, -0.84), parent=obj)
    return obj


def launcher():
    """The engineer's guided launcher: an open shoulder tube with a rocket waiting in its mouth and a
    flared nozzle at the back, over a pistol grip, with a guidance optic on top (sight line
    y = 0.175)."""
    p = _gun("Launcher")
    y = 0.06  # tube axis
    p.cylinder((0, y, 0.38), (0, y, -0.5), 0.07, "GunOlive", sides=12)
    # The back: a collar and an open flared nozzle.
    p.cylinder((0, y, 0.34), (0, y, 0.39), 0.079, "Dark", sides=12)
    p.tube((0, y, 0.385), (0, y, 0.47), 0.072, 0.05, METAL, sides=12, outer_b=0.094, inner_b=0.084)
    p.cylinder((0, y, 0.39), (0, y, 0.392), 0.055, "Rubber", sides=12)
    # The front: a thick open mouth, a seeker ring inside it, and the rocket's nose.
    p.tube((0, y, -0.48), (0, y, -0.645), 0.084, 0.068, "Dark", sides=12)
    p.tube((0, y, -0.53), (0, y, -0.55), 0.09, 0.08, METAL, sides=12)
    p.tube((0, y, -0.615), (0, y, -0.625), 0.0695, 0.0615, "Glow", sides=12)
    p.cylinder((0, y, -0.5), (0, y, -0.56), 0.05, "ArmorLight", sides=10)
    p.cylinder((0, y, -0.56), (0, y, -0.63), 0.05, "Hazard", sides=10, radius_b=0.012)
    p.cylinder((0, y, -0.42), (0, y, -0.455), 0.074, "Hazard", sides=12)  # warning band
    # A polymer sleeve to hold, ribbed, and an armoured saddle over the middle.
    p.cylinder((0, y, -0.21), (0, y, -0.39), 0.077, POLY, sides=12)
    for z in (-0.24, -0.275, -0.325, -0.36):
        p.cylinder((0, y, z), (0, y, z - 0.012), 0.081, "Trim", sides=12)
    p.loft([(-0.2, 0, y + 0.008, 0.07, 0.066, 0.03), (-0.17, 0, y + 0.01, 0.081, 0.074, 0.034), (0.1, 0, y + 0.01, 0.081, 0.074, 0.034), (0.14, 0, y + 0.006, 0.07, 0.066, 0.03)], "GunPanel")
    p.cylinder((0, y, 0.2), (0, y, 0.215), 0.076, METAL, sides=12)
    for s in (-1, 1):
        p.box((s * 0.082, y + 0.015, 0.02), (0.004, 0.008, 0.12), "Glow")  # status strips
        for z in (-0.15, 0.08):
            p.cylinder((s * 0.076, y - 0.02, z), (s * 0.084, y - 0.02, z), 0.007, "Dark", sides=6)
    # Fire-control box on the left, its screen turned back towards the shooter.
    p.box((-0.1, y + 0.012, -0.095), (0.034, 0.066, 0.11), "Dark", chamfer=0.008)
    p.box((-0.1, y + 0.014, -0.0385), (0.024, 0.04, 0.003), "Trim")
    for i in range(3):
        p.box((-0.1, y + 0.028 - i * 0.013, -0.0365), (0.018 - i * 0.004, 0.007, 0.002), "Glow")
    p.box((-0.118, y + 0.02, -0.11), (0.004, 0.012, 0.02), "Hazard")
    # Grip, trigger and guard; foregrip; shoulder rest.
    p.box((0, -0.07, 0.02), (0.05, 0.14, 0.06), "Rubber", chamfer=0.012, xform=rot_x(-12))
    p.box((0, -0.143, 0.036), (0.054, 0.012, 0.064), POLY, chamfer=0.004, xform=rot_x(-12))
    p.box((0, -0.025, -0.05), (0.044, 0.034, 0.16), "Dark", chamfer=0.006)  # trigger housing
    p.box((0, -0.088, -0.045), (0.012, 0.006, 0.08), POLY)  # guard
    p.box((0, -0.066, -0.083), (0.012, 0.045, 0.006), POLY)
    p.box((0, -0.058, -0.03), (0.008, 0.03, 0.008), "Dark", xform=rot_x(18))  # trigger
    p.box((0, -0.075, -0.3), (0.038, 0.115, 0.042), "Rubber", chamfer=0.01, xform=rot_x(6))
    p.box((0, -0.018, -0.3), (0.05, 0.02, 0.075), "Dark", chamfer=0.005)  # foregrip clamp
    p.loft([(0.17, 0, -0.012, 0.026, 0.02, 0.008), (0.2, 0, -0.024, 0.032, 0.032, 0.01), (0.31, 0, -0.03, 0.032, 0.036, 0.01), (0.33, 0, -0.018, 0.026, 0.022, 0.008)], "Rubber")  # shoulder rest
    # Guidance optic on a riser: a hooded housing with a lens in front and an eyecup behind.
    p.box((0, 0.143, -0.06), (0.034, 0.03, 0.08), "Dark", chamfer=0.004)
    p.loft([(-0.14, 0, 0.175, 0.031, 0.026, 0.008), (-0.03, 0, 0.175, 0.031, 0.026, 0.008), (0.01, 0, 0.175, 0.022, 0.021, 0.007)], "GunPanel")
    p.box((0, 0.175, -0.141), (0.045, 0.035, 0.003), "Glow")  # front lens
    p.box((0, 0.204, -0.13), (0.064, 0.005, 0.056), "Dark")  # hood
    p.tube((0, 0.175, 0.008), (0, 0.175, 0.04), 0.024, 0.017, "Rubber", sides=10)  # eyecup
    p.cylinder((0, 0.175, 0.01), (0, 0.175, 0.014), 0.018, "Glass", sides=10)
    p.cylinder((0.028, 0.175, -0.08), (0.04, 0.175, -0.08), 0.014, "Dark", sides=8)  # focus wheel
    obj = p.to_object()
    empty("Muzzle", (0, y, -0.645), parent=obj)
    return obj


def smg():
    """The recon's submachine gun: stubby and front-heavy, a deep housing round a long energy cell
    ahead of the grip, a slotted barrel shroud and a wire stock. Iron sights, sight line
    y = 0.08."""
    p = _gun("Smg")
    p.loft([(-0.17, 0, 0.004, 0.024, 0.03, 0.01), (-0.13, 0, 0.002, 0.031, 0.041, 0.012), (0.05, 0, 0.002, 0.031, 0.041, 0.012), (0.1, 0, 0.0, 0.023, 0.031, 0.01)], "GunOlive")
    p.loft([(-0.14, 0, 0.044, 0.013, 0.007, 0.003), (0.07, 0, 0.044, 0.013, 0.007, 0.003)], METAL)
    p.loft_y([(-0.125, 0, -0.105, 0.0275, 0.04, 0.008), (-0.06, 0, -0.105, 0.03, 0.052, 0.01), (-0.028, 0, -0.1, 0.03, 0.062, 0.01)], POLY)  # the housing
    for s in (-1, 1):
        p.limb([((s * 0.031, 0.014, -0.12), 0.003, 0.012), ((s * 0.031, 0.006, 0.06), 0.003, 0.018)], POLY)
        for i in range(3):
            p.box((s * 0.0345, 0.01, 0.0 + i * 0.018), (0.002, 0.007, 0.012), "Glow")
        p.cylinder((s * 0.028, -0.085, -0.13), (s * 0.0315, -0.085, -0.13), 0.005, "Dark", sides=6)
        p.box((s * 0.0305, -0.075, -0.09), (0.002, 0.008, 0.03), "Hazard")
    p.box((0.034, 0.014, -0.06), (0.004, 0.02, 0.05), "Dark")  # ejection port
    p.box((-0.036, 0.02, -0.08), (0.014, 0.01, 0.016), "Dark", chamfer=0.003)  # cocking handle
    _fire_group(p, height=0.095)
    _cell(p, height=0.095, length=0.12, z=-0.105)
    _rail(p, 0.0635, -0.135, 0.065)
    # Barrel shroud with slanted slots, lit from inside, and a stub of barrel with a flash hider.
    p.loft([(-0.16, 0, -0.003, 0.029, 0.034, 0.013), (-0.285, 0, -0.003, 0.027, 0.031, 0.012), (-0.305, 0, -0.002, 0.02, 0.022, 0.009)], "Trim")
    for z in (-0.19, -0.22, -0.25):
        p.mirror_x(lambda s, z=z: p.box((s * 0.0275, 0.002, z), (0.004, 0.03, 0.011), "Dark", xform=rot_x(24)))
        p.mirror_x(lambda s, z=z: p.box((s * 0.0287, 0.002, z), (0.003, 0.022, 0.004), "Glow", xform=rot_x(24)))
    _barrel(p, 0.0, -0.3, -0.36, radius=0.012, device=0.04, device_radius=0.018)
    p.box((0, -0.085, -0.215), (0.032, 0.09, 0.032), "Rubber", chamfer=0.008, xform=rot_x(6))  # foregrip
    p.box((0, -0.132, -0.21), (0.036, 0.008, 0.036), POLY, xform=rot_x(6))
    p.box((0, -0.036, -0.21), (0.038, 0.014, 0.07), POLY, chamfer=0.004)
    # Wire stock: a hinge block, two rods and a butt plate.
    p.box((0, 0.0, 0.1), (0.056, 0.04, 0.02), "Dark", chamfer=0.006)
    p.mirror_x(lambda s: p.limb([((s * 0.022, 0.006, 0.1), 0.004, 0.005), ((s * 0.022, 0.002, 0.24), 0.004, 0.005), ((s * 0.018, -0.05, 0.248), 0.004, 0.005)], METAL))
    p.box((0, -0.018, 0.25), (0.052, 0.085, 0.012), "Rubber", chamfer=0.006)
    # Iron sights: rear aperture ears, front post with a glowing tip.
    p.mirror_x(lambda s: p.box((s * 0.008, 0.0735, 0.02), (0.005, 0.021, 0.012), "Dark"))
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
    p.cylinder((0, y, -0.14), (0, y, -0.475), 0.04, "GunPanel", sides=10)
    p.tube((0, y, -0.46), (0, y, -0.513), 0.046, 0.034, "Dark", sides=10)  # open mouth...
    p.cylinder((0, y, -0.49), (0, y, -0.503), 0.03, "Hazard", sides=10, radius_b=0.016)  # ...and the grenade in it
    p.cylinder((0, y, -0.478), (0, y, -0.49), 0.0335, "Glow", sides=10)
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


BUILDERS = {"rifle": rifle, "carbine": carbine, "marksman": marksman, "launcher": launcher, "smg": smg, "grenade_launcher": grenade_launcher}

# How the hands hold each gun (see `_hands`).
HANDS = {
    "rifle": (("under", -0.047, 0.035, -0.375),),
    "carbine": (("fist", -0.09, -0.27),),
    "marksman": (("under", -0.045, 0.033, -0.4),),
    "launcher": (("fist", -0.075, -0.3), (0, 0.035, -0.035)),
    "smg": (("fist", -0.085, -0.215),),
    "grenade_launcher": (("under", -0.114, 0.044, -0.4),),
}
BUILDERS.update({f"hands_{gun}": (lambda how=how: _hands(*how)) for gun, how in HANDS.items()})
