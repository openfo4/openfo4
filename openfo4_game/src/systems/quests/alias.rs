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

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] esp::Error),
    /// A non-optional alias did not resolve to a value.
    #[error("non-optional alias did not resolve")]
    NoAliasResoved(u32),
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
    ) -> Result<Self, Error> {
        let mut values = Self::default();

        for alias in &aliases.locations {
            let data = load_location_alias(esp, quest, alias).await?;
            if data.is_none() && !alias.flags.contains(QuestAliasFlags::OPTIONAL) {
                return Err(Error::NoAliasResoved(alias.id));
            }

            if let Some(data) = data {
                values.locations.insert(alias.id, data);
            }
        }

        for alias in &aliases.references {
            let data = load_reference_alias(esp, loader, quest, alias, &values).await?;
            if data.is_none() && !alias.flags.contains(QuestAliasFlags::OPTIONAL) {
                return Err(Error::NoAliasResoved(alias.id));
            }

            if let Some(data) = data {
                values.references.insert(alias.id, data);
            }
        }

        Ok(values)
    }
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
    aliases: &InitQuestAliases,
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
        && let Some(id) = aliases.locations.get(&loc.alias)
    {
        let ref_type = esp_loader.resolve_form(loc.ref_type, *id).unwrap();

        let location = esp_loader.lookup(Some(RecordKind::Location), *id).await?;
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
            .references
            .get(&u32::from(data.alias.alias))
            .and_then(|a| a.record())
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

    Ok(None)
}
