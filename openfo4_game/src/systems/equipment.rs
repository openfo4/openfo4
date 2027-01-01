mod visibility;

use std::sync::Arc;

use hashbrown::{HashMap, HashSet};
use openfo4_asset::AssetLoader;
use openfo4_core::ecs::{CommandBuffer, Entity, World};
use openfo4_core::events::EventBus;
use openfo4_tasks::{FuturePool, Task, TaskId, TaskPool};
use openfo4_tracing::trace_span;

use crate::events::inventory::{ItemEquippedEvent, ItemUnequippedEvent};
use crate::state::equipment::EquipmentItemModels;
use crate::state::esp::EspLoader;
use crate::state::hardcoded::KEYWORD_FEMALE;
use crate::state::npc::ObjectKeywords;
use crate::systems::attachments::{AttachmentId, Attachments};
use crate::systems::equipment::visibility::VisibilityTracker;
use crate::systems::inventory::{Inventory, InventoryKey, ItemData};

pub struct EquipmentSystem {
    esp: Arc<EspLoader>,
    loader: AssetLoader,
    pool: Arc<TaskPool>,
    tasks: FuturePool<Task<(EquipmentItemModels, Entity, InventoryKey)>>,
    entities: HashMap<Entity, Equipment>,
}

impl EquipmentSystem {
    pub fn new(esp: Arc<EspLoader>, loader: AssetLoader, pool: Arc<TaskPool>) -> Self {
        Self {
            esp,
            loader,
            pool,
            tasks: FuturePool::new(),
            entities: HashMap::new(),
        }
    }

    pub fn process_equipment_events(&mut self, world: &mut World, events: &mut EventBus) {
        let _span = trace_span!("EquipmentSystem::process_equipment_events").entered();

        let mut view = world.view::<(
            &mut Inventory,
            &mut Attachments,
            &ObjectKeywords,
            &EquipmentVisible,
        )>();

        let mut commands = CommandBuffer::new();
        let mut visibility_changed = HashSet::new();

        for entity in world.component_added::<EquipmentVisible>() {
            let Some((inventory, _, _, _)) = view.get_mut(entity) else {
                continue;
            };

            let mut equipment = Equipment::default();

            for (slot, item) in inventory.items() {
                if !item.equipped {
                    continue;
                }

                let prev = equipment.items.insert(slot, State::default());
                debug_assert!(prev.is_none());

                equipment
                    .visibility
                    .add(item.visibility.clone(), slot, |key, slots| {
                        let state = equipment.items.get_mut(&key).unwrap();
                        state.visible.clear();
                        state.visible.extend(slots);
                        visibility_changed.insert((entity, key));
                    });
            }

            let prev = self.entities.insert(entity, equipment);
            debug_assert!(prev.is_none());
        }

        for entity in world.component_removed::<EquipmentVisible>() {
            // Removed and re-added in the same frame.
            if view.contains(entity) {
                continue;
            }

            let Some(equipment) = self.entities.remove(&entity) else {
                continue;
            };

            for item in equipment.items.into_values() {
                match item.attachment {
                    Some(Attachment::Visible(keys)) => {
                        if let Some((_, mut attachments, _, _)) = view.get_mut(entity) {
                            for key in keys {
                                let cmds = attachments.detach(entity, key);
                                commands.extend([cmds]);
                            }
                        }
                    }
                    Some(Attachment::Loading(task)) => {
                        self.tasks.remove(task);
                    }
                    _ => {}
                }
            }
        }

        for event in events.read::<ItemEquippedEvent>() {
            let Some((inventory, _, _, _)) = view.get_mut(event.actor) else {
                continue;
            };

            let Some(item) = inventory.get(event.slot) else {
                continue;
            };

            let equipment = self.entities.get_mut(&event.actor).unwrap();

            // If `EquipmentVisible` was added in the same frame as the item
            // was equipped we have already added it.
            if equipment
                .items
                .try_insert(event.slot, State::default())
                .is_err()
            {
                continue;
            }

            equipment
                .visibility
                .add(item.visibility.clone(), event.slot, |key, slots| {
                    let state = equipment.items.get_mut(&key).unwrap();
                    state.visible.clear();
                    state.visible.extend(slots);
                    visibility_changed.insert((event.actor, key));
                });
        }

        for event in events.read::<ItemUnequippedEvent>() {
            let Some(equipment) = self.entities.get_mut(&event.actor) else {
                continue;
            };

            equipment.visibility.remove(event.slot, |key, slots| {
                let item = equipment.items.get_mut(&key).unwrap();
                item.visible.clear();
                item.visible.extend(slots);
                visibility_changed.insert((event.actor, key));
            });

            let Some(state) = equipment.items.remove(&event.slot) else {
                continue;
            };

            match state.attachment {
                Some(Attachment::Visible(keys)) => {
                    if let Some((_, mut attachments, _, _)) = view.get_mut(event.actor) {
                        for key in keys {
                            let cmds = attachments.detach(event.actor, key);
                            commands.extend([cmds]);
                        }
                    }
                }
                Some(Attachment::Loading(task)) => {
                    self.tasks.remove(task);
                }
                None => {}
            }
        }

        for (entity, slot) in visibility_changed {
            let (inventory, mut attachments, keywords, _) = view.get_mut(entity).unwrap();

            let equipment = self.entities.get_mut(&entity).unwrap();

            // `None` if the item was unequipped.
            let Some(state) = equipment.items.get_mut(&slot) else {
                continue;
            };

            // If this returns `None` the inventory is in an inconsistent state
            // and removed an item without emitting an unequip event.
            // This is invalid.
            let item = inventory.get(slot).unwrap();

            // Drop previously visible attachments.
            match state.attachment.take() {
                Some(Attachment::Visible(keys)) => {
                    for key in keys {
                        let cmds = attachments.detach(entity, key);
                        commands.extend([cmds]);
                    }
                }
                Some(Attachment::Loading(task)) => {
                    self.tasks.remove(task);
                }
                None => {}
            }

            let female = keywords.contains(KEYWORD_FEMALE);

            let id = item.item;
            let attachments = item.attachments.clone();
            let keywords = item.combined_keywords.clone();

            let esp = self.esp.clone();
            let loader = self.loader.clone();
            let visible = state.visible.clone();
            let task = self.pool.spawn(async move {
                let models = EquipmentItemModels::load(
                    &loader,
                    &esp,
                    id,
                    &attachments,
                    female,
                    &visible,
                    &keywords,
                )
                .await;

                (models, entity, slot)
            });

            let id = self.tasks.insert(task);
            state.attachment = Some(Attachment::Loading(id));
        }

        while let Some((_, (models, entity, slot))) = self.tasks.try_poll() {
            let (mut inventory, mut attachments, _, _) = view.get_mut(entity).unwrap();

            let equipment = self.entities.get_mut(&entity).unwrap();
            let state = equipment.items.get_mut(&slot).unwrap();

            let (attached, cmds) = models.attach_scene(world, &mut attachments, entity);
            commands.extend([cmds]);

            state.attachment = Some(Attachment::Visible(attached.keys));

            // FIXME: Can we attach this to the `Equipment` instead to avoid
            // having to touch the `Inventory` mutably in any way?
            let item = inventory.get_mut(slot).unwrap();
            if let ItemData::Weapon(weapon) = &mut item.data {
                weapon.projectile_node = attached.projectile_node;
            }
        }

        drop(view);
        commands.run_on(world);
    }
}

/// Component marker to render scenes of equipped [`Inventory`] items.
#[derive(Copy, Clone, Debug, Default)]
pub struct EquipmentVisible;

/// Represents the items of an [`Inventory`] that are visible.
#[derive(Debug, Default)]
struct Equipment {
    visibility: VisibilityTracker,
    items: HashMap<InventoryKey, State>,
}

#[derive(Debug, Default)]
struct State {
    /// Slots that are currently visible for this item.
    visible: HashSet<u32>,
    attachment: Option<Attachment>,
}

#[derive(Debug)]
enum Attachment {
    Visible(Vec<AttachmentId>),
    Loading(TaskId),
}
