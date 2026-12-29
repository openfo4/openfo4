use std::borrow::Cow;

use hashbrown::hash_map::Entry;
use hashbrown::{HashMap, HashSet};
use openfo4_common::components::Transform;
use openfo4_core::record::RecordId;
use openfo4_esp::records::{
    CreateQuestAliasRefKind, QuestAliasFlags, QuestAliases, QuestLocationAlias, QuestReferenceAlias,
};
use openfo4_esp::{RecordData, RecordKind};
use thiserror::Error;
use tracing::instrument;

use crate::components::WorldSpace;
use crate::state::esp::{self, EspLoader};
use crate::state::level::loader::{EntityLoader, EntityRef, SpawnEntityInfo};
use crate::state::level::partial::PartialEntityFlags;
use crate::systems::global::{AliasData, AliasKey, GlobalProperties};

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] esp::Error),
    /// A non-optional alias did not resolve to a value.
    #[error("non-optional alias did not resolve")]
    NoAliasResoved(u32),
    #[error("alias {1} for quest {0} does not exist")]
    NoAlias(RecordId, u32),
    #[error("cycle in alias dependencies")]
    Cycle,
}

/// The initial set of aliases when a quest is first loaded and started.
#[derive(Clone, Debug, Default)]
pub struct InitQuestAliases {
    pub locations: HashMap<u32, RecordId>,
    pub references: HashMap<u32, EntityRef>,
}

impl InitQuestAliases {
    #[instrument(name = "InitQuestAliases::load", skip_all)]
    pub async fn load(
        esp: &EspLoader,
        loader: &EntityLoader,
        quest: RecordId,
        aliases: &QuestAliases,
        globals: &GlobalProperties,
    ) -> Result<Self, Error> {
        let mut values = Self::default();

        let mut visitor = AliasVisitor::default();
        visitor.quests.insert(quest, Cow::Borrowed(aliases));

        for (index, alias) in aliases.locations.iter().enumerate() {
            visitor
                .index
                .insert((quest, alias.id), AliasIndex::Location(index));
        }

        for (index, alias) in aliases.references.iter().enumerate() {
            visitor
                .index
                .insert((quest, alias.id), AliasIndex::Reference(index));
        }

        for alias in &aliases.locations {
            if let Err(err) = visitor.fill(esp, loader, globals, quest, alias.id).await {
                tracing::warn!(
                    "failed to fill alias {} of quest {}: {}",
                    alias.id,
                    quest,
                    err
                );
            }
        }

        for alias in &aliases.references {
            if let Err(err) = visitor.fill(esp, loader, globals, quest, alias.id).await {
                tracing::warn!(
                    "failed to fill alias {} of quest {}: {}",
                    alias.id,
                    quest,
                    err
                );
            }
        }

        for ((q, alias), data) in visitor.loaded {
            if q != quest {
                continue;
            }

            match data {
                AliasData::Location(Some(id)) => {
                    values.locations.insert(alias, id);
                }
                AliasData::Ref(Some(entity)) => {
                    values.references.insert(alias, entity);
                }
                AliasData::RefCollection(_) => {
                    todo!();
                }
                _ => {}
            }
        }

        Ok(values)
    }
}

#[derive(Clone, Debug, Default)]
struct AliasVisitor<'a> {
    quests: HashMap<RecordId, Cow<'a, QuestAliases>>,
    index: HashMap<(RecordId, u32), AliasIndex>,
    loaded: HashMap<(RecordId, u32), AliasData>,
}

impl AliasVisitor<'_> {
    async fn fill(
        &mut self,
        esp: &EspLoader,
        loader: &EntityLoader,
        globals: &GlobalProperties,
        quest: RecordId,
        alias: u32,
    ) -> Result<(), Error> {
        let mut visited = HashSet::new();
        let mut next = Some((quest, alias));
        let mut queue = Vec::new();

        // Descend
        while let Some((quest, alias)) = next.take() {
            if !visited.insert((quest, alias)) {
                return Err(Error::Cycle);
            }

            let aliases = match self.quests.entry(quest) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let record = esp.lookup(Some(RecordKind::Quest), quest).await?;
                    let RecordData::Quest(data) = record.local.data else {
                        todo!();
                    };

                    for (index, alias) in data.aliases.locations.iter().enumerate() {
                        self.index
                            .insert((quest, alias.id), AliasIndex::Location(index));
                    }

                    for (index, alias) in data.aliases.references.iter().enumerate() {
                        self.index
                            .insert((quest, alias.id), AliasIndex::Reference(index));
                    }

                    entry.insert(Cow::Owned(data.aliases))
                }
            };

            let Some(index) = self.index.get(&(quest, alias)).copied() else {
                return Err(Error::NoAlias(quest, alias));
            };

            let dependency = match index {
                AliasIndex::Location(index) => aliases.locations[index].dependency(quest, esp),
                AliasIndex::Reference(index) => aliases.references[index].dependency(quest, esp),
            };

            queue.push((quest, alias));

            if let Some(dependency) = dependency
                && !self.loaded.contains_key(&(quest, alias))
            {
                next = Some(dependency);
            }
        }

        // Ascend
        while let Some((quest, alias)) = queue.pop() {
            // These cannot panic because they are the same keys that we set
            // while descending.
            let aliases = self.quests.get(&quest).unwrap();
            let index = *self.index.get(&(quest, alias)).unwrap();

            let data = match index {
                AliasIndex::Location(index) => {
                    let alias = &aliases.locations[index];
                    let id = load_location_alias(esp, quest, alias).await?;
                    AliasData::Location(id)
                }
                AliasIndex::Reference(index) => {
                    let alias = &aliases.references[index];
                    let entity =
                        load_reference_alias(esp, loader, quest, alias, &self.loaded, globals)
                            .await?;
                    AliasData::Ref(entity)
                }
            };

            self.loaded.insert((quest, alias), data);
        }

        Ok(())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum AliasIndex {
    Location(usize),
    Reference(usize),
}

async fn load_location_alias(
    esp: &EspLoader,
    quest: RecordId,
    alias: &QuestLocationAlias,
) -> Result<Option<RecordId>, Error> {
    if let Some(id) = alias.specific_location {
        let id = esp.resolve_form(id, quest).unwrap();
        return Ok(Some(id));
    }

    Ok(None)
}

async fn load_reference_alias(
    esp_loader: &EspLoader,
    loader: &EntityLoader,
    quest_id: RecordId,
    alias: &QuestReferenceAlias,
    aliases: &HashMap<(RecordId, u32), AliasData>,
    globals: &GlobalProperties,
) -> Result<Option<EntityRef>, Error> {
    // We need to keep AI data so scene-defined AI packages don't
    // get dropped.
    let mut flags = PartialEntityFlags::NONE;
    flags.ai = true;

    if let Some(form) = alias.forced_reference {
        let id = esp_loader.resolve_form(form, quest_id).unwrap();
        let entity = loader.load(id, flags).await.unwrap();
        return Ok(Some(entity));
    }

    // A unique actor is a reference to a NPC record.
    // In this case the Quest record must have a Location and that
    // location links the NPC record to a PlacedActor record.
    if let Some(npc_form) = alias.unique_actor {
        let npc_id = esp_loader.resolve_form(npc_form, quest_id).unwrap();

        let Some(entity) = loader.load_unique_actor(npc_id, flags).await.unwrap() else {
            tracing::warn!("no reference of unique actor {npc_id} exists");
            return Ok(None);
        };

        return Ok(Some(entity));
    }

    if let Some(loc) = &alias.location_alias_reference
        && let Some(location) = aliases
            .get(&(quest_id, loc.alias))
            .and_then(|alias| alias.location())
    {
        let ref_type = esp_loader.resolve_form(loc.ref_type, quest_id).unwrap();

        let location = esp_loader
            .lookup(Some(RecordKind::Location), location)
            .await?;
        let RecordData::Location(data) = location.local.data else {
            todo!();
        };

        let removed: HashSet<_> = data
            .removed_special_refs
            .iter()
            .flatten()
            .copied()
            .collect();
        for ref_ in data
            .special_refs
            .iter()
            .flatten()
            .chain(data.added_special_refs.iter().flatten())
        {
            if removed.contains(&ref_.reference) {
                continue;
            }

            let location_ref_type = esp_loader
                .resolve_form(ref_.location_ref_type, location.id)
                .unwrap();
            if location_ref_type == ref_type {
                let refr = esp_loader
                    .resolve_form(ref_.reference, location.id)
                    .unwrap();

                let entity = loader.load(refr, flags).await.unwrap();
                return Ok(Some(entity));
            }
        }

        return Ok(None);
    }

    if let Some(data) = &alias.create_reference_to_object {
        let base = esp_loader.resolve_form(data.object, quest_id).unwrap();

        let Some(at) = aliases
            .get(&(quest_id, u32::from(data.alias.alias)))
            .and_then(|alias| alias.reference())
            .and_then(|alias| alias.record())
        else {
            return Ok(None);
        };

        match data.alias.kind {
            CreateQuestAliasRefKind::At => {}
            CreateQuestAliasRefKind::In => {
                todo!();
            }
        }

        let entity = loader
            .spawn_at_editor_location(
                base,
                at,
                SpawnEntityInfo {
                    disabled: alias.flags.contains(QuestAliasFlags::INITIALLY_DISABLED),
                    persistent: false,
                    flags,
                    transform: Transform::IDENTITY,
                    worldspace: WorldSpace::NONE,
                },
            )
            .await
            .unwrap();

        return Ok(Some(entity));
    }

    if let Some(data) = &alias.external_alias_reference {
        let ext_quest = esp_loader.resolve_form(data.quest, quest_id).unwrap();

        // If the external quest is already running we need to copy
        // the current alias.
        {
            let mut aliases = globals.quests.aliases.lock();
            if let Some(alias) = aliases.get_mut(&AliasKey {
                quest: ext_quest,
                alias: data.alias,
            }) {
                return Ok(alias.data.reference().cloned());
            }
        }

        let entity = aliases
            .get(&(ext_quest, data.alias))
            .and_then(|alias| alias.reference())
            .cloned();
        return Ok(entity);
    }

    Ok(None)
}

trait AliasDependency {
    fn dependency(&self, quest: RecordId, esp: &EspLoader) -> Option<(RecordId, u32)>;
}

impl AliasDependency for QuestLocationAlias {
    fn dependency(&self, _quest: RecordId, _esp: &EspLoader) -> Option<(RecordId, u32)> {
        None
    }
}

impl AliasDependency for QuestReferenceAlias {
    fn dependency(&self, quest: RecordId, esp: &EspLoader) -> Option<(RecordId, u32)> {
        if let Some(location) = &self.location_alias_reference {
            return Some((quest, location.alias));
        }

        if let Some(external) = &self.external_alias_reference {
            let quest = esp.resolve_form(external.quest, quest).unwrap();
            return Some((quest, external.alias));
        }

        None
    }
}
