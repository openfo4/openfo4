use crate::systems::ai::package::Procedure;
use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct Eat {
    variables: EatVariables,
}

impl Behavior for Eat {
    fn start(&mut self, ctx: &mut Context<'_>) {}

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        Status::Running
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {}
}

#[derive(Copy, Clone, Debug)]
pub struct EatVariables {}

impl Procedure for Eat {
    fn load<T>(inputs: T) -> Self
    where
        T: Iterator<Item = Option<super::VariableId>>,
    {
        Self {
            variables: EatVariables {},
        }
    }
}
