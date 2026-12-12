use openfo4_esp::records::package::ObjectType;

use crate::systems::ai::package::TargetValue;
use crate::systems::ai::{Behavior, Context, Status};
use crate::systems::inventory::{EquipItemEvent, Inventory, InventoryKey, ItemData, WeaponType};
use crate::systems::{WeaponDrawRequest, WeaponDrawnEvent};

/// Makes the actor equip a weapon.
///
/// The behavior succeeds when a weapon is equipped, and fails if the actor has no weapons in its
/// inventory.
#[derive(Debug)]
pub struct EquipWeapon {
    status: Status,
    wait: Option<InventoryKey>,
    criteria: SelectWeaponCriteria,
}

impl EquipWeapon {
    pub fn new(criteria: SelectWeaponCriteria) -> Self {
        Self {
            status: Status::Success,
            wait: None,
            criteria,
        }
    }
}

impl Behavior for EquipWeapon {
    fn start(&mut self, ctx: &mut Context<'_>) {
        self.status = Status::Success;
        self.wait = None;

        let Ok(inventory) = ctx.world.get::<&Inventory>(ctx.entity) else {
            self.status = Status::Failure;
            return;
        };

        let mut best_weapon = None;

        match self.criteria {
            SelectWeaponCriteria::HighestDps => {
                let mut best_weapon_score = 0;

                for (id, item) in inventory.items() {
                    let ItemData::Weapon(weapon) = &item.data else {
                        continue;
                    };

                    let damage = weapon.damage.values().sum();
                    if damage > best_weapon_score {
                        best_weapon = Some(id);
                        best_weapon_score = damage;
                    }
                }
            }
            SelectWeaponCriteria::Target(TargetValue::Type(ty)) => {
                for (id, item) in inventory.items() {
                    let ItemData::Weapon(weapon) = &item.data else {
                        continue;
                    };

                    let is_ok = match ty {
                        ObjectType::WeaponsMelee => weapon.ty == WeaponType::Melee,
                        ObjectType::WeaponsRanged => weapon.ty == WeaponType::Gun,
                        ObjectType::WeaponsAny => true,
                        _ => false,
                    };

                    if is_ok {
                        best_weapon = Some(id);
                        break;
                    }
                }
            }
            SelectWeaponCriteria::Target(_) => {}
        }

        if let Some(id) = best_weapon {
            let item = inventory.get(id).unwrap();

            if !item.equipped {
                let item_id = item.item;
                drop(inventory);

                ctx.send_event(EquipItemEvent {
                    actor: ctx.entity,
                    item: item_id,
                });
                self.wait = Some(id);
            }
        }
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        let Some(id) = self.wait else {
            return self.status;
        };

        let Ok(inventory) = ctx.world.get::<&Inventory>(ctx.entity) else {
            return Status::Failure;
        };

        if let Some(item) = inventory.get(id)
            && item.equipped
        {
            return Status::Running;
        }

        self.wait = None;
        self.status = Status::Success;
        self.status
    }

    fn finish(&mut self, _ctx: &mut Context<'_>) {
        self.wait = None;
        self.status = Status::Success;
    }
}

#[derive(Debug)]
pub struct DrawWeapon {
    status: Status,
    wait_for_event: bool,
}

impl DrawWeapon {
    pub fn new() -> Self {
        Self {
            status: Status::Success,
            wait_for_event: false,
        }
    }
}

impl Behavior for DrawWeapon {
    fn start(&mut self, ctx: &mut Context<'_>) {
        let Ok(inventory) = ctx.world.get::<&Inventory>(ctx.entity) else {
            self.status = Status::Failure;
            return;
        };

        let mut has_equipped_weapon = false;
        for (_, item) in inventory.items() {
            if !item.equipped {
                continue;
            }

            let ItemData::Weapon(weapon) = &item.data else {
                continue;
            };

            has_equipped_weapon = true;
            // Weapon is already equipped.
            if weapon.drawn {
                self.status = Status::Success;
                return;
            }
        }

        drop(inventory);

        if has_equipped_weapon {
            ctx.send_event(WeaponDrawRequest { actor: ctx.entity });
            self.wait_for_event = true;
        } else {
            self.status = Status::Failure;
        }
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        if !self.wait_for_event {
            return self.status;
        }

        for event in ctx.read_events::<WeaponDrawnEvent>() {
            if event.actor == ctx.entity {
                self.wait_for_event = false;
                self.status = Status::Success;
                return self.status;
            }
        }

        Status::Running
    }

    fn finish(&mut self, _ctx: &mut Context<'_>) {
        self.status = Status::Success;
        self.wait_for_event = false;
    }
}

#[derive(Clone, Debug)]
pub enum SelectWeaponCriteria {
    Target(TargetValue),
    HighestDps,
}
