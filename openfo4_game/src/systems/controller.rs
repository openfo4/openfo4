use glam::Vec3;
use openfo4_common::components::Transform;
use openfo4_core::Frozen;
use openfo4_core::ecs::{CommandBuffer, Entity, World};
use openfo4_core::events::EventBus;
use openfo4_physics::components::ColliderShape;
use slab::Slab;

use crate::components::{ActorFurniture, MovementState, Player};
use crate::state::actions::Action;
use crate::state::anim_starter::AnimationSystem;
use crate::state::inputs::ActorInputEvent;
use crate::state::npc::ActorMovementSpeeds;
use crate::systems::movement::{MovementDirection, MovementSpeed};
use crate::systems::scripting::Executor;
use crate::systems::{
    ActivationEvent, FacingDirection, GunFireRequest, GunReloadRequest, PlayerControlState,
    WeaponDrawRequest,
};

pub fn handle_inputs(
    world: &mut World,
    events: &mut EventBus,
    animation: &AnimationSystem,
    executor: &mut Executor,
    actor: Entity,
    input: ActorInputEvent,
) {
    let mut commands = CommandBuffer::new();
    let mut actions = Vec::new();

    enum DeferredAction {
        StartSneak,
        StopSneak,
        StartSprint,
        StopSprint,
        Jump,
        Land,
    }

    for (entity, mut transform, mut facing_dir, mut state, furniture) in world
        .query::<(
            Entity,
            &mut Transform,
            &mut FacingDirection,
            &mut PlayerControlState,
            Option<&ActorFurniture>,
        )>()
        .iter()
    {
        // Exit the furniture when we start moving.
        // Trigger an activation on the furniture to exit.
        if let Some(furniture) = furniture.as_ref()
            && matches!(
                input,
                ActorInputEvent::Move {
                    direction: _,
                    speed: _
                }
            )
        {
            events.send(ActivationEvent {
                actor: entity,
                target: furniture.furniture,
            });
        }

        if furniture.is_some() {
            continue;
        }

        match input {
            ActorInputEvent::Move { direction, speed } => {
                state.move_direction += direction.to_vec3() * speed;
            }
            ActorInputEvent::TurnYaw(yaw) => {
                transform.rotation = (yaw * transform.rotation).normalize();
                facing_dir.0 = (yaw * facing_dir.0).normalize();
            }
            ActorInputEvent::TurnPitch(pitch) => {
                facing_dir.0 = (facing_dir.0 * pitch).normalize();
            }
            ActorInputEvent::ToggleSneak => {
                let action = if state.sneaking {
                    DeferredAction::StopSneak
                } else {
                    DeferredAction::StartSneak
                };

                actions.push((entity, action));

                state.sneaking ^= true;
            }
            ActorInputEvent::ToggleSprint => {
                // Stop sneaking when we start sprinting.
                // When we stop sprinting this is already false.
                if state.sneaking {
                    actions.push((entity, DeferredAction::StopSneak));
                }

                let action = if state.sprinting {
                    DeferredAction::StopSprint
                } else {
                    DeferredAction::StartSprint
                };

                actions.push((entity, action));
            }
            ActorInputEvent::ToggleWalk => {
                state.walking ^= true;
            }
            ActorInputEvent::WeaponDraw => {
                events.send(WeaponDrawRequest { actor });
            }
            ActorInputEvent::WeaponReload => {
                events.send(GunReloadRequest { actor });
            }
            ActorInputEvent::WeaponAttack => {
                events.send(GunFireRequest { actor });
            }
            ActorInputEvent::SetPerspective(perspective) => {
                commands.insert_one(entity, perspective);
            }
            _ => (),
        }
    }

    for (entity, action) in actions {
        let anim_action = match action {
            DeferredAction::StartSneak | DeferredAction::StopSneak => Action::Sneak,
            DeferredAction::StartSprint => Action::SprintStart,
            DeferredAction::StopSprint => Action::SprintStop,
            DeferredAction::Jump => Action::Jump,
            DeferredAction::Land => Action::Land,
        };

        animation.send_action(world, entity, None, anim_action, executor, events);

        let Ok(mut state) = world.get::<&mut PlayerControlState>(entity) else {
            continue;
        };

        match action {
            DeferredAction::StartSneak => state.sneaking = true,
            DeferredAction::StopSneak => state.sneaking = false,
            DeferredAction::StartSprint => state.sprinting = true,
            DeferredAction::StopSprint => state.sprinting = false,
            DeferredAction::Jump => state.jumping = true,
            DeferredAction::Land => state.jumping = false,
        }
    }

    commands.run_on(world);
}

pub fn apply_player_movements(world: &mut World) {
    let mut buffer = CommandBuffer::new();

    for (entity, mut state, speeds, frozen, _) in world.query_mut::<(
        Entity,
        &mut PlayerControlState,
        &ActorMovementSpeeds,
        Option<&Frozen>,
        &Player,
    )>() {
        if frozen.is_some_and(|v| v.controls) {
            buffer.insert_one(entity, MovementDirection::ZERO);
            continue;
        }

        let direction = state.move_direction.normalize_or_zero();

        // Clear for next iteration.
        state.move_direction = Vec3::ZERO;

        let f_forward = f32::from(direction.z < 0.0) * direction.z * direction.z;
        let f_backward = f32::from(direction.z > 0.0) * direction.z * direction.z;
        let f_left = f32::from(direction.x < 0.0) * direction.x * direction.x;
        let f_right = f32::from(direction.x > 0.0) * direction.x * direction.x;

        let mut speed = 0.0;
        if state.sneaking {
            // FIXME: What to use here, all speeds don't seem to match the game speeds?
            speed += f_forward * speeds.sneak.forward.run;
            speed += f_backward * speeds.sneak.backward.run;
            speed += f_left * speeds.sneak.left.run;
            speed += f_right * speeds.sneak.right.run;
        } else if state.sprinting {
            speed += f_forward * speeds.default.forward.sprint;
            speed += f_backward * speeds.default.backward.sprint;
            speed += f_left * speeds.default.left.sprint;
            speed += f_right * speeds.default.right.sprint;
        } else if state.walking {
            speed += f_forward * speeds.default.forward.walk;
            speed += f_backward * speeds.default.backward.walk;
            speed += f_left * speeds.default.left.walk;
            speed += f_right * speeds.default.right.walk;
        } else {
            speed += f_forward * speeds.default.forward.run;
            speed += f_backward * speeds.default.backward.run;
            speed += f_left * speeds.default.left.run;
            speed += f_right * speeds.default.right.run;
        }

        buffer.insert(
            entity,
            (
                MovementDirection::new_normalized(direction),
                MovementSpeed { speed },
                MovementState {
                    is_moving: direction != Vec3::ZERO,
                    is_sneaking: state.sneaking,
                    is_sprinting: state.sprinting,
                },
            ),
        );
    }

    buffer.run_on(world);
}

#[derive(Clone, Debug)]
pub struct ControllerShape {
    pub offset: Transform,
    pub shape: ColliderShape,
}

/// Defines which inputs are possible for this controller.
#[derive(Clone, Debug, Default)]
pub struct InputControllerMask {
    pub layers: Slab<InputControllerLayer>,
}

impl InputControllerMask {
    /// Returns whether activate controls are enabled.
    pub fn activate(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.activate)
    }

    /// Returns whether camera switch controls are enabled.
    pub fn camera_switch(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.camera_switch)
    }

    /// Returns whether fast travel controls are enabled.
    pub fn fast_travel(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.fast_travel)
    }

    /// Returns whether favorites controls are enabled.
    pub fn favorites(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.favorites)
    }

    /// Returns whether fighting controls are enabled.
    pub fn fighting(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.fighting)
    }

    /// Returns whether journal controls are enabled.
    pub fn journal(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.journal)
    }

    /// Returns whether jumping controls are enabled.
    pub fn jumping(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.jumping)
    }

    /// Returns whether looking controls are enabled.
    pub fn looking(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.looking)
    }

    /// Returns whether menu controls are enabled.
    pub fn menu(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.menu)
    }

    /// Returns whether movement controls are enabled.
    pub fn movement(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.movement)
    }

    /// Returns whether sneaking controls are enabled.
    pub fn sneaking(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.sneaking)
    }

    /// Returns whether VATS controls are enabled.
    pub fn vats(&self) -> bool {
        self.layers.iter().all(|(_, l)| l.vats)
    }
}

#[derive(Copy, Clone, Debug)]
pub struct InputControllerLayer {
    pub activate: bool,
    pub camera_switch: bool,
    pub fast_travel: bool,
    pub favorites: bool,
    pub fighting: bool,
    pub journal: bool,
    pub jumping: bool,
    pub looking: bool,
    pub menu: bool,
    pub movement: bool,
    pub running: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub vats: bool,
    pub z_key: bool,
}

impl Default for InputControllerLayer {
    fn default() -> Self {
        Self {
            activate: true,
            camera_switch: true,
            fast_travel: true,
            favorites: true,
            fighting: true,
            journal: true,
            jumping: true,
            looking: true,
            menu: true,
            movement: true,
            running: true,
            sneaking: true,
            sprinting: true,
            vats: true,
            z_key: true,
        }
    }
}
