mod data_ext;
pub mod items;
pub mod leveled_list;
pub mod loader;
mod navmesh;
pub mod partial;
mod record;
mod streaming;
mod terrain;

use std::collections::HashSet;
use std::sync::Arc;

use crossbeam::queue::SegQueue;
use glam::{Vec2, Vec3};
use hashbrown::HashMap;
use openfo4_asset::AssetLoader;
use openfo4_common::collections::slab::{Slab, define_slab_key};
use openfo4_common::components::Transform;
use openfo4_core::WorldExt;
use openfo4_core::ecs::{Entity, World};
use openfo4_core::events::EventBus;
use openfo4_core::hierarchy::Children;
use openfo4_core::record::RecordId;
use openfo4_esp::records::NpcBaseFlags;
use openfo4_esp::{RecordChildren, RecordData, RecordHeaderFlags, RecordKind};
use openfo4_tasks::TaskPool;
use openfo4_tracing::trace_span;
use parking_lot::{Mutex, RwLock};
use tracing::instrument;

use crate::cell::CellId;
use crate::components::{BaseObject, EditorLocation, NiTransform, PlacedReference, WorldSpace};
use crate::loader::FileLoader;
use crate::save::{LivenessState, ObjectId, SaveDriver};
use crate::shared::SharedState;
use crate::state::esp::{self};
use crate::state::level::data_ext::RecordDataExt;
use crate::state::level::loader::EntityLoader;
use crate::state::level::partial::{PartialEntityFlagCounts, PartialEntityFlags};
use crate::state::level::record::SpawnEntity;
use crate::state::level::streaming::StreamingManager;
use crate::systems::ai::{EnableAiMarker, PackageStack};
use crate::systems::global::GlobalProperties;
use crate::systems::scripting::ScriptEntities;
use crate::systems::scripting::loader::ScriptLoader;
use crate::{config, save};

use super::esp::EspLoader;

const INTERIOR_CELL: CellId = CellId::new(0, 0);

/// A streamer is an entity that causes a region around it to be loaded (i.e. streamed in).
#[derive(Copy, Clone, Debug)]
pub struct Streamer;

pub struct Level {
    events: Arc<SegQueue<Event>>,
    loader: Arc<EntityLoader>,
    streaming: StreamingManager,
}

impl Level {
    pub fn new(
        loader: Arc<EspLoader>,
        asset_loader: AssetLoader,
        pool: Arc<TaskPool>,
        file_loader: Arc<FileLoader>,
        shared: Arc<SharedState>,
        script_loader: &Arc<ScriptLoader>,
        config: config::Streaming,
        db: Arc<dyn SaveDriver>,
    ) -> Self {
        let events = Arc::new(SegQueue::new());

        let state = Arc::new(LoaderState {
            persistent: futures_lite::future::block_on(PersistentRecordStore::load(&loader))
                .unwrap(),
            worldspaces: RwLock::default(),
            esp_loader: loader.clone(),
            pool: pool.clone(),
            script_loader: script_loader.clone(),
            loader: asset_loader.clone(),
            events: events.clone(),
            file_loader: file_loader.clone(),
            shared: shared.clone(),
            entities: Mutex::default(),
            db,
        });

        let loader = Arc::new(EntityLoader::new(state.clone()));

        Self {
            events: events.clone(),
            loader: loader.clone(),
            streaming: StreamingManager::new(state, config, loader),
        }
    }

    /// Returns the [`EntityLoader`] that can be used to selectively load entities.
    pub fn loader(&self) -> &Arc<EntityLoader> {
        &self.loader
    }

    pub fn update(
        &mut self,
        world: &mut World,
        event_bus: &mut EventBus,
        script_entities: &ScriptEntities,
        globals: &GlobalProperties,
    ) {
        let _span = trace_span!("Level::update").entered();

        self.streaming.update(world);

        self.sync_entities(world, event_bus, script_entities, globals);

        self.streaming.update_frozen_entities(world);
    }

    fn sync_entities(
        &mut self,
        world: &mut World,
        events: &mut EventBus,
        script_entities: &ScriptEntities,
        globals: &GlobalProperties,
    ) {
        let _span = trace_span!("Level::sync_entities").entered();

        while let Some(event) = self.events.pop() {
            let mut entities = self.loader.state.entities.lock();

            match event {
                Event::Spawn { id, entity, index } => {
                    let state = entities.entities.get_mut(id).unwrap();

                    let (_, event) = state.loading.remove(index).unwrap();

                    let root = *state.entity.get_or_insert_with(|| world.reserve_entity());
                    // FIXME: We need to keep some data here, like script modified
                    // state or animation playback/times.
                    if let Ok(children) = world.remove_one::<Children>(root) {
                        for e in children.0 {
                            world.despawn_recursive(e);
                        }
                    }

                    drop(entities);

                    entity.instantiate(
                        world,
                        events,
                        script_entities,
                        root,
                        &self.loader,
                        id,
                        globals,
                    );

                    event.notify(event.total_listeners());
                }
                Event::Despawn { id } => {
                    let state = entities.entities.remove(id).unwrap();
                    debug_assert_eq!(state.ref_count, 0);

                    if let Some(entity) = state.entity {
                        let obj_id = state
                            .object
                            .unwrap_or_else(|| self.loader.state.db.allocate_object_id());

                        // FIXME: This calls arbitrary `SaveDriver` code, which might be expensive.
                        // We should perform this operation asynchronously and not block the simulation
                        // thread here.
                        // Doing so we MUST be very careful, as another thread may already reload the
                        // object state before we have synced it to the `SaveDriver`.
                        save_object(world, entity, &self.loader.state.db, obj_id);

                        if let Ok(base) = world.get::<&BaseObject>(entity) {
                            let mut actor_base = globals.actor_base.lock();
                            if let Some(info) = actor_base.get_mut(&base.record) {
                                info.actors.remove(&entity);
                            }
                        }

                        world.despawn_recursive(entity);
                    }
                }
                Event::Downgrade {
                    id,
                    old_flags,
                    new_flags,
                } => {
                    let state = entities.entities.get(id).unwrap();

                    if let Some(entity) = state.entity {
                        downgrade_entity(world, entity, old_flags, new_flags);
                    }
                }
            }
        }
    }

    pub fn save_all(&mut self, world: &World) {
        let mut entities = self.loader.state.entities.lock();

        for (record, transform, worldspace, origin) in world
            .query::<(&PlacedReference, &Transform, &WorldSpace, &EditorLocation)>()
            .iter()
        {
            let cell = CellId::from(NiTransform::from(*transform));
            let state = if worldspace.record != origin.worldspace.record || cell != origin.cell {
                LivenessState::Displaced
            } else {
                LivenessState::Live
            };

            self.loader.state.db.set_liveness(
                origin.worldspace.record,
                origin.cell,
                record.0,
                state,
            );
        }

        for (_, state) in &mut entities.entities {
            if let Some(entity) = state.entity {
                let obj_id = state
                    .object
                    .unwrap_or_else(|| self.loader.state.db.allocate_object_id());
                state.object = Some(obj_id);

                // FIXME: Same comment as in `Event::Despawn` applies.
                save_object(world, entity, &self.loader.state.db, obj_id);
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct CellKey {
    /// The ID of the `WorldSpace` or standalone `Cell` record.
    worldspace: RecordId,
    cell: CellId,
}

#[derive(Debug)]
struct LoaderState {
    esp_loader: Arc<EspLoader>,
    loader: AssetLoader,
    script_loader: Arc<ScriptLoader>,
    pool: Arc<TaskPool>,
    events: Arc<SegQueue<Event>>,
    shared: Arc<SharedState>,
    file_loader: Arc<FileLoader>,
    worldspaces: RwLock<HashMap<RecordId, WorldspaceState>>,
    persistent: PersistentRecordStore,
    entities: Mutex<Entities>,
    db: Arc<dyn SaveDriver>,
}

impl LoaderState {
    fn worldspace(&self, mut id: RecordId) -> Option<WorldSpace> {
        while let Some(parent) = self.esp_loader.parent(id) {
            if self.persistent.interiors.contains(&parent) {
                return Some(WorldSpace {
                    record: parent,
                    is_interior: true,
                });
            }

            if self.persistent.worldspaces.contains(&parent) {
                return Some(WorldSpace {
                    record: parent,
                    is_interior: false,
                });
            }

            id = parent;
        }

        None
    }
}

#[derive(Clone, Debug, Default)]
struct WorldspaceState {
    cells: HashMap<CellId, CellState>,
}

#[derive(Clone, Debug)]
struct CellState {
    /// ID of the cell record.
    record: RecordId,
}

#[derive(Copy, Clone, Debug)]
struct LoadContext<'a> {
    cell: CellId,
    loader: &'a AssetLoader,
    esp_loader: &'a EspLoader,
    file_loader: &'a FileLoader,
    script_loader: &'a ScriptLoader,
    shared: &'a SharedState,
}

impl<'a> LoadContext<'a> {
    fn new(cell: CellId, state: &'a LoaderState) -> Self {
        Self {
            cell,
            loader: &state.loader,
            esp_loader: &state.esp_loader,
            file_loader: &state.file_loader,
            script_loader: &state.script_loader,
            shared: &state.shared,
        }
    }

    fn grid_offset(&self) -> Vec2 {
        self.cell.min()
    }
}

#[derive(Debug)]
enum Event {
    Spawn {
        id: TransientEntityId,
        entity: SpawnEntity,
        index: usize,
    },
    Despawn {
        id: TransientEntityId,
    },
    Downgrade {
        id: TransientEntityId,
        old_flags: PartialEntityFlags,
        new_flags: PartialEntityFlags,
    },
}

#[derive(Clone, Debug, Default)]
struct PersistentRecordStore {
    persistent: HashMap<CellKey, Vec<RecordId>>,
    /// Standalone Cell records without a parent Worldspace record.
    interiors: HashSet<RecordId>,
    worldspaces: HashSet<RecordId>,
    unique_actors: HashMap<RecordId, RecordId>,
    cells: HashMap<CellKey, RecordId>,
}

impl PersistentRecordStore {
    #[instrument(name = "PersistentRecordStore::load", skip_all)]
    pub async fn load(loader: &EspLoader) -> Result<Self, esp::Error> {
        let mut cells = Vec::new();
        let mut worldspace_cells = HashSet::new();
        let mut cell_ids = HashMap::new();

        let mut worldspaces = HashSet::new();
        for worldspace in loader.lookup_all(Some(RecordKind::Worldspace)).await? {
            for cell in loader
                .children(RecordChildren::Cells, worldspace.id)
                .await?
            {
                cells.push((worldspace.id, false, cell.id));
                worldspace_cells.insert(cell.id);

                if let RecordData::Cell(data) = cell.local.data
                    && let Some(grid) = data.grid
                {
                    cell_ids.insert(
                        CellKey {
                            worldspace: worldspace.id,
                            cell: CellId::from(grid),
                        },
                        cell.id,
                    );
                }
            }

            worldspaces.insert(worldspace.id);
        }

        let mut interiors = HashSet::new();
        for cell in loader.lookup_all(Some(RecordKind::Cell)).await? {
            // Ignore all cells that are children of a worldspace records,
            // those have already been queued.
            if worldspace_cells.contains(&cell.id) {
                continue;
            }

            if let RecordData::Cell(data) = cell.local.data
                && let Some(grid) = data.grid
            {
                cell_ids.insert(
                    CellKey {
                        worldspace: cell.id,
                        cell: CellId::default(),
                    },
                    cell.id,
                );
            }

            cells.push((cell.id, true, cell.id));
            interiors.insert(cell.id);
        }

        let actors = Self::load_unique_actors(loader).await?;
        let mut unique_actors = HashMap::with_capacity(actors.len());

        let mut persistent: HashMap<CellKey, Vec<RecordId>> = HashMap::new();
        for (worldspace, is_interior, cell) in cells {
            let mut records = loader
                .children(RecordChildren::PersistentEntities, cell)
                .await?;
            records.extend(
                loader
                    .children(RecordChildren::TemporaryEntities, cell)
                    .await?,
            );

            for record in records {
                if let RecordData::PlacedNpc(npc) = &record.local.data
                    && let Some(base) = loader.resolve_form(npc.base_npc, record.id)
                    && actors.contains(&base)
                {
                    unique_actors.insert(base, record.id);
                }

                if !record.local.flags.contains(RecordHeaderFlags::PERSISTENT) {
                    continue;
                }

                let Some(position) = record.local.data.position() else {
                    continue;
                };
                let translation = Vec3::new(
                    position.position_x,
                    position.position_y,
                    position.position_z,
                );

                let cell = if is_interior {
                    INTERIOR_CELL
                } else {
                    CellId::from(NiTransform::from_translation(translation))
                };

                persistent
                    .entry(CellKey { worldspace, cell })
                    .or_default()
                    .push(record.id);
            }
        }

        unique_actors.shrink_to_fit();

        Ok(Self {
            persistent,
            interiors,
            worldspaces,
            unique_actors,
            cells: cell_ids,
        })
    }

    async fn load_unique_actors(esp: &EspLoader) -> Result<HashSet<RecordId>, esp::Error> {
        let mut actors = HashSet::new();
        for npc in esp.lookup_all(Some(RecordKind::Npc)).await? {
            let RecordData::Npc(data) = npc.local.data else {
                continue;
            };

            if data.base_stats.flags.contains(NpcBaseFlags::UNIQUE) {
                actors.insert(npc.id);
            }
        }

        Ok(actors)
    }
}

define_slab_key! {
    /// A unique ID for a entity in the world, including placed object from ESP files and entities
    /// spawned at runtime.
    pub struct TransientEntityId: usize;
}

#[derive(Debug, Default)]
struct Entities {
    entities: Slab<TransientEntityId, EntityState>,
    records: HashMap<RecordId, TransientEntityId>,
    objects: HashMap<ObjectId, TransientEntityId>,
}

#[derive(Debug)]
struct EntityState {
    flags: PartialEntityFlagCounts,
    entity: Option<Entity>,
    ref_count: usize,
    loading: Slab<usize, (PartialEntityFlags, event_listener::Event)>,
    record: Option<RecordId>,
    object: Option<ObjectId>,
}

fn save_object(world: &World, entity: Entity, db: &Arc<dyn SaveDriver>, id: ObjectId) {
    // Terrain will have no base object.
    let Ok(base) = world.get::<&BaseObject>(entity) else {
        return;
    };

    let transform = *world.get::<&Transform>(entity).unwrap();
    let worldspace = *world.get::<&WorldSpace>(entity).unwrap();
    let cell = CellId::from(NiTransform::from(transform));

    let record = world.get::<&PlacedReference>(entity).map(|v| v.0).ok();

    db.set_object(save::Object {
        id,
        worldspace: worldspace.record,
        cell,
        record,
        transform: Some(transform),
        base: base.record,
    });
}

fn downgrade_entity(
    world: &mut World,
    entity: Entity,
    old: PartialEntityFlags,
    new: PartialEntityFlags,
) {
    if old.ai && !new.ai {
        world.remove::<(PackageStack, EnableAiMarker)>(entity).ok();
    }
}
