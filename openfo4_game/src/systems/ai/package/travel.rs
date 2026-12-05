use crate::systems::ai::package::{Procedure, VariableId};
use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct Travel {
    variables: TravelVariables,
}

impl Behavior for Travel {
    fn start(&mut self, ctx: &mut Context<'_>) {}

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        Status::Running
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {}
}

#[derive(Copy, Clone, Debug)]
struct TravelVariables {
    destination: Option<VariableId>,
    ride_horse_if_possible: Option<VariableId>,
    prefer_preferred_path: Option<VariableId>,
    use_soft_radius: Option<VariableId>,
    ignore_marker_orientation: Option<VariableId>,
}

impl Procedure for Travel {
    fn load<T>(mut inputs: T) -> Self
    where
        T: Iterator<Item = Option<VariableId>>,
    {
        let destination = inputs.next().flatten();
        let ride_horse_if_possible = inputs.next().flatten();
        let prefer_preferred_path = inputs.next().flatten();
        let use_soft_radius = inputs.next().flatten();
        let ignore_marker_orientation = inputs.next().flatten();

        Self {
            variables: TravelVariables {
                destination,
                ride_horse_if_possible,
                prefer_preferred_path,
                use_soft_radius,
                ignore_marker_orientation,
            },
        }
    }
}
