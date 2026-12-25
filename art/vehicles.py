"""The vehicles. Each is built around its collision box, seats and gun pivot from the game's specs
(passed in as `spec`, see crates/shared/examples/dump_specs.rs), so the model matches what the
game simulates.

Named nodes the game looks for:
- "Turret": rotates (yaw) about the gun pivot; "Barrel" (its child) pitches about the same point.
- The gunship's "EngineL" and "EngineR" tilt; its "Missile0" to "Missile5" go as they're fired.
"""

import math

from mathutils import Vector

from lib import V, Part, rot_x, rot_y, rot_z


# ---------------------------------------------------------------------------------------------
# Things that go on hulls
# ---------------------------------------------------------------------------------------------


def side_face(sections, i, j, s, cx=0.0):
    """The four corners of a hull's face between sections i and i + 1, from profile point j up to
    j + 1, on side s (-1 left, 1 right): front low, back low, back high, front high."""
    (za, a), (zb, b) = sections[i], sections[i + 1]
    at = lambda p, z: V(cx + s * p[0], p[1], z)
    return [at(a[j], za), at(b[j], zb), at(b[j + 1], zb), at(a[j + 1], za)]


def deck_face(sections, i):
    """The top of a hull between sections i and i + 1: front left, back left, back right, front right."""
    (za, a), (zb, b) = sections[i], sections[i + 1]
    (xa, ya), (xb, yb) = a[-1], b[-1]
    return [V(-xa, ya, za), V(-xb, yb, zb), V(xb, yb, zb), V(xa, ya, za)]


def on_face(face, u, v):
    """The point a fraction u along a face (front to back) and v across it."""
    return face[0].lerp(face[1], u).lerp(face[3].lerp(face[2], u), v)


def plate(part, face, u, v, mat, thick=0.025, middle=(0, 0, 0)):
    """A raised armour plate with sloped edges on part of a face: u and v are (from, to)
    fractions. `middle` is a point inside the hull, to tell which way is out."""
    pts = [on_face(face, *uv) for uv in ((u[0], v[0]), (u[1], v[0]), (u[1], v[1]), (u[0], v[1]))]
    n = (pts[2] - pts[0]).cross(pts[3] - pts[1]).normalized()
    centre = sum(pts, Vector()) / 4
    if n.dot(centre - V(middle[0], middle[1], centre.z)) < 0:
        n = -n
    top = []
    for p in pts:
        d = centre - p
        top.append(p + d.normalized() * min(thick * 0.9, d.length * 0.3) + n * thick)
    part.ring_strip([[p - n * 0.03 for p in pts], pts, top], mat)


def plates(part, face, count, v, mat, thick=0.025, gap=0.03, middle=(0, 0, 0)):
    """A row of plates along a face."""
    for i in range(count):
        plate(part, face, ((i + gap) / count, (i + 1 - gap) / count), v, mat, thick, middle)


def band(part, sections, z, half, grow, mat):
    """A rib round a hull at z: its profile there, a little bigger."""
    for (za, a), (zb, b) in zip(sections, sections[1:]):
        if za <= z <= zb:
            t = (z - za) / (zb - za)
            ring = [(pa[0] + (pb[0] - pa[0]) * t, pa[1] + (pb[1] - pa[1]) * t) for pa, pb in zip(a, b)]
            mid = sum(y for _, y in ring) / len(ring)
            bigger = [(x + grow, y + (grow if y > mid else -grow)) for x, y in ring]
            part.hull([(z - half, bigger), (z + half, bigger)], mat)
            return


def thicken(faces, thick, inside):
    """A sheet of faces (points, material) made solid, so it's seen from both sides: the same again
    `thick` further in, joined round the open edges. `inside` is a point on its inner side."""
    key = lambda p: tuple(round(c, 5) for c in p)
    normals, edges = {}, {}
    for pts, mat in faces:
        n = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalized()
        if n.dot(pts[0] - inside) < 0:
            n = -n
        for i, p in enumerate(pts):
            normals[key(p)] = normals.get(key(p), Vector()) + n
            q = pts[(i + 1) % len(pts)]
            edges.setdefault(frozenset((key(p), key(q))), []).append((p, q, mat))
    inner = lambda p: p - normals[key(p)].normalized() * thick
    shell = list(faces) + [([inner(p) for p in reversed(pts)], mat) for pts, mat in faces]
    shell += [([p, q, inner(q), inner(p)], mat) for (p, q, mat), *more in edges.values() if not more]
    return shell


def grille(part, at, size, slats, mat="Trim"):
    """A dark vent lying flat, crossed by slats."""
    (x, y, z), (w, d) = at, size
    part.box((x, y, z), (w, 0.04, d), "Dark", chamfer=0.01)
    for i in range(slats):
        part.box((x, y + 0.022, z - d / 2 + d * (i + 0.5) / slats), (w * 0.86, 0.025, d / slats * 0.4), mat, xform=rot_x(25))


def fan(part, at, radius, sides=12):
    """A ducted fan lying flat: a rim, a dark well and blades."""
    x, y, z = at
    part.cylinder((x, y - 0.03, z), (x, y + 0.012, z), radius, "Dark", sides=sides)
    part.tube((x, y - 0.03, z), (x, y + 0.045, z), radius * 1.08, radius * 0.9, "Trim", sides=sides)
    part.cylinder((x, y, z), (x, y + 0.035, z), radius * 0.24, "Trim", sides=8)
    for i in range(3):
        a = math.pi * i / 3
        d = V(math.cos(a), 0, math.sin(a)) * radius * 0.92
        part.limb([((x - d.x, y + 0.02, z - d.z), radius * 0.07, 0.008), ((x + d.x, y + 0.02, z + d.z), radius * 0.07, 0.008)], "Trim")


def gunship(spec):
    """The gunship: a heavy attack craft, big brother to the Wasp. A deep armoured chest behind a
    stepped tandem cockpit (the gunner low in the nose, the pilot behind and above, both seen
    through their canopies), with two round engine housings over the shoulders, drawn in to a waist and a short twin tail.
    The cockpit is after the Mi-24 Hind's: stepped, behind flat windscreens, over a blunt nose.
    Thick wings carry the missiles and, at their tips, two big turbine pods.

    Besides the chin gun's "Turret" and "Barrel", the game moves "EngineL" and "EngineR" (they tilt:
    built as in fast flight, nozzles back) and hides "Missile0" to "Missile5" as they're fired."""
    hx, hy, hz = spec["half"]
    pilot, gunner = spec["driver"], spec["weapons"]
    body = Part("Gunship", bevel=0.014, grid=1.1)
    paint, panel = "PaintGraphite", "PanelGraphite"

    # Sections: keel, chine, shoulder, rim, then over the top or down inside to a cockpit's floor.
    def sides(w, keel, rim):
        return [(w * 0.45, keel), (w * 0.86, keel + (rim - keel) * 0.24), (w, keel + (rim - keel) * 0.62), (w * 0.9, rim)]

    def deck(z, w, keel, rim, crown):
        return (z, sides(w, keel, rim) + [(w * 0.52, rim + crown * 0.82), (w * 0.18, rim + crown)])

    def pit(z, w, keel, rim, floor):
        return (z, sides(w, keel, rim) + [(w * 0.9 - 0.05, rim), (w * 0.9 - 0.07, floor)])

    low, high = gunner[1] + 0.85, pilot[1] + 0.85  # the cockpits' floors, just under their hips
    sections = [
        deck(-3.60, 0.30, -0.46, -0.08, 0.05),
        deck(-3.36, 0.46, -0.62, -0.02, 0.05),
        deck(-3.13, 0.545, -0.70, 0.02, 0.03),
        pit(-3.11, 0.545, -0.70, 0.02, low),
        pit(-2.72, 0.645, -0.74, 0.05, low),
        pit(-2.00, 0.73, -0.76, 0.18, low),
        deck(-1.98, 0.73, -0.76, 0.185, 0.10),
        deck(-1.74, 0.757, -0.76, 0.26, 0.10),
        pit(-1.72, 0.757, -0.76, 0.265, high),
        pit(-1.36, 0.822, -0.76, 0.36, high),
        pit(-0.72, 0.90, -0.76, 0.50, high),
        deck(-0.70, 0.90, -0.76, 0.50, 0.40),
        deck(0.10, 0.96, -0.76, 0.54, 0.48),
        deck(1.05, 0.93, -0.70, 0.52, 0.42),
        deck(1.85, 0.62, -0.42, 0.44, 0.30),
        deck(2.55, 0.40, -0.12, 0.42, 0.16),
        deck(3.95, 0.27, 0.16, 0.50, 0.08),
        deck(4.35, 0.15, 0.30, 0.48, 0.04),
    ]
    body.hull(sections, paint)
    for s in (-1, 1):
        # Armour: cheeks by each cockpit, big plates on the chest, darker ones along the belly.
        for i, n, t in ((1, 1, 0.025), (3, 1, 0.025), (4, 1, 0.035), (9, 1, 0.04), (11, 1, 0.045), (12, 2, 0.045), (13, 1, 0.035)):
            plates(body, side_face(sections, i, 2, s), n, (0.10, 0.90), panel, t)
        for i, n in ((4, 1), (9, 1), (11, 1), (12, 2)):
            plates(body, side_face(sections, i, 1, s), n, (0.10, 0.88), "Trim", 0.025)
        plates(body, side_face(sections, 14, 2, s), 1, (0.15, 0.85), "Trim", 0.02)
        plates(body, side_face(sections, 15, 2, s), 2, (0.15, 0.85), panel, 0.02)
        body.strip([(s * (p[3][0] + 0.004), p[3][1] + 0.006, z) for z, p in sections[0:3]], 0.013, 0.015, "TeamGlow")
        # Two round engine housings over the pilot's shoulders, domes in their intakes.
        ex, ey = s * 0.37, 1.10
        body.tube((ex, ey, -0.44), (ex, ey, -0.34), 0.235, 0.20, "Trim", sides=12, outer_b=0.262, inner_b=0.20)
        body.cylinder((ex, ey, -0.34), (ex, ey, 0.60), 0.262, panel, sides=12, radius_b=0.24)
        body.cylinder((ex, ey, 0.60), (s * 0.31, 0.92, 1.50), 0.24, paint, sides=12, radius_b=0.12)
        body.cylinder((ex, ey, 0.12), (ex, ey, 0.17), 0.268, "Trim", sides=12)
        body.ball((ex, ey, -0.42), 0.165, "Dark", sides=10)
        body.box((ex + s * 0.262, ey, -0.08), (0.02, 0.04, 0.28), "TeamGlow")
        # Exhausts on the back of the hump, flare dispensers, a boarding step.
        body.tube((s * 0.27, 0.74, 1.30), (s * 0.31, 0.72, 1.95), 0.15, 0.10, "Dark", sides=8, outer_b=0.13, inner_b=0.105)
        body.cylinder((s * 0.302, 0.722, 1.82), (s * 0.304, 0.721, 1.86), 0.105, "Hot", sides=8)
        for i in range(3):
            body.box((s * 0.50, 0.16, 1.98 + i * 0.13), (0.12, 0.16, 0.08), "Dark", chamfer=0.015)
        body.box((s * 0.71, -0.18, -1.2), (0.06, 0.05, 0.2), "Dark", chamfer=0.01)
        body.box((s * 0.66, -0.36, -2.35), (0.03, 0.04, 0.12), "Hazard")
    body.wing((0, -0.7, 0.75), (0, -0.92, 0.85), 0.3, 0.14, 0.03, "Dark")  # belly aerial

    # -- the cockpits: seats, panels
    for x, y, z in (gunner, pilot):
        body.box((0, y + 0.87, z + 0.04), (0.46, 0.12, 0.44), "Fabric", chamfer=0.03)
        body.box((0, y + 1.22, z + 0.29), (0.46, 0.66, 0.10), "Fabric", chamfer=0.04, xform=rot_x(-8))
        body.box((0, y + 1.66, z + 0.34), (0.26, 0.18, 0.08), "Rubber", chamfer=0.03, xform=rot_x(-8))
        # Grips where the "drive" pose has the hands.
        body.box((0, y + 1.06, z - 0.42), (0.34, 0.04, 0.04), "Rubber")
        body.cylinder((0, y + 1.06, z - 0.42), (0, y + 0.84, z - 0.46), 0.022, "Dark", sides=6)
    body.box((0, -0.04, -2.88), (0.52, 0.16, 0.10), "Dark", chamfer=0.03)
    body.box((0, -0.02, -2.82), (0.36, 0.09, 0.012), "Glow", xform=rot_x(-15))
    body.box((0, 0.55, -1.62), (0.60, 0.18, 0.12), "Dark", chamfer=0.03)
    body.box((0, 0.57, -1.55), (0.42, 0.10, 0.012), "Glow", xform=rot_x(-15))

    # -- the cockpits: like a Hind's, one painted shell with windows let into it. The gunner's roof
    # runs up into the foot of the pilot's windscreen, so the pilot looks out over it, and the sill
    # climbs from the nose to the engine housing. Glass is see-through ("Canopy").
    canopy = Part("Canopies", grid=9.0)
    shell = []

    def pane(pts, keep=0.90):
        """A window: a frame round the face `pts` with its corners cut, and glass in it."""
        pts = [Vector(p) for p in pts]
        mid = sum(pts, Vector()) / len(pts)
        inner = [mid + (p - mid) * keep for p in pts]
        n = len(pts)
        cut = 0.17 if n == 4 else 0.10
        a = [inner[i].lerp(inner[(i + 1) % n], cut) for i in range(n)]  # just after each corner
        b = [inner[i].lerp(inner[(i + 1) % n], 1 - cut) for i in range(n)]  # just before the next
        for i in range(n):
            j = (i + 1) % n
            shell.append(([pts[i], pts[j], b[i], a[i]], panel))
            shell.append(([pts[j], a[j], b[i]], panel))
        canopy.poly([q for i in range(n) for q in (a[i], b[i])], "Canopy")

    # Outlines (right half) at stations going back: sill, shoulder, roof edge.
    front = [
        [(0.490, 0.02, -3.12), (0.43, 0.38, -2.92), (0.24, 0.53, -2.84)],
        [(0.580, 0.05, -2.72), (0.52, 0.46, -2.64), (0.27, 0.64, -2.58)],
        [(0.657, 0.18, -2.00), (0.55, 0.55, -1.98), (0.29, 0.70, -1.96)],
        [(0.681, 0.26, -1.74), (0.47, 0.70, -1.74), (0.24, 0.70, -1.74)],
    ]
    # The hull's edge, sill, shoulder, roof edge; its windscreen stands on the back of the front one.
    back = [
        [(0.681, 0.26, -1.74), (0.47, 0.70, -1.74), (0.41, 1.03, -1.52), (0.23, 1.19, -1.413)],
        [(0.740, 0.36, -1.36), (0.67, 0.62, -1.36), (0.57, 1.07, -1.24), (0.29, 1.28, -1.17)],
        [(0.785, 0.46, -0.90), (0.73, 0.67, -0.88), (0.61, 1.09, -0.84), (0.32, 1.32, -0.82)],
        [(0.810, 0.50, -0.52), (0.76, 0.74, -0.50), (0.62, 1.07, -0.50), (0.33, 1.30, -0.50)],
    ]

    def side(s, p):
        return V(s * p[0], p[1], p[2])

    def face(s, a, b, k, glass=False):
        quad = [side(s, a[k]), side(s, b[k]), side(s, b[k + 1]), side(s, a[k + 1])]
        quad = quad if s < 0 else quad[::-1]
        if glass:
            pane(quad)
        else:
            shell.append((quad, panel))

    for rings, low_k, glazed in ((front, 0, 2), (back, 1, 2)):
        for i in range(3):
            a, b = rings[i], rings[i + 1]
            for s in (-1, 1):
                for k in range(len(a) - 1):
                    face(s, a, b, k, glass=(k == low_k and i < glazed))
            top = [side(-1, a[-1]), side(-1, b[-1]), side(1, b[-1]), side(1, a[-1])]
            if i < glazed:
                pane(top, 0.86)
            else:
                shell.append((top, panel))
        screen = rings[0][low_k:]
        pane([side(1, p) for p in screen] + [side(-1, p) for p in reversed(screen)], 0.91)
    body.shells.append(shell)
    # The bulkhead between the two, and a raised rim along the climbing sill.
    ring = front[3][:2]
    body.poly([side(1, p) for p in ring] + [side(-1, p) for p in reversed(ring)], "Dark")
    for s in (-1, 1):
        body.limb([(side(s, p[0]) + V(s * 0.004, 0, 0), 0.018, 0.022) for p in front + back[1:]], "Trim")
        body.box((s * 0.725, 0.55, -1.02), (0.04, 0.035, 0.16), "Dark", chamfer=0.01)  # the pilot's door handle
        body.box((s * 0.635, 0.06, -2.22), (0.04, 0.035, 0.14), "Dark", chamfer=0.01)
    # The engine housing carries the pilot's roof line back and down into the hump.
    body.hull(
        [
            (-0.51, [(0.81, 0.50), (0.76, 0.74), (0.62, 1.07), (0.33, 1.29)]),
            (0.35, [(0.80, 0.56), (0.72, 0.78), (0.54, 1.02), (0.28, 1.18)]),
            (1.50, [(0.40, 0.66), (0.34, 0.76), (0.22, 0.88), (0.10, 0.93)]),
        ],
        paint,
    )

    # -- the nose: the gunner's sight looks out from just ahead of this turret
    body.cylinder((0, -0.03, -3.50), (0, 0.10, -3.44), 0.13, "Trim", sides=10)
    body.box((0, -0.06, -3.55), (0.34, 0.24, 0.22), "Dark", chamfer=0.06)
    body.box((-0.06, -0.05, -3.665), (0.12, 0.12, 0.01), "Glass")
    body.box((0.09, -0.05, -3.665), (0.07, 0.07, 0.01), "Glow")
    body.mirror_x(lambda s: body.box((s * 0.40, -0.14, -3.46), (0.09, 0.07, 0.04), "Light", xform=rot_y(-s * 40)))

    # The optics pod under the port cheek, and the air-data boom to starboard.
    body.loft([(-3.02, -0.46, -0.62, 0.09, 0.09, 0.04), (-2.90, -0.46, -0.62, 0.14, 0.13, 0.05), (-2.45, -0.46, -0.62, 0.14, 0.13, 0.05), (-2.05, -0.44, -0.60, 0.06, 0.06, 0.02)], "Trim")
    body.box((-0.46, -0.62, -3.025), (0.12, 0.11, 0.01), "Glass")
    body.limb([((0.40, 0.44, -2.80), 0.026, 0.026), ((0.40, 0.44, -3.10), 0.020, 0.020), ((0.40, 0.43, -3.70), 0.010, 0.010)], "Dark")
    for a in (0, 90):
        body.box((0.40, 0.431, -3.60), (0.14, 0.008, 0.05), "Trim", xform=rot_z(a))

    # -- wings, thick at the root, to the engines' pivots
    ex, ey, ez = 2.34, 0.34, 0.25

    def wing(s):
        root, tip = (s * 0.86, 0.26, 0.25), (s * (ex - 0.28), ey, ez)
        body.wing(root, tip, 1.75, 0.80, 0.26, paint, tip_thickness=0.18)
        body.wing((s * 0.95, 0.275, 0.18), (s * 1.62, 0.315, 0.20), 1.25, 0.85, 0.27, panel, tip_thickness=0.23)
        body.wing((s * 1.00, 0.27, 1.06), (s * 1.95, 0.33, 0.70), 0.20, 0.14, 0.17, "Trim", tip_thickness=0.12)
        body.wing((s * 1.0, 0.27, -0.585), (s * 1.95, 0.335, -0.17), 0.03, 0.03, 0.04, "TeamGlow")
        body.cylinder((s * (ex - 0.42), ey, ez), (s * (ex - 0.20), ey, ez), 0.20, "Dark", sides=10)  # the tilt joint
        body.cylinder((s * (ex - 0.36), ey, ez), (s * (ex - 0.31), ey, ez), 0.235, "Trim", sides=10)

    body.mirror_x(wing)
    for px, py, pz in spec["pylons"]:
        s = 1 if px > 0 else -1
        body.box((px, py + 0.24, pz + 0.35), (0.12, 0.24, 0.62), "Trim", chamfer=0.02)
        body.box((px, py + 0.115, pz + 0.33), (0.66, 0.05, 0.88), "Dark", chamfer=0.015)

    # -- the tail: two canted fins and a low tailplane, a ventral fin, a stinger
    def fin(s):
        a, b = V(s * 0.20, 0.44, 3.62), V(s * 0.92, 1.42, 4.12)
        body.wing(a, b, 1.20, 0.58, 0.12, paint, tip_thickness=0.06)
        body.wing(a.lerp(b, 0.18) + V(0, 0, -0.02), a.lerp(b, 0.62), 0.62, 0.46, 0.135, panel, tip_thickness=0.10)
        body.wing(a.lerp(b, 0.25) + V(0, 0, 0.56), a.lerp(b, 0.92) + V(0, 0, 0.32), 0.20, 0.14, 0.11, "Trim", tip_thickness=0.07)
        body.wing(b + V(0, 0.005, 0), b + V(s * 0.02, 0.035, 0.01), 0.58, 0.52, 0.07, "TeamGlow", tip_thickness=0.05)
        body.wing((s * 0.2, 0.34, 3.75), (s * 0.98, 0.28, 4.02), 0.70, 0.40, 0.08, paint, tip_thickness=0.05)

    body.mirror_x(fin)
    body.wing((0, 0.16, 3.35), (0, -0.28, 3.80), 0.75, 0.34, 0.09, paint, tip_thickness=0.05)
    body.box((0, 0.40, 4.37), (0.12, 0.10, 0.06), "Light", chamfer=0.02)

    # -- landing gear: sprung skids at the bottom of the collision box
    def skid(s):
        x = s * 0.86
        body.limb([((x, -hy + 0.14, -1.95), 0.04, 0.03), ((x, -hy + 0.04, -1.72), 0.055, 0.04), ((x, -hy + 0.04, 0.95), 0.055, 0.04), ((x, -hy + 0.09, 1.15), 0.04, 0.03)], "Dark")
        for z in (-1.25, 0.55):
            body.limb([((s * 0.52, -0.58, z), 0.05, 0.07), ((x, -hy + 0.05, z + 0.08), 0.04, 0.05)], "Trim")

    body.mirror_x(skid)
    obj = body.to_object()
    canopy.to_object(parent=obj)

    # -- the engines: turbine pods, built along Z and turned by the game about their pivots
    for s, name in ((-1, "EngineL"), (1, "EngineR")):
        pod = Part(name, bevel=0.014)
        x = s * ex
        c = lambda z: (x, ey, ez + z)
        pod.tube(c(-0.98), c(-0.82), 0.33, 0.275, "Trim", sides=12, outer_b=0.405, inner_b=0.285)
        pod.tube(c(-0.82), c(-0.10), 0.40, 0.29, panel, sides=12, outer_b=0.385)
        pod.tube(c(-0.815), c(-0.77), 0.412, 0.39, "TeamGlow", sides=12)
        pod.tube(c(-0.10), c(0.0), 0.35, 0.2, "Dark", sides=12)
        pod.tube(c(0.0), c(0.66), 0.38, 0.2, paint, sides=12, outer_b=0.30)
        pod.tube(c(0.66), c(1.02), 0.28, 0.21, "Dark", sides=12, outer_b=0.235, inner_b=0.195)
        pod.tube(c(0.72), c(0.78), 0.30, 0.25, "Trim", sides=12)
        pod.cylinder(c(0.80), c(0.86), 0.21, "TeamGlow", sides=12)
        pod.cylinder(c(-0.66), c(-0.6), 0.29, "Dark", sides=12)
        pod.cylinder(c(-0.90), c(-0.64), 0.02, "Trim", sides=8, radius_b=0.10)
        for i in range(8):
            a = 2 * math.pi * i / 8
            d = V(math.cos(a), math.sin(a), 0)
            pod.limb([(V(*c(-0.70)) + d * 0.08, 0.035, 0.007), (V(*c(-0.69)) + d * 0.28, 0.06, 0.007)], "Trim", up=(d.y * 0.8, -d.x * 0.8, 0.6))
        # A shoulder of kit outboard, a hazard band, vanes on the nozzle's cowl.
        pod.box((x + s * 0.37, ey, ez - 0.34), (0.10, 0.26, 0.62), "Trim", chamfer=0.03)
        pod.box((x + s * 0.425, ey, ez - 0.52), (0.012, 0.16, 0.08), "Hazard")
        pod.box((x + s * 0.425, ey, ez - 0.22), (0.02, 0.05, 0.20), "TeamGlow")
        for t in (45, 135, 225, 315):
            d = V(math.cos(math.radians(t)), math.sin(math.radians(t)), 0)
            pod.limb([(V(*c(0.12)) + d * 0.375, 0.02, 0.03), (V(*c(0.62)) + d * 0.32, 0.02, 0.03)], "Trim", up=d)
        pod.to_object(origin=(x, ey, ez), parent=obj)

    # -- the missiles: the one that goes when `k` are left is "Missile<k>"
    for k in range(6):
        px, py, pz = spec["pylons"][k % 2]
        x = px + (0.0, 0.24, -0.24)[k // 2] * (1 if px > 0 else -1)
        missile = Part(f"Missile{k}", bevel=0.006)
        missile.cylinder((x, py, pz - 0.30), (x, py, pz + 0.80), 0.075, "ArmorLight", sides=8)
        missile.cylinder((x, py, pz - 0.44), (x, py, pz - 0.30), 0.045, "Dark", sides=8, radius_b=0.075)
        missile.cylinder((x, py, pz - 0.20), (x, py, pz - 0.12), 0.079, "Hazard", sides=8)
        missile.cylinder((x, py, pz + 0.80), (x, py, pz + 0.84), 0.055, "Dark", sides=8)
        for a in (45, 135):
            missile.box((x, py, pz + 0.68), (0.25, 0.012, 0.18), "Trim", xform=rot_z(a))
            missile.box((x, py, pz + 0.05), (0.21, 0.012, 0.10), "Trim", xform=rot_z(a))
        missile.to_object(origin=(px, py, pz), parent=obj)

    # -- the chin gun: a turret slung under the nose, with twin barrels
    gun = spec["gun"]
    px, py, pz = pivot = gun["pivot"]
    turret = Part("Turret")
    turret.cylinder((px, py + 0.12, pz), (px, py + 0.34, pz), 0.27, "Trim", sides=12)
    turret.mirror_x(lambda s: turret.hull([(pz - 0.20, [(0.03, py - 0.12), (0.045, py), (0.03, py + 0.14)]), (pz + 0.26, [(0.03, py - 0.10), (0.045, py + 0.02), (0.03, py + 0.16)])], panel, cx=px + s * 0.23))
    turret.box((px, py + 0.02, pz + 0.24), (0.30, 0.24, 0.16), "Dark", chamfer=0.04)
    t_obj = turret.to_object(origin=pivot, parent=obj)
    barrel = Part("Barrel")
    end = pz - 0.2 - gun["barrel"]
    barrel.loft([(pz - 0.34, px, py - 0.02, 0.12, 0.08, 0.03), (pz - 0.20, px, py, 0.17, 0.13, 0.04), (pz + 0.16, px, py, 0.17, 0.13, 0.04)], "Dark")
    for s in (-1, 1):
        x, y = px + s * 0.07, py - 0.02
        barrel.cylinder((x, y, pz - 0.2), (x, y, end), 0.036, "Dark", sides=8)
        barrel.tube((x, y, pz - 0.34), (x, y, pz - 0.58), 0.054, 0.038, "Trim", sides=8)
        barrel.tube((x, y, end + 0.13), (x, y, end - 0.01), 0.056, 0.03, "Trim", sides=8)
    barrel.box((px, py - 0.02, pz - 0.62), (0.25, 0.10, 0.05), "Trim", chamfer=0.02)
    barrel.to_object(origin=pivot, parent=t_obj)
    return obj


def tank(spec):
    """The tank: a hover version of a modern battle tank. A broad hull with a thick, sloped front of
    bolted armour blocks, riding on four lift units a side that hang behind segmented skirts where
    road wheels would be; a wide turret with arrowhead cheeks, a cupola and a stowage basket; and a
    long sleeved cannon with a heavy muzzle brake. The back, where it's weakest (`rear_armor`), looks
    it: hot radiator louvres and exhausts. Short lights in the crew's colour."""
    hx, hy, hz = spec["half"]
    body = Part("Tank", bevel=0.016, grid=1.1)
    paint, panel = "PaintGraphite", "PanelGraphite"
    # Lower side, under the sponson, sponson, shoulder, deck edge.
    sections = [
        (-hz - 0.05, [(0.62, -0.44), (0.76, -0.36), (0.98, -0.32), (1.02, -0.24), (0.94, -0.15)]),
        (-hz + 0.28, [(0.76, -0.60), (0.86, -0.34), (1.34, -0.30), (1.42, -0.08), (1.24, 0.06)]),
        (-1.25, [(0.80, -0.62), (0.88, -0.30), (1.42, -0.26), (1.50, 0.26), (1.26, 0.64)]),
        (1.55, [(0.80, -0.62), (0.88, -0.30), (1.42, -0.26), (1.50, 0.28), (1.26, 0.68)]),
        (1.62, [(0.80, -0.62), (0.88, -0.30), (1.42, -0.26), (1.50, 0.26), (1.22, 0.60)]),
        (hz - 0.22, [(0.80, -0.56), (0.88, -0.30), (1.42, -0.24), (1.48, 0.24), (1.20, 0.56)]),
        (hz, [(0.74, -0.42), (0.82, -0.28), (1.30, -0.18), (1.34, 0.18), (1.10, 0.42)]),
    ]
    body.hull(sections, paint)

    # -- lift units and skirts
    def running_gear(s):
        x = s * 1.05
        for z in (-2.12, -0.74, 0.64, 2.02):
            body.cylinder((x, -hy + 0.02, z), (x, -0.24, z), 0.42, "Dark", sides=10, radius_b=0.50)
            body.cylinder((x, -hy + 0.09, z), (x, -hy + 0.135, z), 0.475, "TeamGlow", sides=10)
            body.cylinder((x, -hy + 0.21, z), (x, -hy + 0.33, z), 0.52, "Trim", sides=10)
            body.cylinder((x, -hy, z), (x, -hy + 0.03, z), 0.34, "TeamGlow", sides=10)
        # Skirts: thick plates hung edge to edge off a rail, the front one cut back, the last unit bare.
        z0, wide, x = -2.52, 0.80, s * 1.60
        for i in range(5):
            a, b = z0 + i * wide, z0 + (i + 1) * wide - 0.03
            low = -0.36
            front = a + (0.26 if i == 0 else 0.0)
            quad = [V(x + s * 0.03, low, front), V(x + s * 0.03, low, b), V(x - s * 0.05, 0.24, b), V(x - s * 0.05, 0.24, a)]
            back = [p - V(s * 0.07, 0, 0) for p in quad]
            body.ring_strip([back, quad], panel if i % 2 == 0 else paint)
            mid = (a + b) / 2 + (0.06 if i == 0 else 0)
            body.box((x + s * 0.015, -0.06, mid), (0.05, 0.26, wide * 0.52), "Trim" if i % 2 else paint, chamfer=0.012)
            for dz in (-0.3, 0.3):
                body.box((x - s * 0.02, 0.17, mid + dz), (0.05, 0.05, 0.05), "Dark")  # bolts
        body.box((s * 1.52, 0.26, -0.55), (0.10, 0.05, 4.0), "Trim", chamfer=0.012)
        body.box((s * 1.535, 0.05, 1.98), (0.04, 0.2, 0.5), panel, chamfer=0.01)

    body.mirror_x(running_gear)

    # -- the front: armour blocks up the glacis round the driver's hatch
    glacis = deck_face(sections, 1)
    cols, rows = 6, 3
    for r in range(rows):
        for c in range(cols):
            if r == rows - 1 and c in (2, 3):
                continue
            u, v = (0.05 + r * 0.31, 0.05 + (r + 1) * 0.31 - 0.025), (0.02 + c * 0.16, 0.02 + (c + 1) * 0.16 - 0.018)
            plate(body, glacis, u, v, panel if (r + c) % 3 else "Trim", 0.065)
    hatch = on_face(glacis, 0.84, 0.5)
    body.box(hatch + V(0, 0.03, 0), (0.62, 0.07, 0.50), "Trim", chamfer=0.02, xform=rot_x(22))
    for dx in (-0.17, 0.0, 0.17):
        body.box(hatch + V(dx, 0.04, -0.24), (0.13, 0.08, 0.05), "Dark", chamfer=0.01)
        body.box(hatch + V(dx, 0.045, -0.268), (0.10, 0.045, 0.01), "Glass")
    bow = deck_face(sections, 0)
    plate(body, bow, (0.1, 0.92), (0.04, 0.34), panel, 0.03)
    plate(body, bow, (0.1, 0.92), (0.66, 0.96), panel, 0.03)
    for s in (-1, 1):
        # Lamp clusters in guards, and towing eyes with shackles.
        body.box((s * 0.80, -0.03, -hz + 0.12), (0.34, 0.15, 0.16), "Dark", chamfer=0.03)
        body.box((s * 0.87, -0.02, -hz + 0.035), (0.13, 0.08, 0.02), "Light")
        body.box((s * 0.71, -0.02, -hz + 0.035), (0.11, 0.05, 0.02), "TeamGlow")
        body.limb([((s * 0.62, -0.08, -hz + 0.10), 0.014, 0.014), ((s * 0.62, 0.02, -hz - 0.02), 0.014, 0.014), ((s * 0.98, 0.02, -hz - 0.02), 0.014, 0.014), ((s * 0.98, -0.08, -hz + 0.10), 0.014, 0.014)], "Trim")
        body.box((s * 0.45, -0.38, -hz - 0.06), (0.10, 0.16, 0.16), "Trim", chamfer=0.03)
        body.box((s * 0.45, -0.40, -hz - 0.145), (0.05, 0.08, 0.03), "Hazard")
        # Shoulder armour along the sponson, a tool box and a cable.
        plates(body, side_face(sections, 2, 3, s), 4, (0.18, 0.86), panel, 0.035)
        body.box((s * 1.40, 0.51, 1.98), (0.26, 0.16, 0.62), "Trim", chamfer=0.03, xform=rot_z(-s * 32))
        body.limb([((s * 1.30, 0.66, -1.0), 0.02, 0.02), ((s * 1.36, 0.62, -0.4), 0.02, 0.02), ((s * 1.36, 0.63, 0.5), 0.02, 0.02), ((s * 1.29, 0.70, 0.95), 0.02, 0.02)], "Dark")
        body.box((s * 1.51, 0.262, -1.62), (0.02, 0.03, 0.55), "TeamGlow")

    # -- the engine deck: fans, a grille, and the gunner's hatch with its lid thrown back
    for s in (-1, 1):
        fan(body, (s * 0.72, 0.60, 2.10), 0.30, sides=10)
    grille(body, (0, 0.61, 2.10), (0.44, 0.76), 7)
    gx, gy, gz = spec["gunner"]
    body.cylinder((gx, hy - 0.12, gz), (gx, hy - 0.02, gz), 0.36, "Dark", sides=10)
    body.tube((gx, hy - 0.1, gz), (gx, hy + 0.04, gz), 0.42, 0.34, "Trim", sides=10)
    body.box((gx, hy + 0.22, gz + 0.47), (0.56, 0.06, 0.46), panel, chamfer=0.02, xform=rot_x(68))
    body.box((gx, hy + 0.23, gz + 0.43), (0.40, 0.03, 0.32), "Rubber", xform=rot_x(68))
    body.box((-0.82, 0.70, 1.22), (0.62, 0.05, 0.50), "Trim", chamfer=0.015)  # a closed one opposite
    body.box((-0.82, 0.735, 1.22), (0.20, 0.03, 0.05), "Dark")

    # -- the back: a wide, slatted radiator, dull hot behind its louvres, over two slot exhausts
    z = hz + 0.01
    body.box((0, 0.16, z), (1.90, 0.30, 0.05), "Dark", chamfer=0.03)
    body.box((0, 0.16, z + 0.02), (1.78, 0.22, 0.012), "Hot")
    for i in range(4):
        body.box((0, 0.07 + i * 0.066, z + 0.035), (1.84, 0.045, 0.06), "Trim", xform=rot_x(-28))
    for x in (-0.62, 0.0, 0.62):
        body.box((x, 0.16, z + 0.05), (0.07, 0.32, 0.07), panel, chamfer=0.015)
    for s in (-1, 1):
        x = s * 0.52
        body.box((x, -0.14, z + 0.01), (0.86, 0.20, 0.16), "Trim", chamfer=0.05)
        body.box((x, -0.14, z + 0.095), (0.74, 0.11, 0.02), "Dark")
        body.box((x, -0.14, z + 0.108), (0.68, 0.045, 0.012), "Hot")
        for dx in (-0.2, 0.0, 0.2):
            body.box((x + dx, -0.14, z + 0.12), (0.03, 0.12, 0.05), "Dark")
        body.box((s * 1.18, 0.06, z - 0.02), (0.07, 0.20, 0.05), "TeamGlow", chamfer=0.015)
        body.box((s * 0.45, -0.34, z - 0.02), (0.10, 0.16, 0.16), "Trim", chamfer=0.03)
    body.box((0, -0.34, z - 0.04), (0.5, 0.05, 0.03), "Hazard")
    obj = body.to_object()

    gun = spec["gun"]
    px, py, pz = gun["pivot"]
    turret = Part("Turret", bevel=0.014, grid=1.0)
    # The turret: broad and flat-roofed, its cheeks swept to an arrowhead either side of the gun.
    base, roof = hy - 0.03, 1.54
    t_sections = [
        (pz - 1.30, [(0.50, base + 0.17), (0.60, py - 0.04), (0.46, py + 0.15)]),
        (pz - 0.92, [(0.86, base + 0.03), (1.10, py - 0.04), (0.74, roof - 0.17)]),
        (pz - 0.10, [(0.94, base), (1.20, py - 0.04), (0.84, roof)]),
        (pz + 0.62, [(0.82, base), (1.04, py - 0.02), (0.76, roof)]),
        (pz + 0.98, [(0.60, base + 0.08), (0.76, py), (0.58, roof - 0.10)]),
    ]
    turret.hull(t_sections, paint, cx=px)
    turret.cylinder((px, base - 0.12, pz), (px, base + 0.02, pz), 1.02, "Dark", sides=14)
    middle = (px, py, 0)
    for s in (-1, 1):
        # Add-on armour: thick on the cheeks, thinner along the sides.
        plates(turret, side_face(t_sections, 0, 1, s, cx=px), 1, (0.06, 0.96), panel, 0.10, middle=middle)
        plates(turret, side_face(t_sections, 1, 1, s, cx=px), 2, (0.08, 0.92), panel, 0.08, middle=middle)
        plates(turret, side_face(t_sections, 1, 0, s, cx=px), 2, (0.15, 0.9), "Trim", 0.04, middle=middle)
        plates(turret, side_face(t_sections, 2, 1, s, cx=px), 1, (0.10, 0.90), "Trim", 0.05, middle=middle)
        turret.box((px + s * 0.79, py + 0.30, pz - 0.40), (0.02, 0.035, 0.42), "TeamGlow", xform=rot_z(s * 38))
        # Smoke launchers, fanned forward off the shoulders.
        turret.box((px + s * 1.00, py + 0.25, pz + 0.26), (0.12, 0.05, 0.42), "Trim", chamfer=0.015)
        for i in range(4):
            z = pz + 0.10 + i * 0.105
            turret.cylinder((px + s * 0.98, py + 0.27, z), (px + s * 1.11, py + 0.39, z - 0.09), 0.042, "Dark", sides=6)
        # Lifting eyes.
        turret.box((px + s * 0.62, roof + 0.02, pz - 0.05), (0.04, 0.06, 0.10), "Dark")
    # The commander's cupola, ringed with periscopes, and the loader's hatch.
    cx, cz = px - 0.36, pz + 0.22
    turret.cylinder((cx, roof - 0.02, cz), (cx, roof + 0.10, cz), 0.31, "Trim", sides=10, radius_b=0.28)
    turret.cylinder((cx, roof + 0.10, cz), (cx, roof + 0.14, cz), 0.21, panel, sides=10)
    for i in range(6):
        a = 2 * math.pi * i / 6
        turret.box((cx + 0.27 * math.sin(a), roof + 0.09, cz - 0.27 * math.cos(a)), (0.10, 0.07, 0.06), "Dark", xform=rot_y(-math.degrees(a)))
    turret.box((px + 0.36, roof + 0.01, pz + 0.36), (0.46, 0.05, 0.46), "Trim", chamfer=0.02)
    # The gunner's sight: an armoured box with its doors open.
    turret.box((px + 0.42, roof + 0.08, pz - 0.36), (0.34, 0.24, 0.36), panel, chamfer=0.035)
    turret.box((px + 0.42, roof + 0.09, pz - 0.545), (0.24, 0.14, 0.012), "Glass")
    turret.box((px + 0.42, roof + 0.205, pz - 0.40), (0.38, 0.02, 0.46), "Trim", chamfer=0.006)
    # The basket at the back, loaded; aerials; a wind sensor.
    zb = pz + 1.04
    for y in (py - 0.04, py + 0.16, py + 0.30):
        turret.limb([((px - 0.52, y, zb - 0.10), 0.014, 0.014), ((px - 0.44, y, zb + 0.20), 0.014, 0.014), ((px + 0.44, y, zb + 0.20), 0.014, 0.014), ((px + 0.52, y, zb - 0.10), 0.014, 0.014)], "Dark")
    turret.box((px, py - 0.05, zb + 0.06), (0.86, 0.03, 0.26), "Dark")
    turret.box((px - 0.22, py + 0.10, zb + 0.07), (0.36, 0.24, 0.20), "Olive", chamfer=0.03)
    turret.cylinder((px + 0.02, py + 0.09, zb + 0.08), (px + 0.42, py + 0.09, zb + 0.08), 0.095, "Canvas", sides=8)
    turret.box((px + 0.22, py + 0.25, zb + 0.06), (0.30, 0.10, 0.16), "Trim", chamfer=0.02)
    for x, h in ((-0.56, 1.0), (0.54, 0.75)):
        turret.cylinder((px + x, roof - 0.12, pz + 0.80), (px + x, roof + 0.04, pz + 0.80), 0.028, "Dark", sides=6)
        turret.limb([((px + x, roof + 0.02, pz + 0.80), 0.008, 0.008), ((px + x * 1.05, roof + h, pz + 0.92), 0.004, 0.004)], "Dark", up=(1, 0, 0))
    t_obj = turret.to_object(origin=gun["pivot"], parent=obj)

    barrel = Part("Barrel", bevel=0.012)
    length = gun["barrel"]
    at = lambda z: (px, py, pz - z)
    # A wedge of a mantlet, with the coaxial machine gun beside the cannon in it.
    barrel.loft([(pz - 1.74, px, py, 0.27, 0.19, 0.07), (pz - 1.42, px, py, 0.42, 0.27, 0.09), (pz - 1.02, px, py, 0.46, 0.30, 0.09)], panel)
    barrel.box((px, py + 0.285, pz - 1.28), (0.34, 0.05, 0.34), "Trim", chamfer=0.015)
    barrel.cylinder((px + 0.32, py + 0.06, pz - 1.3), (px + 0.32, py + 0.06, pz - 2.1), 0.032, "Dark", sides=6)
    barrel.tube((px + 0.32, py + 0.06, pz - 1.5), (px + 0.32, py + 0.06, pz - 1.95), 0.056, 0.036, "Trim", sides=8)
    # The cannon: a thermal sleeve in clamped lengths, a fat bore evacuator, a two-baffle brake.
    barrel.cylinder(at(1.6), at(2.10), 0.165, "Trim", sides=10, radius_b=0.15)
    barrel.cylinder(at(2.10), at(length - 0.4), 0.125, "Dark", sides=10, radius_b=0.105)
    for z in (2.10, 2.86):
        barrel.cylinder(at(z), at(z + 0.07), 0.165, panel, sides=10)
    barrel.cylinder(at(2.30), at(2.36), 0.13, "Trim", sides=10, radius_b=0.19)
    barrel.cylinder(at(2.36), at(2.70), 0.19, paint, sides=10)
    barrel.cylinder(at(2.70), at(2.76), 0.19, "Trim", sides=10, radius_b=0.13)
    barrel.cylinder(at(2.50), at(2.535), 0.196, "TeamGlow", sides=10)
    barrel.box((px, py + 0.155, pz - 3.2), (0.05, 0.05, 0.5), "Trim", chamfer=0.01)
    e = length
    barrel.box((px, py, pz - e + 0.40), (0.34, 0.27, 0.10), panel, chamfer=0.06)
    barrel.box((px, py, pz - e + 0.22), (0.40, 0.29, 0.09), panel, chamfer=0.06)
    barrel.box((px, py, pz - e + 0.05), (0.34, 0.27, 0.10), panel, chamfer=0.06)
    barrel.mirror_x(lambda s: barrel.box((px + s * 0.02, py + s * 0.105, pz - e + 0.22), (0.22, 0.045, 0.36), "Trim", chamfer=0.01))
    barrel.cylinder(at(e - 0.42), at(e - 0.02), 0.085, "Dark", sides=10)
    barrel.cylinder(at(e - 0.01), at(e + 0.004), 0.075, "Rubber", sides=10)
    barrel.to_object(origin=gun["pivot"], parent=t_obj)
    return obj


def buggy(spec):
    """The buggy: a hover jeep. A lift fan at each corner (over the pads the physics hovers it on),
    under an angular mudguard and held out from the body on struts where a jeep's wheels would be; a
    sloping bonnet with a bull bar and lamps; a cut-down cab with two seats, a footwell and a raked
    screen; a roll hoop behind each seat, kept low so the deck gun fires over them; and a pickup bed
    where its gunner stands, between side intakes and a pair of thrusters. Light in its crew's colour
    at the fans, the bonnet's edges and the tail."""
    hx, hy, hz = spec["half"]
    gx, gy, gz = spec["weapons"]  # the gunner's feet, on the bed
    dx, dy, dz = spec["driver"]
    pivot = spec["mount"]["pivot"]
    px, py, pz = pivot
    body = Part("Buggy", grid=1.0)
    paint, panel = "PaintSlate", "PanelSlate"
    foot = -0.28  # the cab's floor
    fan_x, fan_z = 0.98, 1.50

    # Sections: keel, chine, shoulder, rim, then over the top or down inside to a floor.
    def sides(w, keel, rim):
        return [(w * 0.6, keel), (w * 0.94, keel + 0.13), (w, keel + 0.13 + (rim - keel - 0.13) * 0.55), (w * 0.94, rim)]

    def deck(z, w, keel, rim, crown):
        return (z, sides(w, keel, rim) + [(w * 0.62, rim + crown * 0.85), (w * 0.2, rim + crown)])

    def pit(z, w, keel, rim, floor):
        return (z, sides(w, keel, rim) + [(w * 0.94 - 0.05, rim), (w * 0.94 - 0.065, floor)])

    sections = [
        deck(-hz - 0.10, 0.42, -0.24, -0.02, 0.03),
        deck(-hz + 0.08, 0.50, -0.34, 0.07, 0.06),
        deck(-1.14, 0.54, -0.40, 0.26, 0.09),
        deck(-1.03, 0.90, -0.40, 0.33, 0.14),
        pit(-1.00, 0.92, -0.40, 0.34, foot),
        pit(-0.55, 0.95, -0.40, 0.24, foot),
        pit(-0.05, 0.95, -0.40, 0.24, foot),
        pit(0.33, 0.95, -0.40, 0.38, foot),
        deck(0.35, 0.95, -0.40, 0.38, 0.06),
        deck(0.48, 0.95, -0.40, 0.38, 0.04),
        pit(0.50, 0.95, -0.40, 0.36, gy),
        pit(1.02, 0.90, -0.40, 0.24, gy),
        pit(1.13, 0.56, -0.38, 0.22, gy),
        pit(hz - 0.04, 0.56, -0.30, 0.18, gy),
        deck(hz - 0.02, 0.56, -0.30, 0.18, 0.01),
        deck(hz + 0.05, 0.53, -0.26, 0.15, 0.01),
    ]
    body.hull(sections, paint)
    # A skid pan under the cab (the crew's boots are down in it).
    body.hull([(-1.12, [(0.55, -0.42), (0.68, -0.38)]), (-0.95, [(0.66, -0.58), (0.80, -0.38)]), (-0.1, [(0.66, -0.58), (0.80, -0.38)]), (0.25, [(0.50, -0.42), (0.62, -0.38)])], "Dark")

    # -- lift fans
    def corner(s, z):
        x, y0, y1 = s * fan_x, -hy, -0.15
        body.cylinder((x, y0, z), (x, y1, z), 0.31, "Dark", sides=10, radius_b=0.35)
        body.cylinder((x, y0 + 0.065, z), (x, y0 + 0.10, z), 0.35, "TeamGlow", sides=10)
        body.cylinder((x, y0 + 0.15, z), (x, y0 + 0.23, z), 0.37, "Trim", sides=10)
        body.cylinder((x, y0 - 0.012, z), (x, y0 + 0.02, z), 0.24, "TeamGlow", sides=10)
        # The mudguard: a folded plate over the fan, with its intake let into the top.
        guard = [(-0.55, -0.27), (-0.36, -0.06), (-0.2, 0.0), (0.2, 0.0), (0.36, -0.06), (0.55, -0.27)]
        body.limb([((x, y, z + dz_), 0.33, 0.028) for dz_, y in guard], paint, chamfer=0.2)
        body.limb([((x + s * 0.325, y - 0.015, z + dz_), 0.03, 0.05) for dz_, y in guard], panel, chamfer=0.2)  # its lip
        fan(body, (x, 0.035, z), 0.205, sides=10)
        # An arm to the body, and a damper.
        body.limb([((s * 0.44, -0.18, z), 0.13, 0.035), ((s * 0.68, -0.25, z), 0.10, 0.035)], "Trim")
        body.cylinder((s * 0.50, 0.04, z), (s * 0.70, -0.14, z), 0.035, "Hazard", sides=6)

    for s in (-1, 1):
        for z in (-fan_z, fan_z):
            corner(s, z)

    # -- the bonnet: a raised centre with vents, lit edges
    body.hull([(-hz + 0.02, [(0.20, 0.08), (0.25, 0.10), (0.20, 0.145)]), (-1.32, [(0.27, 0.24), (0.32, 0.27), (0.26, 0.355)]), (-1.08, [(0.28, 0.32), (0.34, 0.35), (0.27, 0.43)])], panel)
    for i in range(4):
        z = -1.62 + i * 0.12
        body.box((0, 0.262 + i * 0.048, z), (0.34, 0.025, 0.05), "Dark", xform=rot_x(-6))
    body.box((0, 0.135, -hz + 0.012), (0.32, 0.055, 0.03), "Dark", chamfer=0.01)  # its scoop
    for s in (-1, 1):
        body.strip([(s * (p[3][0] + 0.004), p[3][1] + 0.006, z) for z, p in sections[1:3]], 0.012, 0.014, "TeamGlow")
        # Armour on the bonnet's and the cab's sides.
        plate(body, side_face(sections, 1, 2, s), (0.08, 0.92), (0.12, 0.88), panel, 0.018)
        plate(body, side_face(sections, 4, 2, s), (0.12, 1.0), (0.08, 0.84), panel, 0.022)
        plate(body, side_face(sections, 5, 2, s), (0.02, 0.98), (0.08, 0.84), panel, 0.022)
        plate(body, side_face(sections, 5, 1, s), (0.05, 0.95), (0.15, 0.85), "Trim", 0.018)
        plate(body, side_face(sections, 4, 1, s), (0.15, 0.95), (0.15, 0.85), "Trim", 0.018)
        body.box((s * 0.972, -0.02, -0.30), (0.02, 0.035, 0.14), "Dark", chamfer=0.006)  # door handle
        body.box((s * 0.972, 0.045, 0.02), (0.018, 0.05, 0.12), "Hazard")
        # A tube step along each side, between the fans.
        body.limb([((s * 0.84, -0.30, -0.98), 0.028, 0.028), ((s * 1.06, -0.36, -0.82), 0.028, 0.028), ((s * 1.06, -0.36, 0.72), 0.028, 0.028), ((s * 0.84, -0.30, 0.92), 0.028, 0.028)], "Dark")
        for z in (-0.4, 0.3):
            body.limb([((s * 0.86, -0.31, z), 0.022, 0.022), ((s * 1.05, -0.36, z), 0.022, 0.022)], "Dark")

    # -- the front: a sunk grille between lamps, under a bull bar and a winch
    z = -hz - 0.10
    body.box((0, -0.12, z - 0.005), (0.44, 0.13, 0.03), "Dark", chamfer=0.02)
    for i in range(5):
        body.box((-0.16 + i * 0.08, -0.12, z - 0.02), (0.022, 0.12, 0.02), "Trim")
    for s in (-1, 1):
        body.box((s * 0.315, -0.09, z + 0.005), (0.15, 0.11, 0.06), "Dark", chamfer=0.02)
        body.box((s * 0.315, -0.075, z - 0.028), (0.115, 0.04, 0.012), "Light")
        body.limb([((s * 0.40, -0.28, z + 0.08), 0.03, 0.03), ((s * 0.36, -0.27, z - 0.13), 0.03, 0.03), ((s * 0.30, 0.03, z - 0.10), 0.026, 0.026), ((s * 0.27, 0.10, z + 0.12), 0.022, 0.022)], "Trim", up=(1, 0, 0))
    body.limb([((-0.60, -0.25, z + 0.06), 0.035, 0.05), ((-0.36, -0.27, z - 0.13), 0.035, 0.05), ((0.36, -0.27, z - 0.13), 0.035, 0.05), ((0.60, -0.25, z + 0.06), 0.035, 0.05)], "Trim")
    body.limb([((-0.30, 0.03, z - 0.10), 0.022, 0.022), ((0.30, 0.03, z - 0.10), 0.022, 0.022)], "Trim")
    body.cylinder((-0.13, -0.225, z - 0.05), (0.13, -0.225, z - 0.05), 0.05, "Dark", sides=8)

    # -- the cab: dash, wheel (the "drive" pose in soldier.py has its hands on it), seats, screen
    body.box((0, 0.36, -0.96), (1.62, 0.18, 0.13), "Dark", chamfer=0.03)
    body.box((dx, 0.405, -0.888), (0.30, 0.09, 0.015), "Glow", xform=rot_x(-12))
    body.box((-dx, 0.37, -0.89), (0.44, 0.10, 0.02), "Trim", chamfer=0.01)
    wheel = (dx, dy + 1.06, dz - 0.44)
    body.box(wheel, (0.36, 0.045, 0.045), "Rubber")
    body.mirror_x(lambda s: body.limb([((dx + s * 0.17, wheel[1] - 0.05, wheel[2] + 0.02), 0.022, 0.022), ((dx + s * 0.17, wheel[1] + 0.07, wheel[2] - 0.02), 0.022, 0.022)], "Rubber", up=(0, 0, 1)))
    body.cylinder(wheel, (dx, 0.38, -0.95), 0.025, "Dark", sides=6)
    for x in (dx, -dx):
        body.box((x, 0.0, dz + 0.10), (0.44, 0.44, 0.42), "Dark", chamfer=0.03)
        body.box((x, 0.25, dz + 0.06), (0.50, 0.12, 0.54), "Fabric", chamfer=0.03)
        body.box((x, 0.56, dz + 0.42), (0.48, 0.62, 0.11), "Fabric", chamfer=0.04, xform=rot_x(-10))
        body.mirror_x(lambda s: body.box((x + s * 0.22, 0.54, dz + 0.37), (0.075, 0.5, 0.15), "Rubber", chamfer=0.03, xform=rot_x(-10)))
        body.box((x, 0.90, dz + 0.49), (0.27, 0.15, 0.09), "Rubber", chamfer=0.03, xform=rot_x(-10))
        # The hoop behind it, braced back to the bed's sides, with a crash pad on top.
        s = 1 if x > 0 else -1
        a, b = x - 0.27, x + 0.27
        hoop = [(a, 0.38, 0.40), (a + 0.02, 0.86, 0.32), (a + 0.09, 1.02, 0.30), (b - 0.09, 1.02, 0.30), (b - 0.02, 0.86, 0.32), (b, 0.38, 0.40)]
        body.limb([(p, 0.033, 0.033) for p in hoop], "Trim", up=(0, 0.2, 1))
        body.box((x, 1.025, 0.30), (0.30, 0.085, 0.085), "Rubber", chamfer=0.02)
        body.limb([((x + s * 0.23, 0.88, 0.33), 0.026, 0.026), ((s * 0.80, 0.30, 0.94), 0.026, 0.026)], "Trim")
    body.box((0, 0.02, dz + 0.02), (0.2, 0.36, 0.9), "Trim", chamfer=0.03)  # console between the seats
    body.box((0, 0.21, dz - 0.18), (0.12, 0.03, 0.2), "Dark", chamfer=0.01)
    # The screen: two raked panes and side wings in a frame, with a lamp at each end.
    z = -1.02
    foot_ = [V(-0.86, 0.36, z + 0.24), V(-0.70, 0.45, z), V(0.0, 0.47, z - 0.04), V(0.70, 0.45, z), V(0.86, 0.36, z + 0.24)]
    head = [V(-0.80, 0.64, z + 0.38), V(-0.64, 0.80, z + 0.25), V(0.0, 0.82, z + 0.21), V(0.64, 0.80, z + 0.25), V(0.80, 0.64, z + 0.38)]
    for k in range(4):
        a, b, c, d = foot_[k], foot_[k + 1], head[k + 1], head[k]
        back = (b - a).cross(d - a).normalized() * 0.012
        body.ring_strip([[a, b, c, d], [p + back for p in (a, b, c, d)]], "Glass")
    body.limb([(p, 0.024, 0.024) for p in foot_], "Dark")
    body.limb([(p, 0.02, 0.02) for p in head], "Dark")
    for a, b in zip(foot_, head):
        body.limb([(a, 0.018, 0.018), (b, 0.018, 0.018)], "Dark", up=(0, 0, 1))
    for s in (-1, 1):
        body.cylinder((s * 0.76, 0.50, z - 0.09), (s * 0.76, 0.50, z + 0.02), 0.06, "Dark", sides=8, radius_b=0.045)
        body.cylinder((s * 0.76, 0.50, z - 0.10), (s * 0.76, 0.50, z - 0.088), 0.048, "Light", sides=8)
        # Side intakes behind the doors.
        body.loft([(0.42, s * 0.955, 0.12, 0.085, 0.17, 0.04), (0.55, s * 0.95, 0.12, 0.10, 0.175, 0.04), (1.00, s * 0.90, 0.06, 0.04, 0.12, 0.02)], panel)
        body.box((s * 0.955, 0.12, 0.415), (0.12, 0.27, 0.02), "Dark", chamfer=0.03)
        for i in range(3):
            body.box((s * 0.955, 0.04 + i * 0.08, 0.402), (0.12, 0.018, 0.02), "Trim")

    # -- the bed: treads, rails, stowage
    body.box((0, gy + 0.006, 1.22), (0.9, 0.012, 1.26), "Trim")
    for i in range(6):
        body.box((0, gy + 0.016, 1.0 + i * 0.15), (0.8, 0.014, 0.03), "Dark")
    for s in (-1, 1):
        body.limb([((s * 0.52, 0.18, 1.18), 0.022, 0.022), ((s * 0.55, 0.38, 1.26), 0.022, 0.022), ((s * 0.55, 0.38, hz - 0.18), 0.022, 0.022), ((s * 0.52, 0.16, hz - 0.06), 0.022, 0.022)], "Dark", up=(1, 0, 0))
        body.limb([((s * 0.525, 0.18, 1.52), 0.016, 0.016), ((s * 0.55, 0.38, 1.52), 0.016, 0.016)], "Dark", up=(1, 0, 0))
    body.box((-0.68, 0.03, 0.72), (0.26, 0.26, 0.34), "Olive", chamfer=0.03)
    body.box((-0.68, 0.03, 0.72), (0.27, 0.05, 0.35), "Strap", chamfer=0.03)
    body.box((0.68, 0.05, 0.62), (0.20, 0.30, 0.13), "Hazard", chamfer=0.03)  # a can
    body.box((0.68, 0.05, 0.80), (0.20, 0.30, 0.13), "Olive", chamfer=0.03)
    body.cylinder((0.68, 0.19, 0.62), (0.68, 0.23, 0.62), 0.03, "Dark", sides=6)

    # -- the tail: a gate with a light bar, two thrusters, a canvas roll and a whip aerial
    z = hz + 0.05
    body.box((0, 0.02, z + 0.012), (0.62, 0.20, 0.03), panel, chamfer=0.02)
    body.box((0, 0.10, z + 0.032), (0.50, 0.025, 0.012), "TeamGlow")
    body.box((0, -0.01, z + 0.03), (0.22, 0.05, 0.014), "Dark")
    body.cylinder((-0.40, 0.235, hz - 0.02), (0.40, 0.235, hz - 0.02), 0.075, "Canvas", sides=8)
    for s in (-1, 1):
        body.cylinder((s * 0.24, 0.235, hz - 0.02), (s * 0.29, 0.235, hz - 0.02), 0.082, "Strap", sides=8)
        body.tube((s * 0.33, -0.21, z - 0.12), (s * 0.33, -0.21, z + 0.16), 0.115, 0.08, "Dark", sides=10, outer_b=0.13, inner_b=0.105)
        body.tube((s * 0.33, -0.21, z + 0.02), (s * 0.33, -0.21, z + 0.07), 0.137, 0.11, "Trim", sides=10)
        body.cylinder((s * 0.33, -0.21, z + 0.05), (s * 0.33, -0.21, z + 0.07), 0.10, "TeamGlow", sides=10)
        body.box((s * 0.47, 0.06, z + 0.012), (0.06, 0.12, 0.03), "Light", chamfer=0.01)
    body.cylinder((-0.52, 0.16, hz - 0.12), (-0.52, 0.24, hz - 0.12), 0.03, "Dark", sides=6)
    body.limb([((-0.52, 0.22, hz - 0.12), 0.009, 0.009), ((-0.53, 0.85, hz - 0.08), 0.007, 0.007), ((-0.55, 1.35, hz + 0.04), 0.004, 0.004)], "Dark", up=(1, 0, 0))
    # The gun's ring: a rail round the gunner at waist height, on four legs.
    ring, rail_y = spec["mount"]["ring"], gy + 0.93
    centre = V(px, rail_y, pz + ring)
    turn = lambda a: V(math.sin(a), 0, -math.cos(a))
    count = 20
    hoops = []
    for i in range(count + 1):
        out = turn(2 * math.pi * i / count)
        hoops.append([centre + out * (ring + 0.032 * math.cos(t)) + V(0, 0.028 * math.sin(t), 0) for t in (2 * math.pi * (k + 0.5) / 6 for k in range(6))])
    body.ring_strip(hoops, "Trim", cap_start=False, cap_end=False)
    for i in range(4):
        out = turn(math.pi / 4 + math.pi / 2 * i)
        body.limb([(centre + out * ring, 0.024, 0.024), (centre + out * (ring + 0.03) + V(0, -0.5, 0), 0.024, 0.024), (V(px, gy, pz + ring) + out * (ring + 0.10), 0.028, 0.028)], "Trim", up=(-out.z, 0, out.x))
        body.box(V(px, gy + 0.02, pz + ring) + out * (ring + 0.10), (0.12, 0.03, 0.12), "Dark", chamfer=0.02)
    obj = body.to_object()

    # The deck gun, on a carriage that runs round the ring: "Turret" turns, and the game carries it
    # round so it's always in front of the gunner (`GunSpec::pivot_towards`); "Barrel" tilts.
    length = spec["mount"]["barrel"]
    turret = Part("Turret")
    turret.box((px, rail_y, pz), (0.24, 0.10, 0.12), "Trim", chamfer=0.02)  # the carriage, on its rollers
    turret.mirror_x(lambda s: turret.cylinder((px + s * 0.09, rail_y + 0.045, pz + 0.05), (px + s * 0.09, rail_y + 0.045, pz - 0.05), 0.03, "Dark", sides=8))
    turret.cylinder((px, rail_y + 0.04, pz), (px, py - 0.12, pz), 0.055, "Dark", sides=8, radius_b=0.045)
    turret.mirror_x(lambda s: turret.limb([((px, py - 0.15, pz), 0.03, 0.05), ((px + s * 0.12, py - 0.12, pz), 0.03, 0.05), ((px + s * 0.125, py + 0.03, pz), 0.02, 0.045)], "Dark", up=(0, 0, 1)))  # yoke

    # Spade grips, on the carriage: they stay put as the gun tilts, and the "gunner" pose in
    # soldier.py has its hands on them.
    def grips(s):
        turret.limb([((px + s * 0.125, py - 0.10, pz + 0.03), 0.016, 0.02), ((px + s * 0.15, py - 0.07, pz + 0.13), 0.016, 0.016), ((px + s * 0.13, py - 0.07, pz + 0.19), 0.016, 0.016)], "Dark")
        turret.cylinder((px + s * 0.13, py - 0.10, pz + 0.19), (px + s * 0.13, py + 0.05, pz + 0.19), 0.021, "Rubber", sides=6)

    turret.mirror_x(grips)
    t_obj = turret.to_object(origin=pivot, parent=obj)
    barrel = Part("Barrel")
    barrel.loft([(pz - 0.30, px, py, 0.055, 0.065, 0.02), (pz - 0.20, px, py, 0.075, 0.085, 0.025), (pz + 0.08, px, py, 0.075, 0.085, 0.025), (pz + 0.14, px, py - 0.01, 0.05, 0.06, 0.02)], "Dark")
    barrel.box((px, py + 0.088, pz - 0.04), (0.10, 0.03, 0.30), "Trim", chamfer=0.01)
    barrel.box((px, py + 0.106, pz - 0.04), (0.035, 0.014, 0.24), "TeamGlow")
    # A finned jacket, the barrel, and a slotted brake.
    barrel.tube((px, py, pz - 0.28), (px, py, pz - length * 0.70), 0.052, 0.036, "Trim", sides=8)
    for i in range(3):
        z = pz - 0.33 - i * 0.11
        barrel.cylinder((px, py, z), (px, py, z - 0.02), 0.066, "Dark", sides=8)
    barrel.cylinder((px, py, pz - 0.3), (px, py, pz - length + 0.02), 0.028, "Dark", sides=8)
    barrel.tube((px, py, pz - length + 0.12), (px, py, pz - length), 0.048, 0.026, "Dark", sides=8)
    barrel.box((px, py, pz - length + 0.07), (0.115, 0.03, 0.04), "Dark", chamfer=0.008)
    # A shield of two swept plates either side, low enough to see over.
    def shield(s):
        lo, hi = -0.15, 0.10
        inner, bend, outer = 0.085, 0.25, 0.40
        pts = lambda t: [V(px + s * inner, py + lo, pz - 0.24 - t), V(px + s * bend, py + lo, pz - 0.20 - t), V(px + s * outer, py + lo + 0.05, pz - 0.08 - t), V(px + s * outer, py + hi - 0.05, pz - 0.08 - t), V(px + s * bend, py + hi, pz - 0.20 - t), V(px + s * inner, py + hi, pz - 0.24 - t)]
        a, b = pts(0.0), pts(0.022)
        for quad in ((0, 1, 4, 5), (1, 2, 3, 4)):
            barrel.ring_strip([[a[i] for i in quad], [b[i] for i in quad]], panel)
        barrel.box((px + s * 0.21, py - 0.02, pz - 0.235), (0.09, 0.04, 0.012), "Hazard")
    barrel.mirror_x(shield)
    barrel.box((px - 0.17, py - 0.06, pz - 0.02), (0.15, 0.20, 0.24), "Olive", chamfer=0.02)  # ammo, and its feed
    barrel.box((px - 0.17, py + 0.045, pz - 0.02), (0.16, 0.02, 0.25), "Trim", chamfer=0.008)
    barrel.limb([((px - 0.17, py + 0.05, pz - 0.05), 0.045, 0.012), ((px - 0.11, py + 0.075, pz - 0.05), 0.045, 0.012), ((px - 0.06, py + 0.05, pz - 0.05), 0.045, 0.012)], "Brass", up=(0, 1, 0))
    barrel.to_object(origin=pivot, parent=t_obj)
    return obj


def wasp(spec):
    """The Wasp: a two-seat strike skimmer, built like its namesake. A slim faceted fuselage that
    climbs from a dropped, chiselled nose to a tall engine hump behind the crew, and draws in to a
    sting at the tail; two big turbine pods slung beside the passenger on short wings; canards
    reaching down to small skids at the front, swept wingtips with blades at the back. The crew sit
    down in it one behind the other, inside high shoulders, behind a wraparound screen that rises out of the nose. Guns in the
    cheeks. Its crew's colour is in the turbines, along the shoulders and on the leading edges."""
    hx, hy, hz = spec["half"]
    body = Part("Wasp")
    paint, panel = "PaintSlate", "PanelSlate"
    front, rear = spec["driver"], spec["gunner"]
    floor = front[1] + 0.85  # just under their hips
    # Each cockpit opening: from just behind their knees to behind their back.
    pits = [(seat[2] - 0.45, seat[2] + 0.3) for seat in (front, rear)]
    w = hx - 0.02

    # Sections of the fuselage: keel, chine, shoulder (the widest), rim, and then over the top, or
    # for the open cockpits, down the inside to the floor.
    def sides(w, rim, keel):
        return [(w * 0.2, keel), (w * 0.7, keel + 0.13), (w, -0.08 + rim * 0.12), (w * 0.88, rim)]

    def deck(z, w, rim, crown, keel=-hy):
        return (z, sides(w, rim, keel) + [(w * 0.5, rim + crown * 0.75), (w * 0.16, rim + crown)])

    def pit(z, w, rim):
        return (z, sides(w, rim, -hy) + [(w * 0.88 - 0.045, rim - 0.005), (w * 0.88 - 0.07, floor)])

    sections = [
        (-hz - 0.38, [(0.05, -0.27), (0.10, -0.25), (0.13, -0.22), (0.11, -0.19), (0.07, -0.18), (0.03, -0.175)]),
        deck(-hz + 0.1, w * 0.52, -0.06, 0.05, keel=-hy + 0.05),
        deck(-hz + 0.62, w * 0.86, 0.06, 0.10),
        deck(pits[0][0] - 0.02, w, 0.13, 0.13),
        pit(pits[0][0], w, 0.13),
        pit(pits[0][1], w, 0.18),
        deck(pits[0][1] + 0.02, w, 0.18, 0.04),
        deck(pits[1][0] - 0.02, w * 0.98, 0.20, 0.02),
        pit(pits[1][0], w * 0.98, 0.20),
        pit(pits[1][1], w * 0.94, 0.30),
        deck(pits[1][1] + 0.02, w * 0.94, 0.30, 0.22),
        deck(hz - 0.25, w * 0.66, 0.24, 0.17, keel=-hy + 0.12),
        deck(hz + 0.2, w * 0.3, 0.10, 0.07, keel=-hy + 0.33),
    ]
    body.hull(sections, paint)
    # The crew's colour along the shoulders, broken so it doesn't read as a boat's gunwale.
    for a, b in ((1, 3), (9, 11)):
        body.mirror_x(lambda s: body.strip([(s * (p[3][0] + 0.004), p[3][1] + 0.004, z) for z, p in sections[a : b + 1]], 0.012, 0.014, "TeamGlow"))

    # -- armour, in two tones
    for s in (-1, 1):
        plate(body, side_face(sections, 1, 2, s), (0.12, 0.96), (0.1, 0.86), panel, 0.02)
        plate(body, side_face(sections, 2, 2, s), (0.06, 0.94), (0.1, 0.86), panel, 0.02)
        plate(body, side_face(sections, 10, 2, s), (0.1, 0.9), (0.1, 0.86), panel, 0.02)
        plate(body, side_face(sections, 1, 1, s), (0.15, 0.95), (0.12, 0.88), "Trim", 0.015)
        plate(body, side_face(sections, 2, 1, s), (0.05, 0.9), (0.12, 0.88), "Dark", 0.015)
        plate(body, side_face(sections, 1, 3, s), (0.2, 0.92), (0.12, 0.88), panel, 0.015)
        # Raised cheeks along each cockpit: the crew sit between shoulders, not in a tub.
        body.hull(
            [
                (pits[0][0] - 0.28, [(0.012, 0.10), (0.03, 0.13), (0.012, 0.18)]),
                (pits[0][0] + 0.12, [(0.03, 0.08), (0.06, 0.15), (0.022, 0.27)]),
                (pits[0][1] - 0.02, [(0.03, 0.10), (0.06, 0.19), (0.022, 0.30)]),
                (pits[0][1] + 0.26, [(0.012, 0.14), (0.03, 0.18), (0.012, 0.22)]),
            ],
            panel,
            cx=s * (w * 0.88 + 0.005),
        )
        body.box((s * (w * 0.88 + 0.055), 0.175, pits[0][0] + 0.36), (0.02, 0.05, 0.3), "Dark", chamfer=0.006)  # vent
        # Cooling slats down the engine hump.
        for i in range(4):
            z = pits[1][1] + 0.16 + i * 0.1
            body.box((s * (0.27 - i * 0.02), 0.455 - i * 0.012, z), (0.17, 0.03, 0.045), "Dark", xform=rot_z(-s * 28) @ rot_x(20))

    # -- the crew's places
    for z0, z1 in pits:
        body.box((0, floor + 0.20, z1 - 0.045), (0.44, 0.48, 0.07), "Fabric", chamfer=0.03, xform=rot_x(-8))
        body.mirror_x(lambda s: body.box((s * 0.2, floor + 0.2, z1 - 0.08), (0.07, 0.42, 0.1), "Rubber", chamfer=0.02, xform=rot_x(-8)))
    # Head fairings: the rider's runs down between the cockpits, the passenger's into the hump.
    body.loft([(pits[0][1], 0, 0.31, 0.14, 0.12, 0.05), (pits[0][1] + 0.16, 0, 0.29, 0.12, 0.10, 0.05), (pits[1][0] + 0.02, 0, 0.23, 0.09, 0.04, 0.02)], panel)
    body.box((0, 0.36, pits[0][1] - 0.02), (0.22, 0.13, 0.04), "Rubber", chamfer=0.03)
    body.loft([(pits[1][1], 0, 0.50, 0.17, 0.12, 0.05), (pits[1][1] + 0.3, 0, 0.50, 0.14, 0.09, 0.05), (hz - 0.1, 0, 0.37, 0.05, 0.05, 0.02), (hz + 0.3, 0, 0.15, 0.02, 0.02, 0.005)], "Trim")
    body.box((0, 0.51, pits[1][1] - 0.02), (0.24, 0.14, 0.04), "Rubber", chamfer=0.03)
    # The rider's bars (the "pilot" pose in soldier.py has its hands on them) and displays.
    bar_y, bar_z = front[1] + 1.18, front[2] - 0.50
    body.cylinder((0, 0.08, bar_z - 0.12), (0, bar_y, bar_z), 0.04, "Dark", sides=6)
    body.mirror_x(lambda s: body.limb([((0, bar_y, bar_z), 0.022, 0.022), ((s * 0.13, bar_y + 0.02, bar_z - 0.01), 0.022, 0.022), ((s * 0.27, bar_y - 0.01, bar_z + 0.07), 0.026, 0.026)], "Rubber"))
    body.box((0, 0.265, pits[0][0] - 0.1), (0.3, 0.09, 0.03), "Dark", chamfer=0.01, xform=rot_x(-35))
    body.box((0, 0.268, pits[0][0] - 0.082), (0.24, 0.06, 0.01), "Glow", xform=rot_x(-35))
    # The passenger's grab bar.
    z = pits[1][0]
    body.limb([((-0.3, 0.2, z + 0.02), 0.018, 0.018), ((-0.22, 0.31, z - 0.02), 0.018, 0.018), ((0.22, 0.31, z - 0.02), 0.018, 0.018), ((0.3, 0.2, z + 0.02), 0.018, 0.018)], "Dark")
    # The screen, built into the hull: the nose climbs a painted cowl to the foot of the glass, five
    # flush panes wrap round the rider, and the surround runs back down into the raised cheeks. Lines
    # along it (right half, from the middle round to the side): sunk in the deck, the foot of the
    # glass, and its head.
    canopy = Part("Canopies", grid=9.0)
    z = pits[0][0]
    deck_line = [(0.16, 0.06, z - 0.57), (0.36, 0.04, z - 0.37), (0.47, 0.10, z - 0.05)]
    foot = [(0.17, 0.285, z - 0.25), (0.335, 0.250, z - 0.12), (0.480, 0.255, z + 0.13), (0.478, 0.285, z + 0.56)]
    head = [(0.15, 0.500, z + 0.05), (0.285, 0.480, z + 0.17), (0.415, 0.420, z + 0.39), (0.466, 0.310, z + 0.58)]
    side = lambda s, p: V(s * p[0], p[1], p[2])
    cowl = []

    def pane(pts, keep):
        """A window in the cowl: a frame round `pts`, and glass in it."""
        mid = sum(pts, Vector()) / 4
        inner = [mid + (p - mid) * keep for p in pts]
        cowl.extend(([pts[i], pts[(i + 1) % 4], inner[(i + 1) % 4], inner[i]], panel) for i in range(4))
        canopy.poly(inner, "Canopy")

    middle = lambda a, b: [side(-1, a), side(1, a), side(1, b), side(-1, b)]
    cowl.append((middle(deck_line[0], foot[0]), paint))
    pane(middle(foot[0], head[0]), 0.86)
    for s in (-1, 1):
        for k in range(2):
            cowl.append(([side(s, p) for p in (deck_line[k], deck_line[k + 1], foot[k + 1], foot[k])], paint))
            pane([side(s, p) for p in (foot[k], foot[k + 1], head[k + 1], head[k])], 0.84)
        cowl.append(([side(s, p) for p in (deck_line[2], foot[3], foot[2])], paint))
        cowl.append(([side(s, p) for p in (foot[2], foot[3], head[3], head[2])], panel))
    body.shells.append(thicken(cowl, 0.022, V(0, 0.0, z + 0.3)))
    body.limb([(side(-1, p), 0.013, 0.013) for p in reversed(head)] + [(side(1, p), 0.013, 0.013) for p in head], "Dark")

    # -- the nose: a dark brow with a lamp slot under it, and a sensor
    body.loft([(-hz - 0.40, 0, -0.165, 0.09, 0.012, 0.005), (-hz + 0.05, 0, -0.015, 0.17, 0.02, 0.01), (-hz + 0.42, 0, 0.105, 0.155, 0.02, 0.01)], "Dark")
    body.box((0, -0.225, -hz - 0.385), (0.18, 0.025, 0.02), "Light")
    body.ball((0, -0.36, -hz - 0.02), 0.075, "Dark")
    body.box((0, -0.375, -hz - 0.092), (0.05, 0.04, 0.02), "Glow")

    # -- guns in the cheeks
    gx, gy, gz = spec["gun"]["pivot"]
    barrel = spec["gun"]["barrel"]

    def gun(s):
        x = s * 0.33
        body.loft([(gz - 0.02, x, gy - 0.04, 0.05, 0.055, 0.02), (gz + 0.2, x, gy - 0.04, 0.075, 0.08, 0.03), (gz + 0.72, x * 1.15, gy - 0.03, 0.05, 0.06, 0.02)], "Trim")
        body.cylinder((x, gy - 0.04, gz), (x, gy - 0.04, gz - barrel), 0.022, "Dark", sides=6)
        body.tube((x, gy - 0.04, gz), (x, gy - 0.04, gz - barrel * 0.55), 0.04, 0.028, "Dark", sides=8)
        body.tube((x, gy - 0.04, gz - barrel + 0.05), (x, gy - 0.04, gz - barrel - 0.04), 0.034, 0.02, "Dark", sides=6)

    body.mirror_x(gun)

    # -- the turbines, on short thick wings beside the passenger
    pod_x, pod_y, pod_0, pod_1 = 0.98, 0.04, 0.28, 1.62

    def turbine(s):
        c = lambda z: (s * pod_x, pod_y, z)
        body.wing((s * (w - 0.1), -0.02, 0.98), (s * (pod_x - 0.12), pod_y, 0.98), 1.0, 0.86, 0.15, paint, tip_thickness=0.13)
        body.wing((s * (w - 0.02), 0.045, 0.98), (s * (pod_x - 0.2), pod_y + 0.055, 0.98), 0.62, 0.56, 0.05, panel)
        # Casing: a fat intake lip, a waist, and a flared nozzle.
        body.tube(c(pod_0), c(pod_0 + 0.10), 0.235, 0.195, "Trim", sides=12, outer_b=0.285, inner_b=0.20)
        body.tube(c(pod_0 + 0.10), c(pod_0 + 0.62), 0.28, 0.20, panel, sides=12, outer_b=0.27)
        body.tube(c(pod_0 + 0.62), c(pod_0 + 0.70), 0.245, 0.15, "Dark", sides=12)
        body.tube(c(pod_0 + 0.70), c(pod_1 - 0.24), 0.265, 0.15, paint, sides=12, outer_b=0.215)
        body.tube(c(pod_1 - 0.24), c(pod_1), 0.20, 0.15, "Dark", sides=12, outer_b=0.165, inner_b=0.13)
        # Inside: the fan and its hub, and the burner.
        body.cylinder(c(pod_0 + 0.16), c(pod_0 + 0.2), 0.2, "Dark", sides=12)
        body.cylinder(c(pod_0 + 0.02), c(pod_0 + 0.17), 0.02, "Trim", sides=8, radius_b=0.075)
        for i in range(8):
            a = 2 * math.pi * i / 8
            d = V(math.cos(a), math.sin(a), 0)
            body.limb([(V(*c(pod_0 + 0.12)) + d * 0.06, 0.03, 0.006), (V(*c(pod_0 + 0.13)) + d * 0.195, 0.045, 0.006)], "Trim", up=(d.y * 0.8, -d.x * 0.8, 0.6))
        body.tube(c(pod_0 + 0.105), c(pod_0 + 0.135), 0.29, 0.27, "TeamGlow", sides=12)
        body.cylinder(c(pod_1 - 0.16), c(pod_1 - 0.12), 0.15, "TeamGlow", sides=12)
        # A spine of kit along the top, a hazard mark, bolts of trim.
        body.loft([(pod_0 + 0.18, s * pod_x, pod_y + 0.27, 0.05, 0.03, 0.01), (pod_0 + 0.56, s * pod_x, pod_y + 0.27, 0.05, 0.03, 0.01)], "Trim")
        body.box((s * (pod_x + 0.268), pod_y, pod_0 + 0.36), (0.02, 0.05, 0.16), "Hazard")
        # A canted fin standing on the back of it: below the passenger's eyes, so they can shoot
        # over it.
        body.wing((s * (pod_x + 0.05), pod_y + 0.18, pod_1 - 0.38), (s * (pod_x + 0.26), pod_y + 0.46, pod_1 + 0.10), 0.50, 0.24, 0.05, paint, tip_thickness=0.025)
        body.wing((s * (pod_x + 0.262), pod_y + 0.465, pod_1 + 0.10), (s * (pod_x + 0.27), pod_y + 0.488, pod_1 + 0.12), 0.24, 0.21, 0.028, "TeamGlow", tip_thickness=0.02)
        # The outer wing, swept back and down to a blade.
        a, b = V(s * (pod_x + 0.18), pod_y - 0.04, 0.98), V(s * (pod_x + 0.60), -hy + 0.17, 1.28)
        body.wing(a, b, 0.72, 0.36, 0.07, paint, tip_thickness=0.04)
        body.wing(a + V(0, 0.012, 0.02), a.lerp(b, 0.7) + V(0, 0.012, 0.0), 0.42, 0.28, 0.07, panel, tip_thickness=0.05)
        body.wing(a + V(0, 0, -0.37), b + V(0, 0, -0.19), 0.025, 0.025, 0.03, "TeamGlow", tip_thickness=0.03)
        blade = lambda dz, *profile: (b.z + dz, [(x, b.y + y) for x, y in profile])
        body.hull([blade(-0.42, (0.012, -0.03), (0.02, 0.0), (0.012, 0.03)), blade(-0.12, (0.02, -0.12), (0.045, 0.0), (0.02, 0.06)), blade(0.38, (0.015, -0.08), (0.03, 0.02), (0.012, 0.15))], "Trim", cx=b.x)

    body.mirror_x(turbine)

    # -- canards by the nose, reaching down to small skids
    def canard(s):
        a, b = V(s * 0.36, -0.12, -hz + 0.72), V(s * 0.86, -hy + 0.04, -hz + 0.98)
        body.wing(a, b, 0.42, 0.22, 0.055, paint, tip_thickness=0.035)
        body.wing(a + V(0, 0, -0.215), b + V(0, 0, -0.115), 0.02, 0.02, 0.025, "TeamGlow", tip_thickness=0.025)
        body.limb([((b.x, b.y - 0.01, b.z - 0.32), 0.012, 0.02), ((b.x, b.y - 0.03, b.z - 0.08), 0.03, 0.045), ((b.x, b.y, b.z + 0.26), 0.015, 0.03)], "Trim")

    body.mirror_x(canard)

    # -- underneath and behind: the cushion's glow, and the sting
    body.box((0, -hy - 0.012, 0.1), (0.15, 0.03, 1.7), "TeamGlow")
    body.limb([((0, -0.02, hz + 0.12), 0.07, 0.07), ((0, 0.0, hz + 0.34), 0.04, 0.04), ((0, 0.03, hz + 0.62), 0.008, 0.008)], "Dark")
    body.mirror_x(lambda s: body.box((s * 0.12, 0.0, hz + 0.19), (0.06, 0.06, 0.03), "Light", chamfer=0.01))
    obj = body.to_object()
    canopy.to_object(parent=obj)
    return obj


BUILDERS = {"gunship": gunship, "tank": tank, "buggy": buggy, "wasp": wasp}
