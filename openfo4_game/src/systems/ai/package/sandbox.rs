use openfo4_tracing::trace_span;

use crate::systems::ai::package::Procedure;
use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct Sandbox {
    variables: SandboxVariables,
}

impl Behavior for Sandbox {
    fn start(&mut self, ctx: &mut Context<'_>) {}

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        Status::Running
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {}
}

#[derive(Copy, Clone, Debug)]
pub struct SandboxVariables {}

impl Procedure for Sandbox {
    fn load<T>(inputs: T) -> Self
    where
        T: Iterator<Item = Option<super::VariableId>>,
    {
        Self {
            variables: SandboxVariables {},
        }
    }
}
