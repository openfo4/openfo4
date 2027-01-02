use openfo4_common::components::Transform;
use openfo4_tasks::Task;
use openfo4_tracing::trace_span;

use crate::state::level::loader::EntityRef;
use crate::systems::ai::movement::LookAt;
use crate::systems::ai::package::{PackageVariableSet, Procedure, Value, VariableId};
use crate::systems::ai::shared::weapon::{EquipWeapon, SelectWeaponCriteria};
use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct UseWeapon {
    variables: UseWeaponVariables,
    equip: Option<EquipWeapon>,
    status: Status,
    target: TargetState,
    mode: Mode,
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
    fn start(&mut self, ctx: &mut Context<'_>) {
        let _span = trace_span!("UseWeapon::start").entered();

        let vars = ctx.data::<PackageVariableSet>();

        let weapon = self.variables.weapon.map(|v| vars.get(v));
        let target = self.variables.target.map(|v| vars.get(v));
        let aim_without_firing = self.variables.aim_without_firing.map(|v| vars.get(v));

        let Some(Value::Target(target)) = target else {
            self.status = Status::Failure;
            return;
        };

        let Some(task) = target.load(ctx) else {
            tracing::error!("failed to select target");
            self.status = Status::Failure;
            return;
        };

        self.target = TargetState::Load(task);

        self.equip = match weapon {
            Some(Value::Target(weapon)) => {
                Some(EquipWeapon::new(SelectWeaponCriteria::Target(weapon)))
            }
            _ => Some(EquipWeapon::new(SelectWeaponCriteria::HighestDps)),
        };

        if aim_without_firing.and_then(|v| v.to_bool()) == Some(true) {
            self.mode = Mode::Aim;
        } else {
        }

        self.status = Status::Success;
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        let _span = trace_span!("UseWeapon::update").entered();

        if self.status == Status::Failure {
            return Status::Failure;
        }

        if let Some(equip) = &mut self.equip {
            let status = equip.update(ctx);
            if status == Status::Running {
                return Status::Running;
            }

            equip.finish(ctx);
            self.equip = None;
            if status == Status::Failure {
                self.status = Status::Failure;
                return Status::Failure;
            }
        }

        let target = match &mut self.target {
            TargetState::None => return Status::Failure,
            TargetState::Load(task) => {
                let Some(target) = task.get_output() else {
                    return Status::Running;
                };

                let Some(target) = target else {
                    self.status = Status::Failure;
                    return Status::Failure;
                };

                self.target = TargetState::Entity(target);
                return Status::Running;
            }
            TargetState::Entity(entity) => entity,
        };

        let target = *ctx.world.get::<&Transform>(target.entity()).unwrap();
        let mut look = LookAt::new(target.translation);
        look.start(ctx);

        if look.update(ctx) != Status::Success {
            look.finish(ctx);
            return Status::Running;
        }

        match self.mode {
            Mode::Aim => Status::Running,
        }
    }

    fn finish(&mut self, _ctx: &mut Context<'_>) {
        let _span = trace_span!("UseWeapon::finish").entered();
    }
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
            equip: None,
            mode: Mode::Aim,
            status: Status::Success,
            target: TargetState::None,
        }
    }
}

#[derive(Copy, Clone, Debug)]
enum Mode {
    Aim,
}

#[derive(Debug)]
enum TargetState {
    None,
    Entity(EntityRef),
    Load(Task<Option<EntityRef>>),
}
