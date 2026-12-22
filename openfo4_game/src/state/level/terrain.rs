use glam::{UVec2, Vec3};
use openfo4_core::record::RecordId;
use openfo4_esp::records::Land;
use openfo4_physics::components::{Collider, ColliderShape, CollisionLayer, RigidBody, TriMesh};

use crate::cell::CELL_SIZE;
use crate::components::NiTransform;
use crate::state::level::LoadContext;
use crate::state::level::record::SpawnEntity;
use crate::state::terrain::TerrainMeshDescriptor;

pub const LAND_POINTS: UVec2 = UVec2::splat(33);

/// Translation offset applied to terrain mesh entities.
///
/// This is used to place the entity in the center of the cell. If we place it at the edge of cells
/// it causes some numerical instabilities that cause terrains to get incorrectly assigned to cells.
pub const LAND_OFFSET: Vec3 = Vec3::new(2048.0, 2048.0, 0.0);

pub async fn load_land(ctx: &LoadContext<'_>, land_id: RecordId, land: &Land) -> SpawnEntity {
    let positions: Vec<Vec3> = land
        .vertex_height
        .as_ref()
        .unwrap()
        .heightmap
        .iter()
        .flatten()
        .enumerate()
        .map(|(index, point)| {
            // Grid lines up if we stretch by 128, i.e.
            // CELL_SIZE / (LAND_POINTS-1) = 128.
            let cell_size = CELL_SIZE + CELL_SIZE / (LAND_POINTS - 1);

            let x = (index / 33) as f32 / LAND_POINTS.x as f32 * cell_size.x as f32;
            let y = (index % 33) as f32 / LAND_POINTS.y as f32 * cell_size.y as f32;
            let z = *point;
            Vec3::new(x, y, z) - LAND_OFFSET
        })
        .collect();

    let mut heights = Box::new([[0.0; 33]; 33]);
    for a in 0..33 {
        for b in 0..33 {
            let height = land.vertex_height.as_ref().unwrap().heightmap[a][b];
            heights[a][b] = height;
        }
    }

    let mut normals = Box::new([[Vec3::ZERO; 33]; 33]);
    for a in 0..33 {
        for b in 0..33 {
            let [x, y, z] = land.vertex_normals.as_ref().unwrap()[b * 33 + a];
            normals[a][b] =
                (Vec3::new(x as f32, y as f32, z as f32) / i8::MAX as f32).normalize_or_zero();
        }
    }

    let mut indices = Vec::new();
    for index in 0..LAND_POINTS.x * LAND_POINTS.y {
        let x = index % LAND_POINTS.x;
        let y = index / LAND_POINTS.y;

        if x != LAND_POINTS.x - 1 && y != LAND_POINTS.y - 1 {
            indices.extend([
                index,
                index + LAND_POINTS.x,
                index + LAND_POINTS.x + 1,
                index + LAND_POINTS.x + 1,
                index + 1,
                index,
            ]);
        }
    }

    let collider = Collider {
        friction: 1.0,
        restitution: 1.0,
        shape: ColliderShape::TriMesh(TriMesh::new(positions, indices)),
        layer: CollisionLayer::STATIC,
    };

    SpawnEntity {
        transform: NiTransform::from_translation(ctx.grid_offset().extend(0.0) + LAND_OFFSET),
        collider: Some(collider),
        rigid_body: Some(RigidBody::FIXED),
        terrain: Some(TerrainMeshDescriptor { land: land_id }),
        ..Default::default()
    }
}
