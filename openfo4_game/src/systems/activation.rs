use std::time::{Duration, Instant};

use glam::Vec3;
use openfo4_common::components::Transform;
use openfo4_common::math::Ray;
use openfo4_core::ecs::{Entity, World};
use openfo4_core::events::EventBus;
use openfo4_core::hierarchy::Children;
use openfo4_physics::components::{Collider, CollisionLayer};
use openfo4_physics::{PhysicsPipeline, QueryFilter};

use crate::components::{LookingAtTarget, Player, PlayerCameraTransform, RootParent};
use crate::render::{DespawnAt, HitscanRaycast};
use crate::systems::ActivationEvent;

const ACTIVATION_REACH: f32 = 10.0;

pub fn handle_activation_inputs(
    world: &mut World,
    events: &mut EventBus,
    physics_pipeline: &PhysicsPipeline,
) {
    let Some((player, transform, camera_transform)) = world
        .query_mut::<(Entity, &Transform, &PlayerCameraTransform, &Player)>()
        .into_iter()
        .map(|(player, transform, camera, _)| (player, *transform, camera.0))
        .next()
    else {
        return;
    };

    // We must exclude the actor itself, otherwise we're just gonna
    // hit ourselves immediately.
    let mut exclude_colliders = Vec::new();
    let mut queue = vec![player];
    while let Some(entity) = queue.pop() {
        if world.entity(entity).unwrap().has::<Collider>() {
            exclude_colliders.push(entity);
        }

        if let Some(children) = world.entity(entity).unwrap().get::<&Children>() {
            queue.extend_from_slice(&children.0);
        }
    }

    let ray = Ray {
        origin: camera_transform.translation,
        direction: camera_transform.rotation * -Vec3::Z,
    };

    let Some(target) = physics_pipeline.cast_ray(
        ray,
        ACTIVATION_REACH,
        QueryFilter {
            exclude_colliders: &exclude_colliders,
            layers: &[CollisionLayer::STATIC],
        },
    ) else {
        return;
    };

    // Compute whether the target is reachable from the player actor.
    // if ray.point(target.toi).distance(transform.translation) > ACTIVATION_REACH {
    //     return;
    // }

    world.spawn((
        HitscanRaycast {
            ray,
            max_toi: ACTIVATION_REACH,
            impact_toi: Some(target.toi),
        },
        DespawnAt(Instant::now() + Duration::from_secs(5)),
    ));

    let target = match world.get::<&RootParent>(target.entity) {
        Ok(root) => root.0,
        _ => target.entity,
    };

    events.send(ActivationEvent {
        actor: player,
        target,
    });
}

pub fn update_player_looking_at_target(world: &mut World, physics_pipeline: &PhysicsPipeline) {
    let Some((player, camera_transform)) = world
        .query_mut::<(Entity, &PlayerCameraTransform, &Player)>()
        .into_iter()
        .map(|(player, camera_transform, _)| (player, camera_transform.0))
        .next()
    else {
        return;
    };

    // We must exclude the actor itself, otherwise we're just gonna
    // hit ourselves immediately.
    let mut exclude_colliders = Vec::new();
    let mut queue = vec![player];
    while let Some(entity) = queue.pop() {
        if world.entity(entity).unwrap().has::<Collider>() {
            exclude_colliders.push(entity);
        }

        if let Some(children) = world.entity(entity).unwrap().get::<&Children>() {
            queue.extend_from_slice(&children.0);
        }
    }

    let ray = Ray {
        origin: camera_transform.translation,
        direction: camera_transform.rotation * -Vec3::Z,
    };

    let Some(target) = physics_pipeline.cast_ray(
        ray,
        ACTIVATION_REACH,
        QueryFilter {
            exclude_colliders: &exclude_colliders,
            layers: &[CollisionLayer::STATIC],
        },
    ) else {
        world.remove_one::<LookingAtTarget>(player).ok();
        return;
    };

    world
        .insert_one(player, LookingAtTarget(target.entity))
        .unwrap();
}
