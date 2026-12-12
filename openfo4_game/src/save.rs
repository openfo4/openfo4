use std::fmt::Debug;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use hashbrown::{HashMap, HashSet};
use openfo4_common::components::Transform;
use openfo4_core::record::{ModuleId, RecordId};
use parking_lot::RwLock;

use crate::cell::CellId;

/// Driver that manages savegame loads and stores.
pub trait SaveDriver: Send + Sync + 'static + Debug {
    fn allocate_object_id(&self) -> ObjectId;

    /// Query all objects that are stored in the given cell.
    ///
    /// If no object was every stored in the cell, no objects should be returned.
    fn objects_by_cell(&self, worldspace: RecordId, cell: CellId) -> Vec<Object>;

    /// Looks up a single object by ID.
    fn object_by_id(&self, id: ObjectId) -> Option<Object>;

    fn object_by_record(&self, id: RecordId) -> Option<Object>;

    /// Stores the state of an [`Object`].
    ///
    /// If the given object uses an [`ObjectId`] that was previously stored, the previous state
    /// should be overwritten with the new state.
    fn set_object(&self, object: Object);

    fn cell_state(&self, worldspace: RecordId, cell: CellId) -> CellState;

    fn set_liveness(
        &self,
        worldspace: RecordId,
        cell: CellId,
        record: RecordId,
        liveness: LivenessState,
    );

    /// Commit all previous write operations into a save.
    fn commit(&self);
}

#[derive(Clone, Debug, Default)]
pub struct CellState {
    pub liveness: HashMap<RecordId, LivenessState>,
}

impl CellState {
    pub fn liveness(&self, id: RecordId) -> LivenessState {
        self.liveness
            .get(&id)
            .copied()
            .unwrap_or(LivenessState::Live)
    }
}

/// The liveness of a statically (editor-placed) reference with regards to the original cell.
///
/// Since static references may still move between cells arbitrarily (or deleted), a cell will
/// keep track of all static references that were originally placed within it. A reference is
/// considered `Live` if it is still within its original cell, `Displaced` if it was moved into
/// another cell and should no longer be loaded when this cell is loaded, or `Deleted` if was
/// completely deleted.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LivenessState {
    /// The object is still live and inside this cell.
    Live,
    /// The object is still live, but inside another cell.
    Displaced,
    /// The object has been deleted.
    Deleted,
}

/// A unique identifier for all objects.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ObjectId(pub u64);

/// An object in the game world.
///
/// Most fields are wrapped inside an `Option` with `None` carrying the following meaning:
/// - If returned by a [`SaveDriver`] it means the default value is used by the game instead.
/// - If passed by the game to a [`SaveDriver`] it means that the value did not change from the
///   previous state stored inside the [`SaveDriver`].
#[derive(Clone, Debug)]
pub struct Object {
    pub id: ObjectId,
    /// The worldspace where this object is currently located.
    pub worldspace: RecordId,
    /// The cell within the worldspace where this object is currently located.
    pub cell: CellId,
    /// The ID of the placed reference, or `None` if the object is runtime-created.
    pub record: Option<RecordId>,
    /// The ID of the base object type.
    pub base: RecordId,
    pub transform: Option<Transform>,
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub id: ModuleId,
    pub filename: String,
}

#[derive(Debug, Default)]
pub struct MemorySaveDriver {
    pub next_id: AtomicU64,
    pub storage: RwLock<Storage>,
}

impl SaveDriver for MemorySaveDriver {
    fn allocate_object_id(&self) -> ObjectId {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        assert_ne!(id, u64::MAX);
        ObjectId(id)
    }

    fn objects_by_cell(&self, worldspace: RecordId, cell: CellId) -> Vec<Object> {
        let storage = self.storage.read();
        let Some(ids) = storage.by_cell.get(&(worldspace, cell)) else {
            return Vec::new();
        };

        ids.iter().map(|id| storage.objects[id].clone()).collect()
    }

    fn object_by_id(&self, id: ObjectId) -> Option<Object> {
        let storage = self.storage.read();
        storage.objects.get(&id).cloned()
    }

    fn object_by_record(&self, id: RecordId) -> Option<Object> {
        let storage = self.storage.read();
        let id = storage.by_record.get(&id)?;
        storage.objects.get(id).cloned()
    }

    fn set_object(&self, object: Object) {
        let mut storage = self.storage.write();

        if let Some(id) = object.record {
            storage.by_record.insert(id, object.id);
        }

        if let Some(prev) = storage.objects.remove(&object.id) {
            let entities = storage
                .by_cell
                .get_mut(&(prev.worldspace, prev.cell))
                .unwrap();
            entities.remove(&prev.id);
        }

        storage
            .by_cell
            .entry((object.worldspace, object.cell))
            .or_default()
            .insert(object.id);

        storage.objects.insert(object.id, object);
    }

    fn cell_state(&self, worldspace: RecordId, cell: CellId) -> CellState {
        let storage = self.storage.read();
        storage
            .cells
            .get(&(worldspace, cell))
            .cloned()
            .unwrap_or_default()
    }

    fn set_liveness(
        &self,
        worldspace: RecordId,
        cell: CellId,
        record: RecordId,
        liveness: LivenessState,
    ) {
        let mut storage = self.storage.write();
        storage
            .cells
            .entry((worldspace, cell))
            .or_default()
            .liveness
            .insert(record, liveness);
    }

    fn commit(&self) {}
}

#[derive(Clone, Debug, Default)]
pub struct Storage {
    pub objects: HashMap<ObjectId, Object>,
    pub by_record: HashMap<RecordId, ObjectId>,
    pub by_cell: HashMap<(RecordId, CellId), HashSet<ObjectId>>,
    pub cells: HashMap<(RecordId, CellId), CellState>,
}

impl<T> SaveDriver for Arc<T>
where
    T: SaveDriver,
{
    fn allocate_object_id(&self) -> ObjectId {
        T::allocate_object_id(self)
    }

    fn object_by_id(&self, id: ObjectId) -> Option<Object> {
        T::object_by_id(self, id)
    }

    fn cell_state(&self, worldspace: RecordId, cell: CellId) -> CellState {
        T::cell_state(self, worldspace, cell)
    }

    fn object_by_record(&self, id: RecordId) -> Option<Object> {
        T::object_by_record(self, id)
    }

    fn objects_by_cell(&self, worldspace: RecordId, cell: CellId) -> Vec<Object> {
        T::objects_by_cell(self, worldspace, cell)
    }

    fn set_object(&self, object: Object) {
        T::set_object(self, object);
    }

    fn set_liveness(
        &self,
        worldspace: RecordId,
        cell: CellId,
        record: RecordId,
        liveness: LivenessState,
    ) {
        T::set_liveness(self, worldspace, cell, record, liveness);
    }

    fn commit(&self) {
        T::commit(self);
    }
}
