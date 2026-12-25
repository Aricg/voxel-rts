//! Turns one chunk of voxels into a mesh with soft corner shading.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::sim::voxel::Voxel;
use crate::sim::world::{CHUNK, SIZE, World};
use crate::sim::{fbm, hash};

/// Brightness of a corner by how many of its neighbours are open, from none to all three.
const SHADE: [f32; 4] = [0.52, 0.70, 0.86, 1.0];

/// Outward direction, then the two directions along the face, ordered so faces wind outwards.
const FACES: [(IVec3, IVec3, IVec3); 6] = [
    (IVec3::X, IVec3::Y, IVec3::Z),
    (IVec3::NEG_X, IVec3::Z, IVec3::Y),
    (IVec3::Y, IVec3::Z, IVec3::X),
    (IVec3::NEG_Y, IVec3::X, IVec3::Z),
    (IVec3::Z, IVec3::X, IVec3::Y),
    (IVec3::NEG_Z, IVec3::Y, IVec3::X),
];

#[derive(Default)]
pub struct MeshParts {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl MeshParts {
    /// Adds a quad from a corner and two edges, with one colour per corner.
    pub fn quad(&mut self, corner: Vec3, u: Vec3, v: Vec3, colours: [[f32; 4]; 4]) {
        let first = self.positions.len() as u32;
        let normal = u.cross(v).normalize().to_array();
        for (p, colour) in [corner, corner + u, corner + u + v, corner + v]
            .iter()
            .zip(colours)
        {
            self.positions.push(p.to_array());
            self.normals.push(normal);
            self.colours.push(colour);
        }
        // Split along the brighter diagonal so corner shading stays symmetrical.
        let light = |i: usize| colours[i][0] + colours[i][1] + colours[i][2];
        let order = if light(0) + light(2) >= light(1) + light(3) {
            [0, 1, 2, 0, 2, 3]
        } else {
            [1, 2, 3, 1, 3, 0]
        };
        self.indices.extend(order.map(|i| first + i));
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn build(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colours)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

pub fn linear(rgb: [u8; 3]) -> Vec3 {
    let c = Color::srgb_u8(rgb[0], rgb[1], rgb[2]).to_linear();
    vec3(c.red, c.green, c.blue)
}

/// Flowers are drawn as small blossoms on the ground rather than full cubes.
fn is_small(v: Voxel) -> bool {
    !v.is_solid() && !v.is_air()
}

/// Width and height of a crop, drawn as one block that is darker at the foot.
fn crop_size(v: Voxel) -> Option<(f32, f32)> {
    Some(match v {
        Voxel::Sprout => (0.34, 0.25),
        Voxel::WheatGreen => (0.76, 0.6),
        Voxel::WheatRipe => (0.84, 0.95),
        Voxel::GreensYoung => (0.5, 0.3),
        Voxel::Greens => (0.8, 0.45),
        Voxel::PumpkinVine => (0.7, 0.22),
        Voxel::Stubble => (0.6, 0.14),
        Voxel::Pumpkin => (0.74, 0.6),
        _ => return None,
    })
}

/// The parts of a chunk that the seasons treat differently. Each is drawn with a material of its
/// own, so a season can change the whole map without building any mesh again.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Layer {
    Plain,
    Grass,
    Leaves,
    Snow,
}

impl Layer {
    pub const ALL: [Layer; 4] = [Layer::Plain, Layer::Grass, Layer::Leaves, Layer::Snow];

    fn of(v: Voxel) -> Self {
        match v {
            Voxel::Grass => Layer::Grass,
            Voxel::Leaves => Layer::Leaves,
            _ => Layer::Plain,
        }
    }
}

/// How early a leaf falls or a patch of snow settles, from 0.5 to 1. It goes into the opacity of
/// the mesh, where the material's cut-off decides how much of the layer shows.
fn turn(at: IVec3, patchiness: f32) -> f32 {
    let patch = fbm(at.x as f32 / 9.0, at.z as f32 / 9.0, 61, 2);
    let own = hash(at.x + at.y * 31, at.z - at.y * 17, 62);
    0.5 + 0.5 * (own + (patch - own) * patchiness)
}

const SNOW: [u8; 3] = [240, 244, 250];
pub const SNOW_HEIGHT: f32 = 0.12;

/// Y of the voxel snow would lie on in one column, if any.
fn snow_bed(world: &World, x: i32, z: i32) -> Option<i32> {
    use Voxel::*;
    let y = (0..SIZE.y).rev().find(|y| {
        let v = world.get(ivec3(x, *y, z));
        v.is_solid() && !matches!(v, Leaves | Trunk | Branch)
    })?;
    let v = world.get(ivec3(x, y, z));
    let under_trunk = world.get(ivec3(x, y + 1, z)) == Trunk;
    // People sweep the paths, and the hearth keeps itself clear.
    (!v.is_path() && !matches!(v, Water | Fire | Hearth | Chimney) && !under_trunk).then_some(y)
}

pub fn mesh_chunk(world: &World, chunk: IVec3) -> [MeshParts; 4] {
    let mut layers: [MeshParts; 4] = Default::default();
    mesh_snow(world, chunk, &mut layers[Layer::Snow as usize]);
    let origin = chunk * CHUNK;
    let hides = |p: IVec3| p.y < 0 || world.get(p).is_solid();
    for y in 0..CHUNK {
        for z in 0..CHUNK {
            for x in 0..CHUNK {
                let local = ivec3(x, y, z);
                let p = origin + local;
                let v = world.get(p);
                if v.is_air() || v == Voxel::Door {
                    continue;
                }
                let layer = Layer::of(v);
                let out = &mut layers[layer as usize];
                // Bark has to be there when the leaves come down.
                let covers = |p: IVec3| {
                    hides(p) && (layer == Layer::Leaves || world.get(p) != Voxel::Leaves)
                };
                let grain = hash(p.x + p.y * 57, p.z - p.y * 131, 1) - 0.5;
                let mut base = linear(v.colour()) * (1.0 + grain * 2.0 * v.grain());
                let mut alpha = 1.0;
                if layer == Layer::Leaves {
                    alpha = turn(p, 0.35);
                    // Some trees turn red in autumn and others stay yellow.
                    base.x *= 0.45 + 1.1 * fbm(p.x as f32 / 13.0, p.z as f32 / 13.0, 63, 1);
                }
                if let Some((width, height)) = crop_size(v) {
                    let height = height * (0.85 + 0.3 * hash(p.x, p.z, 2));
                    let foot = local.as_vec3() + vec3(0.5, 0.0, 0.5);
                    plant(out, foot, width, height, base);
                    continue;
                }
                if is_small(v) {
                    let colour = [base.extend(1.0).to_array(); 4];
                    let stalk = [linear([84, 138, 62]).extend(1.0).to_array(); 4];
                    cube(
                        out,
                        local.as_vec3() + vec3(0.42, 0.0, 0.42),
                        vec3(0.16, 0.4, 0.16),
                        stalk,
                    );
                    cube(
                        out,
                        local.as_vec3() + vec3(0.28, 0.4, 0.28),
                        vec3(0.44, 0.3, 0.44),
                        colour,
                    );
                    continue;
                }
                for (n, u, w) in FACES {
                    if covers(p + n) {
                        continue;
                    }
                    // Corners in quad order: (0,0) (1,0) (1,1) (0,1).
                    let colours = [(-1, -1), (1, -1), (1, 1), (-1, 1)].map(|(a, b)| {
                        let side_u = hides(p + n + u * a);
                        let side_w = hides(p + n + w * b);
                        let diagonal = hides(p + n + u * a + w * b);
                        let open = if side_u && side_w {
                            0
                        } else {
                            3 - side_u as usize - side_w as usize - diagonal as usize
                        };
                        (base * SHADE[open]).extend(alpha).to_array()
                    });
                    let corner = local.as_vec3() + n.max(IVec3::ZERO).as_vec3();
                    out.quad(corner, u.as_vec3(), w.as_vec3(), colours);
                }
            }
        }
    }
    layers
}

/// A thin white slab on everything that is open to the sky.
fn mesh_snow(world: &World, chunk: IVec3, out: &mut MeshParts) {
    let origin = chunk * CHUNK;
    let n = CHUNK + 2;
    let beds: Vec<Option<i32>> = (0..n * n)
        .map(|i| snow_bed(world, origin.x + i % n - 1, origin.z + i / n - 1))
        .collect();
    let bed = |x: i32, z: i32| beds[((z + 1) * n + x + 1) as usize];
    let white = linear(SNOW);
    for z in 0..CHUNK {
        for x in 0..CHUNK {
            let Some(y) = bed(x, z).filter(|y| y.div_euclid(CHUNK) == chunk.y) else {
                continue;
            };
            let p = ivec3(origin.x + x, y, origin.z + z);
            let alpha = turn(p, 0.6);
            let shade = |a: i32, b: i32| {
                let near = [(a, 0), (0, b), (a, b)];
                let walls = near.iter().filter(|(dx, dz)| {
                    let v = world.get(p + ivec3(*dx, 1, *dz));
                    v.is_solid() && v != Voxel::Leaves
                });
                (white * SHADE[3 - walls.count()]).extend(alpha).to_array()
            };
            let lo = vec3(x as f32, (y - origin.y + 1) as f32, z as f32);
            let up = vec3(0.0, SNOW_HEIGHT, 0.0);
            let colours = [(-1, -1), (-1, 1), (1, 1), (1, -1)].map(|(a, b)| shade(a, b));
            out.quad(lo + up, Vec3::Z, Vec3::X, colours);
            for (n, u, w) in FACES.into_iter().filter(|(n, ..)| n.y == 0) {
                if bed(x + n.x, z + n.z) == Some(y) {
                    continue;
                }
                let size = vec3(1.0, SNOW_HEIGHT, 1.0);
                let corner = lo + n.max(IVec3::ZERO).as_vec3() * size;
                let side = [(white * 0.9).extend(alpha).to_array(); 4];
                out.quad(corner, u.as_vec3() * size, w.as_vec3() * size, side);
            }
        }
    }
}

/// Adds an upright block without an underside, shaded darker towards the ground.
fn plant(out: &mut MeshParts, foot: Vec3, width: f32, height: f32, colour: Vec3) {
    let size = vec3(width, height, width);
    let lo = foot - vec3(width / 2.0, 0.0, width / 2.0);
    for (n, u, w) in FACES.into_iter().filter(|(n, ..)| n.y >= 0) {
        let corner = lo + n.max(IVec3::ZERO).as_vec3() * size;
        let (u, w) = (u.as_vec3() * size, w.as_vec3() * size);
        let colours = [corner, corner + u, corner + u + w, corner + w].map(|p| {
            let shade = if p.y > foot.y + 0.01 { 1.0 } else { 0.5 };
            (colour * shade).extend(1.0).to_array()
        });
        out.quad(corner, u, w, colours);
    }
}

/// Adds a box from its lowest corner and size.
pub fn cube(out: &mut MeshParts, lo: Vec3, size: Vec3, colours: [[f32; 4]; 4]) {
    for (n, u, w) in FACES {
        let corner = lo + n.max(IVec3::ZERO).as_vec3() * size;
        out.quad(corner, u.as_vec3() * size, w.as_vec3() * size, colours);
    }
}
