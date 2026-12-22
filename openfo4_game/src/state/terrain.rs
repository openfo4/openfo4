mod material;

use std::sync::Arc;

use crossbeam::queue::SegQueue;
use glam::{UVec2, Vec2, Vec3};
use hashbrown::HashMap;
use openfo4_asset::{AssetLoader, Handle};
use openfo4_common::components::Transform;
use openfo4_core::ecs::{CommandBuffer, Entity, World};
use openfo4_core::record::RecordId;
use openfo4_core_pipeline::entities::{Entities, MaterialHandle};
use openfo4_core_pipeline::material::StandardMaterial;
use openfo4_core_pipeline::terrain::{TerrainMaterial, TerrainMaterialLayer};
use openfo4_esp::records::{LandLandTexture, LandTextureAlphaLayerPoint, Quadrant};
use openfo4_esp::{RecordData, RecordKind};
use openfo4_render::mesh::{Indices, Mesh};
use openfo4_tasks::TaskPool;
use openfo4_tracing::trace_span;

use crate::assets::texture::FileImageHandle;
use crate::cell::{CELL_SIZE, CellId};
use crate::components::{NiTransform, WorldSpace};
use crate::render::RenderObject;
use crate::state::esp::EspLoader;
use crate::state::terrain::material::{
    load_default_terrain_material, load_terrain_material_from_form,
};

const QUAD_POINTS: UVec2 = UVec2::splat(17);

/// Translation offset applied to terrain mesh entities.
///
/// This is used to place the entity in the center of the cell. If we place it at the edge of cells
/// it causes some numerical instabilities that cause terrains to get incorrectly assigned to cells.
pub const LAND_OFFSET: Vec3 = Vec3::new(2048.0, 2048.0, 0.0);

/// The size in worldspace units of a single quadrant of a cell mesh.
// FIXME: Replace when traits are const
// QUAD_SIZE = CELL_SIZE / 2 + UNIT_SIZE
const QUAD_SIZE: UVec2 = CELL_SIZE.checked_div(UVec2::splat(2)).unwrap();

pub struct TerrainManager {
    esp: Arc<EspLoader>,
    loader: AssetLoader,
    entities: Entities,
    terrain: HashMap<Entity, TerrainState>,
    events: Arc<SegQueue<(Entity, [BuiltQuad; 4])>>,
    pool: Arc<TaskPool>,
}

impl TerrainManager {
    pub fn new(
        entities: Entities,
        esp: Arc<EspLoader>,
        loader: AssetLoader,
        pool: Arc<TaskPool>,
    ) -> Self {
        Self {
            entities,
            esp,
            pool,
            terrain: HashMap::new(),
            loader,
            events: Arc::default(),
        }
    }

    pub fn update(&mut self, world: &mut World) {
        let _span = trace_span!("TerrainManager::update").entered();

        let mut commands = CommandBuffer::new();

        let view = world.view::<(&TerrainMeshDescriptor, &Transform, &WorldSpace)>();

        for entity in world
            .component_added::<TerrainMeshDescriptor>()
            .chain(world.component_changed::<TerrainMeshDescriptor>())
            .chain(world.component_added::<Transform>())
            .chain(world.component_added::<WorldSpace>())
        {
            let Some((descriptor, _, _)) = view.get(entity) else {
                continue;
            };

            if self.terrain.contains_key(&entity) {
                continue;
            }

            let id = descriptor.land;

            let esp = self.esp.clone();
            let loader = self.loader.clone();
            let entities = self.entities.clone();
            let events = self.events.clone();
            self.pool
                .spawn(async move {
                    let terrain = load_terrain(&esp, &loader, id).await;

                    let q0 = build_quadrant(&terrain, &entities, TerrainQuadrant::LxLy);
                    let q1 = build_quadrant(&terrain, &entities, TerrainQuadrant::LxHy);
                    let q2 = build_quadrant(&terrain, &entities, TerrainQuadrant::HxLy);
                    let q3 = build_quadrant(&terrain, &entities, TerrainQuadrant::HxHy);

                    let t0 = LAND_OFFSET;
                    let t1 = LAND_OFFSET + Vec3::new(0.0, QUAD_SIZE.y as f32, 0.0);
                    let t2 = LAND_OFFSET + Vec3::new(QUAD_SIZE.x as f32, 0.0, 0.0);
                    let t3 = LAND_OFFSET + Vec3::new(QUAD_SIZE.x as f32, QUAD_SIZE.y as f32, 0.0);

                    events.push((
                        entity,
                        [
                            BuiltQuad {
                                object: q0,
                                offset: t0,
                            },
                            BuiltQuad {
                                object: q1,
                                offset: t1,
                            },
                            BuiltQuad {
                                object: q2,
                                offset: t2,
                            },
                            BuiltQuad {
                                object: q3,
                                offset: t3,
                            },
                        ],
                    ));
                })
                .deatch();

            self.terrain.insert(entity, TerrainState { entities: None });
        }

        for entity in world
            .component_removed::<TerrainMeshDescriptor>()
            .chain(world.component_removed::<Transform>())
            .chain(world.component_removed::<WorldSpace>())
        {
            let Some(state) = self.terrain.remove(&entity) else {
                continue;
            };

            for entity in state.entities.iter().flatten() {
                commands.despawn(*entity);
            }
        }

        while let Some((entity, quads)) = self.events.pop() {
            let Some(state) = self.terrain.get_mut(&entity) else {
                continue;
            };

            let Some((_, transform, worldspace)) = view.get(entity) else {
                continue;
            };

            let transform = CellId::from(NiTransform::from(*transform));

            let entities = quads.map(|quad| {
                let translation = transform.min().extend(0.0) + quad.offset;
                let transform = Transform::from(NiTransform::from_translation(translation));

                let entity = world.reserve_entity();
                commands.insert(entity, (quad.object, transform, *worldspace));
                entity
            });
            state.entities = Some(entities);
        }

        drop(view);
        commands.run_on(world);
    }
}

#[derive(Clone, Debug)]
struct BuiltQuad {
    object: RenderObject,
    offset: Vec3,
}

async fn load_terrain(esp: &EspLoader, loader: &AssetLoader, id: RecordId) -> TerrainRegion {
    let land = esp.lookup(Some(RecordKind::Land), id).await.unwrap();
    let RecordData::Land(land) = land.local.data else {
        todo!();
    };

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

    let mut layers = Vec::new();

    let mut base_layer_loaded_bottom_left = false;
    let mut base_layer_loaded_bottom_right = false;
    let mut base_layer_loaded_top_left = false;
    let mut base_layer_loaded_top_right = false;

    for base_layer in &land.base_layer {
        if let Some(layer) = load_terrain_layer(id, base_layer, None, esp, loader).await {
            layers.push(layer);

            match base_layer.quadrant {
                Quadrant::BottomLeft => base_layer_loaded_bottom_left = true,
                Quadrant::BottomRight => base_layer_loaded_bottom_right = true,
                Quadrant::TopLeft => base_layer_loaded_top_left = true,
                Quadrant::TopRight => base_layer_loaded_top_right = true,
            }
        }
    }

    for (base_layer_loaded, position) in [
        (base_layer_loaded_bottom_left, TerrainQuadrant::LxLy),
        (base_layer_loaded_bottom_right, TerrainQuadrant::HxLy),
        (base_layer_loaded_top_left, TerrainQuadrant::LxHy),
        (base_layer_loaded_top_right, TerrainQuadrant::HxHy),
    ] {
        if base_layer_loaded {
            continue;
        }

        let material = load_default_terrain_material(loader).await;

        layers.push(TerrainLayer {
            position,
            layer: -1,
            alpha: [[1.0; 17]; 17],
            diffuse_texture: material.diffuse_texture,
            normal_texture: material.normal_texture,
            smooth_spec_texture: material.smooth_spec_texture,
            smoothness: material.smoothness,
            specular_strength: material.specular_strength,
        });
    }

    for alpha_layer in &land.alpha_layer.0 {
        if let Some(layer) = load_terrain_layer(
            id,
            &alpha_layer.texture,
            Some(&alpha_layer.alpha_layer_data.0),
            esp,
            loader,
        )
        .await
        {
            layers.push(layer);
        }
    }

    layers.sort_by(|a, b| a.layer.cmp(&b.layer));

    TerrainRegion {
        heights,
        normals,
        layers,
    }
}

#[derive(Debug)]
struct TerrainState {
    entities: Option<[Entity; 4]>,
}

#[derive(Clone, Debug)]
pub struct TerrainMeshDescriptor {
    /// The id of the [`Land`] record.
    ///
    /// [`Land`]: openfo4_esp::Land
    pub land: RecordId,
}

#[derive(Clone, Debug)]
struct TerrainRegion {
    heights: Box<[[f32; 33]; 33]>,
    normals: Box<[[Vec3; 33]; 33]>,
    layers: Vec<TerrainLayer>,
}

#[derive(Clone, Debug)]
struct TerrainLayer {
    position: TerrainQuadrant,
    layer: i16,
    alpha: [[f32; 17]; 17],
    diffuse_texture: Option<Handle<FileImageHandle>>,
    normal_texture: Option<Handle<FileImageHandle>>,
    smooth_spec_texture: Option<Handle<FileImageHandle>>,
    smoothness: f32,
    specular_strength: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum TerrainQuadrant {
    /// Low X Low Y
    LxLy,
    /// Low X High Y
    LxHy,
    /// High X Low Y
    HxLy,
    // High X High Y
    HxHy,
}

fn build_quadrant(
    region: &TerrainRegion,
    entities: &Entities,
    quad: TerrainQuadrant,
) -> RenderObject {
    let mut layers: Vec<_> = region
        .layers
        .iter()
        .filter(|layer| layer.position == quad)
        .collect();
    layers.sort_by(|a, b| a.layer.cmp(&b.layer));

    let mesh = build_quadrant_mesh(&region.heights, &region.normals, quad);
    let mesh = entities.create_mesh(mesh);

    let material = build_quadrant_material(entities, &layers);

    RenderObject { mesh, material }
}

fn build_quadrant_mesh(
    heights: &[[f32; 33]; 33],
    normals: &[[Vec3; 33]; 33],
    quad: TerrainQuadrant,
) -> Mesh {
    let (start_x, start_y, end_x, end_y) = match quad {
        TerrainQuadrant::LxLy => (0, 0, 17, 17),
        TerrainQuadrant::LxHy => (0, 16, 17, 33),
        TerrainQuadrant::HxLy => (16, 0, 33, 17),
        TerrainQuadrant::HxHy => (16, 16, 33, 33),
    };

    let mut positions = Vec::new();
    let mut norms = Vec::new();
    let mut uvs = Vec::new();

    for x in start_x..end_x {
        for y in start_y..end_y {
            let height = heights[x][y];
            let normal = normals[x][y];

            let l_x = (x - start_x) as f32 / (end_x - 1 - start_x) as f32;
            let l_y = (y - start_y) as f32 / (end_y - 1 - start_y) as f32;

            let x = l_x * QUAD_SIZE.x as f32;
            let y = l_y * QUAD_SIZE.y as f32;

            positions.push(Vec3::new(x, y, height) - LAND_OFFSET);
            norms.push(normal);
            uvs.push(Vec2::new(l_x, l_y));
        }
    }

    let mut indices = Vec::new();
    for index in 0..QUAD_POINTS.x * QUAD_POINTS.y {
        let x = index % QUAD_POINTS.x;
        let y = index / QUAD_POINTS.x;

        if x != QUAD_POINTS.x - 1 && y != QUAD_POINTS.y - 1 {
            indices.extend([
                index,
                index + QUAD_POINTS.x,
                index + QUAD_POINTS.x + 1,
                index + QUAD_POINTS.x + 1,
                index + 1,
                index,
            ]);
        }
    }

    let mut mesh = Mesh::new();
    mesh.set_positions(positions);
    mesh.set_normals(norms);
    mesh.set_uvs(uvs);
    mesh.set_indices(Indices::U32(indices));
    mesh.compute_tangents();

    mesh
}

fn build_quadrant_material(entities: &Entities, regions: &[&TerrainLayer]) -> MaterialHandle {
    let mut layers = Vec::new();

    for region in regions {
        layers.push(TerrainMaterialLayer {
            material: StandardMaterial {
                base_color_texture: region.diffuse_texture.as_ref().map(|v| v.0.clone()),
                normal_texture: region.normal_texture.as_ref().map(|v| v.0.clone()),
                specular_glossiness_texture: region
                    .smooth_spec_texture
                    .as_ref()
                    .map(|v| v.0.clone()),
                roughness: 1.0 - region.smoothness,
                specular_strength: region.specular_strength,
                flip_normal_y: true,
                two_component_normal_encoding: true,
                ..Default::default()
            },
            alpha: region.alpha,
        });
    }

    entities.create_terrain_material(TerrainMaterial { layers })
}

async fn load_terrain_layer(
    land_id: RecordId,
    texture: &LandLandTexture,
    alpha_layer: Option<&[LandTextureAlphaLayerPoint]>,
    esp_loader: &EspLoader,
    loader: &AssetLoader,
) -> Option<TerrainLayer> {
    let material = if !texture.land_texture.is_null() {
        let id = esp_loader
            .resolve_form(texture.land_texture, land_id)
            .unwrap();
        match load_terrain_material_from_form(esp_loader, loader, id).await {
            Ok(material) => material,
            Err(err) => {
                tracing::error!("failed to load terrain layer for {land_id}: {}", err);
                load_default_terrain_material(loader).await
            }
        }
    } else {
        load_default_terrain_material(loader).await
    };

    let position = match texture.quadrant {
        Quadrant::BottomLeft => TerrainQuadrant::LxLy,
        Quadrant::BottomRight => TerrainQuadrant::HxLy,
        Quadrant::TopLeft => TerrainQuadrant::LxHy,
        Quadrant::TopRight => TerrainQuadrant::HxHy,
    };

    let alpha = if let Some(alpha_layer) = alpha_layer {
        let mut alpha = [[0.0; 17]; 17];

        for point in alpha_layer {
            let x = point.position % 17;
            let y = point.position / 17;
            alpha[x as usize][y as usize] = point.alpha;
        }

        alpha
    } else {
        // If the alpha layer is missing it is considered fully opaque (1.0).
        [[1.0; 17]; 17]
    };

    Some(TerrainLayer {
        position,
        layer: texture.texture_layer,
        alpha,
        diffuse_texture: material.diffuse_texture,
        normal_texture: material.normal_texture,
        smooth_spec_texture: material.smooth_spec_texture,
        smoothness: material.smoothness,
        specular_strength: material.specular_strength,
    })
}
