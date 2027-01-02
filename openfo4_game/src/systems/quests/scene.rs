use std::sync::{Arc, OnceLock};

use hashbrown::HashMap;
use openfo4_common::collections::vec_map::VecMap;
use openfo4_core::ecs::{Entity, World};
use openfo4_core::events::EventBus;
use openfo4_core::record::RecordId;
use openfo4_esp::records::{Scene, SceneActionData, SceneActionFlags};
use openfo4_esp::{RecordChildren, RecordData};

use crate::components::Player;
use crate::state::esp::{self, EspLoader};
use crate::systems::conditions::{CompiledCondition, ConditionCompiler, EvalProps};
use crate::systems::global::{AliasKey, GlobalProperties};
use crate::systems::quests::action::{ActionId, Actions};
use crate::systems::quests::dialogue::{
    DialogueDescriptor, DialogueTriggers, PlayerDialogue, PlayerDialogueQueue,
};
use crate::systems::quests::{StageId, action};
use crate::systems::scripting::Executor;

#[derive(Clone, Debug)]
pub struct SceneInfo {
    actions: VecMap<u32, Action>,
    phases: VecMap<u32, Phase>,
    /// Quest stage to set when this scene is started.
    pub set_stage_begin: Option<StageId>,
    /// Quest stage to setwhen this scene finished playing.
    pub set_stage_end: Option<StageId>,
    pub quest: RecordId,
    ignore_action_completion: VecMap<u32, ()>,
}

impl SceneInfo {
    pub async fn load(
        esp: &EspLoader,
        compiler: &ConditionCompiler,
        scene: &Scene,
        id: RecordId,
    ) -> Result<Self, esp::Error> {
        let mut phase_start = HashMap::<_, Vec<_>>::new();
        let mut phase_end = HashMap::<_, Vec<_>>::new();
        let mut ignore_action_completion = VecMap::new();

        let mut actions = VecMap::new();
        for (index, action) in scene.actions.iter().enumerate() {
            let data = match &action.data {
                SceneActionData::Dialogue(data) => {
                    let topic = esp.resolve_form(data.topic, id).unwrap();
                    let topic = DialogueTopicAction::load(esp, compiler, topic).await?;

                    Action::PlayDialogue {
                        actor: action.actor.cast_unsigned(),
                        topic,
                    }
                }
                SceneActionData::PlayerDialogue(data) => {
                    let mut options = Vec::new();
                    for (dialogue, resp) in [
                        (data.player_positive_response, data.npc_positive_response),
                        (data.player_negative_response, data.npc_negative_response),
                        (data.player_neutral_response, data.npc_neutral_response),
                        (data.player_question_response, data.npc_question_response),
                    ] {
                        let Some(dialogue) = dialogue else {
                            continue;
                        };

                        let dialogue = esp.resolve_form(dialogue, id).unwrap();
                        let dialogue = DialogueTopicAction::load(esp, compiler, dialogue).await?;

                        let mut response = None;
                        if let Some(resp) = resp {
                            let resp = esp.resolve_form(resp, id).unwrap();
                            let resp = DialogueTopicAction::load(esp, compiler, resp).await?;
                            response = Some(resp);
                        }

                        options.push(PlayerDialogueOption { dialogue, response });
                    }

                    Action::PlayerDialogue {
                        actor: action.actor.cast_unsigned(),
                        options,
                    }
                }
                SceneActionData::Package(data) => {
                    let packages = data
                        .packages
                        .iter()
                        .map(|pkg| esp.resolve_form(*pkg, id).unwrap())
                        .collect();

                    Action::AddPackages {
                        actor: action.actor.cast_unsigned(),
                        packages,
                    }
                }
                _ => continue,
            };

            let index = index as u32;
            actions.insert(index, data);
            phase_start
                .entry(action.start_phase)
                .or_default()
                .push(index);
            phase_end.entry(action.end_phase).or_default().push(index);

            let flags = action.flags.unwrap_or_default();
            if flags.contains(SceneActionFlags::IGNORE_FOR_COMPLETION) {
                ignore_action_completion.insert(index, ());
            }
        }

        let mut phases = VecMap::new();
        for (index, _phase) in scene.phases.iter().enumerate() {
            let index = index as u32;
            let start_actions = phase_start.remove(&index).unwrap_or_default();
            let end_actions = phase_end.remove(&index).unwrap_or_default();
            phases.insert(
                index,
                Phase {
                    start_actions,
                    end_actions,
                },
            );
        }

        let quest = esp.resolve_form(scene.parent_quest, id).unwrap();
        let set_stage_begin = scene
            .set_parent_quest_stage
            .and_then(|s| StageId::try_from(s.on_start).ok());
        let set_stage_end = scene
            .set_parent_quest_stage
            .and_then(|s| StageId::try_from(s.on_completion).ok());

        Ok(Self {
            actions,
            phases,
            quest,
            set_stage_begin,
            set_stage_end,
            ignore_action_completion,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Phase {
    /// List of actions that are started when entering this `Phase`.
    start_actions: Vec<u32>,
    /// List of actions that must end before exiting this `Phase`.
    end_actions: Vec<u32>,
}

#[derive(Clone, Debug)]
enum Action {
    PlayDialogue {
        actor: u32,
        topic: DialogueTopicAction,
    },
    PlayerDialogue {
        /// The actor that the player will speak with, and the actor that will respond.
        actor: u32,
        options: Vec<PlayerDialogueOption>,
    },
    AddPackages {
        actor: u32,
        packages: Vec<RecordId>,
    },
}

#[derive(Clone, Debug)]
struct PlayerDialogueOption {
    /// The line that the player speaks.
    dialogue: DialogueTopicAction,
    /// The line that the other actor responds with.
    response: Option<DialogueTopicAction>,
}

#[derive(Clone, Debug)]
struct DialogueOption {
    /// Only play the dialogue when this condition is `true`.
    condition: CompiledCondition,
    dialogue: Vec<Dialogue>,
    /// The quest stage to set when this dialogue starts.
    set_stage_start: Option<StageId>,
    /// The quest stage to set when this dialogue finishes.
    set_stage_end: Option<StageId>,
    /// The scene to start when this dialogue finishes.
    start_scene_end: Option<RecordId>,
}

#[derive(Clone, Debug)]
struct Dialogue {
    id: RecordId,
    respnum: usize,
}

#[derive(Clone, Debug)]
pub struct SceneState {
    pub info: SceneInfo,
    active_phase: Option<u32>,
    active_actions: VecMap<u32, PlayingAction>,
    pub is_playing: bool,
}

impl SceneState {
    pub fn new(info: SceneInfo) -> Self {
        Self {
            info,
            active_phase: None,
            active_actions: VecMap::new(),
            is_playing: false,
        }
    }

    pub(super) fn advance(
        &mut self,
        world: &mut World,
        events: &mut EventBus,
        executor: &mut Executor,
        quest: RecordId,
        globals: &GlobalProperties,
        actions: &mut Actions,
    ) -> bool {
        for (index, state) in &mut self.active_actions {
            let action = self.info.actions.get(index).unwrap();
            state.update(action, world, events, executor, actions, quest);
        }

        self.active_actions
            .retain(|_, action| !action.is_done(actions));

        if let Some(phase) = self.active_phase {
            let phase = self.info.phases.get(phase).unwrap();

            // Current phase still has some actions active.
            if phase.end_actions.iter().any(|action| {
                self.active_actions.contains_key(*action)
                    && !self.info.ignore_action_completion.contains_key(*action)
            }) {
                return false;
            }

            // Stop all actions that are non-blocking.
            for action_id in &phase.end_actions {
                if let Some(action) = self.active_actions.remove(*action_id) {
                    action.stop(actions);
                }
            }
        }

        let next_phase = self.active_phase.map(|v| v + 1).unwrap_or_default();

        let Some(phase) = self.info.phases.get(next_phase) else {
            // No more phases, scene is complete.
            return true;
        };

        tracing::debug!("starting scene phase {next_phase}");
        self.active_phase = Some(next_phase);

        for action_id in &phase.start_actions {
            let action = self.info.actions.get(*action_id).unwrap();

            match action {
                Action::PlayDialogue { actor, topic } => {
                    let Some(entity) = globals.quests.ref_alias(quest, *actor) else {
                        continue;
                    };

                    let Some(action) = PlayingDialogue::new(
                        entity.entity(),
                        topic,
                        world,
                        events,
                        executor,
                        quest,
                        *actor,
                        actions,
                        false,
                    ) else {
                        continue;
                    };

                    self.active_actions
                        .insert(*action_id, PlayingAction::Dialogue(action));
                }
                Action::PlayerDialogue { actor, options } => {
                    let Some(actor) = globals.quests.ref_alias(quest, *actor) else {
                        continue;
                    };

                    let Some((player, _)) = world.query::<(Entity, &Player)>().iter().next() else {
                        continue;
                    };

                    if world.get::<&PlayerDialogueQueue>(player).is_err() {
                        world
                            .insert_one(player, PlayerDialogueQueue::default())
                            .unwrap();
                    }

                    let mut queue = world.get::<&mut PlayerDialogueQueue>(player).unwrap();

                    let mut opts = Vec::new();
                    for (index, _option) in options.iter().enumerate() {
                        opts.push(index.to_string());
                    }

                    let selector = Arc::new(OnceLock::new());
                    queue.push(PlayerDialogue {
                        options: opts,
                        selector: selector.clone(),
                    });

                    self.active_actions.insert(
                        *action_id,
                        PlayingAction::PlayerDialogue(PlayingPlayerDialogue {
                            player,
                            responder: actor.entity(),
                            state: PlayingPlayerDialogueState::Waiting(selector),
                            done: false,
                        }),
                    );
                }
                Action::AddPackages { actor, packages } => {
                    let alias = AliasKey {
                        quest,
                        alias: *actor,
                    };

                    let id = actions.play(alias, action::Action::Package(packages.clone()));
                    self.active_actions
                        .insert(*action_id, PlayingAction::Alias(id));
                }
            }
        }

        false
    }
}

#[derive(Clone, Debug)]
enum PlayingAction {
    Dialogue(PlayingDialogue),
    PlayerDialogue(PlayingPlayerDialogue),
    /// An action that is attached to an alias.
    Alias(ActionId),
}

impl PlayingAction {
    fn update(
        &mut self,
        action: &Action,
        world: &mut World,
        events: &mut EventBus,
        executor: &mut Executor,
        actions: &mut Actions,
        quest: RecordId,
    ) {
        match (self, action) {
            (Self::Dialogue(_), _) => {}
            (Self::PlayerDialogue(action), Action::PlayerDialogue { actor, options }) => {
                match &mut action.state {
                    PlayingPlayerDialogueState::Waiting(selector) => {
                        let Some(index) = selector.get() else {
                            return;
                        };

                        let Some(dialogue) = PlayingDialogue::new(
                            action.player,
                            &options[*index].dialogue,
                            world,
                            events,
                            executor,
                            quest,
                            *actor,
                            actions,
                            true,
                        ) else {
                            action.done = true;
                            return;
                        };

                        action.state = PlayingPlayerDialogueState::PlayDialogue(dialogue, *index);
                    }
                    PlayingPlayerDialogueState::PlayDialogue(state, index) => {
                        if state.sounds.iter().any(|sound| !actions.is_done(*sound)) {
                            return;
                        };

                        let Some(resp) = &options[*index].response else {
                            action.done = true;
                            return;
                        };

                        let Some(dialogue) = PlayingDialogue::new(
                            action.responder,
                            resp,
                            world,
                            events,
                            executor,
                            quest,
                            *actor,
                            actions,
                            false,
                        ) else {
                            action.done = true;
                            return;
                        };

                        action.state = PlayingPlayerDialogueState::PlayResponse(dialogue);
                    }
                    PlayingPlayerDialogueState::PlayResponse(state) => {
                        if state.sounds.iter().any(|sound| !actions.is_done(*sound)) {
                            return;
                        };

                        action.done = true;
                    }
                }
            }
            (Self::Alias(_), _) => {}
            _ => unreachable!(),
        }
    }

    fn is_done(&self, actions: &Actions) -> bool {
        match self {
            Self::Dialogue(action) => action.sounds.iter().all(|sound| actions.is_done(*sound)),
            Self::PlayerDialogue(action) => action.done,
            Self::Alias(id) => actions.is_done(*id),
        }
    }

    fn stop(&self, actions: &mut Actions) {
        match self {
            Self::Alias(id) => {
                actions.stop(*id);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlayingDialogue {
    sounds: Vec<ActionId>,
}

impl PlayingDialogue {
    pub fn new(
        actor: Entity,
        topic: &DialogueTopicAction,
        world: &mut World,
        events: &mut EventBus,
        executor: &mut Executor,
        quest: RecordId,
        alias: u32,
        actions: &mut Actions,
        is_player: bool,
    ) -> Option<Self> {
        let opt = topic.options.iter().find(|opt| {
            opt.condition
                .eval_entity(executor, world, events, actor, None, EvalProps::default())
        })?;

        let alias = AliasKey { quest, alias };

        let sounds = opt
            .dialogue
            .iter()
            .map(|dialogue| {
                let desc = DialogueDescriptor {
                    record: dialogue.id,
                    respnum: dialogue.respnum,
                    on_start: DialogueTriggers {
                        set_quest_stage: opt.set_stage_start.map(|id| (quest, id)),
                        start_scene: None,
                    },
                    on_end: DialogueTriggers {
                        set_quest_stage: opt.set_stage_end.map(|id| (quest, id)),
                        start_scene: opt.start_scene_end,
                    },
                };

                let action = if is_player {
                    action::Action::PlayerDialogue(actor, desc)
                } else {
                    action::Action::Dialogue(desc)
                };

                actions.play(alias, action)
            })
            .collect();

        Some(Self { sounds })
    }
}

#[derive(Clone, Debug)]
struct PlayingPlayerDialogue {
    /// The player entity.
    player: Entity,
    /// The actor that will respond to the player.
    responder: Entity,
    state: PlayingPlayerDialogueState,
    done: bool,
}

#[derive(Clone, Debug)]
enum PlayingPlayerDialogueState {
    Waiting(Arc<OnceLock<usize>>),
    PlayDialogue(PlayingDialogue, usize),
    PlayResponse(PlayingDialogue),
}

#[derive(Clone, Debug)]
pub struct DialogueTopicAction {
    /// Choose the first dialogue that matches the conditions.
    options: Vec<DialogueOption>,
}

impl DialogueTopicAction {
    pub async fn load(
        esp: &EspLoader,
        compiler: &ConditionCompiler,
        id: RecordId,
    ) -> Result<Self, esp::Error> {
        let infos = esp.children(RecordChildren::DialogueInfos, id).await?;

        let mut options = Vec::new();

        for info in infos {
            let info_id = info.id;
            let RecordData::DialogueInfo(info) = info.local.data else {
                continue;
            };

            let num_conditions = info.conditions.conditions.len();
            let condition = compiler
                .compile(info_id, 0, &info.conditions.conditions)
                .await;

            let mut dialogue = Vec::new();
            for (index, _resp) in info.responses.iter().enumerate() {
                dialogue.push(Dialogue {
                    id: info_id,
                    respnum: index + 1,
                });
            }

            let set_stage_start = info
                .set_parent_quest_stage
                .and_then(|s| StageId::try_from(s.on_start).ok());
            let set_stage_end = info
                .set_parent_quest_stage
                .and_then(|s| StageId::try_from(s.on_completion).ok());
            let start_scene_end = info
                .start_scene
                .map(|scene| esp.resolve_form(scene, id).unwrap());

            options.push((
                DialogueOption {
                    dialogue,
                    condition,
                    set_stage_start,
                    set_stage_end,
                    start_scene_end,
                },
                num_conditions,
            ));
        }

        // Dialogue options are chosen based on the number of conditions,
        // options with more conditions are attempted first.
        options.sort_by_key(|(_, num_conditions)| *num_conditions);
        options.reverse();
        let options = options.into_iter().map(|(v, _)| v).collect();

        Ok(Self { options })
    }
}
