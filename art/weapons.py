"""The guns (and the engineer's launcher): one model each, used both as the first-person viewmodel and in third-person hands.

Origin: the middle of the receiver, where the hand grips it. Forward is -Z. A "Muzzle" node marks
the end of the barrel (shots and muzzle flashes start there).
"""

from lib import Part, empty, rot_x


def _common(part, length_front, length_back, height=0.11, width=0.075):
    """Receiver, grip, rail and an energy-cell magazine. Returns nothing."""
    part.box((0, 0, (length_back - length_front) / 2), (width, height, length_front + length_back), "Dark", chamfer=0.015)
    part.box((0, -0.11, 0.06), (0.05, 0.13, 0.06), "Rubber", xform=rot_x(-15))  # pistol grip
    part.box((0, height / 2 + 0.012, -0.05), (0.03, 0.02, 0.24), "Trim")  # rail
    part.box((0, -0.095, -0.08), (0.055, 0.1, 0.07), "Trim")  # magazine well
    part.box((0, -0.15, -0.08), (0.045, 0.04, 0.06), "Glow")  # energy cell
    part.box((width / 2 + 0.002, 0.01, -0.02), (0.004, 0.02, 0.2), "Glow")  # status strip


def rifle():
    p = Part("Rifle")
    _common(p, 0.3, 0.22)
    p.box((0, 0.0, -0.36), (0.065, 0.085, 0.14), "Trim", chamfer=0.015)  # handguard
    p.cylinder((0, 0.01, -0.43), (0, 0.01, -0.56), 0.017, "Dark", sides=8)
    p.box((0, 0.0, 0.3), (0.05, 0.12, 0.14), "Rubber", chamfer=0.01)  # stock pad
    # Reflex sight: an open frame you look through (the game draws the dot). Sight line y = 0.09.
    p.box((0, 0.069, -0.06), (0.042, 0.01, 0.08), "Dark")  # base
    p.mirror_x(lambda s: p.box((s * 0.019, 0.09, -0.07), (0.005, 0.034, 0.05), "Dark"))  # sides
    p.box((0, 0.108, -0.07), (0.043, 0.005, 0.05), "Dark")  # top
    p.box((0.0215, 0.09, -0.07), (0.001, 0.02, 0.02), "Glow")  # brightness dial
    obj = p.to_object()
    empty("Muzzle", (0, 0.01, -0.56), parent=obj)
    return obj


def carbine():
    p = Part("Carbine")
    _common(p, 0.22, 0.16, height=0.1)
    p.box((0, -0.01, -0.28), (0.06, 0.07, 0.1), "Trim", chamfer=0.012)
    p.box((0, -0.09, -0.27), (0.035, 0.1, 0.035), "Rubber")  # foregrip
    p.cylinder((0, 0.0, -0.33), (0, 0.0, -0.44), 0.016, "Dark", sides=8)
    p.box((0, -0.01, 0.22), (0.03, 0.09, 0.08), "Trim")  # folding stock
    # Iron sights on the rail: a rear aperture (two ears) and a front post. Sight line y = 0.085.
    p.mirror_x(lambda s: p.box((s * 0.008, 0.08, 0.0), (0.005, 0.02, 0.012), "Dark"))
    p.box((0, 0.07, -0.25), (0.012, 0.012, 0.012), "Dark")
    p.box((0, 0.081, -0.25), (0.003, 0.01, 0.004), "Glow")  # glowing front post
    obj = p.to_object()
    empty("Muzzle", (0, 0.0, -0.44), parent=obj)
    return obj


def marksman():
    p = Part("Marksman")
    _common(p, 0.36, 0.28, height=0.115)
    p.box((0, 0.0, -0.45), (0.06, 0.08, 0.2), "Trim", chamfer=0.012)
    p.cylinder((0, 0.01, -0.55), (0, 0.01, -0.82), 0.016, "Dark", sides=8)
    p.box((0, 0.01, -0.8), (0.04, 0.04, 0.05), "Dark")  # muzzle brake
    p.box((0, -0.005, 0.36), (0.06, 0.14, 0.16), "Rubber", chamfer=0.012)
    p.box((0, 0.065, 0.28), (0.04, 0.03, 0.12), "Rubber")  # cheek rest
    # Scope.
    p.cylinder((0, 0.105, 0.07), (0, 0.105, -0.2), 0.028, "Dark", sides=8)
    p.cylinder((0, 0.105, -0.2), (0, 0.105, -0.25), 0.036, "Dark", sides=8)
    p.cylinder((0, 0.105, -0.251), (0, 0.105, -0.254), 0.03, "Glow", sides=8)
    obj = p.to_object()
    empty("Muzzle", (0, 0.01, -0.84), parent=obj)
    return obj


def launcher():
    """The engineer's guided launcher: a shoulder tube over a pistol grip, with a guidance optic
    on top (sight line y = 0.175) and a glowing seeker ring round the muzzle."""
    p = Part("Launcher")
    y = 0.06  # tube axis
    p.cylinder((0, y, 0.44), (0, y, -0.62), 0.072, "Trim", sides=10)
    p.cylinder((0, y, 0.46), (0, y, 0.36), 0.088, "Dark", sides=10)  # flared back
    p.cylinder((0, y, -0.5), (0, y, -0.64), 0.084, "Dark", sides=10)  # muzzle collar
    p.cylinder((0, y, -0.64), (0, y, -0.645), 0.07, "Glow", sides=10)  # seeker ring
    p.cylinder((0, y, -0.38), (0, y, -0.42), 0.075, "Hazard", sides=10)  # warning band
    p.box((0.074, y, -0.05), (0.004, 0.02, 0.5), "Glow")  # status strip
    p.box((0, -0.07, 0.02), (0.05, 0.14, 0.06), "Rubber", xform=rot_x(-12))  # pistol grip
    p.box((0, -0.035, -0.06), (0.04, 0.03, 0.12), "Dark")  # trigger housing
    p.box((0, -0.07, -0.3), (0.04, 0.11, 0.045), "Rubber")  # foregrip
    p.box((0, 0.0, 0.25), (0.06, 0.08, 0.12), "Rubber", chamfer=0.01)  # shoulder pad
    # Guidance optic on a riser.
    p.box((0, 0.14, -0.06), (0.03, 0.03, 0.06), "Dark")
    p.box((0, 0.175, -0.06), (0.06, 0.05, 0.16), "Dark", chamfer=0.01)
    p.box((0, 0.175, -0.141), (0.045, 0.035, 0.003), "Glow")  # front lens
    obj = p.to_object()
    empty("Muzzle", (0, y, -0.645), parent=obj)
    return obj


def smg():
    """The recon's submachine gun: stubby, with a vented barrel shroud, a long energy cell, a
    foregrip and a wire stock. Iron sights, sight line y = 0.08."""
    p = Part("Smg")
    _common(p, 0.16, 0.1, height=0.095, width=0.07)
    p.box((0, -0.005, -0.23), (0.062, 0.07, 0.14), "Trim", chamfer=0.01)  # barrel shroud
    for z in (-0.19, -0.23, -0.27):
        p.mirror_x(lambda s, z=z: p.box((s * 0.0315, 0.0, z), (0.002, 0.03, 0.018), "Glow"))  # vents
    p.cylinder((0, 0.0, -0.3), (0, 0.0, -0.36), 0.015, "Dark", sides=8)
    p.box((0, -0.085, -0.2), (0.032, 0.09, 0.032), "Rubber")  # foregrip
    p.box((0, -0.19, -0.08), (0.045, 0.07, 0.055), "Glow")  # long energy cell
    # Wire stock: two rails and a butt plate.
    p.mirror_x(lambda s: p.box((s * 0.022, 0.0, 0.17), (0.008, 0.012, 0.16), "Dark"))
    p.box((0, -0.02, 0.25), (0.05, 0.09, 0.012), "Rubber")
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
    p = Part("GrenadeLauncher")
    _common(p, 0.3, 0.22)
    p.box((0, 0.0, -0.36), (0.065, 0.085, 0.14), "Trim", chamfer=0.015)  # handguard
    p.cylinder((0, 0.01, -0.43), (0, 0.01, -0.58), 0.017, "Dark", sides=8)  # rifle barrel
    p.box((0, 0.0, 0.3), (0.05, 0.12, 0.14), "Rubber", chamfer=0.01)  # stock pad
    # The launcher: a tube under the barrel, a ring at its muzzle, a band, and the breech and
    # trigger housing behind it, in front of the magazine.
    y = -0.07
    p.cylinder((0, y, -0.14), (0, y, -0.5), 0.04, "Trim", sides=10)
    p.cylinder((0, y, -0.48), (0, y, -0.51), 0.045, "Dark", sides=10)
    p.cylinder((0, y, -0.51), (0, y, -0.513), 0.034, "Glow", sides=10)
    p.cylinder((0, y, -0.3), (0, y, -0.33), 0.043, "Hazard", sides=10)
    p.box((0, y + 0.005, -0.15), (0.06, 0.07, 0.06), "Dark", chamfer=0.01)  # breech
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
