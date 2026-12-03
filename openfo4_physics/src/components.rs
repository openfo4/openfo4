use std::collections::VecDeque;

use glam::Vec3;
use openfo4_common::components::Axis;
use openfo4_core::ecs::{Entity, Satisfies, World};
use openfo4_core::hierarchy::Children;
use rapier3d::geometry::InteractionTestMode;
use rapier3d::prelude::{Group, InteractionGroups};

#[derive(Clone, Debug)]
pub struct RigidBody {
    pub kind: RigidBodyKind,
    pub linvel: Vec3,
    pub angvel: Vec3,
    /// A list of colliders attached to this rigid body.
    ///
    /// All entities must have a [`Collider`] and [`GlobalTransform`] component.
    pub colliders: Vec<Entity>,
}

impl RigidBody {
    pub const FIXED: Self = Self {
        kind: RigidBodyKind::Fixed,
        linvel: Vec3::ZERO,
        angvel: Vec3::ZERO,
        colliders: Vec::new(),
    };

    pub const DYNAMIC: Self = Self {
        kind: RigidBodyKind::Dynamic,
        linvel: Vec3::ZERO,
        angvel: Vec3::ZERO,
        colliders: Vec::new(),
    };
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum RigidBodyKind {
    Dynamic,
    Fixed,
}

#[derive(Clone, Debug)]
pub struct Collider {
    pub friction: f32,
    pub restitution: f32,
    pub shape: ColliderShape,
    pub layer: CollisionLayer,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CollisionLayer(Group);

impl CollisionLayer {
    /// Static objects.
    pub const STATIC: Self = Self(Group::GROUP_1);
    /// Character controllers.
    pub const CHARACTER_CONTROLLER: Self = Self(Group::GROUP_2);
    /// Weapon projectiles.
    pub const PROJECTILE: Self = Self(Group::GROUP_3);

    pub(crate) fn to_interaction_groups(self) -> InteractionGroups {
        match self {
            Self::STATIC => InteractionGroups {
                memberships: self.0,
                filter: self.0 | Self::CHARACTER_CONTROLLER.0 | Self::PROJECTILE.0,
                test_mode: InteractionTestMode::And,
            },
            Self::CHARACTER_CONTROLLER => InteractionGroups {
                memberships: self.0,
                filter: self.0 | Self::STATIC.0,
                test_mode: InteractionTestMode::And,
            },
            Self::PROJECTILE => InteractionGroups {
                memberships: self.0,
                filter: self.0 | Self::STATIC.0,
                test_mode: InteractionTestMode::And,
            },
            _ => unreachable!(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum ColliderShape {
    Capsule(Capsule),
    TriMesh(TriMesh),
}

#[derive(Clone, Debug)]
pub struct Capsule {
    pub axis: Axis,
    pub half_height: f32,
    pub radius: f32,
}

#[derive(Clone, Debug)]
pub struct TriMesh {
    vertices: Vec<Vec3>,
    indices: Vec<u32>,
    convex: bool,
}

impl TriMesh {
    pub fn new(vertices: Vec<Vec3>, indices: Vec<u32>) -> Self {
        assert!(!indices.is_empty());
        assert_eq!(indices.len() % 3, 0);
        Self {
            vertices,
            indices,
            convex: false,
        }
    }

    /// Creates a new `TriMesh` that is assumed to be convex.
    pub fn new_convex(vertices: Vec<Vec3>, indices: Vec<u32>) -> Self {
        assert!(!indices.is_empty());
        assert_eq!(indices.len() % 3, 0);
        Self {
            vertices,
            indices,
            convex: true,
        }
    }

    pub fn vertices(&self) -> &[Vec3] {
        &self.vertices
    }

    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    pub fn is_convex(&self) -> bool {
        self.convex
    }
}

/// Recursively finds all entities with a [`Collider`] that have no [`RigidBody`].
///
/// The root entity is ignored for the [`RigidBody`] check.
pub fn collect_collider_children(root: Entity, world: &World) -> Vec<Entity> {
    let mut entities = Vec::new();
    let mut queue = VecDeque::new();

    let view = world.view::<(
        Satisfies<&RigidBody>,
        Satisfies<&Collider>,
        Option<&Children>,
    )>();

    let Some((_, is_collider, children)) = view.get(root) else {
        return entities;
    };

    // The root entity can also be a collider.
    if is_collider {
        entities.push(root);
    }

    if let Some(children) = children {
        for &child in &children.0 {
            queue.push_back(child);
        }
    }

    while let Some(entity) = queue.pop_front() {
        let Some((is_rigid_body, is_collider, children)) = view.get(entity) else {
            continue;
        };

        // If the child itself is a rigid body it should
        // not be considered a child of this rigid body
        // anymore and be detached.
        if is_rigid_body {
            continue;
        }

        if is_collider {
            entities.push(entity);
        }

        if let Some(children) = children {
            for &child in &children.0 {
                queue.push_back(child);
            }
        }
    }

    entities
}
