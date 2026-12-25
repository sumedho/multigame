"""The vehicles. Each is built around its collision box, seats and gun pivot from the game's specs
(passed in as `spec`, see crates/shared/examples/dump_specs.rs), so the model matches what the
game simulates.

Named nodes the game looks for:
- "Turret": rotates (yaw) about the gun pivot; "Barrel" (its child) pitches about the same point.
"""

from lib import V, Part, empty, rot_x, rot_z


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
            (3.90, 0, 0.38, 0.20, 0.18, 0.07),
            (4.35, 0, 0.42, 0.13, 0.13, 0.04),
        ],
        paint,
    )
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
    body.mirror_x(lambda s: body.box((s * 0.5, 0.82, -0.1), (0.2, 0.2, 0.5), "Dark", chamfer=0.04))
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
        body.box((x, 0.46, 1.46), (0.3, 0.2, 0.02), "TeamGlow")  # exhaust
        body.box((x, 0.185, 0.2), (0.3, 0.03, 1.2), "TeamGlow")  # lift vent
        body.box((x + s * 0.38, 0.46, -0.6), (0.03, 0.06, 0.08), "Light")
    body.mirror_x(wing_and_pod)
    for px, py, pz in spec["pylons"]:
        body.box((px, py + 0.17, pz + 0.3), (0.1, 0.2, 0.5), "Dark")
        body.box((px, py + 0.09, pz + 0.3), (0.62, 0.04, 0.8), "Trim", chamfer=0.01)
        for dx in (-0.2, 0.0, 0.2):
            body.cylinder((px + dx, py, pz - 0.25), (px + dx, py, pz + 0.75), 0.07, "Trim", sides=6)
            body.cylinder((px + dx, py, pz - 0.42), (px + dx, py, pz - 0.25), 0.07, "Dark", sides=6, radius_b=0.07)
            body.cylinder((px + dx, py, pz - 0.5), (px + dx, py, pz - 0.42), 0.02, "Dark", sides=6, radius_b=0.07)

    # V-tail (lit along its tips) and a small stabiliser.
    body.mirror_x(lambda s: body.wing((s * 0.12, 0.5, 3.85), (s * 0.95, 1.35, 4.15), 0.9, 0.55, 0.08, paint))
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
    barrel.to_object(origin=pivot, parent=t_obj)
    return obj


def nacelle(body, x, y0, z0, z1, w, h, mat="Dark"):
    """A hover nacelle: a long faceted pod (centre x, underside y0, nose z0 to tail z1, half-width
    w, height h) tapering to a blade at the nose, with a light line along its outer edge and a
    glowing strip underneath that lights the ground."""
    s = 1 if x > 0 else -1
    full = [(w * 0.7, y0), (w, y0 + h * 0.36), (w * 0.55, y0 + h)]
    nose = [(w * 0.3, y0 + h * 0.2), (w * 0.4, y0 + h * 0.36), (w * 0.2, y0 + h * 0.5)]
    tail = [(w * 0.5, y0 + h * 0.1), (w * 0.7, y0 + h * 0.36), (w * 0.35, y0 + h * 0.8)]
    taper = min(0.6, (z1 - z0) * 0.15)
    body.hull([(z0, nose), (z0 + taper, full), (z1 - taper * 0.6, full), (z1, tail)], mat, cx=x)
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
    body.mirror_x(lambda s: nacelle(body, s * (pad_x - 0.03), -hy, -hz + 0.05, hz, 0.26, 0.6))
    # Tail: a recessed panel with one wide exhaust bar, and marker lights low on the nose.
    body.box((0, 0.12, hz + 0.05), (1.6, 0.34, 0.03), "Dark")
    body.box((0, 0.12, hz + 0.07), (1.35, 0.1, 0.03), "TeamGlow")
    body.mirror_x(lambda s: body.box((s * 0.5, -0.33, -hz - 0.06), (0.3, 0.05, 0.03), "Light"))
    # Deck: intake slots at the back, a spine panel on the glacis, the gunner's hatch.
    body.mirror_x(lambda s: body.box((s * 0.35, hy - 0.045, hz - 0.75), (0.16, 0.04, 0.8), "Dark"))
    body.hull([(-hz + 0.5, [(0.12, -0.02), (0.14, 0.0)]), (-1.3, [(0.3, hy - 0.22), (0.32, hy - 0.2)])], "Trim")
    gx, gy, gz = spec["gunner"]
    body.cylinder((gx, hy - 0.1, gz), (gx, hy + 0.02, gz), 0.36, "Dark", sides=6)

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
    turret.cylinder((px, base - 0.25, pz), (px, base + 0.02, pz), 0.98, "Dark", sides=12)
    turret.mirror_x(lambda s: turret.strip([(px + s * (p[1][0] + 0.01), p[1][1], z) for z, p in t_sections], 0.02, 0.025, "TeamGlow"))
    # A sensor slit across the brow, a flush roof hatch, and a light bar across the back.
    turret.box((px, roof - 0.33, pz - 0.76), (0.7, 0.07, 0.03), "Glass", xform=rot_x(-25))
    turret.box((px - 0.2, roof - 0.02, pz + 0.35), (0.5, 0.05, 0.6), "Trim", chamfer=0.02)
    turret.box((px, py - 0.1, pz + 1.16), (1.0, 0.06, 0.03), "TeamGlow")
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
    barrel.cylinder((px + 0.38, py + 0.05, pz - 1.3), (px + 0.38, py + 0.05, pz - 2.2), 0.04, "Dark", sides=6)
    barrel.to_object(origin=gun["pivot"], parent=t_obj)
    return obj


def buggy(spec):
    """A two-seat hover buggy, in the tank's language: a slim wedge tub between two hover
    nacelles, an open cockpit behind a low screen, a swept hoop, and a sunken rear deck for a
    standing gunner. Light lines in the crew's colour along its edges."""
    hx, hy, hz = spec["half"]
    gx, gy, gz = spec["weapons"]
    body = Part("Buggy")
    deck = 0.2  # the cockpit floor / seat level
    step = gz - 0.6  # where the rear deck drops to the gunner's feet
    sections = [
        (-hz - 0.1, [(0.42, -0.30), (0.52, -0.23), (0.38, -0.17)]),
        (-hz + 0.7, [(0.60, -0.36), (0.80, -0.12), (0.55, 0.08)]),
        (-0.9, [(0.65, -0.36), (0.85, -0.06), (0.72, deck)]),
        (step, [(0.65, -0.36), (0.85, -0.06), (0.72, deck)]),
        (step + 0.04, [(0.65, -0.36), (0.85, gy - 0.1), (0.82, gy)]),
        (hz - 0.15, [(0.62, -0.34), (0.82, gy - 0.1), (0.78, gy)]),
        (hz + 0.05, [(0.55, -0.26), (0.72, gy - 0.1), (0.66, gy - 0.02)]),
    ]
    body.hull(sections, "PaintSlate")
    body.mirror_x(lambda s: body.strip([(s * p[2][0], p[2][1] + 0.005, z) for z, p in sections[:4]], 0.025, 0.02, "TeamGlow"))
    # Hover nacelles over the pads.
    pad_x = max(p[0] for p in spec["pads"])
    body.mirror_x(lambda s: nacelle(body, s * pad_x, -hy, -hz, hz, 0.19, 0.42))
    # Cowl rising to a low windscreen; a dash with a display and a yoke.
    body.hull(
        [
            (-hz + 0.5, [(0.40, 0.0), (0.42, 0.02)]),
            (-1.0, [(0.74, deck - 0.02), (0.62, 0.46)]),
            (-0.85, [(0.74, deck - 0.02), (0.60, 0.44)]),
        ],
        "PaintSlate",
    )
    body.box((0, 0.56, -0.9), (1.15, 0.3, 0.03), "Glass", xform=rot_x(-35))
    dx, dy, dz = spec["driver"]
    body.box((dx, 0.4, -0.82), (0.3, 0.1, 0.03), "Glow")
    body.box((dx, 0.42, -0.7), (0.34, 0.05, 0.05), "Rubber")
    body.mirror_x(lambda s: body.box((s * 0.3, -0.2, -hz - 0.11), (0.22, 0.04, 0.03), "Light"))
    # Seats: the driver's (left) and a passenger's.
    for x in (dx, -dx):
        body.box((x, deck - 0.02, dz + 0.1), (0.5, 0.12, 0.5), "Fabric", chamfer=0.03)
        body.box((x, deck + 0.32, dz + 0.4), (0.5, 0.6, 0.12), "Fabric", chamfer=0.04, xform=rot_x(-12))
    # The hoop behind the seats: two blade pylons swept forward and a flat bar, lit along its back.
    def pylon(s):
        x = s * 0.74
        foot = [V(x - 0.04, deck, step - 0.5), V(x + 0.04, deck, step - 0.34), V(x + 0.04, deck, step), V(x - 0.04, deck, step)]
        x = s * 0.62
        head = [V(x - 0.03, 1.27, 0.0), V(x + 0.03, 1.27, 0.08), V(x + 0.03, 1.27, 0.26), V(x - 0.03, 1.27, 0.26)]
        body.ring_strip([foot, head], "Dark")
    body.mirror_x(pylon)
    body.box((0, 1.28, 0.13), (1.36, 0.05, 0.24), "Dark", chamfer=0.02)
    body.box((0, 1.28, 0.29), (1.2, 0.03, 0.02), "TeamGlow")
    # The gunner's deck: low side rails to brace against, and a light bar across the tail.
    body.mirror_x(lambda s: body.hull([(step + 0.1, [(0.03, gy), (0.03, gy + 0.3)]), (hz - 0.1, [(0.03, gy), (0.03, gy + 0.1)])], "Dark", cx=s * 0.78))
    body.box((0, gy + 0.005, gz + 0.1), (1.2, 0.01, 0.9), "Trim")
    body.box((0, -0.2, hz + 0.06), (1.1, 0.07, 0.03), "TeamGlow")
    obj = body.to_object()

    # The deck gun, on a post in front of whoever stands at it: "Turret" turns, "Barrel" tilts.
    pivot = spec["mount"]["pivot"]
    px, py, pz = pivot
    length = spec["mount"]["barrel"]
    turret = Part("Turret")
    turret.cylinder((px, gy, pz), (px, py - 0.12, pz), 0.05, "Dark", sides=6)
    turret.box((px, py - 0.1, pz), (0.2, 0.08, 0.16), "Trim", chamfer=0.02)
    t_obj = turret.to_object(origin=pivot, parent=obj)
    barrel = Part("Barrel")
    barrel.box((px, py, pz - 0.05), (0.13, 0.15, 0.5), "Dark", chamfer=0.03)
    barrel.cylinder((px, py + 0.01, pz - 0.3), (px, py + 0.01, pz - length), 0.03, "Dark", sides=6)
    barrel.box((px, py + 0.01, pz - length + 0.06), (0.08, 0.08, 0.12), "Trim", chamfer=0.02)
    barrel.box((px - 0.14, py - 0.05, pz - 0.05), (0.14, 0.16, 0.22), "Trim", chamfer=0.02)  # ammo
    barrel.box((px, py + 0.085, pz - 0.05), (0.05, 0.02, 0.3), "TeamGlow")
    barrel.mirror_x(lambda s: barrel.cylinder((px + s * 0.09, py - 0.02, pz + 0.2), (px + s * 0.09, py - 0.02, pz + 0.36), 0.02, "Rubber", sides=6))
    barrel.to_object(origin=pivot, parent=t_obj)
    return obj


def wasp(spec):
    """The Wasp: a two-seat skimmer. An open, canoe-like hull with two cockpits one behind the
    other (the crew sit down in it, legs under the deck ahead of them), drawn out to a needle
    nose, on a ground-effect wing: straight leading edge, trailing edges running back to the
    tail, tips drooped to a pair of hover skids. No tail: it's a flying wing, which is how it
    flies (a cushion when slow, lift from speed, banking into turns). Twin guns beside the nose.
    Light lines in its crew's colour along the gunwales, the wing's leading edge and the skids."""
    hx, hy, hz = spec["half"]
    body = Part("Wasp")
    paint = "PaintSlate"
    front, rear = spec["driver"], spec["gunner"]
    floor = front[1] + 0.85  # just under their hips
    gun_y = 0.12  # the gunwale
    # Each cockpit opening: from just behind their knees to behind their back.
    pits = [(seat[2] - 0.45, seat[2] + 0.3) for seat in (front, rear)]

    def deck(z, w, crown, keel=-hy - 0.05):
        """A closed section: keel, chine, gunwale, then over the top."""
        return (z, [(w * 0.45, keel), (w * 0.9, keel + 0.2), (w, gun_y), (w * 0.85, gun_y + crown * 0.4), (w * 0.55, gun_y + crown)])

    def pit(z, w):
        """An open section: over the gunwale and down the inside to the floor."""
        return (z, [(w * 0.45, -hy - 0.05), (w * 0.9, -hy + 0.15), (w, gun_y), (w - 0.07, gun_y), (w - 0.09, floor)])

    w = hx - 0.03
    sections = [
        (-hz - 0.25, [(0.02, -0.11), (0.03, -0.08), (0.04, -0.05), (0.03, -0.04), (0.02, -0.03)]),
        # (Deep enough here for the rider's feet.)
        deck(-hz + 0.45, w * 0.6, 0.05, keel=-hy + 0.02),
        deck(pits[0][0] - 0.02, w, 0.14),
        pit(pits[0][0], w),
        pit(pits[0][1], w),
        deck(pits[0][1] + 0.02, w, 0.06),
        deck(pits[1][0] - 0.02, w, 0.06),
        pit(pits[1][0], w),
        pit(pits[1][1], w),
        deck(pits[1][1] + 0.02, w * 0.96, 0.18),
        deck(hz - 0.3, w * 0.72, 0.14, keel=-hy + 0.08),
        deck(hz + 0.05, w * 0.42, 0.08, keel=-hy + 0.22),
    ]
    body.hull(sections, paint)
    body.mirror_x(lambda s: body.strip([(s * (p[2][0] + 0.005), p[2][1], z) for z, p in sections], 0.015, 0.02, "TeamGlow"))
    # Seat backs, a yoke and a low screen for the rider, a grab bar for the passenger.
    for (z0, z1) in pits:
        body.box((0, floor + 0.22, z1 - 0.04), (0.5, 0.44, 0.06), "Fabric", chamfer=0.03)
    z = pits[0][0]
    body.cylinder((-0.2, gun_y + 0.1, z + 0.04), (0.2, gun_y + 0.1, z + 0.04), 0.025, "Rubber", sides=6)
    body.box((0, gun_y + 0.24, z - 0.12), (0.62, 0.22, 0.02), "Glass", xform=rot_x(-50))
    body.box((0, gun_y + 0.13, z - 0.04), (0.2, 0.03, 0.08), "Glow")  # dash
    z = pits[1][0]
    body.cylinder((-0.3, gun_y + 0.08, z - 0.06), (0.3, gun_y + 0.08, z - 0.06), 0.02, "Dark", sides=6)
    # A dark spine down the nose, and the engine: intakes either side of the tail deck, one wide
    # exhaust across the back.
    body.hull([(-hz + 0.2, [(0.03, 0.0), (0.04, 0.01)]), (pits[0][0] - 0.3, [(0.12, gun_y + 0.1), (0.13, gun_y + 0.11)])], "Dark")
    body.mirror_x(lambda s: body.box((s * 0.3, gun_y + 0.1, pits[1][1] + 0.1), (0.14, 0.12, 0.2), "Dark", chamfer=0.03))
    body.box((0, 0.1, hz + 0.06), (0.3, 0.1, 0.03), "TeamGlow")
    body.box((0, -hy - 0.055, 0.1), (0.16, 0.02, 1.8), "TeamGlow")  # the cushion under the keel

    # The wing: root along the hull's side, tip drooped to a hover skid.
    lead, trail = -0.25, hz - 0.15
    tip_x, tip_y, tip_z, tip_chord = hx + 0.85, -hy + 0.2, 0.55, 0.55

    def wing(s):
        root = (s * (w - 0.08), -0.02, (lead + trail) / 2)
        tip = (s * tip_x, tip_y, tip_z)
        body.wing(root, tip, trail - lead, tip_chord, 0.09, paint, tip_thickness=0.04)
        # Lit along the leading edge.
        body.wing((root[0], root[1], lead - 0.01), (tip[0], tip[1], tip_z - tip_chord / 2 - 0.01), 0.03, 0.03, 0.035, "TeamGlow", tip_thickness=0.03)
        nacelle(body, s * (tip_x + 0.02), -hy, tip_z - 0.75, tip_z + 0.75, 0.09, 0.2)
    body.mirror_x(wing)

    # A headlamp, and the guns either side of the nose.
    body.box((0, -0.045, -hz - 0.255), (0.04, 0.03, 0.01), "Light")
    gx, gy, gz = spec["gun"]["pivot"]
    barrel = spec["gun"]["barrel"]
    def gun(s):
        body.box((s * 0.2, gy, gz + 0.45), (0.1, 0.1, 0.5), "Dark", chamfer=0.02)
        body.cylinder((s * 0.2, gy, gz + 0.25), (s * 0.2, gy, gz - barrel), 0.025, "Dark", sides=6)
    body.mirror_x(gun)
    return body.to_object()


BUILDERS = {"gunship": gunship, "tank": tank, "buggy": buggy, "wasp": wasp}
