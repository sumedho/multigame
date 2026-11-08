"""The vehicles. Each is built around its collision box, seats and gun pivot from the game's specs
(passed in as `spec`, see crates/shared/examples/dump_specs.rs), so the model matches what the
game simulates.

Named nodes the game looks for:
- "Turret": rotates (yaw) about the gun pivot; "Barrel" (its child) pitches about the same point.
"""

from lib import V, Part, empty, rot_x, rot_z


def gunship(spec):
    """A twin-engine VTOL gunship: a slab-sided fuselage with a stepped cockpit, stub wings with
    engine pods and big lift vents, a chin cannon, a door-gunner step and a V-tail."""
    body = Part("Gunship")
    # Fuselage: nose (-Z) to the end of the cabin.
    body.loft(
        [
            (-3.55, 0, -0.22, 0.10, 0.10, 0.04),
            (-3.20, 0, -0.14, 0.42, 0.32, 0.14),
            (-2.40, 0, 0.02, 0.72, 0.58, 0.24),
            (-1.00, 0, 0.10, 0.96, 0.70, 0.30),
            (0.90, 0, 0.10, 1.00, 0.70, 0.30),
            (1.70, 0, 0.18, 0.78, 0.56, 0.24),
        ],
        "PaintGrey",
    )
    # Tail boom.
    body.loft(
        [
            (1.65, 0, 0.18, 0.50, 0.40, 0.15),
            (3.90, 0, 0.38, 0.22, 0.20, 0.07),
            (4.35, 0, 0.42, 0.14, 0.14, 0.04),
        ],
        "PaintGrey",
    )
    # Cockpit glazing over the pilot (whose eyes are ~1.6 m above their feet).
    body.loft(
        [
            (-2.75, 0, 0.42, 0.10, 0.04, 0.0),
            (-2.25, 0, 0.66, 0.52, 0.26, 0.16),
            (-1.25, 0, 0.84, 0.58, 0.28, 0.16),
            (-0.65, 0, 0.78, 0.46, 0.18, 0.10),
        ],
        "Glass",
    )
    # A spine fairing behind the canopy, with intakes.
    body.loft([(-0.7, 0, 0.88, 0.40, 0.12, 0.08), (1.4, 0, 0.92, 0.45, 0.14, 0.08), (2.2, 0, 0.62, 0.18, 0.06, 0.04)], "Trim")
    body.mirror_x(lambda s: body.box((s * 0.48, 0.9, -0.2), (0.22, 0.18, 0.5), "Dark", chamfer=0.04))
    # Panel lines around the fuselage.
    for z in (-2.0, -0.6, 1.2):
        body.loft([(z - 0.03, 0, 0.1, 1.02, 0.71, 0.31), (z + 0.03, 0, 0.1, 1.02, 0.71, 0.31)], "Trim", cap_start=False, cap_end=False)

    # Stub wings and engine pods, pods carrying big glowing lift vents underneath.
    def wing_and_pod(s):
        body.wing((s * 0.9, 0.42, 0.25), (s * 2.25, 0.5, 0.25), 1.7, 1.2, 0.2, "PaintGrey", sweep=0.15)
        body.box((s * 2.0, 0.62, 0.3), (0.3, 0.03, 0.9), "Hazard")
        x = s * 2.55
        body.loft(
            [
                (-0.95, x, 0.5, 0.26, 0.26, 0.0),
                (-0.75, x, 0.5, 0.42, 0.42, 0.0),
                (1.15, x, 0.5, 0.42, 0.42, 0.0),
                (1.45, x, 0.5, 0.30, 0.30, 0.0),
            ],
            "PaintGrey",
            sides=10,
        )
        body.cylinder((x, 0.5, -0.97), (x, 0.5, -0.99), 0.24, "Dark", sides=10)  # intake
        body.cylinder((x, 0.5, 1.45), (x, 0.5, 1.48), 0.27, "Glow", sides=10)  # exhaust
        body.box((x, 0.06, 0.25), (0.5, 0.04, 1.3), "Glow")  # lift vent
        body.box((x, 0.08, 0.25), (0.6, 0.06, 1.45), "Dark")
        body.box((x + s * 0.43, 0.5, -0.6), (0.04, 0.06, 0.08), "Light")
    body.mirror_x(wing_and_pod)

    # V-tail and a small stabiliser.
    body.mirror_x(lambda s: body.wing((s * 0.12, 0.5, 3.85), (s * 0.95, 1.35, 4.15), 0.9, 0.55, 0.08, "PaintGrey"))
    body.wing((-0.9, 0.42, 3.95), (0.9, 0.42, 3.95), 0.6, 0.6, 0.06, "PaintGrey")
    body.box((0, 0.42, 4.4), (0.08, 0.08, 0.08), "Light")

    # Landing skids, resting on the bottom of the collision box.
    def skid(s):
        x = s * 0.95
        body.box((x, -0.75, -0.25), (0.1, 0.08, 3.4), "Dark")
        for z in (-1.4, 0.9):
            body.box((x * 0.92, -0.66, z), (0.08, 0.22, 0.1), "Dark", xform=rot_z(s * 15))
    body.mirror_x(skid)

    # Door gunner: an open door on the right with a step to stand on and a grab rail.
    gx, gy, gz = spec["gunner"]
    body.box((1.0, 0.0, gz), (0.04, 1.1, 1.3), "Dark")
    body.box((gx - 0.1, gy - 0.04, gz), (0.7, 0.08, 1.1), "Trim")
    body.box((gx + 0.22, gy + 1.0, gz), (0.05, 0.05, 1.0), "Dark")

    obj = body.to_object()

    # Chin cannon: a ball turret under the nose with twin barrels.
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


def tank(spec):
    """A hover tank: a low, wide hull with a sloped glacis, armoured skirts over the hover pads, an
    angular turret with a long gun, and an engine deck at the back."""
    hx, hy, hz = spec["half"]
    body = Part("Tank")
    body.loft(
        [
            (-hz - 0.1, 0, -0.30, hx - 0.35, 0.30, 0.12),
            (-hz + 0.35, 0, 0.12, hx - 0.15, 0.72, 0.22),
            (-hz + 1.2, 0, 0.15, hx - 0.05, 0.75, 0.25),
            (hz - 0.35, 0, 0.15, hx - 0.05, 0.75, 0.25),
            (hz + 0.05, 0, 0.05, hx - 0.2, 0.62, 0.2),
        ],
        "PaintOlive",
    )
    # Armoured skirts, in three segments a side, with a hazard stripe at the front.
    def skirts(s):
        for z0, z1 in ((-hz + 0.2, -0.95), (-0.85, 0.95), (1.05, hz - 0.2)):
            body.box((s * (hx + 0.06), -0.3, (z0 + z1) / 2), (0.16, 0.85, z1 - z0), "Trim", chamfer=0.05)
        body.box((s * (hx + 0.15), -0.3, -hz + 0.45), (0.02, 0.5, 0.3), "Hazard")
    body.mirror_x(skirts)
    # Hover pad housings with glowing undersides.
    for px, py, pz in spec["pads"]:
        body.cylinder((px, py + 0.4, pz), (px, py - 0.02, pz), 0.55, "Dark", sides=10)
        body.cylinder((px, py - 0.02, pz), (px, py - 0.05, pz), 0.45, "Glow", sides=10)
    # Engine deck: grille slats and two glowing exhausts on the back face.
    for i in range(5):
        body.box((0, hy + 0.02, hz - 1.4 + i * 0.25), (2.2, 0.06, 0.12), "Dark")
    body.mirror_x(lambda s: body.box((s * 0.75, 0.15, hz + 0.06), (0.8, 0.3, 0.04), "Glow"))
    # Headlights, tow hooks, a hatch for the gunner (behind the turret) and its ring.
    body.mirror_x(lambda s: body.box((s * 1.15, 0.45, -hz + 0.3), (0.2, 0.1, 0.06), "Light"))
    body.mirror_x(lambda s: body.box((s * 0.7, -0.45, -hz - 0.1), (0.12, 0.12, 0.2), "Dark"))
    gx, gy, gz = spec["gunner"]
    body.cylinder((gx, hy - 0.02, gz), (gx, hy + 0.1, gz), 0.42, "Dark", sides=10)

    obj = body.to_object()

    gun = spec["gun"]
    px, py, pz = gun["pivot"]
    turret = Part("Turret")
    # Angular turret, front (-Z) sloped. It sits on the hull's roof and stops short of the hatch.
    bottom, top = hy - py, hy - py + 0.85
    mid = (bottom + top) / 2
    turret.loft(
        [
            (pz - 1.55, px, py + mid - 0.05, 0.75, 0.25, 0.10),
            (pz - 0.95, px, py + mid, 1.20, 0.42, 0.18),
            (pz + 0.65, px, py + mid, 1.25, 0.42, 0.18),
            (pz + 1.05, px, py + mid + 0.02, 1.05, 0.36, 0.14),
        ],
        "PaintOlive",
    )
    # Turret ring, commander's sight, sensor block, smoke launchers, rear stowage rack.
    turret.cylinder((px, py + bottom - 0.05, pz), (px, py + bottom + 0.05, pz), 1.05, "Dark", sides=12)
    turret.box((px - 0.55, py + top + 0.12, pz + 0.2), (0.4, 0.24, 0.45), "Trim", chamfer=0.05)
    turret.box((px - 0.55, py + top + 0.16, pz - 0.02), (0.3, 0.12, 0.02), "Glow")
    turret.box((px + 0.6, py + top + 0.05, pz - 0.2), (0.3, 0.1, 0.5), "Dark")
    turret.mirror_x(lambda s: [turret.cylinder((px + s * 1.05, py + mid + 0.15, pz - 0.6 + i * 0.18), (px + s * 1.3, py + mid + 0.28, pz - 0.6 + i * 0.18), 0.06, "Dark", sides=6) for i in range(3)])
    turret.box((px, py + mid, pz + 1.15), (1.6, 0.35, 0.25), "Dark")
    turret.box((px + 1.27, py + mid + 0.1, pz + 0.1), (0.02, 0.12, 0.9), "Glow")
    turret.box((px - 1.27, py + mid + 0.1, pz + 0.1), (0.02, 0.12, 0.9), "Glow")
    t_obj = turret.to_object(origin=gun["pivot"], parent=obj)

    barrel = Part("Barrel")
    length = gun["barrel"]
    # Mantlet, barrel with a fume extractor, and a boxy muzzle brake at the very end.
    barrel.box((px, py, pz - 1.55), (0.75, 0.5, 0.45), "PaintOlive", chamfer=0.08)
    barrel.cylinder((px, py, pz - 1.7), (px, py, pz - length + 0.2), 0.12, "Dark", sides=8)
    barrel.cylinder((px, py, pz - 2.5), (px, py, pz - 2.9), 0.17, "Dark", sides=8)
    barrel.box((px, py, pz - length + 0.12), (0.32, 0.26, 0.32), "Dark", chamfer=0.05)
    barrel.to_object(origin=gun["pivot"], parent=t_obj)
    return obj


def buggy(spec):
    """A two-seat hover buggy: an open tub on four pad pods, a roll cage, and a rear deck for a
    standing gunner."""
    hx, hy, hz = spec["half"]
    body = Part("Buggy")
    body.loft(
        [
            (-hz - 0.1, 0, -0.18, 0.75, 0.16, 0.08),
            (-hz + 0.45, 0, -0.05, 0.98, 0.28, 0.12),
            (hz - 0.3, 0, -0.05, 1.0, 0.28, 0.12),
            (hz + 0.05, 0, 0.0, 0.85, 0.24, 0.1),
        ],
        "PaintSand",
    )
    # Nose cowl and bumper, headlights.
    body.loft([(-hz - 0.05, 0, 0.16, 0.6, 0.06, 0.03), (-0.9, 0, 0.32, 0.85, 0.1, 0.05)], "PaintSand")
    body.box((0, -0.2, -hz - 0.15), (1.5, 0.16, 0.12), "Dark", chamfer=0.04)
    body.mirror_x(lambda s: body.box((s * 0.6, 0.2, -hz - 0.02), (0.22, 0.08, 0.05), "Light"))
    # Pad pods with fenders.
    for px, py, pz in spec["pads"]:
        s = 1 if px > 0 else -1
        body.loft([(pz - 0.42, px, py + 0.12, 0.22, 0.2, 0.06), (pz + 0.42, px, py + 0.12, 0.22, 0.2, 0.06)], "Dark")
        body.cylinder((px, py - 0.08, pz), (px, py - 0.1, pz), 0.26, "Glow", sides=10)
        body.box((px + s * 0.02, py + 0.42, pz), (0.36, 0.06, 1.0), "PaintSand", chamfer=0.02)
    # Seats: the driver's (left) and a passenger's.
    dx, dy, dz = spec["driver"]
    for x in (dx, -dx):
        body.box((x, 0.12, dz + 0.1), (0.5, 0.12, 0.5), "Fabric")
        body.box((x, 0.45, dz + 0.4), (0.5, 0.6, 0.12), "Fabric", xform=rot_x(-12))
    # Dash with a glowing display, and a steering yoke.
    body.box((0, 0.35, -0.95), (1.8, 0.2, 0.25), "Dark")
    body.box((dx, 0.47, -0.9), (0.3, 0.04, 0.12), "Glow")
    body.box((dx, 0.5, -0.7), (0.36, 0.06, 0.06), "Rubber")
    # Roll cage.
    for s in (-1, 1):
        body.cylinder((s * 0.95, 0.25, -0.95), (s * 0.85, 1.25, 0.0), 0.05, "Dark", sides=6)
        body.cylinder((s * 0.85, 1.25, 0.0), (s * 0.9, 0.25, 0.55), 0.05, "Dark", sides=6)
    body.cylinder((-0.85, 1.25, 0.0), (0.85, 1.25, 0.0), 0.05, "Dark", sides=6)
    body.cylinder((-0.95, 0.25, -0.95), (0.95, 0.25, -0.95), 0.05, "Dark", sides=6)
    # Rear deck for the gunner, a grab rail, and spare energy cells.
    gx, gy, gz = spec["gunner"]
    body.box((0, gy - 0.03, gz), (1.6, 0.06, 1.1), "Trim")
    body.cylinder((-0.7, gy + 1.0, gz + 0.5), (0.7, gy + 1.0, gz + 0.5), 0.04, "Dark", sides=6)
    body.mirror_x(lambda s: body.cylinder((s * 0.7, gy, gz + 0.5), (s * 0.7, gy + 1.0, gz + 0.5), 0.04, "Dark", sides=6))
    body.mirror_x(lambda s: body.box((s * 0.6, 0.15, hz + 0.08), (0.25, 0.25, 0.14), "Glow"))
    body.box((0.75, 1.6, 0.6), (0.02, 0.9, 0.02), "Dark")  # antenna
    return body.to_object()


def wasp(spec):
    """The Wasp: a single-seat flying bike. A slim amber body tapering to a sharp nose, slung
    between a front and a rear pair of hover pods, with a saddle, handlebars behind a little
    windscreen, stub wings with glowing tips, a tail fin, and a rapid-fire gun under the nose."""
    hx, hy, hz = spec["half"]
    body = Part("Wasp")
    body.loft(
        [
            (-hz - 0.15, 0, -0.02, 0.06, 0.05, 0.02),
            (-hz + 0.35, 0, 0.04, 0.26, 0.2, 0.06),
            (-0.3, 0, 0.1, 0.42, 0.3, 0.1),
            (0.6, 0, 0.12, 0.4, 0.28, 0.1),
            (hz, 0, 0.16, 0.24, 0.2, 0.06),
        ],
        "PaintWasp",
    )
    # Dark stripes round the body.
    for z in (-0.75, 0.25, 0.95):
        body.box((0, 0.1, z), (0.85, 0.61, 0.05), "Dark", chamfer=0.02)
    # Hover pods: two pairs, each a dark nacelle with a glowing disc underneath.
    for z in (-0.85, 0.95):
        for s in (-1, 1):
            x = s * (hx - 0.05)
            body.loft([(z - 0.32, x, -0.22, 0.13, 0.12, 0.04), (z + 0.32, x, -0.22, 0.13, 0.12, 0.04)], "Dark")
            body.cylinder((x, -0.36, z), (x, -0.38, z), 0.17, "Glow", sides=10)
            body.box(((x + s * 0.0) * 0.5, -0.12, z), (abs(x), 0.06, 0.12), "Trim")  # strut
    # Saddle where the rider sits, footrests, handlebars and a windscreen.
    dx, dy, dz = spec["driver"]
    body.box((0, 0.42, dz + 0.15), (0.32, 0.1, 0.75), "Fabric", chamfer=0.03)
    body.mirror_x(lambda s: body.box((s * 0.36, -0.05, dz - 0.15), (0.14, 0.04, 0.3), "Trim"))
    body.cylinder((0, 0.32, -0.42), (0, 0.55, -0.36), 0.04, "Dark", sides=6)  # stem
    body.cylinder((-0.34, 0.55, -0.36), (0.34, 0.55, -0.36), 0.025, "Dark", sides=6)
    body.mirror_x(lambda s: body.box((s * 0.36, 0.55, -0.36), (0.06, 0.06, 0.14), "Rubber"))
    body.box((0, 0.48, -0.66), (0.42, 0.24, 0.02), "Glass", xform=rot_x(-40))
    body.box((0, 0.38, -0.52), (0.2, 0.04, 0.14), "Glow")  # dash
    # Stub wings with glowing tips, and a tail fin.
    body.mirror_x(lambda s: body.wing((s * 0.35, 0.05, 0.4), (s * (hx + 0.45), 0.0, 0.7), 0.6, 0.3, 0.05, "PaintWasp", sweep=0.25))
    body.mirror_x(lambda s: body.box((s * (hx + 0.45), 0.0, 0.75), (0.04, 0.05, 0.3), "Glow"))
    body.box((0, 0.5, hz - 0.1), (0.05, 0.45, 0.42), "PaintWasp", chamfer=0.01, xform=rot_x(30))
    # Exhaust glow at the tail, a headlamp, and the gun under the nose.
    body.box((0, 0.16, hz + 0.02), (0.3, 0.16, 0.04), "Glow")
    body.box((0, 0.12, -hz - 0.05), (0.12, 0.05, 0.03), "Light")
    gx, gy, gz = spec["gun"]["pivot"]
    barrel = spec["gun"]["barrel"]
    body.box((gx, gy, gz + 0.15), (0.14, 0.12, 0.3), "Dark", chamfer=0.02)
    body.mirror_x(lambda s: body.cylinder((s * 0.035, gy, gz), (s * 0.035, gy, gz - barrel - 0.05), 0.022, "Dark", sides=6))
    return body.to_object()


BUILDERS = {"gunship": gunship, "tank": tank, "buggy": buggy, "wasp": wasp}
