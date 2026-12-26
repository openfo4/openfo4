use std::sync::Arc;
use std::time::Duration;

use crossbeam::queue::SegQueue;
use hashbrown::HashSet;
use openfo4_animation::driver::AnimationDriver;
use openfo4_animation::skeleton::{BoneId, SkeletonInstance};
use openfo4_animation::systems::update_animation;
use openfo4_asset::AssetLoader;
use openfo4_common::collections::slab::Slab;
use openfo4_common::define_slab_key;
use openfo4_core::ecs::{CommandBuffer, Entity, World};
use openfo4_core::events::EventBus;
use openfo4_core::hierarchy::Children;
use openfo4_core::record::RecordId;
use openfo4_esp::records::{SubgraphPerspective, SubgraphRole};
use openfo4_tasks::TaskPool;
use openfo4_tracing::trace_span;

use crate::assets::animation::AnimationSet;
use crate::components::{ActorFurniture, PlayerPerspective};
use crate::state::UPS;
use crate::state::actor::behavior::{ActorBehaviorData, ActorBehaviorDescriptor};
use crate::state::anim_starter::ActiveBehaviorGraphs;
use crate::state::npc::{ActorAnimationGraphData, ObjectKeywords};
use crate::systems::inventory::{Inventory, ItemData};

pub fn update_actor_animation_graphs(world: &mut World, loader: &AssetLoader, pool: &TaskPool) {
    let _span = trace_span!("update_actor_animation_graphs").entered();

    let mut buffer = CommandBuffer::new();

    for (entity, graphs, keywords, inventory, active_graph, perspective, furniture) in world
        .query::<(
            Entity,
            &ActorAnimationGraphData,
            &ObjectKeywords,
            &Inventory,
            Option<&ActiveAnimationGraph>,
            Option<&PlayerPerspective>,
            Option<&ActorFurniture>,
        )>()
        .iter()
    {
        let mut active_index = None;
        let mut max_actor_keywords = 0;
        let mut max_target_keywords = 0;

        let perspective = match perspective.as_deref() {
            Some(PlayerPerspective::First) => SubgraphPerspective::First,
            Some(PlayerPerspective::Third) => SubgraphPerspective::Third,
            None => SubgraphPerspective::Third,
        };

        let is_weapon_drawn = inventory.items().any(|(_, item)| match &item.data {
            ItemData::Weapon(weapon) => weapon.drawn,
            _ => false,
        });

        let (expected_role, target_keywords) = if let Some(furniture) = furniture {
            let keywords = world.get::<&ObjectKeywords>(furniture.furniture).unwrap();
            (SubgraphRole::Furniture, keywords.iter().collect())
        } else if is_weapon_drawn {
            let weapon_keywords: HashSet<_> = inventory
                .items()
                .filter(|(_, item)| match &item.data {
                    ItemData::Weapon(weapon) => weapon.drawn,
                    _ => false,
                })
                .map(|(_, v)| v.combined_keywords.iter())
                .flatten()
                .copied()
                .collect();

            (SubgraphRole::Weapon, weapon_keywords)
        } else {
            (SubgraphRole::Mt, HashSet::new())
        };

        // Avoid recomputing the current graph if no properties have changed compared
        // to the last frame.
        // Computing the graph is expensive and actors rarely change it.
        if let Some(active) = &active_graph {
            if active.actor_keywords.len() == keywords.len()
                && active
                    .actor_keywords
                    .iter()
                    .all(|kw| keywords.contains(*kw))
                && active.target_keywords == target_keywords
                && active.role == expected_role
                && active.perspective == perspective
            {
                continue;
            }
        }

        for (index, graph) in graphs.subgraphs.iter().enumerate() {
            if graph.flags.role != expected_role {
                continue;
            }

            if graph.flags.perspective != perspective {
                continue;
            }

            if !graph.actor_keywords.iter().all(|kw| keywords.contains(*kw)) {
                continue;
            }

            if !graph
                .target_keywords
                .iter()
                .all(|kw| target_keywords.contains(kw))
            {
                continue;
            }

            if max_actor_keywords > graph.actor_keywords.len() {
                continue;
            }

            if max_target_keywords > graph.target_keywords.len() {
                continue;
            }

            active_index = Some(index);
            max_actor_keywords = graph.actor_keywords.len();
            max_target_keywords = graph.target_keywords.len();
        }

        let Some(active_index) = active_index else {
            continue;
        };

        if active_graph.is_some_and(|v| v.index == active_index) {
            continue;
        }

        let graph = &graphs.subgraphs[active_index];

        let Ok(behavior) = futures_lite::future::block_on(ActorBehaviorData::load(
            loader,
            pool,
            ActorBehaviorDescriptor {
                root_path: &graphs.root_path,
                behavior_path: graphs.root_behavior_path.clone(),
                character: &graphs.character,
                subgraph_path: graph.behavior.clone(),
                search_paths: &graph.search_paths,
                bonemap: graph.bonemap.clone(),
            },
        ))
        .inspect_err(|err| {
            tracing::error!(
                "failed to load behavior graph {} with subgraph {}: {:?}",
                graphs.root_behavior_path,
                graph.behavior,
                err
            );
        }) else {
            // Continue as if we loaded the behavior files successfully,
            // otherwise we would reload the same (broken) behavior every
            // frame.
            buffer.insert_one(
                entity,
                ActiveAnimationGraph {
                    index: active_index,
                    actor_keywords: keywords.iter().collect(),
                    target_keywords: target_keywords.clone(),
                    role: expected_role,
                    perspective,
                },
            );
            continue;
        };

        buffer.insert(
            entity,
            (
                ActiveAnimationGraph {
                    index: active_index,
                    actor_keywords: keywords.iter().collect(),
                    target_keywords: target_keywords.clone(),
                    role: expected_role,
                    perspective,
                },
                AnimationDriver::new(Arc::new(behavior.graph)),
                behavior.clips,
                ActiveBehaviorGraphs(behavior.behavior_files.clone()),
            ),
        );
    }

    buffer.run_on(world);
}

#[derive(Clone, Debug)]
struct ActiveAnimationGraph {
    index: usize,
    actor_keywords: HashSet<RecordId>,
    target_keywords: HashSet<RecordId>,
    role: SubgraphRole,
    perspective: SubgraphPerspective,
}

define_slab_key! {
    pub struct AnchorId: usize;
}

#[derive(Clone, Debug)]
pub struct SkeletonAnchor {
    pub entity: Entity,
    /// The bone ID where the entity is anchored.
    pub bone: BoneId,
}

#[derive(Clone, Debug, Default)]
pub struct SkeletonAnchors(pub Slab<AnchorId, SkeletonAnchor>);

pub fn sync_skeleton_anchors(world: &mut World) {
    let mut commands = CommandBuffer::new();

    for (skeleton, anchors, children) in world
        .query::<(&SkeletonInstance, &SkeletonAnchors, &Children)>()
        .iter()
    {
        for anchor in anchors.0.values() {
            debug_assert!(children.0.contains(&anchor.entity));

            let transform = skeleton.transforms.global(anchor.bone);
            commands.insert_one(anchor.entity, transform);
        }
    }

    commands.run_on(world);
}

pub fn drive_animations(world: &World, events: &mut EventBus, compute_pool: &TaskPool) {
    let mut query = world.query::<(
        Entity,
        &mut SkeletonInstance,
        &mut AnimationDriver,
        &AnimationSet,
    )>();

    let resp = &SegQueue::new();

    compute_pool.scope(|s| {
        for (entity, mut skeleton, mut driver, set) in query.iter() {
            s.spawn(async move {
                let _span = trace_span!("update_animation").entered();

                let mut bus = EventBus::new();
                update_animation(
                    entity,
                    &mut skeleton,
                    &mut driver,
                    &*set,
                    Duration::from_secs(1) / UPS,
                    &mut bus,
                );

                resp.push(bus);
            });
        }
    });

    while let Some(mut bus) = resp.pop() {
        bus.move_to(events);
    }
}
