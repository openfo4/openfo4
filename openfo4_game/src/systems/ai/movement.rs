use glam::{Quat, Vec3};
use openfo4_ai::navmesh::{Agent, Path};
use openfo4_common::components::Transform;
use openfo4_common::math::Ray;
use openfo4_core::transform::ConvertCoordinateSystem;
use openfo4_tracing::trace_span;

use crate::components::MovementState;
use crate::systems::FacingDirection;
use crate::systems::ai::{Behavior, Context, Status};
use crate::systems::movement::{MovementDirection, MovementSpeed};

const TARGET_REACHED_THRESHOLD: f32 = 0.2;

#[derive(Clone, Debug)]
pub struct MoveTo {
    target: Vec3,
    state: PathState,
    speed: f32,
}

impl MoveTo {
    pub fn new(target: Vec3, speed: f32) -> Self {
        Self {
            target,
            state: PathState::None,
            speed,
        }
    }
}

impl Behavior for MoveTo {
    fn start(&mut self, ctx: &mut Context<'_>) {
        let Ok(position) = ctx.world.get::<&Transform>(ctx.entity) else {
            self.state = PathState::Failed;
            return;
        };

        let Some(navmesh) = ctx.navmeshes.get(&ctx.worldspace) else {
            self.state = PathState::Failed;
            return;
        };

        let mut start = position.translation;
        if let Some(toi) = navmesh.cast_ray(Ray::new(start, Vec3::Y), 100.0) {
            start += toi * Vec3::Y;
        }

        start += 0.001 * Vec3::Y;

        let Some(path) = navmesh.search(
            &Agent {
                position: start,
                width: 1.0,
            },
            self.target,
        ) else {
            self.state = PathState::Failed;
            return;
        };

        let index = ctx.paths.insert((ctx.entity, path.clone()));
        self.state = PathState::Moving(path, index);
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        let _span = trace_span!("MoveTo::update").entered();

        match &mut self.state {
            PathState::None => unreachable!(),
            PathState::Moving(path, index) => loop {
                let Some(waypoint) = path.waypoints.first() else {
                    ctx.paths.remove(*index);
                    self.state = PathState::Reached;

                    ctx.world
                        .insert(
                            ctx.entity,
                            (MovementDirection::ZERO, MovementSpeed::default()),
                        )
                        .ok();

                    return Status::Success;
                };

                let Ok(transform) = ctx.world.get::<&Transform>(ctx.entity).map(|v| *v) else {
                    ctx.paths.remove(*index);
                    self.state = PathState::Failed;
                    return Status::Failure;
                };

                let delta = waypoint - transform.translation;
                if delta.length_squared() < TARGET_REACHED_THRESHOLD {
                    path.waypoints.remove(0);
                    continue;
                }

                let facing_dir = ctx
                    .world
                    .get::<&FacingDirection>(ctx.entity)
                    .map(|f| f.0)
                    .unwrap_or_default();
                let dir = facing_dir.conjugate() * delta.normalize_or_zero();

                ctx.world
                    .insert(
                        ctx.entity,
                        (
                            MovementDirection::new_normalized(dir),
                            MovementSpeed { speed: self.speed },
                            MovementState {
                                is_moving: true,
                                is_sneaking: false,
                                is_sprinting: false,
                            },
                        ),
                    )
                    .unwrap();

                return Status::Running;
            },
            PathState::Failed => Status::Failure,
            PathState::Reached => Status::Success,
        }
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {
        if let PathState::Moving(_, index) = &self.state {
            ctx.paths.remove(*index);
            self.state = PathState::None;
        }

        ctx.world
            .insert_one(ctx.entity, MovementDirection::ZERO)
            .ok();
    }
}

#[derive(Clone, Debug)]
enum PathState {
    None,
    Moving(Path, usize),
    Reached,
    Failed,
}

#[derive(Clone, Debug)]
pub struct LookAt {
    target: Vec3,
}

impl LookAt {
    pub fn new(target: Vec3) -> Self {
        Self { target }
    }
}

impl Behavior for LookAt {
    fn start(&mut self, _ctx: &mut Context<'_>) {}

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        let (Ok(mut transform), Ok(mut facing_dir)) = (
            ctx.world.get::<&mut Transform>(ctx.entity),
            ctx.world.get::<&mut FacingDirection>(ctx.entity),
        ) else {
            return Status::Failure;
        };

        let mut target = self.target;

        facing_dir.0 = transform.looking_at(target, Vec3::Y).rotation;

        target.y = transform.translation.y;
        transform.rotation =
            transform.looking_at(target, Vec3::Y).rotation * Quat::IDENTITY.to_opengl();

        Status::Success
    }

    fn finish(&mut self, _ctx: &mut Context<'_>) {}
}
