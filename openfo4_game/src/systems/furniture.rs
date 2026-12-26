use openfo4_common::components::Transform;
use openfo4_core::ecs::{CommandBuffer, Entity, World};
use openfo4_core::events::EventBus;
use openfo4_physics::controller::CharacterController;

use crate::components::{ActorFurniture, FurnitureMarkers};
use crate::state::actions::Action;
use crate::state::anim_starter::AnimationSystem;
use crate::systems::ActivationEvent;
use crate::systems::scripting::Executor;

pub fn handle_furniture_activations(world: &mut World, events: &mut EventBus) {
    let actors = world.view::<&ActorFurniture>();
    let furnitures = world.view::<&FurnitureMarkers>();

    let mut commands = CommandBuffer::new();
    let mut enter = Vec::new();
    let mut exit = Vec::new();

    for event in events.read::<ActivationEvent>() {
        let Some(markers) = furnitures.get(event.target) else {
            continue;
        };

        // Activating the same furniture again will exit.
        let cur_furniture = actors.get(event.actor);
        if cur_furniture.is_some_and(|furn| furn.furniture == event.target) {
            exit.push(DeferredFurnitureExitEvent { actor: event.actor });

            continue;
        }

        if markers.0.is_empty() {
            continue;
        }

        commands.insert_one(
            event.actor,
            ActorFurniture {
                furniture: event.target,
            },
        );
        enter.push(DeferredFurnitureEnterEvent {
            actor: event.actor,
            object: event.target,
            marker: 0,
        });
    }

    events.extend(enter);
    events.extend(exit);

    drop(actors);
    drop(furnitures);
    commands.run_on(world);
}

pub fn start_furniture_animation_events(
    world: &mut World,
    events: &mut EventBus,
    anim: &AnimationSystem,
    executor: &mut Executor,
) {
    let mut commands = CommandBuffer::new();

    for event in events
        .read::<DeferredFurnitureEnterEvent>()
        .copied()
        .collect::<Vec<_>>()
    {
        {
            let Ok(transform) = world.get::<&Transform>(event.object) else {
                continue;
            };
            let Ok(markers) = world.get::<&FurnitureMarkers>(event.object) else {
                continue;
            };

            let Some(marker) = markers.0.get(event.marker) else {
                continue;
            };

            let transform = *transform * marker.offset;

            commands.insert_one(event.actor, transform);
            commands.remove_one::<CharacterController>(event.actor);
        }

        anim.send_action(
            world,
            event.actor,
            Some(event.object),
            Action::InteractionEnter,
            executor,
            events,
        );
    }

    for event in events
        .read::<DeferredFurnitureExitEvent>()
        .copied()
        .collect::<Vec<_>>()
    {
        commands.remove_one::<ActorFurniture>(event.actor);
        commands.insert_one(event.actor, CharacterController::new());
    }

    commands.run_on(world);
}

#[derive(Copy, Clone, Debug)]
struct DeferredFurnitureEnterEvent {
    actor: Entity,
    /// The furniture object.
    object: Entity,
    marker: usize,
}

#[derive(Copy, Clone, Debug)]
struct DeferredFurnitureExitEvent {
    actor: Entity,
}
