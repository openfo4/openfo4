use crate::systems::ai::package::{Procedure, VariableId};
use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct Sit {
    variables: SitVariables,
}

impl Behavior for Sit {
    fn start(&mut self, ctx: &mut Context<'_>) {}

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        Status::Running
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {}
}

#[derive(Copy, Clone, Debug)]
struct SitVariables {
    target: Option<VariableId>,
}

impl Procedure for Sit {
    fn load<T>(mut inputs: T) -> Self
    where
        T: Iterator<Item = Option<VariableId>>,
    {
        let target = inputs.next().flatten();

        Self {
            variables: SitVariables { target },
        }
    }
}
