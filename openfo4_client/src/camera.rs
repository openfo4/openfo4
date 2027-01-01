use std::f32::consts::PI;

use glam::Vec3;
use openfo4_animation::skeleton::{BoneId, SkeletonInstance};
use openfo4_common::components::Transform;
use openfo4_core::ecs::{Entity, World};
use openfo4_core::record::RecordId;
use openfo4_game::assets::nif::NIF_TO_METERS;
use openfo4_game::components::{Player, PlayerCameraTransform, PlayerPerspective, WorldSpace};
use openfo4_game::state::GameState;
use openfo4_game::state::inputs::ActorInputEvent;
use openfo4_game::systems::FacingDirection;

use crate::input::InputEvent;
use crate::render::RenderState;

// Distances in CK units.
const CAMERA_DISTANCE_MIN: f32 = 150.0;
const CAMERA_DISTANCE_MAX: f32 = 400.0;

#[derive(Clone, Debug)]
pub struct CameraState {
    pub transform: Transform,
    pub worldspace: WorldSpace,
    mode: CameraMode,
    player: Entity,
    bone: BoneId,
    distance: f32,
    pub fov: f32,
    freecam: bool,
}

impl CameraState {
    pub fn new(world: &World) -> Option<Self> {
        let mut player = None;
        let mut bone = None;
        for (entity, skeleton, _) in world.query::<(Entity, &SkeletonInstance, &Player)>().iter() {
            let Some(b) = skeleton
                .skeleton
                .bones()
                .iter()
                .find(|bone| bone.name.eq_ignore_ascii_case("camera"))
            else {
                tracing::error!("cannot attach camera, player skeleton has no camera bone");
                continue;
            };

            player = Some(entity);
            bone = Some(b.id);
        }

        let player = player?;
        let bone = bone?;

        Some(Self {
            transform: Transform::IDENTITY,
            worldspace: WorldSpace {
                record: RecordId::DANGLING,
                is_interior: false,
            },
            mode: CameraMode::First,
            player,
            bone,
            distance: CAMERA_DISTANCE_MIN,
            fov: PI / 4.0,
            freecam: false,
        })
    }

    pub fn update(&mut self, game: &mut GameState<RenderState>) {
        let world = &mut game.world;

        if self.freecam {
            return;
        }

        let transform = *world.get::<&Transform>(self.player).unwrap();
        let worldspace = *world.get::<&WorldSpace>(self.player).unwrap();
        let skeleton = world.get::<&SkeletonInstance>(self.player).unwrap();
        let facing = world.get::<&FacingDirection>(self.player).unwrap().0;

        let distance = match self.mode {
            CameraMode::First => 0.0,
            CameraMode::Third => self.distance,
        };
        let offset = Vec3::new(0.0, 0.0, distance * NIF_TO_METERS);

        self.transform = transform * skeleton.transforms.global(self.bone);
        self.transform.rotation = facing;
        self.transform.translation += self.transform.rotation * offset;

        self.worldspace = worldspace;

        drop(skeleton);

        world
            .insert_one(self.player, PlayerCameraTransform(self.transform))
            .unwrap();
    }

    pub fn send_input(&mut self, game: &mut GameState<RenderState>, event: InputEvent) -> bool {
        match event {
            InputEvent::Actor(ActorInputEvent::Move { direction, speed }) if self.freecam => {
                self.transform.translation +=
                    self.transform.rotation * (direction.to_vec3() * speed);
                true
            }
            InputEvent::Actor(ActorInputEvent::TurnYaw(yaw)) if self.freecam => {
                self.transform.rotation = (yaw * self.transform.rotation).normalize();
                true
            }
            InputEvent::Actor(ActorInputEvent::TurnPitch(pitch)) if self.freecam => {
                self.transform.rotation = (self.transform.rotation * pitch).normalize();
                true
            }
            InputEvent::ToggleCameraMode => {
                self.mode = match self.mode {
                    CameraMode::First => CameraMode::Third,
                    CameraMode::Third => CameraMode::First,
                };

                match self.mode {
                    CameraMode::First => {
                        game.send_actor_input(
                            self.player,
                            ActorInputEvent::SetPerspective(PlayerPerspective::First),
                        );
                    }
                    CameraMode::Third => {
                        game.send_actor_input(
                            self.player,
                            ActorInputEvent::SetPerspective(PlayerPerspective::Third),
                        );
                    }
                }

                true
            }
            InputEvent::ToggleFreeCamera => {
                self.freecam ^= true;
                true
            }
            _ => false,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
enum CameraMode {
    #[default]
    First,
    Third,
}
