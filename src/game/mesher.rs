//! Turns one chunk of voxels into a mesh with soft corner shading.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::sim::hash;
use crate::sim::voxel::Voxel;
use crate::sim::world::{CHUNK, World};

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
        Voxel::Pumpkin => (0.74, 0.6),
        _ => return None,
    })
}

pub fn mesh_chunk(world: &World, chunk: IVec3) -> MeshParts {
    let mut out = MeshParts::default();
    let origin = chunk * CHUNK;
    let hides = |p: IVec3| p.y < 0 || world.get(p).is_solid();
    for y in 0..CHUNK {
        for z in 0..CHUNK {
            for x in 0..CHUNK {
                let local = ivec3(x, y, z);
                let p = origin + local;
                let v = world.get(p);
                if v.is_air() {
                    continue;
                }
                let grain = hash(p.x + p.y * 57, p.z - p.y * 131, 1) - 0.5;
                let base = linear(v.colour()) * (1.0 + grain * 2.0 * v.grain());
                if let Some((width, height)) = crop_size(v) {
                    let height = height * (0.85 + 0.3 * hash(p.x, p.z, 2));
                    let foot = local.as_vec3() + vec3(0.5, 0.0, 0.5);
                    plant(&mut out, foot, width, height, base);
                    continue;
                }
                if is_small(v) {
                    let colour = [base.extend(1.0).to_array(); 4];
                    let stalk = [linear([84, 138, 62]).extend(1.0).to_array(); 4];
                    cube(
                        &mut out,
                        local.as_vec3() + vec3(0.42, 0.0, 0.42),
                        vec3(0.16, 0.4, 0.16),
                        stalk,
                    );
                    cube(
                        &mut out,
                        local.as_vec3() + vec3(0.28, 0.4, 0.28),
                        vec3(0.44, 0.3, 0.44),
                        colour,
                    );
                    continue;
                }
                for (n, u, w) in FACES {
                    if hides(p + n) {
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
                        (base * SHADE[open]).extend(1.0).to_array()
                    });
                    let corner = local.as_vec3() + n.max(IVec3::ZERO).as_vec3();
                    out.quad(corner, u.as_vec3(), w.as_vec3(), colours);
                }
            }
        }
    }
    out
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
