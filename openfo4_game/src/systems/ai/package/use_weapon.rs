use crate::systems::ai::package::{Procedure, VariableId};
use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct UseWeapon {
    variables: UseWeaponVariables,
}

#[derive(Copy, Clone, Debug)]
struct UseWeaponVariables {
    location: Option<VariableId>,
    weapon: Option<VariableId>,
    target: Option<VariableId>,
    always_hit: Option<VariableId>,
    headtrack_target: Option<VariableId>,
    volley_fire: Option<VariableId>,
    crouch_reload: Option<VariableId>,
    do_no_damage: Option<VariableId>,
    hold_when_blocked: Option<VariableId>,
    volley_wait_min: Option<VariableId>,
    volley_wait_max: Option<VariableId>,
    volleys_to_fire: Option<VariableId>,
    volley_shots_min: Option<VariableId>,
    volley_shots_max: Option<VariableId>,
    allow_combat_start: Option<VariableId>,
    aim_without_firing: Option<VariableId>,
    always_power_attach: Option<VariableId>,
    block_percent: Option<VariableId>,
    power_attack_percent: Option<VariableId>,
    body_location: Option<VariableId>,
}

impl Behavior for UseWeapon {
    fn start(&mut self, ctx: &mut Context<'_>) {}

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        todo!()
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {}
}

impl Procedure for UseWeapon {
    fn load<T>(mut inputs: T) -> Self
    where
        T: Iterator<Item = Option<VariableId>>,
    {
        let location = inputs.next().flatten();
        let weapon = inputs.next().flatten();
        let target = inputs.next().flatten();
        let always_hit = inputs.next().flatten();
        let headtrack_target = inputs.next().flatten();
        let volley_fire = inputs.next().flatten();
        let crouch_reload = inputs.next().flatten();
        let do_no_damage = inputs.next().flatten();
        let hold_when_blocked = inputs.next().flatten();
        let volley_wait_min = inputs.next().flatten();
        let volley_wait_max = inputs.next().flatten();
        let volleys_to_fire = inputs.next().flatten();
        let volley_shots_min = inputs.next().flatten();
        let volley_shots_max = inputs.next().flatten();
        let allow_combat_start = inputs.next().flatten();
        let aim_without_firing = inputs.next().flatten();
        let always_power_attach = inputs.next().flatten();
        let block_percent = inputs.next().flatten();
        let power_attack_percent = inputs.next().flatten();
        let body_location = inputs.next().flatten();

        Self {
            variables: UseWeaponVariables {
                location,
                weapon,
                target,
                always_hit,
                headtrack_target,
                volley_fire,
                crouch_reload,
                do_no_damage,
                hold_when_blocked,
                volley_wait_min,
                volley_wait_max,
                volleys_to_fire,
                volley_shots_min,
                volley_shots_max,
                allow_combat_start,
                aim_without_firing,
                always_power_attach,
                block_percent,
                power_attack_percent,
                body_location,
            },
        }
    }
}
