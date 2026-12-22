use std::collections::VecDeque;

use hashbrown::{HashMap, HashSet};
use openfo4_common::collections::slab::Slab;
use openfo4_common::define_slab_key;
use openfo4_core::ecs::{Entity, World};
use openfo4_core::record::RecordId;

use crate::state::level::loader::EntityRef;
use crate::systems::ai::{ActivePackageId, PackageStack};
use crate::systems::global::{AliasKey, GlobalProperties};
use crate::systems::quests::dialogue::{DialogueDescriptor, DialogueQueue, DialogueSound};

define_slab_key! {
    pub struct ActionId: usize;
}

/// Playback of actions attached to aliases.
#[derive(Debug, Default)]
pub struct Actions {
    actions: Slab<ActionId, ActionState>,
    aliases: HashMap<AliasKey, AliasState>,
    play: VecDeque<ActionId>,
    stop: VecDeque<ActionId>,
}

impl Actions {
    /// Schedule the given action for playback on the given alias.
    ///
    /// The action playback will be adjusted as needed when the alias is updated.
    pub fn play(&mut self, alias: AliasKey, action: Action) -> ActionId {
        let id = self.actions.insert(ActionState {
            is_done: false,
            alias,
            active: HashMap::new(),
            action,
        });

        self.play.push_back(id);
        id
    }

    /// Stops a playing action.
    pub fn stop(&mut self, id: ActionId) {
        self.stop.push_back(id);
    }

    /// Returns whether playback if an action is done.
    ///
    /// Note that some actions are never considered done and will always return `false`.
    pub fn is_done(&self, id: ActionId) -> bool {
        self.actions[id].is_done
    }

    pub fn update(&mut self, world: &mut World, globals: &GlobalProperties) {
        let aliases = globals.quests.aliases.lock();

        while let Some(id) = self.play.pop_front() {
            let state = self.actions.get_mut(id).unwrap();
            let alias = aliases.get(&state.alias).unwrap();

            let alias_state = self.aliases.entry(state.alias).or_default();
            for actor in alias.data.iter_refs() {
                let action = state.action.clone().play(actor, world);
                state.active.insert(actor.entity(), action);
                alias_state.actors.push(actor.clone());
            }

            alias_state.actions.insert(id);
        }

        for (_, action) in &mut self.actions {
            if action.active.values().all(|act| act.is_done()) {
                action.is_done = true;
            }
        }

        while let Some(id) = self.stop.pop_front() {
            let Some(action) = self.actions.remove(id) else {
                continue;
            };

            for (actor, action) in action.active {
                action.stop(actor, world);
            }

            let alias = self.aliases.get_mut(&action.alias).unwrap();
            alias.actions.remove(&id);
            if alias.actions.is_empty() {
                self.aliases.remove(&action.alias);
            }
        }
    }

    pub fn update_alias(&mut self, world: &mut World, globals: &GlobalProperties, key: AliasKey) {
        let aliases = globals.quests.aliases.lock();

        let Some(state) = self.aliases.get_mut(&key) else {
            return;
        };

        for action in &state.actions {
            let action = self.actions.get_mut(*action).unwrap();

            for actor in &state.actors {
                let Some(action) = action.active.remove(&actor.entity()) else {
                    continue;
                };

                action.stop(actor.entity(), world);
            }

            let alias = aliases.get(&key).unwrap();
            for actor in alias.data.iter_refs() {
                action
                    .active
                    .insert(actor.entity(), action.action.clone().play(actor, world));
                state.actors.push(actor.clone());
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    /// Dialogue originating from the alias.
    Dialogue(DialogueDescriptor),
    /// Dialogue originating from the player. The dialogue target is the alias.
    PlayerDialogue(Entity, DialogueDescriptor),
    Package(Vec<RecordId>),
}

impl Action {
    fn play(self, actor: &EntityRef, world: &mut World) -> ActiveAction {
        match self {
            Self::Dialogue(dialogue) => {
                if world.get::<&DialogueQueue>(actor.entity()).is_err() {
                    world
                        .insert_one(actor.entity(), DialogueQueue::default())
                        .unwrap();
                }

                let mut queue = world.get::<&mut DialogueQueue>(actor.entity()).unwrap();
                let sound = queue.push(dialogue.clone());

                ActiveAction::Dialogue(dialogue, sound)
            }
            Self::PlayerDialogue(player, dialogue) => {
                if world.get::<&DialogueQueue>(player).is_err() {
                    world.insert_one(player, DialogueQueue::default()).unwrap();
                }

                let mut queue = world.get::<&mut DialogueQueue>(player).unwrap();
                let sound = queue.push(dialogue.clone());

                ActiveAction::Dialogue(dialogue, sound)
            }
            Self::Package(packages) => {
                let mut stack = world.get::<&mut PackageStack>(actor.entity()).unwrap();
                // The first package has the highest priority.
                let id = stack.add(packages.iter().copied());

                ActiveAction::Package(packages, id)
            }
        }
    }
}

#[derive(Clone, Debug)]
struct ActionState {
    is_done: bool,
    alias: AliasKey,
    active: HashMap<Entity, ActiveAction>,
    action: Action,
}

#[derive(Clone, Debug)]
enum ActiveAction {
    Dialogue(DialogueDescriptor, DialogueSound),
    Package(Vec<RecordId>, ActivePackageId),
}

impl ActiveAction {
    fn stop(self, actor: Entity, world: &World) -> Action {
        match self {
            Self::Dialogue(dialogue, _) => Action::Dialogue(dialogue),
            Self::Package(packages, id) => {
                let mut stack = world.get::<&mut PackageStack>(actor).unwrap();
                stack.remove(id);
                Action::Package(packages)
            }
        }
    }

    fn is_done(&self) -> bool {
        match self {
            Self::Dialogue(_, sound) => sound.is_done(),
            Self::Package(_, _) => false,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct AliasState {
    actions: HashSet<ActionId>,
    actors: Vec<EntityRef>,
}
