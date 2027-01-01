use std::time::Instant;

use hashbrown::{HashMap, HashSet};
use openfo4_common::components::{
    AmbientLight, DirectionalLight, GlobalTransform, PointLight, Transform,
};
use openfo4_common::math::Ray;
use openfo4_core::ecs::{CommandBuffer, Entity, World};
use openfo4_core_pipeline::entities::{MaterialHandle, MeshHandle};

use crate::components::WorldSpace;

#[derive(Clone, Debug)]
pub struct RenderObject {
    pub mesh: MeshHandle,
    pub material: MaterialHandle,
}

/// Entities with this component are despawned when the time is reached.
#[derive(Copy, Clone, Debug)]
pub struct DespawnAt(pub Instant);

#[derive(Copy, Clone, Debug)]
pub struct HitscanRaycast {
    pub ray: Ray,
    pub max_toi: f32,
    pub impact_toi: Option<f32>,
}

pub(crate) fn despawn_expired(world: &mut World) {
    let mut commands = CommandBuffer::new();

    let now = Instant::now();
    for (entity, expires) in world.query::<(Entity, &DespawnAt)>().iter() {
        if now >= expires.0 {
            commands.despawn(entity);
        }
    }

    commands.run_on(world);
}

pub trait Renderer {
    type ObjectId;
    type LightId;

    fn create_object(
        &mut self,
        entity: Entity,
        transform: Transform,
        worldspace: WorldSpace,
        object: &RenderObject,
    ) -> Self::ObjectId;

    fn update_object_transform(&mut self, id: &Self::ObjectId, transform: Transform);

    fn destroy_object(&mut self, entity: Entity, id: Self::ObjectId);

    fn create_ambient_light(
        &mut self,
        worldspace: WorldSpace,
        light: AmbientLight,
    ) -> Self::LightId;

    fn destroy_ambient_light(&mut self, id: Self::LightId);

    fn create_directional_light(
        &mut self,
        transform: Transform,
        worldspace: WorldSpace,
        light: DirectionalLight,
    ) -> Self::LightId;

    fn destroy_directional_light(&mut self, id: Self::LightId);

    fn create_point_light(
        &mut self,
        transform: Transform,
        worldspace: WorldSpace,
        light: PointLight,
    ) -> Self::LightId;

    fn destroy_point_light(&mut self, id: Self::LightId);
}

#[derive(Debug)]
pub(crate) struct RenderState<R>
where
    R: Renderer,
{
    pub(crate) renderer: R,
    objects: HashMap<Entity, R::ObjectId>,
    ambient: HashMap<Entity, R::LightId>,
    directional: HashMap<Entity, R::LightId>,
    point: HashMap<Entity, R::LightId>,
}

impl<R> RenderState<R>
where
    R: Renderer,
{
    pub(crate) fn new(renderer: R) -> Self {
        Self {
            renderer,
            objects: HashMap::new(),
            ambient: HashMap::new(),
            directional: HashMap::new(),
            point: HashMap::new(),
        }
    }

    pub(crate) fn update(&mut self, world: &mut World) {
        for entity in world
            .component_removed::<GlobalTransform>()
            .chain(world.component_removed::<WorldSpace>())
            .chain(world.component_removed::<RenderObject>())
            .chain(world.component_removed::<AmbientLight>())
            .chain(world.component_removed::<DirectionalLight>())
            .chain(world.component_removed::<PointLight>())
        {
            if let Some(id) = self.objects.remove(&entity) {
                self.renderer.destroy_object(entity, id);
            }

            if let Some(id) = self.ambient.remove(&entity) {
                self.renderer.destroy_ambient_light(id);
            }

            if let Some(id) = self.directional.remove(&entity) {
                self.renderer.destroy_directional_light(id);
            }

            if let Some(id) = self.point.remove(&entity) {
                self.renderer.destroy_point_light(id);
            }
        }

        {
            let view = world.view::<(&GlobalTransform, &WorldSpace, &RenderObject)>();
            let mut visited = HashSet::new();

            for entity in world
                .component_added::<GlobalTransform>()
                .chain(world.component_added::<WorldSpace>())
                .chain(world.component_changed::<WorldSpace>())
                .chain(world.component_added::<RenderObject>())
                .chain(world.component_changed::<RenderObject>())
            {
                if !visited.insert(entity) {
                    continue;
                }

                let Some((transform, worldspace, object)) = view.get(entity) else {
                    continue;
                };

                if let Some(prev) = self.objects.remove(&entity) {
                    self.renderer.destroy_object(entity, prev);
                }

                let id = self
                    .renderer
                    .create_object(entity, transform.0, *worldspace, &object);
                self.objects.insert(entity, id);
            }

            for entity in world.component_changed::<GlobalTransform>() {
                if !visited.insert(entity) {
                    continue;
                }

                let Some((transform, _, _)) = view.get(entity) else {
                    continue;
                };

                if let Some(id) = self.objects.get(&entity) {
                    self.renderer.update_object_transform(id, transform.0);
                }
            }
        }

        {
            let view = world.view::<(&WorldSpace, &AmbientLight)>();
            let mut visited = HashSet::new();

            for entity in world
                .component_added::<WorldSpace>()
                .chain(world.component_added::<AmbientLight>())
                .chain(world.component_changed::<WorldSpace>())
                .chain(world.component_changed::<AmbientLight>())
            {
                if !visited.insert(entity) {
                    continue;
                }

                let Some((worldspace, light)) = view.get(entity) else {
                    continue;
                };

                if let Some(prev) = self.ambient.remove(&entity) {
                    self.renderer.destroy_ambient_light(prev);
                }

                let id = self.renderer.create_ambient_light(*worldspace, *light);
                self.ambient.insert(entity, id);
            }
        }

        {
            let view = world.view::<(&GlobalTransform, &WorldSpace, &DirectionalLight)>();
            let mut visited = HashSet::new();

            for entity in world
                .component_added::<GlobalTransform>()
                .chain(world.component_changed::<GlobalTransform>())
                .chain(world.component_added::<WorldSpace>())
                .chain(world.component_added::<DirectionalLight>())
                .chain(world.component_changed::<WorldSpace>())
                .chain(world.component_changed::<DirectionalLight>())
            {
                if !visited.insert(entity) {
                    continue;
                }

                let Some((transform, worldspace, light)) = view.get(entity) else {
                    continue;
                };

                if let Some(prev) = self.directional.remove(&entity) {
                    self.renderer.destroy_directional_light(prev);
                }

                let id = self
                    .renderer
                    .create_directional_light(transform.0, *worldspace, *light);
                self.directional.insert(entity, id);
            }
        }

        {
            let view = world.view::<(&GlobalTransform, &WorldSpace, &PointLight)>();
            let mut visited = HashSet::new();

            for entity in world
                .component_added::<GlobalTransform>()
                .chain(world.component_changed::<GlobalTransform>())
                .chain(world.component_added::<WorldSpace>())
                .chain(world.component_added::<PointLight>())
                .chain(world.component_changed::<WorldSpace>())
                .chain(world.component_changed::<PointLight>())
            {
                if !visited.insert(entity) {
                    continue;
                }

                let Some((transform, worldspace, light)) = view.get(entity) else {
                    continue;
                };

                if let Some(prev) = self.point.remove(&entity) {
                    self.renderer.destroy_point_light(prev);
                }

                let id = self
                    .renderer
                    .create_point_light(transform.0, *worldspace, *light);
                self.point.insert(entity, id);
            }
        }
    }
}
