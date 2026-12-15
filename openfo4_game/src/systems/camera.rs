use glam::{Quat, Vec3};
use openfo4_animation::skeleton::SkeletonInstance;
use openfo4_common::components::{GlobalTransform, Transform};
use openfo4_core::WorldExt;
use openfo4_core::ecs::{CommandBuffer, Entity, World};

// Distances in CK units.
const CAMERA_DISTANCE_MIN: f32 = 150.0;
const CAMERA_DISTANCE_MAX: f32 = 400.0;

use crate::assets::nif::NIF_TO_METERS;
use crate::components::{Camera, WorldSpace};
use crate::state::animation::{SkeletonAnchor, SkeletonAnchors};
use crate::state::inputs::ActorInputEvent;

#[derive(Copy, Clone, Debug)]
pub struct CameraOffset {
    /// Rotation applied on top of the actor entity rotation.
    pub rotation: Quat,
    pub entity: Entity,
}

#[derive(Copy, Clone, Debug)]
pub struct PlayerControlled;

#[derive(Copy, Clone, Debug)]
pub enum CameraMode {
    Free,
    First { entity: Entity },
    Third { entity: Entity, distance: f32 },
}

pub fn attach_camera(world: &mut World, entity: Entity) {
    let camera_entity = world.reserve_entity();

    let skeleton = world.get::<&SkeletonInstance>(entity).unwrap();
    let mut anchors = world.get::<&mut SkeletonAnchors>(entity).unwrap();

    let bone_index = skeleton
        .skeleton
        .bones()
        .iter()
        .find_map(|bone| (bone.name.to_lowercase() == "camera").then_some(bone.id))
        .unwrap();

    let transform = skeleton.skeleton.bind_pose(bone_index).unwrap();

    anchors.0.insert(SkeletonAnchor {
        bone: bone_index,
        entity: camera_entity,
    });

    drop(skeleton);
    drop(anchors);

    world.add_children(entity, camera_entity);

    world
        .insert(
            entity,
            (
                Transform::IDENTITY,
                CameraOffset {
                    rotation: Quat::IDENTITY,
                    entity: camera_entity,
                },
            ),
        )
        .unwrap();
    world.insert_one(entity, PlayerControlled).unwrap();
}

pub fn handle_free_camera(world: &mut World, event: ActorInputEvent) {
    let entity = world
        .query_mut::<(Entity, &PlayerControlled)>()
        .into_iter()
        .find_map(|(entity, _)| Some(entity));

    for (mut transform, mut camera) in world.query_mut::<(&mut Transform, &mut Camera)>() {
        // if !matches!(camera.mode, CameraMode::Free) {
        //     continue;
        // }
        let transform = &mut *transform;

        match &event {
            ActorInputEvent::TurnYaw(yaw) => {
                transform.rotation = yaw * transform.rotation;
                transform.rotation = transform.rotation.normalize();
            }
            ActorInputEvent::TurnPitch(pitch) => {
                transform.rotation = transform.rotation * pitch;
                transform.rotation = transform.rotation.normalize();
            }
            ActorInputEvent::Move { direction, speed } => {
                transform.translation += transform.rotation * (direction.to_vec3() * speed);
            }
            ActorInputEvent::ToggleFreeCamera => match camera.mode {
                CameraMode::Free => {
                    if let Some(entity) = entity {
                        camera.mode = CameraMode::Third {
                            entity,
                            distance: CAMERA_DISTANCE_MIN * 0.0,
                        };
                    }
                }
                _ => camera.mode = CameraMode::Free,
            },
            _ => (),
        }
    }
}

pub fn update_camera_transform(world: &mut World) {
    let mut buffer = CommandBuffer::new();

    for (entity, camera) in world.query::<(Entity, &Camera)>().iter() {
        let mut dist = 0.0;
        let parent = match camera.mode {
            CameraMode::First { entity: parent } => parent,
            CameraMode::Third { entity, distance } => {
                dist = distance;
                entity
            }
            _ => continue,
        };

        let worldspace = *world.get::<&WorldSpace>(parent).unwrap();
        let offset = world.get::<&CameraOffset>(parent).ok();

        let parent_transform = world.get::<&GlobalTransform>(parent).unwrap();
        let mut transform = parent_transform.0;

        if let Some(offset) = offset {
            transform = world.get::<&GlobalTransform>(offset.entity).unwrap().0;

            transform.rotation *= offset.rotation;
            transform.translation += transform.rotation * Vec3::new(0.0, 0.0, dist * NIF_TO_METERS);
        }

        buffer.insert(entity, (transform, GlobalTransform(transform), worldspace));
    }

    buffer.run_on(world);
}
