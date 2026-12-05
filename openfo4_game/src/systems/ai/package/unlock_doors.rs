use crate::systems::ai::package::{Procedure, VariableId};
use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct UnlockDoors {
    variables: UnlockDoorsVariables,
}

impl Behavior for UnlockDoors {
    fn start(&mut self, ctx: &mut Context<'_>) {}

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        Status::Running
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {}
}

#[derive(Copy, Clone, Debug)]
struct UnlockDoorsVariables {
    location: Option<VariableId>,
}

impl Procedure for UnlockDoors {
    fn load<T>(mut inputs: T) -> Self
    where
        T: Iterator<Item = Option<VariableId>>,
    {
        let location = inputs.next().flatten();

        Self {
            variables: UnlockDoorsVariables { location },
        }
    }
}
