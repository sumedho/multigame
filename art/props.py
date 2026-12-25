"""The small things: grenades, charges, rockets, dropped ammo, supplies and the control points'
flags. The game places them (`Models::prop`); sizes match what it expects:

- grenade, charge, pouch, medkit: origin at the middle.
- rocket: lies along -Z (the way it flies), 0.75 m long, origin at the middle.
- ammo_crate, pad, flag: origin on the ground, at the middle.
- banner: hangs from its left edge, in the +X direction, origin at the middle of that edge.

"Team" and "TeamGlow" parts take the colour of the team that owns the thing.
"""

import math

from lib import V, Part, rot_y

# As in client/src/conquest.rs.
POLE_HEIGHT = 7.0


def _small(name):
    return Part(name, bevel=0.006, ao=0.08, grid=0.2)


def grenade():
    """A ribbed canister with a glowing band, a cap and a lever."""
    p = _small("Grenade")
    p.cylinder((0, -0.09, 0), (0, 0.07, 0), 0.08, "Olive", sides=10)
    p.cylinder((0, -0.12, 0), (0, -0.085, 0), 0.055, "Dark", sides=10, radius_b=0.08)
    p.cylinder((0, 0.07, 0), (0, 0.095, 0), 0.08, "Dark", sides=10, radius_b=0.05)
    p.cylinder((0, -0.03, 0), (0, 0.01, 0), 0.084, "Alert", sides=10)
    for y in (-0.055, 0.035):
        p.cylinder((0, y - 0.008, 0), (0, y + 0.008, 0), 0.087, "Dark", sides=10)
    p.cylinder((0, 0.095, 0), (0, 0.13, 0), 0.028, "Trim", sides=8)
    p.limb([((0, 0.125, 0.0), 0.014, 0.006), ((0, 0.12, 0.06), 0.014, 0.006), ((0, 0.02, 0.1), 0.014, 0.006)], "ArmorLight", up=(0, 1, 0.3))
    p.tube((0.028, 0.115, 0), (0.036, 0.115, 0), 0.026, 0.018, "Trim", sides=8)
    return p.to_object()


def charge():
    """An engineer's charge: two bricks strapped to a base plate, with a timer and a team light."""
    p = _small("Charge")
    p.box((0, -0.075, 0), (0.34, 0.05, 0.34), "Dark", chamfer=0.012)
    for x in (-0.13, 0.13):
        for z in (-0.13, 0.13):
            p.cylinder((x, -0.05, z), (x, -0.036, z), 0.022, "Trim", sides=8)
    for x in (-0.075, 0.075):
        p.box((x, 0.0, 0), (0.135, 0.105, 0.26), "Canvas", chamfer=0.016)
    for z in (-0.085, 0.085):
        p.box((0, 0.002, z), (0.3, 0.115, 0.035), "Strap", chamfer=0.016)
    p.box((0, 0.07, 0), (0.15, 0.045, 0.11), "Dark", chamfer=0.012)
    p.box((0, 0.096, 0.0), (0.11, 0.012, 0.06), "TeamGlow")
    p.cylinder((0.11, 0.05, 0.0), (0.11, 0.085, 0.0), 0.02, "Hazard", sides=8)
    p.limb([((0.06, 0.075, 0.03), 0.006, 0.006), ((0.1, 0.1, 0.09), 0.006, 0.006), ((0.13, 0.04, 0.115), 0.006, 0.006)], "Alert")
    p.mirror_x(lambda s: p.box((s * 0.168, -0.06, 0), (0.014, 0.03, 0.2), "TeamGlow"))
    return p.to_object()


def rocket():
    """A guided rocket: seeker nose, banded body, four tail fins and a nozzle."""
    p = _small("Rocket")
    p.cylinder((0, 0, 0.3), (0, 0, -0.2), 0.07, "ArmorLight", sides=10)
    p.cylinder((0, 0, -0.2), (0, 0, -0.31), 0.07, "Hazard", sides=10, radius_b=0.045)
    p.cylinder((0, 0, -0.31), (0, 0, -0.375), 0.045, "Glass", sides=10, radius_b=0.014)
    for z in (-0.16, 0.1, 0.24):
        p.cylinder((0, 0, z), (0, 0, z - 0.025), 0.075, "Dark", sides=10)
    p.tube((0, 0, 0.29), (0, 0, 0.375), 0.062, 0.045, "Dark", sides=10, outer_b=0.055, inner_b=0.048)
    for k in range(4):
        a = math.radians(45 + 90 * k)
        d = V(math.cos(a), math.sin(a), 0)
        fin = [d * 0.06 + V(0, 0, 0.1), d * 0.06 + V(0, 0, 0.34), d * 0.18 + V(0, 0, 0.37), d * 0.18 + V(0, 0, 0.28)]
        side = V(-d.y, d.x, 0) * 0.006
        p.ring_strip([[q - side for q in fin], [q + side for q in fin]], "Trim")
        canard = [d * 0.06 + V(0, 0, -0.14), d * 0.06 + V(0, 0, -0.06), d * 0.115 + V(0, 0, -0.06)]
        p.ring_strip([[q - side for q in canard], [q + side for q in canard]], "Trim")
    return p.to_object()


def pouch():
    """Dropped ammo: a canvas pouch with energy cells showing at the top."""
    p = _small("Pouch")
    p.box((0, -0.02, 0), (0.34, 0.17, 0.2), "Canvas", chamfer=0.03)
    p.mirror_x(lambda s: p.box((s * 0.1, -0.02, 0), (0.035, 0.182, 0.212), "Strap", chamfer=0.03))
    p.mirror_x(lambda s: p.box((s * 0.1, 0.02, 0.108), (0.045, 0.035, 0.012), "ArmorLight"))
    for x in (-0.1, 0.0, 0.1):
        p.box((x, 0.1, 0), (0.07, 0.11, 0.11), "Dark", chamfer=0.01)
        p.box((x, 0.115, 0), (0.074, 0.05, 0.114), "Ammo", chamfer=0.01)
        p.box((x, 0.158, 0), (0.05, 0.012, 0.08), "Trim")
    return p.to_object()


def ammo_crate():
    """An open ammo crate: ribbed sides, corner posts, a light band in its holder's colour, and
    cells and shells standing in it."""
    p = Part("AmmoCrate", bevel=0.012, ao=0.2, grid=0.4)
    p.box((0, 0.27, 0), (0.94, 0.46, 0.59), "Olive", chamfer=0.02)
    p.box((0, 0.045, 0), (1.0, 0.07, 0.65), "Dark", chamfer=0.015)
    p.box((0, 0.42, 0), (0.98, 0.06, 0.63), "TeamGlow")
    for x in (-0.46, 0.46):
        for z in (-0.285, 0.285):
            p.box((x, 0.29, z), (0.09, 0.54, 0.09), "Trim", chamfer=0.018)
    for z in (-0.3, 0.3):
        for x in (-0.2, 0.0, 0.2):
            p.box((x, 0.24, z), (0.035, 0.3, 0.03), "Trim")
        p.box((-0.31, 0.25, z), (0.1, 0.1, 0.02), "Hazard")
    for s in (-1, 1):  # handles
        p.limb([((s * 0.46, 0.27, -0.12), 0.014, 0.014), ((s * 0.54, 0.27, -0.09), 0.014, 0.014), ((s * 0.54, 0.27, 0.09), 0.014, 0.014), ((s * 0.46, 0.27, 0.12), 0.014, 0.014)], "Dark")
        p.box((s * 0.3, 0.12, 0.0), (0.05, 0.05, 0.66), "Dark")
    # A rim round the open top, and what's in it.
    for z in (-0.275, 0.275):
        p.box((0, 0.545, z), (0.92, 0.05, 0.05), "Trim", chamfer=0.01)
    for x in (-0.44, 0.44):
        p.box((x, 0.545, 0), (0.05, 0.05, 0.5), "Trim", chamfer=0.01)
    p.box((0, 0.49, 0), (0.86, 0.04, 0.5), "Rubber")
    for i in range(3):
        for z in (-0.13, 0.11):
            x = -0.33 + i * 0.14
            p.box((x, 0.58, z), (0.09, 0.2, 0.13), "Dark", chamfer=0.012)
            p.box((x, 0.61, z), (0.095, 0.07, 0.136), "Ammo", chamfer=0.012)
    for i in range(3):
        for z in (-0.13, 0.03):
            x = 0.1 + i * 0.12
            p.cylinder((x, 0.5, z), (x, 0.68, z), 0.042, "Brass", sides=10)
            p.cylinder((x, 0.68, z), (x, 0.79, z), 0.038, "Dark", sides=10, radius_b=0.01)
    p.box((0.22, 0.55, 0.17), (0.38, 0.12, 0.1), "Canvas", chamfer=0.03)
    return p.to_object()


def medkit():
    """A health pack: a rounded white case with a handle, latches and a green cross on both faces."""
    p = Part("Medkit", bevel=0.012, ao=0.12, grid=0.3)
    p.box((0, 0, 0), (0.55, 0.32, 0.36), "White", chamfer=0.05)
    p.box((0, 0.03, 0), (0.565, 0.022, 0.375), "Dark", chamfer=0.05)
    for x in (-0.25, 0.25):
        for y in (-0.13, 0.13):
            p.box((x, y, 0), (0.075, 0.075, 0.38), "ArmorLight", chamfer=0.03)
    p.limb([((-0.1, 0.15, 0), 0.02, 0.016), ((-0.085, 0.21, 0), 0.02, 0.014), ((0.085, 0.21, 0), 0.02, 0.014), ((0.1, 0.15, 0), 0.02, 0.016)], "Dark")
    for z in (-0.185, 0.185):
        p.cylinder((0, -0.02, z * 0.95), (0, -0.02, z * 1.04), 0.125, "ArmorLight", sides=16)
        for w, h in ((0.18, 0.06), (0.06, 0.18)):
            p.box((0, -0.02, z * 1.04), (w, h, 0.024), "Heal")
        p.mirror_x(lambda s: p.box((s * 0.17, 0.035, z), (0.045, 0.07, 0.025), "Trim", chamfer=0.006))
    p.mirror_x(lambda s: p.box((s * 0.278, 0.0, 0), (0.012, 0.03, 0.2), "Heal"))
    return p.to_object()


def pad(radius):
    """A vehicle pad: a hexagonal plate with a sloped edge, inset panels, lamps on its corners,
    and a ring and arrows in its holder's colour."""
    p = Part("Pad", bevel=0.02, ao=0.4, grid=1.6)
    a = lambda k, r, y: V(r * math.sin(math.pi * k / 3), y, r * math.cos(math.pi * k / 3))
    ring = lambda r, y: [a(k, r, y) for k in range(6)]
    p.ring_strip([ring(radius, -0.06), ring(radius - 0.02, 0.0), ring(radius - 0.16, 0.06)], "Trim")
    p.ring_strip([ring(radius - 0.75, 0.0), ring(radius - 0.79, 0.075)], "Dark")
    p.ring_strip([ring(1.35, 0.0), ring(1.31, 0.09)], "Trim")
    p.ring_strip([ring(1.0, 0.0), ring(0.97, 0.1)], "Dark")
    for k in range(6):
        # Between the corners: a strip of the light ring, an arrow pointing in, a plate either side.
        for r, w, y in ((radius - 0.42, 0.11, 0.07),):
            u, v = a(k, r, y), a(k + 1, r, y)
            e = (v - u).normalized()
            p.limb([(u + e * 0.12, w, 0.012), (v - e * 0.12, w, 0.012)], "TeamGlow", chamfer=0)
        turn = rot_y(60 * k + 30)
        put = lambda x, y, z: turn @ V(x, y, z)
        apothem = radius * math.cos(math.pi / 6)
        for z in (apothem - 1.35, apothem - 1.95):
            for s in (-1, 1):
                p.limb([(put(0, 0.08, z - 0.32), 0.075, 0.01), (put(s * 0.42, 0.08, z), 0.075, 0.01)], "TeamGlow", chamfer=0)
            corners = lambda s: [put(s * 0.62, 0.06, z - 0.32), put(s * 0.62, 0.06, z + 0.16), put(s * (z * 0.5 + 0.02), 0.06, z + 0.16), put(s * (z * 0.5 - 0.22), 0.06, z - 0.32)]
            for s in (-1, 1):
                c = corners(s)
                p.ring_strip([c, [q + V(0, 0.032, 0) for q in c]], "Trim")
        post = a(k, radius - 0.22, 0)
        p.cylinder((post.x, 0.0, post.z), (post.x, 0.16, post.z), 0.13, "Dark", sides=8, radius_b=0.09)
        p.cylinder((post.x, 0.16, post.z), (post.x, 0.2, post.z), 0.07, "TeamGlow", sides=8)
    return p.to_object()


def flag(height):
    """A control point's mast: a braced base, a tapering pole with a rail for the banner, rings,
    and a cradle for the beacon at the top."""
    p = Part("Flag", bevel=0.012, ao=0.25, grid=1.0)
    p.ring_strip([[V(r * math.cos(t), y, r * math.sin(t)) for t in (math.pi * (k + 0.5) / 4 for k in range(8))] for r, y in ((0.62, 0.0), (0.6, 0.1), (0.42, 0.22))], "Trim")
    p.cylinder((0, 0.2, 0), (0, 0.6, 0), 0.24, "Dark", sides=8, radius_b=0.15)
    p.tube((0, 0.225, 0), (0, 0.27, 0), 0.4, 0.3, "TeamGlow", sides=16)
    for k in range(4):
        t = math.pi * k / 2 + math.pi / 4
        c, s = math.cos(t), math.sin(t)
        p.limb([((c * 0.46, 0.14, s * 0.46), 0.035, 0.05), ((c * 0.1, 0.95, s * 0.1), 0.028, 0.035)], "Trim")
        p.cylinder((c * 0.52, 0.06, s * 0.52), (c * 0.52, 0.15, s * 0.52), 0.035, "Dark", sides=6)
    p.cylinder((0, 0.5, 0), (0, height, 0), 0.1, "Dark", sides=10, radius_b=0.065)
    for y in (1.0, 2.6, 4.2, 5.8):
        p.cylinder((0, y, 0), (0, y + 0.09, 0), 0.125, "Trim", sides=10)
    p.box((0.1, height / 2 + 0.4, 0), (0.035, height - 1.3, 0.05), "ArmorLight")  # the banner's rail
    p.cylinder((0, height - 0.22, 0), (0, height - 0.05, 0), 0.08, "Trim", sides=10, radius_b=0.24)
    for k in range(3):  # prongs round the beacon
        t = 2 * math.pi * k / 3 + 0.5
        c, s = math.cos(t), math.sin(t)
        p.limb([((c * 0.2, height - 0.1, s * 0.2), 0.03, 0.03), ((c * 0.52, height + 0.12, s * 0.52), 0.026, 0.026), ((c * 0.5, height + 0.46, s * 0.5), 0.018, 0.018)], "Trim")
    return p.to_object()


def banner():
    """The flag itself: cloth in the team's colour, rippling away from the pole, between two
    battens, with a pale stripe."""
    p = Part("Banner", bevel=0.01, ao=0.3, grid=10)
    n, w, h = 10, 2.4, 1.4
    def wave(t):
        return 0.16 * t * math.sin(t * 7.5)
    def cloth(y0, y1, half, mat, x0=0.0, x1=1.0, tail=0.0):
        rings = []
        for i in range(n + 1):
            t = x0 + (x1 - x0) * i / n
            x, z = 0.1 + t * w, wave(t)
            droop = -0.1 * t * t
            rings.append([V(x, y0 + droop + tail * t, z - half), V(x, y1 + droop - tail * t, z - half), V(x, y1 + droop - tail * t, z + half), V(x, y0 + droop + tail * t, z + half)])
        p.ring_strip(rings, mat)
    cloth(-h / 2, h / 2, 0.018, "Team", tail=0.1)
    cloth(-0.13, -0.05, 0.026, "White", 0.03, 0.97)
    cloth(0.05, 0.13, 0.026, "White", 0.03, 0.97)
    for y in (-h / 2 + 0.03, h / 2 - 0.03):
        p.cylinder((0.0, y, 0), (0.16, y, 0), 0.03, "Dark", sides=6)
    p.box((0.13, 0, 0), (0.07, h, 0.06), "Dark", chamfer=0.015)
    return p.to_object()


def builders(specs):
    return {
        "grenade": grenade,
        "charge": charge,
        "rocket": rocket,
        "pouch": pouch,
        "ammo_crate": ammo_crate,
        "medkit": medkit,
        "pad": lambda: pad(specs["pad_radius"]),
        "flag": lambda: flag(POLE_HEIGHT),
        "banner": banner,
    }
