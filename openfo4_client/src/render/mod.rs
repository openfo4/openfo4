pub mod physics_debug;
mod skinning;

use std::cell::Cell;
use std::cell::RefCell;
use std::sync::Arc;

use glam::UVec2;
use hashbrown::HashMap;
use openfo4_common::components::AmbientLight as AmbientLightComp;
use openfo4_common::components::DirectionalLight as DirectionalLightComp;
use openfo4_common::components::PointLight as PointLightComp;
use openfo4_common::components::Transform;
use openfo4_core::ecs::{Entity, World};
use openfo4_core_pipeline::camera::{Camera, Projection};
use openfo4_core_pipeline::entities::{
    CameraHandle, Entities, LightHandle, Object, ObjectHandle, SceneHandle,
};
use openfo4_core_pipeline::lights::{AmbientLight, DirectionalLight, Light, PointLight};
use openfo4_game::components::WorldSpace;
use openfo4_game::render::RenderObject;
use openfo4_game::shared::SharedState;
use openfo4_gizmos::Gizmos;
use openfo4_render::RenderTarget;
use openfo4_render::Renderer;
use openfo4_tracing::trace_span;

use crate::camera::CameraState;

pub struct RenderState {
    entities: Entities,
    pub renderer: Renderer,
    target: RenderTarget,
    pub target_size: UVec2,
    shared: Arc<SharedState>,
    // FIXME: worldspace cleanup,
    // for now we never destroy scenes when all entities are dropped.
    worldspaces: RefCell<HashMap<WorldSpace, SceneHandle>>,

    objects: HashMap<Entity, ObjectHandle>,

    pub camera: Cell<Option<CameraHandle>>,
}

impl RenderState {
    pub fn new(
        renderer: Renderer,
        target: RenderTarget,
        shared: Arc<SharedState>,
        entities: Entities,
    ) -> Self {
        Self {
            entities,
            renderer,
            target,
            target_size: UVec2::ZERO,
            objects: HashMap::new(),
            shared,
            worldspaces: RefCell::new(HashMap::default()),
            camera: Cell::new(None),
        }
    }

    pub fn render(&mut self) {
        self.renderer.render();
    }

    pub fn sync(&self, world: &World, gizmos: &Gizmos, camera: Option<&CameraState>) {
        let _span = trace_span!("RenderState::sync").entered();

        self.camera.set(None);
        if let Some(cam) = camera {
            let scene = self
                .worldspaces
                .borrow_mut()
                .entry(cam.worldspace)
                .or_insert_with(|| self.entities.create_scene())
                .clone();

            let mut camera = Camera {
                transform: cam.transform,
                projection: Projection::default(),
                target: self.target,
                scene,
            };
            camera.projection.fov = cam.fov;
            camera.update_aspect_ratio(self.target_size);

            let handle = self.entities.create_camera(camera.clone());

            self.camera.set(Some(handle));
            gizmos.update_camera(camera);
        }

        skinning::mesh_skinning(world, &self.objects, &self.shared);

        // Note that the renderer can run in parallel to our thread.
        // If the renderer is slow it might still process the events
        // from our last submission.
        // For this case we notify it to stop after a single submission
        // to prevent it from already reading the next submission which
        // may still be incomplete.
        self.entities.barrier();
    }
}

impl openfo4_game::render::Renderer for RenderState {
    type ObjectId = ObjectHandle;
    type LightId = LightHandle;

    fn create_object(
        &mut self,
        entity: Entity,
        transform: Transform,
        worldspace: WorldSpace,
        object: &RenderObject,
    ) -> Self::ObjectId {
        let scene = self
            .worldspaces
            .borrow_mut()
            .entry(worldspace)
            .or_insert_with(|| self.entities.create_scene())
            .clone();

        let handle = self.entities.create_object(Object {
            transform,
            mesh: object.mesh.clone(),
            material: object.material.clone(),
            scene,
        });
        self.objects.insert(entity, handle.clone());
        handle
    }

    fn update_object_transform(&mut self, handle: &Self::ObjectId, transform: Transform) {
        self.entities.set_transform(handle, transform);
    }

    fn destroy_object(&mut self, entity: Entity, handle: Self::ObjectId) {
        self.objects.remove(&entity);
        drop(handle);
    }

    fn create_ambient_light(
        &mut self,
        worldspace: WorldSpace,
        light: AmbientLightComp,
    ) -> Self::LightId {
        let scene = self
            .worldspaces
            .borrow_mut()
            .entry(worldspace)
            .or_insert_with(|| self.entities.create_scene())
            .clone();

        self.entities.create_light(Light::Ambient(AmbientLight {
            scene: scene.clone(),
            brightness: light.brightness,
            top: light.top,
            bottom: light.bottom,
            left: light.left,
            right: light.right,
            front: light.front,
            back: light.back,
        }))
    }

    fn destroy_ambient_light(&mut self, handle: Self::LightId) {
        drop(handle);
    }

    fn create_directional_light(
        &mut self,
        transform: Transform,
        worldspace: WorldSpace,
        light: DirectionalLightComp,
    ) -> Self::LightId {
        let scene = self
            .worldspaces
            .borrow_mut()
            .entry(worldspace)
            .or_insert_with(|| self.entities.create_scene())
            .clone();

        self.entities
            .create_light(Light::Directional(DirectionalLight {
                transform,
                scene: scene.clone(),
                color: light.color,
                illuminance: light.illuminance,
            }))
    }

    fn destroy_directional_light(&mut self, handle: Self::LightId) {
        drop(handle);
    }

    fn create_point_light(
        &mut self,
        transform: Transform,
        worldspace: WorldSpace,
        light: PointLightComp,
    ) -> Self::LightId {
        let scene = self
            .worldspaces
            .borrow_mut()
            .entry(worldspace)
            .or_insert_with(|| self.entities.create_scene())
            .clone();

        self.entities.create_light(Light::Point(PointLight {
            color: light.color,
            intensity: light.intensity,
            radius: light.radius,
            transform,
            scene: scene.clone(),
        }))
    }

    fn destroy_point_light(&mut self, handle: Self::LightId) {
        drop(handle);
    }
}
