"""Shared modelling helpers for the game's models.

Everything here works in *game* coordinates: metres, +Y up, forward is -Z (Bevy's convention),
right is +X. `to_blender` converts to Blender's Z-up space; the glTF exporter (with +Y up)
converts back, so a model built here lands in the game exactly where its numbers say.

Style (see art/README.md): grounded near-future military hardware. Chamfered hard-surface shapes
with flat faces and soft bevelled edges, a small muted palette, cyan glow accents. No textures:
colour, the darkening of crevices and the wear on edges are all baked into vertex colours (see
`Part.to_object`), over a handful of materials.
"""

import math

import bmesh
import bpy
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

# ---------------------------------------------------------------------------------------------
# Palette
# ---------------------------------------------------------------------------------------------

# Surfaces that only differ in colour share a material (their colour goes in the vertices), so a
# model is drawn in few pieces: (roughness, metallic) of each finish.
FINISHES = {
    "Painted": (0.62, 0.1),
    "Metal": (0.42, 0.6),
    "Matte": (0.9, 0.0),
}

# name: (base colour sRGB, finish, how much its edges are worn: 0 to 1)
SURFACES = {
    "PaintGraphite": ((0.19, 0.23, 0.28), "Painted", 0.7),  # tank, gunship
    "PaintSlate": ((0.23, 0.31, 0.38), "Painted", 0.6),  # buggy, Wasp
    "PanelGraphite": ((0.29, 0.335, 0.385), "Painted", 0.7),  # armour plates over each paint
    "PanelSlate": ((0.32, 0.41, 0.48), "Painted", 0.6),
    "Trim": ((0.27, 0.29, 0.32), "Painted", 0.6),  # secondary panels
    "Dark": ((0.11, 0.12, 0.13), "Metal", 0.5),  # metal, guns, intakes
    "Rubber": ((0.07, 0.07, 0.08), "Matte", 0.25),
    "Hazard": ((0.85, 0.58, 0.10), "Painted", 0.3),  # warning stripes
    # Guns: bare machined metal for receivers and barrels, a matt polymer for furniture, and
    # painted cover panels.
    "GunMetal": ((0.21, 0.23, 0.26), "Metal", 0.8),
    "Polymer": ((0.10, 0.105, 0.115), "Matte", 0.4),
    "GunPanel": ((0.36, 0.39, 0.42), "Painted", 0.6),
    "GunOlive": ((0.25, 0.29, 0.20), "Painted", 0.6),
    "Brass": ((0.72, 0.55, 0.22), "Metal", 0.4),
    # Soldiers: armour plate, and each class's cloth and kit.
    "Armor": ((0.24, 0.27, 0.31), "Painted", 0.7),
    "ArmorLight": ((0.38, 0.41, 0.44), "Painted", 0.5),
    "White": ((0.80, 0.81, 0.80), "Painted", 0.1),
    "Fabric": ((0.21, 0.23, 0.27), "Matte", 0.2),
    "Canvas": ((0.40, 0.33, 0.22), "Matte", 0.2),
    "Olive": ((0.23, 0.26, 0.18), "Matte", 0.2),
    "Strap": ((0.20, 0.16, 0.12), "Matte", 0.3),
    "Glove": ((0.13, 0.13, 0.14), "Matte", 0.3),
}

# Cloth and rubber: no hard edges to catch the light, so no bevels (which saves triangles).
SOFT = ("Fabric", "Canvas", "Olive", "Strap", "Rubber", "Glove")

# Materials the game recolours, or that glow or shine in their own way:
# name: (base colour sRGB, roughness, metallic, emission strength)
MATERIALS = {
    "Glass": ((0.10, 0.16, 0.20), 0.08, 0.6, 0.0),
    "Hot": ((1.0, 0.36, 0.08), 0.6, 0.0, 1.4),  # exhausts
    "Canopy": ((0.16, 0.27, 0.32), 0.05, 0.0, 0.0),  # see-through (see `CLEAR`)
    "Glow": ((0.25, 0.90, 1.00), 0.4, 0.0, 6.0),  # engines, hover pads, energy cells
    "Light": ((1.00, 0.85, 0.55), 0.4, 0.0, 4.0),  # lamps
    "Alert": ((1.00, 0.28, 0.06), 0.4, 0.0, 6.0),  # live explosives
    "Heal": ((0.25, 1.00, 0.45), 0.4, 0.0, 4.0),  # health
    "Ammo": ((1.00, 0.72, 0.18), 0.4, 0.0, 2.5),  # energy cells
    # "Team" pieces are recoloured in the game to the team colour: a player's plates, and the
    # light lines of the tank and buggy (which take their crew's colour).
    "Team": ((0.80, 0.80, 0.80), 0.6, 0.1, 0.0),
    "TeamGlow": ((0.90, 0.90, 0.90), 0.4, 0.0, 3.0),
    "Visor": ((0.30, 0.90, 1.00), 0.15, 0.0, 3.0),
}


# How solid the see-through materials are.
CLEAR = {"Canopy": 0.32}


def srgb_to_linear(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def finish_of(name):
    """The material a palette entry is drawn with."""
    return SURFACES[name][1] if name in SURFACES else name


def material(name):
    """The Blender material called `name` (one of MATERIALS or FINISHES)."""
    mat = bpy.data.materials.get(name)
    if mat:
        return mat
    if name in FINISHES:
        colour, emit = (1.0, 1.0, 1.0), 0.0
        rough, metal = FINISHES[name]
    else:
        colour, rough, metal, emit = MATERIALS[name]
    mat = bpy.data.materials.new(name)
    if mat.node_tree is None:
        mat.use_nodes = True
    bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    lin = tuple(srgb_to_linear(c) for c in colour) + (1.0,)
    bsdf.inputs["Base Color"].default_value = lin
    bsdf.inputs["Roughness"].default_value = rough
    bsdf.inputs["Metallic"].default_value = metal
    if name in CLEAR:
        bsdf.inputs["Alpha"].default_value = CLEAR[name]
        mat.surface_render_method = "BLENDED"
    if emit > 0:
        bsdf.inputs["Emission Color"].default_value = lin
        bsdf.inputs["Emission Strength"].default_value = emit
    return mat


# ---------------------------------------------------------------------------------------------
# Coordinates
# ---------------------------------------------------------------------------------------------


def to_blender(p):
    """Game (x, y up, z back) -> Blender (x, y forward, z up)."""
    return Vector((p[0], -p[2], p[1]))


def V(x, y, z):
    return Vector((x, y, z))


def rot_x(deg):
    return Matrix.Rotation(math.radians(deg), 3, "X")


def rot_y(deg):
    return Matrix.Rotation(math.radians(deg), 3, "Y")


def rot_z(deg):
    return Matrix.Rotation(math.radians(deg), 3, "Z")


# ---------------------------------------------------------------------------------------------
# Mesh building
# ---------------------------------------------------------------------------------------------


# Edges sharper than this (degrees) are bevelled. The 45 degree corners of chamfered shapes aren't.
BEVEL_ANGLE = 50


class Part:
    """Accumulates polygons (in game coordinates) for one object, with a palette entry per face.
    Each primitive is a shell of its own. `to_object` bevels and shades them and makes the
    Blender object.

    `bevel` is the width of the bevels (m; thin pieces get less), `ao` how far away something
    still darkens a surface, and `grid` how finely big faces are cut up to hold that shading."""

    def __init__(self, name, bevel=0.012, ao=0.35, grid=0.7):
        self.name = name
        self.bevel, self.ao, self.grid = bevel, ao, grid
        self.shells = []  # each a list of (points, palette entry)

    def poly(self, pts, mat):
        """A loose polygon: a shell of its own."""
        self.shells.append([([Vector(p) for p in pts], mat)])

    def ring_strip(self, rings, mat, cap_start=True, cap_end=True):
        """Connect rings of equal length (lists of points) with quads; optionally cap the ends."""
        n = len(rings[0])
        shell = []
        for a, b in zip(rings, rings[1:]):
            for i in range(n):
                j = (i + 1) % n
                shell.append(([a[i], a[j], b[j], b[i]], mat))
        if cap_start:
            shell.append((list(reversed(rings[0])), mat))
        if cap_end:
            shell.append((list(rings[-1]), mat))
        self.shells.append(shell)

    # -- primitives ---------------------------------------------------------------------------

    def box(self, center, size, mat, chamfer=0.0, xform=None, pivot=None):
        """An axis-aligned box (optionally with its long edges along Z chamfered), then
        optionally transformed by the 3x3 `xform` about `pivot` (default: its centre)."""
        cx, cy, cz = center
        sx, sy, sz = (s / 2 for s in size)
        rings = [rect_ring(cx, cy, cz - sz, sx, sy, chamfer), rect_ring(cx, cy, cz + sz, sx, sy, chamfer)]
        if xform is not None:
            p = Vector(pivot if pivot is not None else center)
            rings = [[p + xform @ (q - p) for q in r] for r in rings]
        self.ring_strip(rings, mat)

    def loft(self, sections, mat, sides=None, cap_start=True, cap_end=True):
        """A hull lofted along Z through sections (z, cx, cy, half_w, half_h, chamfer). With
        `sides`, sections are ellipses with that many sides instead of chamfered rectangles."""
        rings = []
        for z, cx, cy, hw, hh, ch in sections:
            if sides:
                rings.append(ellipse_ring(cx, cy, z, hw, hh, sides))
            else:
                rings.append(rect_ring(cx, cy, z, hw, hh, ch))
        self.ring_strip(rings, mat, cap_start, cap_end)

    def loft_y(self, sections, mat):
        """A shape lofted upwards through chamfered sections (y, cx, cz, half_w, half_d, chamfer):
        limbs, torsos, helmets."""
        rings = []
        for y, cx, cz, hw, hd, ch in sections:
            rings.append([V(p.x, y, p.y) for p in rect_ring(cx, cz, 0.0, hw, hd, ch)])
        self.ring_strip(rings, mat)

    def limb(self, points, mat, up=(0, 1, 0), chamfer=0.35):
        """A chamfered bar through points (position, half_w, half_h), in any direction: fingers,
        arms, struts. `up` says which way its height goes."""
        at = [Vector(p) for p, _, _ in points]
        rings = []
        for i, (_, hw, hh) in enumerate(points):
            d = (at[min(i + 1, len(at) - 1)] - at[max(i - 1, 0)]).normalized()
            side = d.cross(Vector(up)).normalized()
            top = side.cross(d)
            rings.append([at[i] + side * p.x + top * p.y for p in rect_ring(0, 0, 0, hw, hh, chamfer * min(hw, hh))])
        self.ring_strip(rings, mat)

    def ball(self, center, radius, mat, sides=8):
        """A low-poly ball (a joint)."""
        cx, cy, cz = center
        rings = []
        for k in range(1, 4):
            t = math.pi * k / 4
            r, y = radius * math.sin(t), cy - radius * math.cos(t)
            rings.append([V(cx + r * math.cos(u), y, cz + r * math.sin(u)) for u in (2 * math.pi * (i + 0.5) / sides for i in range(sides))])
        self.ring_strip(rings, mat)

    def hull(self, sections, mat, cx=0.0, cap_start=True, cap_end=True):
        """A hull lofted along Z through sections (z, profile), symmetric about x = cx. A profile
        is the right-hand half of the cross-section, bottom to top, as (x offset, y) points (the
        same number in every section): e.g. bottom edge, shoulder, deck edge for a faceted wedge."""
        rings = []
        for z, profile in sections:
            right = [V(cx + x, y, z) for x, y in profile]
            left = [V(cx - x, y, z) for x, y in reversed(profile)]
            rings.append(right + left)
        self.ring_strip(rings, mat, cap_start, cap_end)

    def strip(self, points, half_w, half_h, mat):
        """A thin bar following a line of points that runs mostly along Z: light lines along a
        hull's edges."""
        rings = [rect_ring(x, y, z, half_w, half_h, 0.0) for x, y, z in points]
        self.ring_strip(rings, mat)

    def cylinder(self, a, b, radius, mat, sides=8, radius_b=None):
        """A cylinder (or cone, with radius_b) from point a to point b."""
        a, b = Vector(a), Vector(b)
        axis = (b - a).normalized()
        helper = Vector((0, 1, 0)) if abs(axis.y) < 0.9 else Vector((1, 0, 0))
        u = axis.cross(helper).normalized()
        w = axis.cross(u)
        rb = radius if radius_b is None else radius_b

        def ring(c, r):
            return [c + (u * math.cos(t) + w * math.sin(t)) * r for t in (2 * math.pi * i / sides for i in range(sides))]

        self.ring_strip([ring(a, radius), ring(b, rb)], mat)

    def tube(self, a, b, outer, inner, mat, sides=10, outer_b=None, inner_b=None):
        """An open pipe from a to b with walls: muzzles, nozzles, eyecups. It can flare towards b."""
        a, b = Vector(a), Vector(b)
        axis = (b - a).normalized()
        helper = Vector((0, 1, 0)) if abs(axis.y) < 0.9 else Vector((1, 0, 0))
        u = axis.cross(helper).normalized()
        w = axis.cross(u)
        ring = lambda c, r: [c + (u * math.cos(t) + w * math.sin(t)) * r for t in (2 * math.pi * i / sides for i in range(sides))]
        out_b, in_b = outer_b or outer, inner_b or inner
        self.ring_strip([ring(a, outer), ring(b, out_b), ring(b, in_b), ring(a, inner), ring(a, outer)], mat, cap_start=False, cap_end=False)

    def wing(self, root, tip, root_chord, tip_chord, thickness, mat, sweep=0.0, tip_thickness=None):
        """A tapered flat slab from `root` to `tip` (centres of the leading/trailing midline),
        chord along Z. `sweep` pushes the tip back (+Z)."""
        rt = thickness / 2
        tt = (tip_thickness if tip_thickness is not None else thickness * 0.6) / 2
        r, t = Vector(root), Vector(tip) + Vector((0, 0, sweep))
        rc, tc = root_chord / 2, tip_chord / 2
        ring_r = [r + V(0, rt, -rc), r + V(0, rt, rc), r + V(0, -rt, rc), r + V(0, -rt, -rc)]
        ring_t = [t + V(0, tt, -tc), t + V(0, tt, tc), t + V(0, -tt, tc), t + V(0, -tt, -tc)]
        self.ring_strip([ring_r, ring_t], mat)

    def mirror_x(self, fn):
        """Call fn(sign) for sign in (-1, 1): build symmetric pairs."""
        for s in (-1, 1):
            fn(s)

    def reshape(self, about, scale, shift=(0, 0, 0)):
        """Scale everything built so far about a point, then move it."""
        c, d = Vector(about), Vector(shift)
        self.shells = [
            [([Vector(c[i] + (p[i] - c[i]) * scale[i] + d[i] for i in range(3)) for p in pts], m) for pts, m in shell]
            for shell in self.shells
        ]

    # -- output ---------------------------------------------------------------------------------

    def to_object(self, origin=(0, 0, 0), parent=None):
        """Create the Blender object. Its origin is `origin` (game coords) and vertices are stored
        relative to it.

        Every sharp edge gets a narrow bevel. Faces keep their flat shading and the bevels blend
        from one face's to the next, so edges catch the light without the facets going soft. The
        vertex colours hold each surface's colour, lighter along worn edges, darkened where other
        pieces close it in."""
        o = Vector(origin)
        faces = []  # (points, normals, palette entry, is a bevel)
        for shell in self.shells:
            faces += self._finish_shell(shell)

        # What can shade what: everything in this part.
        soup, tris = [], []
        for pts, _, _, _ in faces:
            tris.append(tuple(range(len(soup), len(soup) + len(pts))))
            soup.extend(pts)
        tree = BVHTree.FromPolygons(soup, tris)

        mesh = bpy.data.meshes.new(self.name)
        slots = []
        for _, _, m, _ in faces:
            if finish_of(m) not in slots:
                slots.append(finish_of(m))
        mesh.from_pydata([tuple(to_blender(v - o)) for v in soup], [], tris)
        for name in slots:
            mesh.materials.append(material(name))
        normals, colours, cache = [], [], {}
        for poly, (pts, ns, m, bevel) in zip(mesh.polygons, faces):
            poly.material_index = slots.index(finish_of(m))
            poly.use_smooth = True
            base, wear = (1.0, 1.0, 1.0), 0.0
            if m in SURFACES:
                base, wear = tuple(srgb_to_linear(c) for c in SURFACES[m][0]), SURFACES[m][2]
            shaded = m in SURFACES or m == "Team"
            centre = sum(pts, Vector()) / len(pts)
            for p, n in zip(pts, ns):
                k = 1.0
                if shaded:
                    key = tuple(round(c, 5) for c in (*p, *n))
                    if key not in cache:
                        # From just inside the face, so a neighbour that only touches its edge
                        # doesn't count as covering it.
                        cache[key] = openness(tree, p.lerp(centre, 0.04) + n * self.ao * 0.01, n, self.ao)
                    k = cache[key]
                lift = 1.0 + wear * 0.9 if bevel else 1.0
                c = [min(1.0, (b * lift + (0.02 * wear if bevel else 0.0)) * k) for b in base]
                colours.extend((*c, 1.0))
                normals.append(tuple(to_blender(n)))
        layer = mesh.color_attributes.new("Color", "FLOAT_COLOR", "CORNER")
        layer.data.foreach_set("color", colours)
        mesh.color_attributes.active_color = layer
        mesh.normals_split_custom_set(normals)
        mesh.update()
        obj = bpy.data.objects.new(self.name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        obj.location = to_blender(o)
        if parent is not None:
            obj.parent = parent
            obj.location = to_blender(o) - parent_world_location(parent)
        return obj

    def _finish_shell(self, shell):
        """One primitive, cut up, bevelled and with its normals: a list of (points, normals,
        palette entry, is a bevel)."""
        bm = bmesh.new()
        names = []
        for pts, m in shell:
            if m not in names:
                names.append(m)
            bm.faces.new([bm.verts.new(p) for p in pts]).material_index = names.index(m)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)
        bmesh.ops.dissolve_degenerate(bm, dist=1e-5, edges=bm.edges)
        # Make all normals point outwards, whatever order the points were given in.
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        lit = any(m in SURFACES or m in ("Team", "Glass") for m in names)
        lo = Vector([min(v.co[i] for v in bm.verts) for i in range(3)])
        hi = Vector([max(v.co[i] for v in bm.verts) for i in range(3)])
        size = hi - lo
        bevelled = set()
        if lit:
            for axis in range(3):
                n = int(size[axis] / self.grid)
                for i in range(1, n + 1):
                    at, normal = lo.copy(), Vector((0, 0, 0))
                    at[axis], normal[axis] = lo[axis] + size[axis] * i / (n + 1), 1.0
                    bmesh.ops.bisect_plane(bm, geom=[*bm.verts, *bm.edges, *bm.faces], dist=1e-5, plane_co=at, plane_no=normal)
            width = min(self.bevel, min(size) * 0.2)
            if all(m in SOFT for m in names):
                width = 0.0
            edges = [e for e in bm.edges if e.is_manifold and math.degrees(e.calc_face_angle(0.0)) > BEVEL_ANGLE]
            if edges and width > self.bevel * 0.25:
                made = bmesh.ops.bevel(bm, geom=edges, offset=width, offset_type="WIDTH", segments=1, profile=0.5, affect="EDGES", clamp_overlap=True, material=-1)
                bevelled = set(made["faces"])
        bm.normal_update()
        out = []
        for f in bm.faces:
            if f.calc_area() < 1e-10:
                continue
            ns = []
            for v in f.verts:
                n = f.normal
                if f in bevelled:
                    flat = [g for g in v.link_faces if g not in bevelled]
                    if flat:
                        n = max(flat, key=lambda g: g.calc_area()).normal
                ns.append(n.copy())
            out.append(([v.co.copy() for v in f.verts], ns, names[f.material_index], f in bevelled))
        bm.free()
        return out


def _hemisphere(count=32):
    """Directions spread over the upper (+Z) hemisphere, more of them towards the top."""
    out = []
    for i in range(count):
        r, a = math.sqrt((i + 0.5) / count), i * 2.39996
        out.append(Vector((r * math.cos(a), r * math.sin(a), math.sqrt(1.0 - r * r))))
    return out


_RAYS = _hemisphere()


def openness(tree, at, normal, reach):
    """How open to the sky the point is, 1 (nothing within `reach`) down to 0.35 (closed in)."""
    turn = Vector((0, 0, 1)).rotation_difference(normal)
    shut = 0.0
    for ray in _RAYS:
        _, _, _, dist = tree.ray_cast(at, turn @ ray, reach)
        if dist is not None:
            shut += 1.0 - 0.6 * dist / reach
    return max(0.35, 1.0 - 0.85 * shut / len(_RAYS))


def parent_world_location(obj):
    loc = Vector((0, 0, 0))
    while obj is not None:
        loc += obj.location
        obj = obj.parent
    return loc


def empty(name, at, parent=None):
    """A named point (exported as a glTF node) the game looks up, e.g. "Muzzle"."""
    e = bpy.data.objects.new(name, None)
    e.empty_display_size = 0.1
    bpy.context.scene.collection.objects.link(e)
    e.location = to_blender(Vector(at))
    if parent is not None:
        e.parent = parent
        e.location = to_blender(Vector(at)) - parent_world_location(parent)
    return e


def rect_ring(cx, cy, z, hw, hh, ch):
    """A rectangle in the XY plane at depth z, with its corners chamfered by `ch`."""
    if ch <= 0:
        return [V(cx - hw, cy - hh, z), V(cx + hw, cy - hh, z), V(cx + hw, cy + hh, z), V(cx - hw, cy + hh, z)]
    ch = min(ch, hw * 0.95, hh * 0.95)
    return [
        V(cx - hw + ch, cy - hh, z),
        V(cx + hw - ch, cy - hh, z),
        V(cx + hw, cy - hh + ch, z),
        V(cx + hw, cy + hh - ch, z),
        V(cx + hw - ch, cy + hh, z),
        V(cx - hw + ch, cy + hh, z),
        V(cx - hw, cy + hh - ch, z),
        V(cx - hw, cy - hh + ch, z),
    ]


def ellipse_ring(cx, cy, z, hw, hh, sides):
    return [V(cx + hw * math.cos(t), cy + hh * math.sin(t), z) for t in (2 * math.pi * (i + 0.5) / sides for i in range(sides))]


# ---------------------------------------------------------------------------------------------
# Scene and export
# ---------------------------------------------------------------------------------------------


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    for coll in (bpy.data.objects, bpy.data.meshes, bpy.data.materials, bpy.data.armatures, bpy.data.actions):
        for item in list(coll):
            coll.remove(item)


def export(path, animations=False):
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        export_yup=True,
        export_apply=False,
        export_animations=animations,
        export_animation_mode="ACTIONS",
        export_cameras=False,
        export_lights=False,
        export_extras=False,
        export_vertex_color="ACTIVE",
        export_texcoords=False,
    )
    tris = sum(len(p.vertices) - 2 for o in bpy.data.objects if o.type == "MESH" for p in o.data.polygons)
    print(f"EXPORTED {path} ({tris} triangles)")
