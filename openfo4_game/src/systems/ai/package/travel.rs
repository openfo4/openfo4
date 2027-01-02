use openfo4_common::components::Transform;
use openfo4_tasks::Task;
use openfo4_tracing::trace_span;

use crate::state::level::loader::EntityRef;
use crate::systems::ai::movement::MoveTo;
use crate::systems::ai::package::{Location, PackageVariableSet, Procedure, VariableId};
use crate::systems::ai::{Behavior, Context, Status};

const TARGET_MAX_TRANSLATION_DIFF: f32 = 0.1;
const TARGET_MAX_ROTATION_DIFF: f32 = 0.1;
const TARGET_UPDATE_TICKS: u8 = 15;

#[derive(Debug)]
pub struct Travel {
    variables: TravelVariables,
    destination: DestState,
    ignore_orientation: bool,
}

impl Behavior for Travel {
    fn start(&mut self, ctx: &mut Context<'_>) {
        let _span = trace_span!("Travel::start").entered();

        let vars = ctx.data::<PackageVariableSet>();

        let Some(dst) = self.variables.destination else {
            return;
        };

        let dst = vars.get(dst);
        let dst = dst.to_location().unwrap();

        let Some(task) = dst.load(ctx) else {
            self.destination = DestState::Failed;
            return;
        };

        self.destination = DestState::Load(task);

        self.ignore_orientation = self
            .variables
            .ignore_marker_orientation
            .and_then(|var| vars.get(var).to_bool())
            .unwrap_or(false);
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        let _span = trace_span!("Travel::update").entered();

        loop {
            match &mut self.destination {
                DestState::Load(task) => {
                    let Some(dst) = task.get_output() else {
                        return Status::Running;
                    };

                    let Some(dst) = dst else {
                        self.destination = DestState::Failed;
                        return Status::Failure;
                    };

                    self.destination = DestState::Dest(match dst {
                        Location::Static(transform) => Dest::Static {
                            transform,
                            moveto: None,
                        },
                        Location::Reference(target) => Dest::Reference {
                            target,
                            moveto: None,
                            cached: CachedTransform::default(),
                        },
                    });
                }
                DestState::Dest(Dest::Static { transform, moveto }) => {
                    let to = moveto.get_or_insert_with(|| {
                        let mut moveto = MoveTo::new(transform.translation, 225.0);
                        moveto.start(ctx);
                        moveto
                    });

                    let status = to.update(ctx);
                    match status {
                        Status::Running => return Status::Running,
                        Status::Failure => {
                            to.finish(ctx);
                            *moveto = None;
                            self.destination = DestState::Failed;
                        }
                        Status::Success => {
                            to.finish(ctx);
                            *moveto = None;
                            self.destination = DestState::Reached;

                            // TODO: Orientation
                        }
                    }
                }
                DestState::Dest(Dest::Reference {
                    target,
                    moveto,
                    cached,
                }) => {
                    // We want to avoid recomputing a new path every tick.
                    // Instead we only load the new target transform every few ticks
                    // and we only recompute a new path when the transform changed significantly.
                    if cached.tick == 0 {
                        let transform = *ctx.world.get::<&Transform>(target.entity()).unwrap();
                        let mut updated = false;
                        if !cached
                            .transform
                            .translation
                            .abs_diff_eq(transform.translation, TARGET_MAX_TRANSLATION_DIFF)
                        {
                            cached.transform.translation = transform.translation;
                            updated = true;
                        }

                        if !cached
                            .transform
                            .rotation
                            .abs_diff_eq(transform.rotation, TARGET_MAX_ROTATION_DIFF)
                            && !self.ignore_orientation
                        {
                            cached.transform.rotation = transform.rotation;
                            updated = true;
                        }

                        cached.tick = TARGET_UPDATE_TICKS;

                        if updated {
                            if let Some(mut to) = moveto.take() {
                                to.finish(ctx);
                            }

                            let mut to = MoveTo::new(transform.translation, 225.0);
                            to.start(ctx);
                            *moveto = Some(to);
                        }
                    }

                    cached.tick -= 1;

                    let to = moveto.as_mut().unwrap();

                    let status = to.update(ctx);
                    match status {
                        Status::Running => return Status::Running,
                        Status::Failure => {
                            to.finish(ctx);
                            *moveto = None;
                            self.destination = DestState::Failed;
                        }
                        Status::Success => {
                            to.finish(ctx);
                            *moveto = None;
                            self.destination = DestState::Reached;

                            // TODO: Orientation
                        }
                    }
                }
                DestState::Reached => return Status::Success,
                DestState::Failed => return Status::Failure,
            }

            return Status::Running;
        }
    }

    fn finish(&mut self, _ctx: &mut Context<'_>) {
        let _span = trace_span!("Travel::finish").entered();

        self.destination = DestState::Failed;
    }
}

#[derive(Copy, Clone, Debug)]
struct TravelVariables {
    destination: Option<VariableId>,
    // ride_horse_if_possible: Option<VariableId>,
    // prefer_preferred_path: Option<VariableId>,
    // use_soft_radius: Option<VariableId>,
    ignore_marker_orientation: Option<VariableId>,
}

impl Procedure for Travel {
    fn load<T>(mut inputs: T) -> Self
    where
        T: Iterator<Item = Option<VariableId>>,
    {
        let destination = inputs.next().flatten();
        // let ride_horse_if_possible = inputs.next().flatten();
        // let prefer_preferred_path = inputs.next().flatten();
        // let use_soft_radius = inputs.next().flatten();
        let ignore_marker_orientation = inputs.next().flatten();

        Self {
            variables: TravelVariables {
                destination,
                // ride_horse_if_possible,
                // prefer_preferred_path,
                // use_soft_radius,
                ignore_marker_orientation,
            },
            destination: DestState::Failed,
            ignore_orientation: false,
        }
    }
}

#[derive(Debug)]
enum DestState {
    Load(Task<Option<Location>>),
    Dest(Dest),
    Reached,
    Failed,
}

#[derive(Debug)]
enum Dest {
    Static {
        transform: Transform,
        moveto: Option<MoveTo>,
    },
    Reference {
        target: EntityRef,
        moveto: Option<MoveTo>,
        cached: CachedTransform,
    },
}

#[derive(Copy, Clone, Debug, Default)]
struct CachedTransform {
    tick: u8,
    transform: Transform,
}
