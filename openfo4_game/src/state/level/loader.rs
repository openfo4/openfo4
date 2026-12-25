use std::sync::Arc;

use event_listener::EventListener;
use glam::Vec3;
use openfo4_common::collections::slab::Slab;
use openfo4_common::components::Transform;
use openfo4_common::utils::AbortOnDrop;
use openfo4_core::ecs::Entity;
use openfo4_core::record::RecordId;

use crate::cell::CellId;
use crate::components::{NiTransform, WorldSpace};
use crate::save::{self, ObjectId};
use crate::state::esp::GlobalRecord;
use crate::state::level::data_ext::RecordDataExt;
use crate::state::level::partial::PartialEntityFlags;
use crate::state::level::record::SpawnEntity;
use crate::state::level::{
    CellKey, EntityState, Event, LoadContext, LoaderState, PartialEntityFlagCounts,
    TransientEntityId,
};

#[derive(Debug)]
pub struct EntityLoader {
    pub(super) state: Arc<LoaderState>,
}

impl EntityLoader {
    pub(super) fn new(state: Arc<LoaderState>) -> Self {
        Self { state }
    }

    #[tracing::instrument(name = "EntityLoader::spawn", skip_all)]
    pub async fn spawn(&self, base: RecordId, info: SpawnEntityInfo) -> Result<EntityRef, ()> {
        let record = self.state.esp_loader.lookup(None, base).await.unwrap();

        let cell = CellId::from(NiTransform::from(info.transform));
        let ctx = LoadContext::new(cell, &self.state);

        let mut entity = SpawnEntity::load_base(&ctx, &record, info.flags)
            .await
            .unwrap();
        entity.transform = NiTransform::from(info.transform);
        entity.worldspace = Some(info.worldspace);
        entity.disabled = info.disabled;

        let mut loading = Slab::new();
        let event = event_listener::Event::new();
        let listener = event.listen();
        let index = loading.insert((info.flags, event));

        let id;
        {
            let mut entities = self.state.entities.lock();
            id = entities.entities.insert(EntityState {
                flags: PartialEntityFlagCounts::default() + info.flags,
                entity: None,
                ref_count: 1,
                loading,
                record: None,
                object: None,
            });

            self.state.events.push(Event::Spawn { id, entity, index });

            drop(entities);
        }

        let entity = self.wait_until_loaded(id, info.flags, listener).await;
        return Ok(entity);
    }

    /// Spawn a new instance of the `base` object at the editor location of another object `at`.
    ///
    /// The given [`transform`] and [`worldspace`] values will be overwritten.
    ///
    /// [`transform`]: SpawnEntityInfo::transform
    /// [`worldspace`]: SpawnEntityInfo::worldspace
    pub async fn spawn_at_editor_location(
        &self,
        base: RecordId,
        at: RecordId,
        mut info: SpawnEntityInfo,
    ) -> Result<EntityRef, ()> {
        let at_rec = self.state.esp_loader.lookup(None, at).await.unwrap();

        info.transform = Transform::from(NiTransform::from(at_rec.local.data.position().unwrap()));
        info.worldspace = self.state.worldspace(at).unwrap();

        self.spawn(base, info).await
    }

    /// Returns the entity of the given [`RecordId`].
    ///
    /// When the entity is not spawned yet, it will be spawned before this function returns. The
    /// returned [`EntityRef`] will keep the entity alive until it it dropped, even if the entity
    /// is not in the active streaming area.
    ///
    /// In addition note that the game loop must make progress in case this future suspends. If
    /// that is not the case, the future might never resolve.
    #[tracing::instrument(name = "EntityLoader::load", skip_all)]
    pub async fn load(&self, id: RecordId, flags: PartialEntityFlags) -> Result<EntityRef, ()> {
        let record = id;
        let worldspace = self.state.worldspace(id).unwrap();

        let (id, saved) = match self.state.db.object_by_record(id) {
            Some(object) => (RecordOrObjectId::Both(object.id, id), Some(object)),
            None => (RecordOrObjectId::Record(id), None),
        };

        self.load_custom(id, flags, async move || {
            let record = self.state.esp_loader.lookup(None, record).await.unwrap();
            let position = record.local.data.position().unwrap_or_default();
            let translation = Vec3::new(
                position.position_x,
                position.position_y,
                position.position_z,
            );
            let cell = CellId::from(NiTransform::from_translation(translation));

            CustomRecordInfo {
                worldspace,
                cell,
                saved,
                source: RecordSource::Static(record),
            }
        })
        .await
    }

    /// Creates a new [`EntityRef`] to an entity that is already loaded.
    ///
    /// The returned [`EntityRef`] will have only the base flags associated.
    pub fn get(&self, id: TransientEntityId) -> Option<EntityRef> {
        let mut entities = self.state.entities.lock();
        let state = entities.entities.get_mut(id)?;
        let entity = state.entity?;

        state.ref_count += 1;
        state.flags += PartialEntityFlags::NONE;

        Some(EntityRef(Arc::new(EntityRefInner {
            id,
            entity,
            flags: PartialEntityFlags::default(),
            state: self.state.clone(),
            record: state.record,
        })))
    }

    /// Returns the placed reference entity for a unique actor.
    ///
    /// Unlike [`load`], the given id is a reference to an [`Npc`] entity, not a placed reference
    /// or actor. If no reference of the actor exists, `None` is returned. If multiple references
    /// of the actor exist, it is unspecified which one is returned.
    ///
    /// [`Npc`]: openfo4_esp::Npc
    pub async fn load_unique_actor(
        &self,
        id: RecordId,
        flags: PartialEntityFlags,
    ) -> Result<Option<EntityRef>, ()> {
        let Some(id) = self.state.persistent.unique_actors.get(&id) else {
            return Ok(None);
        };

        self.load(*id, flags).await.map(Some)
    }

    /// Returns the ID of the [`Cell`] record for the given cell in worldspace.
    ///
    /// [`Cell`]: openfo4_esp::Cell
    pub fn cell(&self, worldspace: WorldSpace, cell: CellId) -> Option<RecordId> {
        if worldspace.is_interior {
            return Some(worldspace.record);
        }

        self.state
            .persistent
            .cells
            .get(&CellKey {
                worldspace: worldspace.record,
                cell,
            })
            .copied()
    }

    /// Loads the entity with the given id.
    ///
    /// If the entity is not fully loaded, the custom closure `F` will be used to perform the
    /// actual IO part of the loading operation.
    pub(super) async fn load_custom<F, Fut>(
        &self,
        id: RecordOrObjectId,
        flags: PartialEntityFlags,
        get_record: F,
    ) -> Result<EntityRef, ()>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = CustomRecordInfo>,
    {
        let mut do_load = true;
        let mut index = 0;
        let eid;
        let mut listener = None;
        {
            let entities = &mut *self.state.entities.lock();

            let cur_id = match id {
                RecordOrObjectId::Both(object, record) => entities
                    .objects
                    .get(&object)
                    .or_else(|| entities.records.get(&record)),
                RecordOrObjectId::Object(object) => entities.objects.get(&object),
                RecordOrObjectId::Record(record) => entities.records.get(&record),
            };

            eid = cur_id.copied().unwrap_or_else(|| {
                entities.entities.insert(EntityState {
                    flags: PartialEntityFlagCounts::default(),
                    entity: None,
                    ref_count: 0,
                    loading: Slab::new(),
                    record: id.record(),
                    object: id.object(),
                })
            });

            if let Some(id) = id.object() {
                entities.objects.insert(id, eid);
            }

            if let Some(id) = id.record() {
                entities.records.insert(id, eid);
            }

            let state = entities.entities.get_mut(eid).unwrap();

            // Our requested flags are already loaded.
            if let Some(entity) = state.entity
                && state.flags.flags().is_subset(&flags)
            {
                state.ref_count += 1;
                state.flags += flags;

                return Ok(EntityRef(Arc::new(EntityRefInner {
                    id: eid,
                    entity,
                    flags,
                    state: Arc::clone(&self.state),
                    record: state.record,
                })));
            }

            for (_, (cur_flags, event)) in &state.loading {
                // Another future is already loading the flags that we need.
                if cur_flags.is_subset(&flags) {
                    state.ref_count += 1;
                    state.flags += flags;

                    listener = Some(event.listen());

                    do_load = false;
                    break;
                }
            }

            if do_load {
                state.ref_count += 1;
                state.flags += flags;

                let event = event_listener::Event::new();
                listener = Some(event.listen());
                index = state.loading.insert((flags, event));
            }
        }

        if do_load {
            let info = get_record().await;

            let ctx = LoadContext::new(info.cell, &self.state);
            let mut entity = match info.source {
                RecordSource::Static(record) => {
                    SpawnEntity::load(&ctx, &record, info.saved.as_ref(), flags)
                        .await
                        .unwrap_or_else(|| {
                            SpawnEntity::null(record.local.data.position().unwrap_or_default())
                        })
                }
                RecordSource::Dynamic(base) => {
                    let base = self.state.esp_loader.lookup(None, base).await.unwrap();
                    SpawnEntity::load_base(&ctx, &base, flags).await.unwrap()
                }
            };

            entity.worldspace = Some(info.worldspace);
            entity.form = id.record();
            self.state.events.push(Event::Spawn {
                id: eid,
                entity,
                index,
            });
        }

        let listener = listener.unwrap();

        let entity = self.wait_until_loaded(eid, flags, listener).await;
        Ok(entity)
    }

    /// Wait until the given [`EntityId`] has been spawned by the [`Level`] after an [`Spawn`]
    /// event was sent.
    ///
    /// [`Level`]: super::Level
    /// [`Spawn`]: Event::Spawn
    fn wait_until_loaded(
        &self,
        id: TransientEntityId,
        flags: PartialEntityFlags,
        listener: EventListener,
    ) -> impl Future<Output = EntityRef> {
        AbortOnDrop::new(
            async move {
                listener.await;

                let mut entities = self.state.entities.lock();
                let state = entities.entities.get_mut(id).unwrap();

                let entity = state.entity.unwrap();
                EntityRef(Arc::new(EntityRefInner {
                    id,
                    entity,
                    flags,
                    state: Arc::clone(&self.state),
                    record: state.record,
                }))
            },
            move || {
                // We have already send a `Spawn` and the entity may already have been spawned
                // so we must abort the same way as Dropping an EntityRef.
                discard_entity_ref(id, flags, &self.state);
            },
        )
    }
}

/// A reference to an [`Entity`].
///
/// While this `EntityRef` exists, the entity will not be streamed out.
#[derive(Clone, Debug)]
pub struct EntityRef(Arc<EntityRefInner>);

impl EntityRef {
    pub fn entity(&self) -> Entity {
        self.0.entity
    }

    /// Returns the [`RecordId`] of this placed reference. Only works for editor placed references,
    /// runtime references return `None`.
    pub fn record(&self) -> Option<RecordId> {
        self.0.record
    }
}

#[derive(Debug)]
pub struct EntityRefInner {
    id: TransientEntityId,
    entity: Entity,
    flags: PartialEntityFlags,
    state: Arc<LoaderState>,
    record: Option<RecordId>,
}

impl Drop for EntityRefInner {
    fn drop(&mut self) {
        discard_entity_ref(self.id, self.flags, &self.state);
    }
}

#[derive(Clone, Debug)]
pub struct SpawnEntityInfo {
    pub transform: Transform,
    pub worldspace: WorldSpace,
    /// Flag the new entity as disabled on creation.
    pub disabled: bool,
    /// Flag the new entity as persistent.
    pub persistent: bool,
    pub flags: PartialEntityFlags,
}

fn discard_entity_ref(id: TransientEntityId, flags: PartialEntityFlags, lstate: &LoaderState) {
    let entities = &mut *lstate.entities.lock();
    let state = entities.entities.get_mut(id).unwrap();

    state.ref_count -= 1;
    if state.ref_count == 0 {
        lstate.events.push(Event::Despawn { id });

        if let Some(record) = state.record {
            entities.records.remove(&record);
        }

        if let Some(object) = state.object {
            entities.objects.remove(&object);
        }

        return;
    }

    let prev_flags = state.flags.flags();
    state.flags -= flags;
    debug_assert!(state.flags.max() <= state.ref_count);
    if state.flags.flags() == prev_flags {
        return;
    }

    lstate.events.push(Event::Downgrade {
        id,
        old_flags: prev_flags,
        new_flags: state.flags.flags(),
    });
}

#[derive(Clone, Debug)]
pub(super) struct CustomRecordInfo {
    pub worldspace: WorldSpace,
    pub cell: CellId,
    pub source: RecordSource,
    pub saved: Option<save::Object>,
}

#[derive(Clone, Debug)]
pub(super) enum RecordSource {
    /// A statically (editor-placed) reference.
    Static(GlobalRecord),
    /// A reference dynamically created at runtime.
    Dynamic(RecordId),
}

pub(super) enum RecordOrObjectId {
    Both(ObjectId, RecordId),
    Record(RecordId),
    Object(ObjectId),
}

impl RecordOrObjectId {
    fn object(&self) -> Option<ObjectId> {
        match self {
            Self::Both(id, _) => Some(*id),
            Self::Object(id) => Some(*id),
            Self::Record(_) => None,
        }
    }

    fn record(&self) -> Option<RecordId> {
        match self {
            Self::Both(_, id) => Some(*id),
            Self::Record(id) => Some(*id),
            Self::Object(_) => None,
        }
    }
}
