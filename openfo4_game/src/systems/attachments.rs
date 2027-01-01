use std::collections::VecDeque;

use hashbrown::{HashMap, HashSet};
use openfo4_animation::skeleton::{BoneId, Skeleton, SkeletonInstance};
use openfo4_common::collections::slab::Slab;
use openfo4_common::components::Transform;
use openfo4_common::define_slab_key;
use openfo4_common::string::Lowercase;
use openfo4_core::ecs::{CommandBuffer, Entity, World};
use openfo4_core::hierarchy::Children;

use crate::assets::nif::{LoadNifFlags, NifScene};
use crate::components::RootParent;
use crate::state::actor::character::SkinInstance;

const NODE_CHARACTER_BUMPER: &str = "CharacterBumper";

define_slab_key! {
    pub struct AttachmentId: usize;
}

/// Scenes that are attached to an object.
#[derive(Clone, Debug, Default)]
pub struct Attachments {
    attachments: Slab<AttachmentId, Attachment>,
    anchors: SkeletonAnchors,
    bones: HashMap<Lowercase<String>, BoneId>,
}

impl Attachments {
    pub fn new(skeleton: &Skeleton) -> Self {
        let mut bones = HashMap::new();
        for bone in skeleton.bones() {
            bones.insert(Lowercase::new(&*bone.name), bone.id);
        }

        Self {
            bones,
            anchors: SkeletonAnchors::default(),
            attachments: Slab::new(),
        }
    }

    #[must_use = "The `CommandBuffer` must be applied"]
    pub fn attach(
        &mut self,
        root: Entity,
        world: &World,
        scene: &NifScene,
        flags: LoadNifFlags,
        parent: Option<AttachmentId>,
    ) -> (AttachmentId, CommandBuffer) {
        let mut commands = CommandBuffer::new();

        let mut skins = Vec::new();
        let mut entities = Vec::new();
        let mut attachments = HashMap::new();
        let mut attachment_parents = Vec::new();
        let mut new_anchors = Vec::new();

        let mut skip_nodes = HashSet::new();

        // Cull all nodes that are unimportant to the 3D representation
        // of the scene.
        // For skipped meshes this includes almost all nodes and
        // reduces the cost of maintaining the scene once spawned.
        let mut queue = scene
            .nodes
            .iter_topo_sorted()
            .map(|(key, _)| key)
            .collect::<Vec<_>>();
        queue.reverse();
        'next: for key in queue {
            let node = scene.nodes.get(key).unwrap();

            if node.has_3d() {
                continue;
            }

            // We can only cull a node if all children are also culled.
            // We have already visited all children before the parent node
            // itself.
            if let Some(children) = scene.nodes.children(key) {
                for (child, _) in children {
                    if !skip_nodes.contains(&child) {
                        continue 'next;
                    }
                }
            }

            skip_nodes.insert(key);
        }

        let skip_character_bumper = flags.contains(LoadNifFlags::COLLIDERS);

        for (key, node) in scene.nodes.iter_topo_sorted() {
            if skip_nodes.contains(&key) {
                continue;
            }

            if node.name.eq_ignore_ascii_case(NODE_CHARACTER_BUMPER) && skip_character_bumper {
                // Skip all recursive children.
                let mut queue = vec![key];
                while let Some(key) = queue.pop() {
                    skip_nodes.insert(key);

                    if let Some(children) = scene.nodes.children(key) {
                        for (child, _) in children {
                            queue.push(child);
                        }
                    }
                }

                continue;
            }

            match &node.skin {
                Some(skin) => {
                    let Some(object) = &node.renderable else {
                        continue;
                    };

                    let mut bone_indices = Vec::new();

                    for name in &skin.bones {
                        let Some(bone) = self.bones.get(&Lowercase::new(&**name)) else {
                            tracing::warn!(
                                "cannot map skinned bone {name}; no such bone in skeleton",
                            );
                            continue;
                        };

                        bone_indices.push(*bone);
                    }

                    let entity = world.reserve_entity();
                    commands.insert(entity, (Transform::default(), object.clone()));
                    // Add the skinned component as child so that it gets despawned with the actor.
                    commands.add_children(root, entity);

                    entities.push(entity);

                    skins.push(SkinInstance {
                        entity,
                        bones: bone_indices,
                    });
                }
                None => {
                    // If the node matches the name of a bone we will attach it there.
                    // This includes all children of the node, unless they match the
                    // name of another bone, in which case they will get attached there
                    // instead.
                    // If a node matches both a skeleton bone and an attachment point
                    // the skeleton bone should be preferred.
                    let root = match self.bones.get(&Lowercase::new(&*node.attaches)).copied() {
                        Some(bone) => {
                            let entity = world.reserve_entity();

                            let anchor = self.anchors.0.insert(SkeletonAnchor { entity, bone });

                            commands.insert_one(entity, Transform::IDENTITY);
                            commands.add_children(root, entity);
                            new_anchors.push(anchor);

                            entity
                        }
                        None if let (Some(attaches), Some(parent_key)) =
                            (&scene.attaches, parent) =>
                        {
                            let Some(parent) = self.attachments.get(parent_key) else {
                                continue;
                            };

                            let Some(point) = parent.attachments.get(attaches) else {
                                continue;
                            };

                            attachment_parents.push((parent_key, attaches));

                            // If we have no offset we can directly attach to the parent
                            // scene node, otherwise we have to apply the offset transform
                            // first.
                            if point.offset == Transform::IDENTITY {
                                point.entity
                            } else {
                                let entity = world.reserve_entity();
                                commands.insert_one(entity, point.offset);
                                commands.add_children(point.entity, entity);

                                entities.push(entity);
                                entity
                            }
                        }
                        // Mount at the root entity instead.
                        None => root,
                    };

                    let mut queue = VecDeque::new();
                    queue.push_back((root, key));

                    while let Some((parent, key)) = queue.pop_front() {
                        let node = scene.nodes.get(key).unwrap();

                        let entity = world.reserve_entity();
                        commands.insert(entity, node.build(flags).build());

                        for attachment in &node.attachments {
                            attachments.insert(
                                attachment.name.clone(),
                                AttachmentPoint {
                                    entity,
                                    offset: attachment.offset,
                                    attachments: Vec::new(),
                                },
                            );
                        }

                        // If the node is root, i.e. matches the bone name the transform
                        // of that node should be overwritten by the bone transform.
                        if parent == root {
                            commands.insert_one(entity, Transform::default());
                        }

                        commands.add_children(parent, entity);

                        for (child_key, child_node) in
                            scene.nodes.children(key).into_iter().flatten()
                        {
                            // Skip the node if it matches the name of another bone.
                            let has_other_bone_name =
                                self.bones.contains_key(&Lowercase::new(&*child_node.name));

                            if has_other_bone_name || child_node.skin.is_some() {
                                continue;
                            }

                            skip_nodes.insert(child_key);
                            queue.push_back((entity, child_key));
                        }

                        entities.push(entity);
                    }
                }
            }
        }

        for entity in &entities {
            commands.insert_one(*entity, RootParent(root));
        }

        let key = self.attachments.insert(Attachment {
            entities,
            attachments,
            skins,
            anchors: new_anchors,
            parent,
        });

        for (parent, name) in attachment_parents {
            let parent = self.attachments.get_mut(parent).unwrap();
            let point = parent.attachments.get_mut(name).unwrap();
            point.attachments.push(key);
        }

        (key, commands)
    }

    /// Detaches a scene that was previously attached with [`attach`].
    ///
    /// If the scene has children they will also be despawned.
    ///
    /// After calling `detach` the [`AttachmentId`] may be reused immediately.
    ///
    /// [`attach`]: Self::attach
    #[must_use = "The `CommandBuffer` must be applied"]
    pub fn detach(&mut self, root: Entity, key: AttachmentId) -> CommandBuffer {
        if !self.attachments.contains(key) {
            return CommandBuffer::new();
        }

        let mut commands = CommandBuffer::new();
        let mut entities = HashSet::new();

        let mut queue = vec![key];
        while let Some(key) = queue.pop() {
            let attachment = self.attachments.remove(key).unwrap();

            for anchor in &attachment.anchors {
                self.anchors.0.remove(*anchor).unwrap();
            }

            for entity in &attachment.entities {
                entities.insert(*entity);
            }

            for children in attachment.attachments.values() {
                queue.extend(&children.attachments);
            }

            if let Some(parent) = attachment.parent
                && let Some(parent) = self.attachments.get_mut(parent)
            {
                for pt in parent.attachments.values_mut() {
                    pt.attachments.retain(|k| *k != key);
                }
            }
        }

        for entity in &entities {
            commands.despawn(*entity);
        }

        commands.queue(move |world| {
            // Walk the entire entity hierarchy starting with the actor root
            // and cull all entities from Children that we just removed.
            // FIXME: In the future maybe just remeber where we attached
            // so we don't have to walk the entire tree.
            let mut queue = vec![root];
            while let Some(entity) = queue.pop() {
                if let Ok(mut children) = world.get::<&mut Children>(entity) {
                    children.0.retain(|v| !entities.contains(v));
                    queue.extend(&children.0);
                }
            }
        });

        commands
    }

    pub fn bone(&self, bone: BoneId) -> Option<Entity> {
        self.anchors
            .0
            .values()
            .find_map(|b| (b.bone == bone).then_some(b.entity))
    }

    pub fn attachment_point(&self, key: AttachmentId, name: &str) -> Option<&AttachmentPoint> {
        let attachment = self.attachments.get(key)?;
        attachment.attachments.get(name)
    }

    pub fn skins(&self) -> impl Iterator<Item = &SkinInstance> {
        self.attachments.values().map(|at| &at.skins).flatten()
    }
}

#[derive(Clone, Debug)]
struct Attachment {
    /// All attached entities, including skinned entities.
    entities: Vec<Entity>,
    attachments: HashMap<String, AttachmentPoint>,
    skins: Vec<SkinInstance>,
    anchors: Vec<AnchorId>,
    /// The parent [`Attachment`] where this attachment is mounted.
    parent: Option<AttachmentId>,
}

#[derive(Clone, Debug)]
pub struct AttachmentPoint {
    /// Entity of the node where to attach to.
    pub entity: Entity,
    pub offset: Transform,
    /// References to other [`Attachment`]s that are attached currently.
    attachments: Vec<AttachmentId>,
}

define_slab_key! {
    struct AnchorId: usize;
}

#[derive(Clone, Debug)]
struct SkeletonAnchor {
    entity: Entity,
    /// The bone ID where the entity is anchored.
    bone: BoneId,
}

#[derive(Clone, Debug, Default)]
struct SkeletonAnchors(Slab<AnchorId, SkeletonAnchor>);

pub fn sync_skeleton_anchors(world: &mut World) {
    let mut commands = CommandBuffer::new();

    for (skeleton, attachments, children) in world
        .query::<(&SkeletonInstance, &Attachments, &Children)>()
        .iter()
    {
        for anchor in attachments.anchors.0.values() {
            debug_assert!(children.0.contains(&anchor.entity));

            let transform = skeleton.transforms.global(anchor.bone);
            commands.insert_one(anchor.entity, transform);
        }
    }

    commands.run_on(world);
}
