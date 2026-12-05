use crate::systems::ai::package::{Procedure, VariableId};
use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct Wait {
    variables: WaitVariables,
}

impl Behavior for Wait {
    fn start(&mut self, ctx: &mut Context<'_>) {}

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        Status::Running
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {}
}

#[derive(Copy, Clone, Debug)]
struct WaitVariables {
    seconds: Option<VariableId>,
    stop_movement: Option<VariableId>,
}

impl Procedure for Wait {
    fn load<T>(mut inputs: T) -> Self
    where
        T: Iterator<Item = Option<VariableId>>,
    {
        let seconds = inputs.next().flatten();
        let stop_movement = inputs.next().flatten();

        Self {
            variables: WaitVariables {
                seconds,
                stop_movement,
            },
        }
    }
}
