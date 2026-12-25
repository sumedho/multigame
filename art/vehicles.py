"""The vehicles. Each is built around its collision box, seats and gun pivot from the game's specs
(passed in as `spec`, see crates/shared/examples/dump_specs.rs), so the model matches what the
game simulates.

Named nodes the game looks for:
- "Turret": rotates (yaw) about the gun pivot; "Barrel" (its child) pitches about the same point.
"""

import math

from mathutils import Vector

from lib import V, Part, rot_x, rot_z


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
    """A twin-engine VTOL gunship with an attack helicopter's tandem cockpit: the gunner low in the
    nose under their own canopy, the pilot behind and above under a second, taller one, with a
    step between. A narrow faceted fuselage, a sensor turret on the nose and a cannon under it,
    stub wings carrying missile racks and engine pods with lift vents, and a V-tail. Light lines
    in the crew's colour, like the tank and buggy."""
    body = Part("Gunship")
    paint = "PaintGraphite"
    # Fuselage: (belly edge, shoulder, deck edge) per section, nose (-Z) to the end of the cabin.
    sections = [
        (-3.60, [(0.10, -0.24), (0.14, -0.13), (0.08, -0.03)]),
        (-3.10, [(0.28, -0.50), (0.42, -0.25), (0.26, 0.02)]),
        (-2.60, [(0.40, -0.62), (0.60, -0.25), (0.42, 0.10)]),
        (-1.60, [(0.45, -0.65), (0.68, -0.20), (0.50, 0.30)]),
        (-0.60, [(0.50, -0.65), (0.75, -0.10), (0.55, 0.55)]),
        (1.20, [(0.50, -0.62), (0.75, -0.05), (0.50, 0.66)]),
        (1.90, [(0.36, -0.38), (0.52, 0.02), (0.34, 0.52)]),
    ]
    body.hull(sections, paint)
    body.mirror_x(lambda s: body.strip([(s * (p[1][0] + 0.01), p[1][1], z) for z, p in sections[1:]], 0.02, 0.025, "TeamGlow"))
    # Tail boom.
    body.loft(
        [
            (1.85, 0, 0.20, 0.34, 0.30, 0.12),
            (3.90, 0, 0.38, 0.24, 0.22, 0.08),
            (4.40, 0, 0.42, 0.16, 0.15, 0.05),
        ],
        paint,
    )
    for z, w, h, y in ((2.35, 0.335, 0.295, 0.235), (3.15, 0.295, 0.27, 0.31)):
        body.box((0, y, z), (w * 2, h * 2, 0.09), "Trim", chamfer=0.11)
    body.loft([(2.0, 0, 0.49, 0.05, 0.05, 0.02), (2.5, 0, 0.53, 0.07, 0.07, 0.025), (3.5, 0, 0.6, 0.04, 0.05, 0.015)], "Dark")  # spine
    # Armour over the fuselage: a cheek under each canopy, the cabin's flanks, the belly's edges.
    for s in (-1, 1):
        plates(body, side_face(sections, 2, 1, s), 1, (0.14, 0.8), "PanelGraphite")
        plates(body, side_face(sections, 3, 1, s), 1, (0.14, 0.72), "PanelGraphite")
        plates(body, side_face(sections, 4, 1, s), 2, (0.16, 0.5), "PanelGraphite")
        plates(body, side_face(sections, 3, 0, s), 1, (0.25, 0.8), "Trim")
        plates(body, side_face(sections, 4, 0, s), 3, (0.25, 0.8), "Trim")
        body.box((s * 0.69, 0.02, -0.95), (0.05, 0.05, 0.16), "Dark", chamfer=0.01)  # step
        # Flare dispensers behind the cabin.
        for i in range(3):
            body.box((s * 0.42, 0.33, 1.98 + i * 0.13), (0.14, 0.11, 0.08), "Dark", chamfer=0.015)
    body.wing((0, -0.6, 0.55), (0, -0.82, 0.62), 0.3, 0.14, 0.03, "Dark")  # belly aerial
    # The stepped cockpit. The gunner's canopy, low over the nose...
    step = -1.72
    body.hull(
        [
            (-3.00, [(0.22, 0.02), (0.18, 0.06)]),
            (-2.60, [(0.40, 0.10), (0.28, 0.48)]),
            (-1.90, [(0.46, 0.25), (0.32, 0.62)]),
            (step, [(0.47, 0.28), (0.32, 0.64)]),
        ],
        "Glass",
    )
    # ...a frame at the step, and the pilot's canopy rising behind it.
    gunner = [(-3.00, [(0.22, 0.02), (0.18, 0.06)]), (-2.60, [(0.40, 0.10), (0.28, 0.48)]), (-1.90, [(0.46, 0.25), (0.32, 0.62)])]
    pilot = [(step + 0.04, [(0.48, 0.30), (0.33, 0.66)]), (-1.35, [(0.52, 0.38), (0.35, 1.00)]), (-0.60, [(0.54, 0.55), (0.36, 1.05)])]
    band(body, gunner, -2.58, 0.025, 0.012, "Dark")
    band(body, gunner, -2.2, 0.02, 0.012, "Dark")
    band(body, pilot, -1.34, 0.025, 0.012, "Dark")
    band(body, pilot, -0.85, 0.02, 0.012, "Dark")
    body.hull([(step - 0.05, [(0.49, 0.27), (0.35, 0.68)]), (step + 0.05, [(0.49, 0.29), (0.35, 0.68)])], "Dark")
    body.hull(
        [
            (step + 0.04, [(0.48, 0.30), (0.33, 0.66)]),
            (-1.35, [(0.52, 0.38), (0.35, 1.00)]),
            (-0.60, [(0.54, 0.55), (0.36, 1.05)]),
            (-0.32, [(0.52, 0.58), (0.34, 0.96)]),
        ],
        "Glass",
    )
    # (The crew aren't drawn: the glass is dark. The game hides them in these seats.)
    # The engine fairing behind the canopy, with intakes either side.
    body.hull(
        [
            (-0.36, [(0.52, 0.58), (0.36, 1.00)]),
            (1.20, [(0.50, 0.64), (0.36, 0.94)]),
            (2.10, [(0.26, 0.46), (0.18, 0.66)]),
        ],
        paint,
    )
    for s in (-1, 1):
        body.loft([(-0.42, s * 0.52, 0.83, 0.13, 0.125, 0.04), (0.2, s * 0.5, 0.83, 0.12, 0.12, 0.04), (0.9, s * 0.42, 0.8, 0.06, 0.07, 0.03)], "PanelGraphite")
        body.box((s * 0.52, 0.83, -0.425), (0.2, 0.19, 0.02), "Dark", chamfer=0.03)
        for i in range(3):
            body.box((s * 0.52, 0.775 + i * 0.055, -0.436), (0.18, 0.012, 0.02), "Trim")
    grille(body, (0, 0.975, 0.45), (0.44, 0.7), 7)
    # The sensor turret on the nose: the gunner's sight looks out from just ahead of it.
    body.box((0, -0.06, -3.52), (0.34, 0.26, 0.26), "Dark", chamfer=0.06)
    body.box((0, -0.05, -3.655), (0.2, 0.13, 0.01), "Glass")

    # Stub wings: a missile rack under each, an engine pod with a lift vent at the tip.
    def wing_and_pod(s):
        body.wing((s * 0.7, 0.16, 0.25), (s * 2.2, 0.22, 0.25), 1.5, 1.05, 0.16, paint, sweep=0.15)
        x = s * 2.4
        pod = [(0.20, 0.20), (0.36, 0.46), (0.20, 0.72)]
        thin = [(0.14, 0.30), (0.24, 0.46), (0.14, 0.62)]
        body.hull([(-0.95, thin), (-0.7, pod), (1.1, pod), (1.45, thin)], "Dark", cx=x)
        body.strip([(x + s * 0.25, 0.46, -0.95), (x + s * 0.37, 0.46, -0.7), (x + s * 0.37, 0.46, 1.1), (x + s * 0.25, 0.46, 1.45)], 0.02, 0.025, "TeamGlow")
        pod_sections = [(-0.95, thin), (-0.7, pod), (1.1, pod), (1.45, thin)]
        for side in (-1, 1):
            plates(body, side_face(pod_sections, 1, 1, side, cx=x), 2, (0.12, 0.88), "PanelGraphite", middle=(x, 0.46, 0))
        for z in (-0.68, 1.08):
            body.hull([(z - 0.03, [(a + 0.015, b + (0.015 if b > 0.46 else -0.015)) for a, b in pod]), (z + 0.03, [(a + 0.015, b + (0.015 if b > 0.46 else -0.015)) for a, b in pod])], "Trim", cx=x)
        # An open intake at the front with a spinner in it, a nozzle round the exhaust.
        body.tube((x, 0.46, -0.9), (x, 0.46, -1.04), 0.19, 0.15, "Trim", sides=12, outer_b=0.215, inner_b=0.19)
        body.cylinder((x, 0.46, -0.95), (x, 0.46, -0.965), 0.155, "Dark", sides=sides)
        body.cylinder((x, 0.46, -0.96), (x, 0.46, -1.06), 0.06, "Trim", sides=8, radius_b=0.012)
        body.tube((x, 0.46, 1.4), (x, 0.46, 1.54), 0.21, 0.16, "Dark", sides=10, outer_b=0.18, inner_b=0.15)
        body.cylinder((x, 0.46, 1.44), (x, 0.46, 1.47), 0.155, "TeamGlow", sides=10)
        # The wing's control surface and a plate over its root.
        body.wing((s * 0.95, 0.175, 0.98), (s * 2.05, 0.225, 0.86), 0.18, 0.14, 0.12, "Trim")
        body.wing((s * 0.72, 0.17, 0.1), (s * 1.25, 0.182, 0.13), 1.0, 0.85, 0.2, "PanelGraphite", tip_thickness=0.17)
        body.box((x, 0.185, 0.2), (0.3, 0.03, 1.2), "TeamGlow")  # lift vent
        body.box((x + s * 0.38, 0.46, -0.6), (0.03, 0.06, 0.08), "Light")
    body.mirror_x(wing_and_pod)
    for px, py, pz in spec["pylons"]:
        body.box((px, py + 0.17, pz + 0.3), (0.1, 0.2, 0.5), "Dark")
        body.box((px, py + 0.09, pz + 0.3), (0.62, 0.04, 0.8), "Trim", chamfer=0.01)
        for dx in (-0.2, 0.0, 0.2):
            body.cylinder((px + dx, py, pz - 0.25), (px + dx, py, pz + 0.75), 0.07, "Trim", sides=6)
            body.cylinder((px + dx, py, pz - 0.42), (px + dx, py, pz - 0.25), 0.07, "Hazard", sides=6)
            for a in (0, 90):
                body.box((px + dx, py, pz + 0.68), (0.2, 0.012, 0.14), "Dark", xform=rot_z(a + 45))
            body.cylinder((px + dx, py, pz - 0.5), (px + dx, py, pz - 0.42), 0.02, "Dark", sides=6, radius_b=0.07)

    # V-tail (lit along its tips) and a small stabiliser.
    body.mirror_x(lambda s: body.wing((s * 0.12, 0.5, 3.85), (s * 0.95, 1.35, 4.15), 0.9, 0.55, 0.1, paint))
    body.mirror_x(lambda s: body.wing((s * 0.3, 0.68, 4.25), (s * 0.88, 1.28, 4.42), 0.22, 0.16, 0.11, "Trim"))  # rudders
    body.mirror_x(lambda s: body.box((s * 0.96, 1.36, 4.15), (0.03, 0.04, 0.5), "TeamGlow"))
    body.wing((-0.9, 0.42, 3.95), (0.9, 0.42, 3.95), 0.6, 0.6, 0.06, paint)
    body.box((0, 0.42, 4.4), (0.08, 0.08, 0.08), "Light")

    # Landing skids, resting on the bottom of the collision box.
    def skid(s):
        x = s * 0.8
        body.box((x, -0.75, -0.4), (0.1, 0.08, 3.2), "Dark")
        for z in (-1.5, 0.7):
            body.box((x * 0.86, -0.66, z), (0.08, 0.22, 0.1), "Dark", xform=rot_z(s * 18))
    body.mirror_x(skid)

    obj = body.to_object()

    # Chin cannon: a turret under the nose with twin barrels.
    gun = spec["gun"]
    pivot = gun["pivot"]
    turret = Part("Turret")
    turret.loft(
        [(pivot[2] - 0.3, pivot[0], pivot[1], 0.18, 0.16, 0.06), (pivot[2] + 0.3, pivot[0], pivot[1], 0.26, 0.22, 0.09)],
        "Dark",
    )
    turret.cylinder((pivot[0], pivot[1] + 0.1, pivot[2]), (pivot[0], pivot[1] + 0.27, pivot[2]), 0.24, "Trim", sides=10)
    turret.mirror_x(lambda s: turret.box((pivot[0] + s * 0.23, pivot[1], pivot[2] + 0.05), (0.07, 0.24, 0.34), "PanelGraphite", chamfer=0.03))
    t_obj = turret.to_object(origin=pivot, parent=obj)
    barrel = Part("Barrel")
    for s in (-1, 1):
        barrel.cylinder(
            (pivot[0] + s * 0.07, pivot[1] - 0.02, pivot[2] - 0.2),
            (pivot[0] + s * 0.07, pivot[1] - 0.02, pivot[2] - 0.2 - gun["barrel"]),
            0.04,
            "Dark",
            sides=6,
        )
        x, y, z = pivot[0] + s * 0.07, pivot[1] - 0.02, pivot[2] - 0.2 - gun["barrel"]
        barrel.tube((x, y, z + 0.14), (x, y, z - 0.01), 0.056, 0.03, "Trim", sides=8)
    barrel.box((pivot[0], pivot[1] - 0.02, pivot[2] - 0.42), (0.26, 0.12, 0.1), "Trim", chamfer=0.03)
    barrel.to_object(origin=pivot, parent=t_obj)
    return obj


def nacelle(body, x, y0, z0, z1, w, h, panel, mat="Dark"):
    """A hover nacelle: a long faceted pod (centre x, underside y0, nose z0 to tail z1, half-width
    w, height h) tapering to a blade at the nose, with a light line along its outer edge and a
    glowing strip underneath that lights the ground. `panel` paints the plates on it."""
    s = 1 if x > 0 else -1
    full = [(w * 0.7, y0), (w, y0 + h * 0.36), (w * 0.55, y0 + h)]
    nose = [(w * 0.3, y0 + h * 0.2), (w * 0.4, y0 + h * 0.36), (w * 0.2, y0 + h * 0.5)]
    tail = [(w * 0.5, y0 + h * 0.1), (w * 0.7, y0 + h * 0.36), (w * 0.35, y0 + h * 0.8)]
    taper = min(0.6, (z1 - z0) * 0.15)
    body.hull([(z0, nose), (z0 + taper, full), (z1 - taper * 0.6, full), (z1, tail)], mat, cx=x)
    # Armour along the top outer face, ribs between, a dark mouth at the nose and a nozzle behind.
    sections = [(z0, nose), (z0 + taper, full), (z1 - taper * 0.6, full), (z1, tail)]
    count = max(2, round((z1 - z0) / 1.3))
    for side in (-1, 1):
        plates(body, side_face(sections, 1, 1, side, cx=x), count, (0.18, 0.86), panel, thick=w * 0.09, middle=(x, y0 + h * 0.4, 0))
    for i in range(count + 1):
        z = z0 + taper + (z1 - z0 - taper * 1.6) * i / count
        rib = [(px + w * 0.06, py + (h * 0.03 if py > y0 + h * 0.5 else 0.0)) for px, py in full[1:]]
        body.hull([(z - w * 0.12, rib), (z + w * 0.12, rib)], "Trim", cx=x)
    body.box((x, y0 + h * 0.42, z1 + 0.005), (w * 0.8, h * 0.3, 0.03), "Trim", chamfer=h * 0.06)
    body.box((x, y0 + h * 0.42, z1 + 0.022), (w * 0.55, h * 0.16, 0.012), "TeamGlow")
    edge = y0 + h * 0.36
    body.strip(
        [
            (x + s * (w * 0.4 + 0.01), edge, z0 + 0.02),
            (x + s * (w + 0.01), edge, z0 + taper),
            (x + s * (w + 0.01), edge, z1 - taper * 0.6),
            (x + s * (w * 0.7 + 0.01), edge, z1 - 0.02),
        ],
        0.025,
        0.03,
        "TeamGlow",
    )
    body.box((x, y0 - 0.01, (z0 + z1) / 2), (w * 1.1, 0.03, (z1 - z0) - taper * 2.2), "TeamGlow")


def tank(spec):
    """A hover tank: one long faceted wedge, a knife-edged nose rising in an unbroken line to a
    low rear deck, slung between two full-length hover nacelles; a low wedge turret blended into
    the deck, carrying a twin-rail cannon. Light lines in the crew's colour trace its edges."""
    hx, hy, hz = spec["half"]
    body = Part("Tank")
    # The hull: (bottom edge, shoulder, deck edge) per section, nose (-Z) to tail.
    sections = [
        (-hz - 0.05, [(0.75, -0.42), (0.90, -0.32), (0.70, -0.24)]),
        (-hz + 0.6, [(0.95, -0.55), (1.20, -0.20), (0.80, 0.05)]),
        (-1.1, [(1.00, -0.55), (1.25, -0.05), (0.95, hy - 0.12)]),
        (1.6, [(1.00, -0.55), (1.25, 0.00), (1.10, hy - 0.03)]),
        (hz - 0.2, [(0.95, -0.50), (1.20, 0.05), (1.08, hy - 0.07)]),
        (hz + 0.05, [(0.85, -0.35), (1.05, 0.08), (0.90, hy - 0.25)]),
    ]
    body.hull(sections, "PaintGraphite")
    # A light line along each shoulder, nose to tail.
    body.mirror_x(lambda s: body.strip([(s * (p[1][0] + 0.01), p[1][1], z) for z, p in sections], 0.025, 0.03, "TeamGlow"))
    # Hover nacelles under the shoulders, over the pads.
    pad_x = max(p[0] for p in spec["pads"])
    body.mirror_x(lambda s: nacelle(body, s * (pad_x - 0.03), -hy, -hz + 0.05, hz, 0.26, 0.6, "PanelGraphite"))
    # Tail: a recessed panel with one wide exhaust bar, and marker lights low on the nose.
    body.box((0, 0.12, hz + 0.05), (1.6, 0.34, 0.03), "Dark")
    body.box((0, 0.12, hz + 0.07), (1.35, 0.1, 0.03), "TeamGlow")
    body.mirror_x(lambda s: body.box((s * 0.5, -0.33, -hz - 0.06), (0.3, 0.05, 0.03), "Light"))
    # Deck: intake slots at the back, a spine panel on the glacis, the gunner's hatch.
    body.mirror_x(lambda s: fan(body, (s * 0.62, hy - 0.05, hz - 0.78), 0.3))
    grille(body, (0, hy - 0.05, hz - 0.72), (0.42, 0.9), 8)
    # Armour: rows of plates down the sides, two on the glacis, and bins on the back corners.
    for s in (-1, 1):
        plates(body, side_face(sections, 1, 1, s), 2, (0.16, 0.86), "PanelGraphite", 0.035)
        plates(body, side_face(sections, 2, 1, s), 3, (0.16, 0.86), "PanelGraphite", 0.035)
        plates(body, side_face(sections, 3, 1, s), 1, (0.16, 0.86), "Trim", 0.05)
        glacis = deck_face(sections, 1)
        across = (0.05, 0.36) if s < 0 else (0.64, 0.95)
        plate(body, glacis, (0.06, 0.5), across, "PanelGraphite", 0.035)
        plate(body, glacis, (0.54, 0.94), across, "PanelGraphite", 0.035)
        # Lamps in armoured housings, towing eyes, and grab rails along the deck.
        body.box((s * 0.5, -0.33, -hz - 0.035), (0.38, 0.11, 0.05), "Dark", chamfer=0.02)
        body.box((s * 0.68, -0.42, -hz + 0.02), (0.07, 0.12, 0.16), "Trim", chamfer=0.02)
        body.box((s * 0.75, -0.12, hz + 0.05), (0.1, 0.12, 0.16), "Trim", chamfer=0.025)
        body.limb([((s * 1.0, hy - 0.08, 1.1), 0.014, 0.014), ((s * 1.0, hy + 0.05, 1.15), 0.014, 0.014), ((s * 1.0, hy + 0.05, 1.75), 0.014, 0.014), ((s * 1.0, hy - 0.08, 1.8), 0.014, 0.014)], "Dark", up=(1, 0, 0))
    body.hull([(-hz + 0.5, [(0.12, -0.02), (0.14, 0.0)]), (-1.3, [(0.3, hy - 0.22), (0.32, hy - 0.2)])], "Trim")
    gx, gy, gz = spec["gunner"]
    body.cylinder((gx, hy - 0.1, gz), (gx, hy + 0.02, gz), 0.36, "Dark", sides=10)
    body.tube((gx, hy - 0.08, gz), (gx, hy + 0.05, gz), 0.41, 0.34, "Trim", sides=10)

    obj = body.to_object()

    gun = spec["gun"]
    px, py, pz = gun["pivot"]
    turret = Part("Turret")
    # A low wedge, widest and tallest behind the pivot; its collar sinks into the deck.
    base, roof = hy - 0.07, hy + 0.75
    t_sections = [
        (pz - 1.5, [(0.42, base + 0.06), (0.52, py - 0.1), (0.36, py + 0.14)]),
        (pz - 0.7, [(0.85, base), (1.08, py - 0.12), (0.58, roof - 0.27)]),
        (pz + 0.5, [(0.90, base), (1.12, py - 0.10), (0.68, roof)]),
        (pz + 1.15, [(0.72, base + 0.04), (0.92, py - 0.10), (0.52, roof - 0.18)]),
    ]
    turret.hull([(z, [(px + x, y) for x, y in p]) for z, p in t_sections], "PaintGraphite")
    turret.cylinder((px, base - 0.25, pz), (px, base + 0.02, pz), 0.98, "Dark", sides=sides)
    turret.mirror_x(lambda s: turret.strip([(px + s * (p[1][0] + 0.01), p[1][1], z) for z, p in t_sections], 0.02, 0.025, "TeamGlow"))
    shifted = [(z, [(x, y) for x, y in p]) for z, p in t_sections]
    for s in (-1, 1):
        plates(turret, side_face(shifted, 0, 1, s, cx=px), 1, (0.2, 0.86), "PanelGraphite", 0.035, middle=(px, py, 0))
        plates(turret, side_face(shifted, 1, 1, s, cx=px), 2, (0.14, 0.86), "PanelGraphite", 0.04, middle=(px, py, 0))
        for i in range(3):  # smoke launchers
            z = pz + 0.62 + i * 0.13
            turret.tube((px + s * 0.86, py + 0.12, z), (px + s * 1.0, py + 0.24, z - 0.03), 0.05, 0.034, "Dark", sides=8)
    # A bustle rack with stowage, an aerial, and the commander's sight.
    turret.box((px, py + 0.12, pz + 1.27), (1.05, 0.26, 0.24), "Trim", chamfer=0.04)
    turret.box((px + 0.28, py + 0.29, pz + 1.25), (0.42, 0.12, 0.2), "Canvas", chamfer=0.04)
    turret.box((px - 0.24, py + 0.28, pz + 1.25), (0.4, 0.09, 0.2), "Dark", chamfer=0.02)
    turret.cylinder((px - 0.5, roof - 0.2, pz + 0.95), (px - 0.5, roof - 0.05, pz + 0.95), 0.03, "Dark", sides=6)
    turret.cylinder((px - 0.5, roof - 0.05, pz + 0.95), (px - 0.52, roof + 0.85, pz + 1.02), 0.009, "Dark", sides=5)
    turret.cylinder((px + 0.36, roof - 0.06, pz + 0.4), (px + 0.36, roof + 0.05, pz + 0.4), 0.17, "Trim", sides=10)
    turret.box((px + 0.36, roof + 0.12, pz + 0.38), (0.2, 0.15, 0.22), "Dark", chamfer=0.035)
    turret.box((px + 0.36, roof + 0.125, pz + 0.268), (0.13, 0.075, 0.008), "Glass")
    # A sensor slit across the brow, a flush roof hatch, and a light bar across the back.
    turret.box((px, roof - 0.33, pz - 0.76), (0.7, 0.07, 0.03), "Glass", xform=rot_x(-25))
    turret.box((px - 0.2, roof - 0.02, pz + 0.35), (0.5, 0.05, 0.6), "Trim", chamfer=0.02)
    turret.box((px, py - 0.1, pz + 1.16), (1.0, 0.06, 0.03), "TeamGlow")
    turret.box((px, py - 0.1, pz + 1.4), (0.8, 0.05, 0.02), "TeamGlow")
    t_obj = turret.to_object(origin=gun["pivot"], parent=obj)

    barrel = Part("Barrel")
    length = gun["barrel"]
    # A rail cannon: two slab rails with a charged slot between them, clamped at intervals, on a
    # faceted breech; the coaxial machine gun beside it.
    barrel.box((px, py, pz - 1.5), (0.62, 0.42, 0.6), "PaintGraphite", chamfer=0.1)
    barrel.mirror_x(lambda s: barrel.box((px + s * 0.14, py, pz - (1.5 + length) / 2), (0.08, 0.24, length - 1.5), "Dark"))
    barrel.box((px, py, pz - (1.7 + length) / 2), (0.2, 0.06, length - 1.9), "TeamGlow")
    for z in (2.0, 3.0):
        barrel.box((px, py, pz - z), (0.44, 0.3, 0.18), "Trim", chamfer=0.05)
    barrel.box((px, py, pz - 1.5), (0.68, 0.24, 0.4), "PanelGraphite", chamfer=0.06)
    barrel.box((px, py + 0.21, pz - 1.52), (0.3, 0.05, 0.42), "Trim", chamfer=0.015)
    for i in range(5):  # cooling fins between the clamps
        barrel.box((px, py, pz - 2.25 - i * 0.11), (0.385, 0.265, 0.035), "Dark", chamfer=0.03)
    barrel.box((px, py, pz - length + 0.13), (0.46, 0.33, 0.2), "PanelGraphite", chamfer=0.06)  # muzzle shroud
    barrel.box((px, py, pz - length + 0.025), (0.24, 0.16, 0.03), "Dark")
    barrel.tube((px + 0.38, py + 0.05, pz - 2.1), (px + 0.38, py + 0.05, pz - 2.26), 0.058, 0.03, "Trim", sides=8)
    barrel.cylinder((px + 0.38, py + 0.05, pz - 1.3), (px + 0.38, py + 0.05, pz - 2.2), 0.04, "Dark", sides=6)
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
    down in it one behind the other, inside high shoulders, behind a wraparound screen. Guns in the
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
    # The screen: three raked panes in a dark frame.
    z = pits[0][0]
    foot = [V(-0.47, 0.20, z + 0.10), V(-0.24, 0.255, z - 0.30), V(0.24, 0.255, z - 0.30), V(0.47, 0.20, z + 0.10)]
    head = [V(-0.40, 0.40, z + 0.24), V(-0.19, 0.47, z - 0.04), V(0.19, 0.47, z - 0.04), V(0.40, 0.40, z + 0.24)]
    for k in range(3):
        a, b, c, d = foot[k], foot[k + 1], head[k + 1], head[k]
        back = (b - a).cross(d - a).normalized() * 0.012
        body.ring_strip([[a, b, c, d], [p + back for p in (a, b, c, d)]], "Glass")
    body.limb([(p, 0.016, 0.016) for p in head], "Dark")
    body.limb([(p, 0.022, 0.022) for p in foot], "Dark")
    for a, b in zip(foot, head):
        body.limb([(a, 0.014, 0.014), (b, 0.014, 0.014)], "Dark", up=(0, 0, 1))

    # -- the nose: a dark brow with a lamp slot under it, and a sensor
    body.loft([(-hz - 0.40, 0, -0.165, 0.09, 0.012, 0.005), (-hz + 0.05, 0, -0.015, 0.17, 0.02, 0.01), (-hz + 0.5, 0, 0.13, 0.15, 0.02, 0.01)], "Dark")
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
    return body.to_object()


BUILDERS = {"gunship": gunship, "tank": tank, "buggy": buggy, "wasp": wasp}
