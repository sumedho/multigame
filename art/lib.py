"""Shared modelling helpers for the game's models.

Everything here works in *game* coordinates: metres, +Y up, forward is -Z (Bevy's convention),
right is +X. `to_blender` converts to Blender's Z-up space; the glTF exporter (with +Y up)
converts back, so a model built here lands in the game exactly where its numbers say.

Style (see art/README.md): grounded near-future military hardware. Flat-shaded, chamfered
hard-surface shapes, a small muted palette, cyan glow accents. No textures: every surface is a
material from PALETTE.
"""

import math

import bmesh
import bpy
from mathutils import Matrix, Quaternion, Vector

# ---------------------------------------------------------------------------------------------
# Palette
# ---------------------------------------------------------------------------------------------

# name: (base colour sRGB, roughness, metallic, emission strength)
PALETTE = {
    "PaintGraphite": ((0.30, 0.33, 0.37), 0.55, 0.3, 0.0),  # tank, gunship
    "PaintSlate": ((0.44, 0.48, 0.52), 0.55, 0.3, 0.0),  # buggy, Wasp
    "Trim": ((0.30, 0.32, 0.34), 0.6, 0.3, 0.0),  # secondary panels
    "Dark": ((0.11, 0.12, 0.13), 0.55, 0.5, 0.0),  # metal, guns, intakes
    "Rubber": ((0.07, 0.07, 0.08), 0.9, 0.0, 0.0),
    # Guns: bare machined metal for receivers and barrels, a matt polymer for furniture.
    "GunMetal": ((0.21, 0.23, 0.26), 0.42, 0.65, 0.0),
    "Polymer": ((0.10, 0.105, 0.115), 0.8, 0.05, 0.0),
    "Glass": ((0.10, 0.16, 0.20), 0.08, 0.6, 0.0),
    "Glow": ((0.25, 0.90, 1.00), 0.4, 0.0, 6.0),  # engines, hover pads, energy cells
    "Hazard": ((0.85, 0.62, 0.12), 0.6, 0.0, 0.0),  # warning stripes
    "Light": ((1.00, 0.85, 0.55), 0.4, 0.0, 4.0),  # lamps
    # "Team" pieces are recoloured in the game to the team colour: a player's plates, and the
    # light lines of the tank and buggy (which take their crew's colour).
    "Team": ((0.80, 0.80, 0.80), 0.6, 0.1, 0.0),
    "TeamGlow": ((0.90, 0.90, 0.90), 0.4, 0.0, 3.0),
    "Armor": ((0.20, 0.22, 0.24), 0.55, 0.35, 0.0),
    "Fabric": ((0.16, 0.17, 0.17), 0.95, 0.0, 0.0),
    "Visor": ((0.30, 0.90, 1.00), 0.15, 0.0, 3.0),
}


def srgb_to_linear(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def material(name):
    mat = bpy.data.materials.get(name)
    if mat:
        return mat
    colour, rough, metal, emit = PALETTE[name]
    mat = bpy.data.materials.new(name)
    if mat.node_tree is None:
        mat.use_nodes = True
    bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    lin = tuple(srgb_to_linear(c) for c in colour) + (1.0,)
    # The preview renderer (Workbench) shows the viewport colour, not the shader's.
    mat.diffuse_color = lin
    mat.roughness = rough
    mat.metallic = metal
    bsdf.inputs["Base Color"].default_value = lin
    bsdf.inputs["Roughness"].default_value = rough
    bsdf.inputs["Metallic"].default_value = metal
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


class Part:
    """Accumulates flat-shaded polygons (in game coordinates) for one object, with a material per
    face. `to_object` turns it into a Blender object."""

    def __init__(self, name):
        self.name = name
        self.verts = []
        self.faces = []  # (vertex indices, material name)

    def poly(self, pts, mat):
        base = len(self.verts)
        self.verts.extend(Vector(p) for p in pts)
        self.faces.append((list(range(base, base + len(pts))), mat))

    def ring_strip(self, rings, mat, cap_start=True, cap_end=True):
        """Connect rings of equal length (lists of points) with quads; optionally cap the ends."""
        n = len(rings[0])
        for a, b in zip(rings, rings[1:]):
            for i in range(n):
                j = (i + 1) % n
                self.poly([a[i], a[j], b[j], b[i]], mat)
        if cap_start:
            self.poly(list(reversed(rings[0])), mat)
        if cap_end:
            self.poly(list(rings[-1]), mat)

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

    # -- output ---------------------------------------------------------------------------------

    def to_object(self, origin=(0, 0, 0), parent=None):
        """Create the Blender object. Its origin is `origin` (game coords) and vertices are stored
        relative to it."""
        o = Vector(origin)
        mesh = bpy.data.meshes.new(self.name)
        mats = []
        for _, m in self.faces:
            if m not in mats:
                mats.append(m)
        verts = [to_blender(v - o) for v in self.verts]
        mesh.from_pydata([tuple(v) for v in verts], [], [f for f, _ in self.faces])
        for m in mats:
            mesh.materials.append(material(m))
        for poly, (_, m) in zip(mesh.polygons, self.faces):
            poly.material_index = mats.index(m)
            poly.use_smooth = False
        # Make all normals point outwards, whatever order the points were given in.
        bm = bmesh.new()
        bm.from_mesh(mesh)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        bm.to_mesh(mesh)
        bm.free()
        mesh.update()
        obj = bpy.data.objects.new(self.name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        obj.location = to_blender(o)
        if parent is not None:
            obj.parent = parent
            obj.location = to_blender(o) - parent_world_location(parent)
        return obj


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
    )
    tris = sum(len(p.vertices) - 2 for o in bpy.data.objects if o.type == "MESH" for p in o.data.polygons)
    print(f"EXPORTED {path} ({tris} triangles)")
