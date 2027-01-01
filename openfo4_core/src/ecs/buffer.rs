use crate::WorldExt;
use crate::ecs::{Bundle, Component, DynamicBundle, Entity, World};

/// A buffer to record changes to a [`World`].
#[must_use = "The CommandBuffer must be applied on a World to have an effect"]
pub struct CommandBuffer {
    events: Vec<Event>,
}

impl CommandBuffer {
    /// Creates a new, empty `CommandBuffer`.
    pub fn new() -> Self {
        Self { events: Vec::new() }
    }

    /// Spawns a new entity with the given components.
    pub fn spawn<T>(&mut self, components: T)
    where
        T: DynamicBundle + Send + Sync + 'static,
    {
        self.insert_or_spawn(None, components);
    }

    /// Inserts components into the given [`Entity`], if it exists.
    ///
    /// If the [`Entity`] does not exist when the `CommandBuffer` is executed, the operation is
    /// ignored.
    pub fn insert<T>(&mut self, entity: Entity, components: T)
    where
        T: DynamicBundle + Send + Sync + 'static,
    {
        self.insert_or_spawn(Some(entity), components);
    }

    /// Inserts a single component into the given [`Entity`].
    pub fn insert_one<T>(&mut self, entity: Entity, component: T)
    where
        T: Component,
    {
        self.insert(entity, (component,));
    }

    fn insert_or_spawn<T>(&mut self, entity: Option<Entity>, components: T)
    where
        T: DynamicBundle + Send + Sync + 'static,
    {
        fn insert_deferred<T>(world: &mut World, entity: Option<Entity>, components: *mut ())
        where
            T: DynamicBundle,
        {
            let boxed: Box<T> = unsafe { Box::from_raw(components.cast::<T>()) };
            let components: T = *boxed;

            match entity {
                Some(entity) => {
                    world.insert(entity, components).ok();
                }
                None => {
                    world.spawn(components);
                }
            }
        }

        let boxed = Box::into_raw(Box::new(components));

        self.events.push(Event::Insert {
            func: insert_deferred::<T>,
            entity,
            components: boxed.cast::<()>(),
        });
    }

    pub fn remove<T>(&mut self, entity: Entity)
    where
        T: Bundle + 'static,
    {
        fn remove_deferred<T>(world: &mut World, entity: Entity)
        where
            T: Bundle + 'static,
        {
            world.remove::<T>(entity).ok();
        }

        self.events.push(Event::Remove {
            func: remove_deferred::<T>,
            entity,
        });
    }

    pub fn remove_one<T>(&mut self, entity: Entity)
    where
        T: Component,
    {
        self.remove::<(T,)>(entity);
    }

    pub fn despawn(&mut self, entity: Entity) {
        self.events.push(Event::Despawn(entity))
    }

    pub fn run_on(&mut self, world: &mut World) {
        for event in self.events.drain(..) {
            match event {
                Event::Insert {
                    func,
                    entity,
                    components,
                } => {
                    func(world, entity, components);
                }
                Event::Remove { func, entity } => {
                    func(world, entity);
                }
                Event::Despawn(entity) => {
                    world.despawn(entity).ok();
                }
                Event::Queue(f) => {
                    f(world);
                }
            }
        }
    }

    pub fn queue(&mut self, f: impl FnOnce(&mut World) + Send + Sync + 'static) {
        self.events.push(Event::Queue(Box::new(f)));
    }

    pub fn add_children(&mut self, parent: Entity, children: Entity) {
        self.queue(move |world| world.add_children(parent, children));
    }
}

impl Extend<Self> for CommandBuffer {
    fn extend<I>(&mut self, iter: I)
    where
        I: IntoIterator<Item = Self>,
    {
        for buf in iter {
            self.events.extend(buf.events);
        }
    }
}

impl FromIterator<Self> for CommandBuffer {
    fn from_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = Self>,
    {
        let mut buf = CommandBuffer::new();
        buf.extend(iter);
        buf
    }
}

enum Event {
    Insert {
        func: fn(world: &mut World, entity: Option<Entity>, components: *mut ()),
        entity: Option<Entity>,
        components: *mut (),
    },
    Remove {
        func: fn(world: &mut World, entity: Entity),
        entity: Entity,
    },
    Despawn(Entity),
    Queue(Box<dyn FnOnce(&mut World) + Send + Sync + 'static>),
}

#[cfg(test)]
mod tests {
    use crate::ecs::{CommandBuffer, EntityBuilder, World};

    #[test]
    fn command_buffer_entity_builder() {
        let mut world = World::new();
        let mut cmds = CommandBuffer::new();

        {
            let entity = world.reserve_entity();
            let mut builder = EntityBuilder::new();
            builder.add(String::from("Hello"));
            cmds.insert(entity, builder.build());
        }

        cmds.run_on(&mut world);
    }
}
