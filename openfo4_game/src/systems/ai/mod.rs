mod combat;
mod movement;
pub mod package;
mod shared;

use std::any::{Any, TypeId};
use std::rc::Rc;
use std::sync::Arc;

use hashbrown::HashMap;
use openfo4_ai::navmesh::{Mesh, NavMesh, Path};
use openfo4_core::ecs::{Entity, World};
use openfo4_core::events::{Event, EventBus, EventReader};
use openfo4_core::record::RecordId;
use openfo4_esp::FormId;
use openfo4_tasks::{Task, TaskPool};
use openfo4_tracing::trace_span;
use slab::Slab;

use crate::components::{BaseObject, PlacedReference, WorldSpace};
use crate::state::esp::EspLoader;
use crate::state::hardcoded::HARDCODED_MODULE_ID;
use crate::state::level::loader::EntityLoader;
use crate::systems::ai::combat::CombatBehavior;
use crate::systems::ai::package::{PackageBehavior, PackageLoader};
use crate::systems::conditions::ConditionCompiler;
use crate::systems::pathing;
use crate::systems::scripting::Executor;

#[derive(Debug)]
pub struct AiSystem {
    pub navmeshes: HashMap<WorldSpace, NavMesh>,
    navmesh_entities: HashMap<Entity, ()>,
    pub paths: Slab<(Entity, Path)>,
    behaviors: HashMap<Entity, CombatBehavior>,
    events: EventBus,
    loader: Arc<PackageLoader>,
    entities: HashMap<Entity, PackageStackState>,
    pool: Arc<TaskPool>,
    dead_packages: Vec<(Entity, PackageBehavior)>,
    entity_loader: Arc<EntityLoader>,
    esp: Arc<EspLoader>,
}

impl AiSystem {
    pub fn new(
        esp: Arc<EspLoader>,
        conditions: Arc<ConditionCompiler>,
        pool: Arc<TaskPool>,
        entity_loader: Arc<EntityLoader>,
    ) -> Self {
        Self {
            loader: Arc::new(PackageLoader::new(esp.clone(), conditions)),
            events: EventBus::new(),
            paths: Slab::new(),
            behaviors: HashMap::new(),
            navmesh_entities: HashMap::new(),
            navmeshes: HashMap::new(),
            entities: HashMap::new(),
            pool,
            dead_packages: Vec::new(),
            esp,
            entity_loader,
        }
    }

    pub fn update(&mut self, world: &mut World, events: &mut EventBus, executor: &mut Executor) {
        let _span = trace_span!("AiSystem::update").entered();

        self.update_navmeshes(world);
        // self.update_ai_actors(world, events);
        self.update_package_stacks(world);
        self.run_packages(world, events, executor);
    }

    pub fn run_events(&mut self, world: &mut World, events: &mut EventBus) {
        self.events.move_to(events);
    }

    fn update_navmeshes(&mut self, world: &mut World) {
        let _span = trace_span!("AiSystem::update_navmeshes").entered();

        let mut delete_entities = self.navmesh_entities.clone();
        for (entity, worldspace, mesh) in world
            .query::<(Entity, &WorldSpace, &pathing::NavMesh)>()
            .iter()
        {
            // New navmesh
            if !self.navmesh_entities.contains_key(&entity) {
                let navmesh = self.navmeshes.entry(*worldspace).or_default();
                navmesh.append(&Mesh {
                    triangles: mesh.vertices.clone(),
                    indices: mesh.indices.clone(),
                });

                self.navmesh_entities.insert(entity, ());
                continue;
            }

            delete_entities.remove(&entity);
        }
    }

    // fn update_ai_actors(&mut self, world: &mut World, events: &EventBus) {
    //     let mut entities = Vec::new();
    //     for (e, _) in world.query_mut::<(Entity, &EnableAiMarker)>() {
    //         entities.push(e);
    //     }

    //     let Some(player) = world
    //         .query::<(Entity, &Player)>()
    //         .iter()
    //         .map(|(e, _)| e)
    //         .next()
    //     else {
    //         return;
    //     };

    //     for e in entities {
    //         if world.get::<&Player>(e).is_ok() {
    //             continue;
    //         }

    //         let bh = self.behaviors.entry(e).or_insert_with(|| {
    //             CombatBehavior::new(DefaultCombatPackageConfig::default(), vec![player])
    //         });

    //         let mut ctx = Context {
    //             entity: e,
    //             worldspace: WorldSpace {
    //                 record: RecordId::new(HARDCODED_MODULE_ID, FormId(0x3c)),
    //                 is_interior: false,
    //             },
    //             navmeshes: &self.navmeshes,
    //             world,
    //             paths: &mut self.paths,
    //             rx_events: events,
    //             tx_events: &mut self.events,
    //         };

    //         bh.update(&mut ctx);
    //     }
    // }

    fn update_package_stacks(&mut self, world: &World) {
        let _span = trace_span!("AiSystem::update_package_stacks").entered();

        for entity in world
            .component_added::<PackageStack>()
            .chain(world.component_changed::<PackageStack>())
        {
            let Ok(stack) = world.get::<&PackageStack>(entity) else {
                continue;
            };

            let state = self.entities.entry(entity).or_default();

            for (id, _) in &stack.stack {
                if state.packages.contains_key(id) || state.loading.contains_key(id) {
                    continue;
                }

                let id = *id;
                let loader = self.loader.clone();
                let task = self.pool.spawn(async move {
                    loader
                        .load(id)
                        .await
                        .inspect_err(|err| {
                            tracing::error!("failed to load package {id}: {err}");
                        })
                        .ok()
                });
                state.loading.insert(id, task);
            }
        }

        for entity in world.component_removed::<PackageStack>() {
            // If we have started a package we must also finish it before dropping it.
            if let Some(mut state) = self.entities.remove(&entity)
                && let Some(active) = state.active
                && let Some(Some(package)) = state.packages.remove(&active)
            {
                self.dead_packages.push((entity, package));
            }
        }

        for state in self.entities.values_mut() {
            state.loading.retain(|id, task| {
                let Some(package) = task.get_output() else {
                    return true;
                };

                let Some(package) = package else {
                    tracing::warn!("package {id} failed to load for actor");

                    // We still need to insert the package here to signal that it failed
                    // to load, otherwise it would be loaded again next frame.
                    state.packages.insert(*id, None);
                    return false;
                };

                state.packages.insert(*id, Some(package));
                false
            });
        }
    }

    fn run_packages(&mut self, world: &mut World, events: &EventBus, executor: &mut Executor) {
        let _span = trace_span!("AiSystem::run_packages").entered();

        let mut queue = Vec::new();

        for (entity, stack, _) in world.query_mut::<(Entity, &PackageStack, &EnableAiMarker)>() {
            queue.push((entity, stack.clone()));
        }

        let mut ctx = Context {
            entity: Entity::DANGLING,
            worldspace: WorldSpace {
                record: RecordId::new(HARDCODED_MODULE_ID, FormId(0x3c)),
                is_interior: false,
            },
            navmeshes: &self.navmeshes,
            world,
            paths: &mut self.paths,
            rx_events: events,
            tx_events: &mut self.events,
            executor,
            data: HashMap::new(),
            entity_loader: &self.entity_loader,
            esp: &self.esp,
            pool: &self.pool,
        };

        for (entity, stack) in queue {
            ctx.entity = entity;
            ctx.data.clear();

            let Some(state) = self.entities.get_mut(&entity) else {
                continue;
            };

            // Select the top-most package that has finished loading.
            for (id, _) in stack.stack.iter().rev().copied() {
                let Some(Some(package)) = state.packages.get_mut(&id) else {
                    continue;
                };

                if !package.is_valid(&mut ctx) {
                    continue;
                }

                if let Some(active) = state.active
                    && active != id
                    && let Some(Some(active)) = state.packages.get_mut(&active)
                {
                    active.finish(&mut ctx);
                }

                let Some(Some(package)) = state.packages.get_mut(&id) else {
                    continue;
                };

                tracing::trace!("run package {} for {:?}", id, entity);

                if state.active != Some(id) {
                    package.start(&mut ctx);
                    state.active = Some(id);
                }

                let status = package.update(&mut ctx);
                if status != Status::Running {
                    package.finish(&mut ctx);
                    state.active = None;
                }

                break;
            }
        }

        for (entity, mut package) in self.dead_packages.drain(..) {
            ctx.entity = entity;
            package.finish(&mut ctx);
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum Status {
    Success,
    Failure,
    Running,
}

/// Marker component for actors that have AI processing enabled.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct EnableAiMarker;

#[derive(Clone, Debug, Default)]
pub struct PackageStack {
    stack: Vec<(RecordId, ActivePackageId)>,
    ids: Slab<()>,
}

impl PackageStack {
    /// Adds a batch of new packages to the top of the package stack.
    ///
    /// The packages will be placed on the stack in the order they were in the iterator, i.e. the
    /// last element will be at the top.
    ///
    /// The topmost possible package will be selected to run.
    pub fn add(&mut self, packages: impl IntoIterator<Item = RecordId>) -> ActivePackageId {
        let id = ActivePackageId(self.ids.insert(()));
        self.stack.extend(packages.into_iter().map(|pkg| (pkg, id)));
        id
    }

    /// Remove a previously added set of packages.
    pub fn remove(&mut self, id: ActivePackageId) {
        if self.ids.try_remove(id.0).is_none() {
            return;
        }

        self.stack.retain(|(_, i)| *i != id);
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ActivePackageId(usize);

impl FromIterator<RecordId> for PackageStack {
    fn from_iter<I: IntoIterator<Item = RecordId>>(iter: I) -> Self {
        let mut stack = Self::default();
        stack.add(iter);
        stack
    }
}

#[derive(Debug, Default)]
struct PackageStackState {
    loading: HashMap<RecordId, Task<Option<PackageBehavior>>>,
    packages: HashMap<RecordId, Option<PackageBehavior>>,
    /// The last active package.
    active: Option<RecordId>,
}

trait Behavior: Send + Sync + 'static + std::fmt::Debug {
    /// Is this behavior valid for execution?
    ///
    /// This is only considered a hint, a behavior should still expect to be started when
    /// `is_valid` returns `false`.
    fn is_valid(&mut self, _ctx: &mut Context<'_>) -> bool {
        true
    }

    fn start(&mut self, ctx: &mut Context<'_>);

    fn update(&mut self, ctx: &mut Context<'_>) -> Status;

    fn finish(&mut self, ctx: &mut Context<'_>);
}

struct Context<'a> {
    entity: Entity,
    worldspace: WorldSpace,
    navmeshes: &'a HashMap<WorldSpace, NavMesh>,
    world: &'a mut World,
    paths: &'a mut Slab<(Entity, Path)>,
    rx_events: &'a EventBus,
    tx_events: &'a mut EventBus,
    executor: &'a mut Executor,
    data: HashMap<TypeId, Rc<dyn Any>>,
    pool: &'a TaskPool,
    entity_loader: &'a Arc<EntityLoader>,
    esp: &'a Arc<EspLoader>,
}

impl Context<'_> {
    fn read_events<T>(&self) -> EventReader<'_, T>
    where
        T: Event,
    {
        self.rx_events.read()
    }

    fn send_event<T>(&mut self, event: T)
    where
        T: Event,
    {
        self.tx_events.send(event);
    }

    /// Returns the ID of the actor base.
    fn base_object(&self) -> RecordId {
        self.world.get::<&BaseObject>(self.entity).unwrap().record
    }

    fn placed_id(&self) -> Option<RecordId> {
        self.world
            .get::<&PlacedReference>(self.entity)
            .map(|v| v.0)
            .ok()
    }

    fn data<T>(&self) -> Rc<T>
    where
        T: Any,
    {
        match self.data.get(&TypeId::of::<T>()) {
            Some(data) => data.clone().downcast::<T>().unwrap(),
            None => {
                panic!("no data of type {} provided", std::any::type_name::<T>());
            }
        }
    }

    fn set_data<T>(&mut self, data: T)
    where
        T: Any,
    {
        self.data.insert(TypeId::of::<T>(), Rc::new(data));
    }

    fn spawn<F>(&self, f: F)
    where
        F: Future + Send + Sync + 'static,
    {
    }
}
