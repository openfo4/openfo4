use std::iter::FusedIterator;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crossbeam::queue::SegQueue;
use event_listener::Event;
use hashbrown::{HashMap, HashSet};
use indexmap::IndexSet;
use openfo4_common::string::Lowercase;
use openfo4_core::ecs::Entity;
use openfo4_core::record::RecordId;
use openfo4_esp::records::TypedValue;
use openfo4_esp::{RecordData, RecordKind};
use parking_lot::Mutex;

use crate::components::ActorProtection;
use crate::state::esp::{self, EspLoader};
use crate::state::level::loader::EntityRef;
use crate::systems::quests::StageId;

/// Globals valid across the entire game state.
#[derive(Debug)]
pub struct GlobalProperties {
    pub game_rules: GameRules,
    /// Global variables / Globals / `GLOB`
    pub variables: Mutex<HashMap<RecordId, f32>>,
    pub form_lists: Mutex<HashMap<RecordId, FormList>>,
    pub factions: Mutex<HashMap<RecordId, Faction>>,
    pub mods: RecordModifications,
    pub playtime: PlayTime,
    pub settings: GameSettings,
    pub voice_types: HashMap<RecordId, Lowercase<String>>,
    pub quests: QuestSystemState,
    pub actor_base: Mutex<HashMap<RecordId, ActorBaseInfo>>,
    pub weather: WeatherSystemState,
}

/// Set of game rules.
#[derive(Clone, Debug)]
pub struct GameRules {
    pub difficulty: Difficulty,
    /// Whether the player is allowed to fast travel.
    pub fast_travel_enabled: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Difficulty {
    VeryEasy,
    Easy,
    Normal,
    Hard,
    VeryHard,
    Survival,
}

impl Difficulty {
    pub const fn to_i32(&self) -> i32 {
        match self {
            Self::VeryEasy => 0,
            Self::Easy => 1,
            Self::Normal => 2,
            Self::Hard => 3,
            Self::VeryHard => 4,
            Self::Survival => 6,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FormList {
    // Entries must be ordered.
    entries: IndexSet<RecordId>,
    added: HashSet<RecordId>,
}

impl FormList {
    pub fn new<T>(base: T) -> Self
    where
        T: IntoIterator<Item = RecordId>,
    {
        Self {
            entries: base.into_iter().collect(),
            added: HashSet::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn get(&self, index: usize) -> Option<RecordId> {
        self.entries.get_index(index).copied()
    }

    pub fn index(&self, id: RecordId) -> Option<usize> {
        self.entries.get_index_of(&id)
    }

    pub fn add(&mut self, id: RecordId) {
        if self.added.contains(&id) {
            return;
        }

        self.entries.insert(id);
    }

    pub fn remove(&mut self, id: RecordId) {
        if !self.added.contains(&id) {
            return;
        }

        self.added.remove(&id);
        // Ensure we preserve order.
        self.entries.shift_remove(&id);
    }

    pub fn contains(&self, id: RecordId) -> bool {
        self.entries.contains(&id)
    }

    pub fn reset(&mut self) {
        for id in self.added.drain() {
            // Preserve order.
            self.entries.shift_remove(&id);
        }
    }

    pub fn iter(&self) -> FormListIter<'_> {
        FormListIter {
            inner: self.entries.iter(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FormListIter<'a> {
    inner: indexmap::set::Iter<'a, RecordId>,
}

impl<'a> Iterator for FormListIter<'a> {
    type Item = RecordId;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().copied()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len(), Some(self.len()))
    }
}

impl<'a> ExactSizeIterator for FormListIter<'a> {
    fn len(&self) -> usize {
        self.inner.len()
    }
}

impl<'a> FusedIterator for FormListIter<'a> {}

#[derive(Clone, Debug)]
pub struct Faction {
    pub relations: HashMap<RecordId, FactionReaction>,
    /// Whether the player is considered an temporary enemy of this faction.
    pub player_enemy: bool,
    /// Whether the player is considered expelled from this faction.
    pub player_expelled: bool,
}

impl Faction {
    pub fn relation(&self, other: RecordId) -> FactionReaction {
        self.relations
            .get(&other)
            .copied()
            .unwrap_or(FactionReaction::Neutral)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FactionReaction {
    Neutral,
    Ally,
    Friend,
    Enemy,
}

#[derive(Debug, Default)]
pub struct RecordModifications {
    /// Dynamically added leveled list additions.
    pub leveled_list: Mutex<HashMap<RecordId, Vec<LevelListAddition>>>,
}

#[derive(Copy, Clone, Debug)]
pub struct LevelListAddition {
    pub item: RecordId,
    pub level: u16,
    pub count: u32,
}

#[derive(Debug, Default)]
pub struct PlayTime(Mutex<Duration>);

impl PlayTime {
    pub fn get(&self) -> Duration {
        *self.0.lock()
    }

    /// Increases the time by the given [`Duration`].
    pub fn increase(&self, delta: Duration) {
        let mut dur = self.0.lock();
        *dur = dur.saturating_add(delta);
    }
}

#[derive(Debug)]
pub struct GameSettings {
    values: Mutex<HashMap<RecordId, GameSettingValue>>,
}

impl GameSettings {
    pub async fn load(loader: &EspLoader) -> Result<Self, esp::Error> {
        let mut values = HashMap::new();
        for record in loader.lookup_all(Some(RecordKind::GameSetting)).await? {
            let RecordData::GameSetting(data) = record.local.data else {
                continue;
            };

            let value = match data.data {
                TypedValue::Int(v) => GameSettingValue::I32(v),
                TypedValue::Float(v) => GameSettingValue::F32(v),
                // TODO
                _ => continue,
            };

            values.insert(record.id, value);
        }

        Ok(Self {
            values: Mutex::new(values),
        })
    }

    pub fn get(&self, id: RecordId) -> Option<GameSettingValue> {
        self.values.lock().get(&id).copied()
    }

    pub fn set(&self, id: RecordId, value: GameSettingValue) {
        // Don't insert the value if the key does not exist.
        self.values.lock().entry(id).and_modify(|v| {
            *v = value;
        });
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GameSettingValue {
    I32(i32),
    F32(f32),
}

impl GameSettingValue {
    pub const fn as_f32(&self) -> Option<f32> {
        match self {
            Self::F32(v) => Some(*v),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
pub struct QuestSystemState {
    pub events: SegQueue<QuestEvent>,
    pub quests: Mutex<HashMap<RecordId, Quest>>,
    pub aliases: Mutex<HashMap<AliasKey, Alias>>,
}

impl QuestSystemState {
    pub fn ref_alias(&self, quest: RecordId, alias: u32) -> Option<EntityRef> {
        let aliases = self.aliases.lock();
        let alias = aliases.get(&AliasKey { quest, alias })?;
        let alias = alias.data.as_ref()?;
        alias.clone()
    }
}

#[derive(Clone, Debug)]
pub struct Quest {
    pub state: QuestState,
    /// Whether the quest is currently tracked by the player.
    pub is_active: bool,
    /// The set of stages that are complete.
    pub stages_done: HashSet<StageId>,
    /// The current stage id.
    pub cur_stage: StageId,
    pub objectives: HashMap<u32, QuestObjective>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum QuestState {
    Stopped,
    Starting,
    Running,
    Stopping,
}

#[derive(Debug)]
pub enum QuestEvent {
    Load {
        quest: RecordId,
        waker: Event,
    },
    Start {
        quest: RecordId,
        waker: Event<bool>,
    },
    Stop {
        quest: RecordId,
        waker: Event,
    },
    SetStage {
        quest: RecordId,
        stage: StageId,
        waker: Event<bool>,
    },
    UpdateAlias(AliasKey),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct AliasKey {
    pub quest: RecordId,
    pub alias: u32,
}

#[derive(Clone, Debug)]
pub struct Alias {
    pub is_optional: bool,
    pub data: AliasData,
}

#[derive(Clone, Debug)]
pub enum AliasData {
    Ref(Option<EntityRef>),
    RefCollection(Vec<EntityRef>),
    Location(Option<RecordId>),
}

impl AliasData {
    pub fn location(&self) -> Option<RecordId> {
        match self {
            Self::Location(id) => *id,
            _ => None,
        }
    }

    pub fn reference(&self) -> Option<&EntityRef> {
        match self {
            Self::Ref(ref_) => ref_.as_ref(),
            Self::RefCollection(col) => col.first(),
            _ => None,
        }
    }

    pub const fn as_ref(&self) -> Option<&Option<EntityRef>> {
        match self {
            Self::Ref(v) => Some(v),
            _ => None,
        }
    }

    pub const fn as_mut_ref(&mut self) -> Option<&mut Option<EntityRef>> {
        match self {
            Self::Ref(v) => Some(v),
            _ => None,
        }
    }

    pub const fn as_mut_ref_collection(&mut self) -> Option<&mut Vec<EntityRef>> {
        match self {
            Self::RefCollection(v) => Some(v),
            _ => None,
        }
    }

    pub fn clear(&mut self) {
        match self {
            Self::Ref(v) => *v = None,
            Self::RefCollection(v) => v.clear(),
            Self::Location(v) => *v = None,
        }
    }

    pub fn iter_refs(&self) -> impl Iterator<Item = &EntityRef> {
        match self {
            Self::Ref(v) => AliasDataRefsIters::Option(v.as_ref()),
            Self::RefCollection(v) => AliasDataRefsIters::Slice(v.iter()),
            Self::Location(_) => AliasDataRefsIters::Option(None),
        }
    }
}

#[derive(Copy, Clone, Debug, Default)]
pub struct QuestObjective {
    pub displayed: bool,
    pub failed: bool,
    pub completed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ActorBaseInfo {
    pub protection_override: Option<ActorProtection>,
    /// List of actors that are currently alive.
    ///
    /// Only valid while holding a [`World`].
    pub actors: HashSet<Entity>,
}

enum AliasDataRefsIters<'a> {
    Option(Option<&'a EntityRef>),
    Slice(std::slice::Iter<'a, EntityRef>),
}

impl<'a> Iterator for AliasDataRefsIters<'a> {
    type Item = &'a EntityRef;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Option(v) => v.take(),
            Self::Slice(v) => v.next(),
        }
    }
}

#[derive(Debug, Default)]
pub struct WeatherSystemState {
    /// The currently active weather.
    pub active: Mutex<Option<RecordId>>,
    pub transition: Mutex<Option<WeatherTransition>>,
    /// Whether the current weather is fixed, i.e. no automatic transitions from it will happen.
    pub fixed: AtomicBool,
    pub events: SegQueue<WeatherEvent>,
}

#[derive(Copy, Clone, Debug)]
pub struct WeatherTransition {
    /// The weather that is being phased out.
    pub outgoing_weather: RecordId,
    /// Progress where 0 is the old weather fully, 1 is the new weather fully.
    pub progress: f32,
}

#[derive(Clone, Debug)]
pub enum WeatherEvent {
    SetWeather { id: RecordId, instant: bool },
}
