use std::ops::{Mul, MulAssign};

use glam::{EulerRot, IVec3, Quat, Vec3};
use hashbrown::{HashMap, HashSet};
use openfo4_common::components::{Color, Transform};
use openfo4_core::ecs::Entity;
use openfo4_core::record::RecordId;
use openfo4_core::transform::ConvertCoordinateSystem;
use openfo4_esp::records::PositionRotation;

use crate::cell::CellId;
use crate::systems::inventory::ItemStack;

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct NiTransform(Transform);

impl NiTransform {
    pub fn from_ni_transform(transform: Transform) -> Self {
        Self(transform)
    }

    pub fn to_ni_transform(self) -> Transform {
        self.0
    }

    pub fn from_translation(translation: Vec3) -> Self {
        Self(Transform::from_translation(translation))
    }

    pub fn translation(&self) -> Vec3 {
        self.0.translation
    }

    pub fn rotation(&self) -> Quat {
        self.0.rotation
    }

    pub fn scale(&self) -> Vec3 {
        self.0.scale
    }
}

impl From<Transform> for NiTransform {
    fn from(value: Transform) -> Self {
        Self(value.to_nif())
    }
}

impl From<NiTransform> for Transform {
    fn from(value: NiTransform) -> Self {
        value.0.to_opengl()
    }
}

impl Mul for NiTransform {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self::Output {
        Self(self.0 * rhs.0)
    }
}

impl MulAssign for NiTransform {
    fn mul_assign(&mut self, rhs: Self) {
        *self = *self * rhs;
    }
}

impl From<PositionRotation> for NiTransform {
    fn from(position: PositionRotation) -> Self {
        Self::from_ni_transform(Transform {
            translation: Vec3::new(
                position.position_x,
                position.position_y,
                position.position_z,
            ),
            // Rotation is negative for some reason?
            rotation: Quat::from_euler(
                EulerRot::XYZ,
                -position.rotation_x,
                -position.rotation_y,
                -position.rotation_z,
            ),
            scale: Vec3::splat(1.0),
        })
    }
}

/// A root entity.
///
/// A root entity represents a gameplay entity (such as Actor, Object, etc.) and has no
/// [`Children`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Root;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RootParent(pub Entity);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Player;

/// Indicates the worldspace that the entity is contained in.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WorldSpace {
    pub record: RecordId,
    pub is_interior: bool,
}

impl WorldSpace {
    pub(crate) const NONE: Self = Self {
        record: RecordId::DANGLING,
        is_interior: false,
    };
}

/// Marker for all actor entities (including player).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ActorMarker;

/// Marker for dead actors.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DeadActor;

/// Marker for disabled object references.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Disabled;

/// Marker for [`Root`] objects that are in the active area.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ActiveMarker;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LookingAtTarget(pub Entity);

/// An item placed in the world.
#[derive(Clone, Debug)]
pub struct PlacedItem(pub ItemStack);

#[derive(Clone, Debug)]
pub struct TriggerBox {
    pub half_extents: Vec3,
    pub marker_color: Color,
    pub entities_inside: HashSet<Entity>,
}

/// Assorted actor properties.
#[derive(Clone, Debug)]
pub struct ActorProperties {
    pub protection: ActorProtection,
    /// Whether bleedout recovery is enabled.
    ///
    /// If `true` the actor will automatically recover when `Protected` or `Essential` and reach
    /// zero health.
    pub bleedout_recovery: bool,
    pub level: u32,
    /// The number of available perk points to spend.
    pub perk_points: u32,
    /// Factions that the actor is a member of.
    pub factions: HashMap<RecordId, i32>,
    /// Whether the actor is currently dead.
    pub is_dead: bool,
    /// Whether the actor is classified as a child.
    pub is_child: bool,
    pub voice_type: Option<RecordId>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActorProtection {
    /// No protection.
    None,
    /// Protected
    ///
    /// Protected actors ignore lethal damage from any non-player actors.
    Protected,
    /// Essential
    ///
    /// Essential actors ignore lethal damage from any actor.
    Essential,
}

/// Object bounds as reported in the form in NIF space.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ObjectBounds {
    pub min: IVec3,
    pub max: IVec3,
}

#[derive(Copy, Clone, Debug)]
pub struct BaseObject {
    pub record: RecordId,
}

#[derive(Copy, Clone, Debug)]
pub struct PlacedReference(pub RecordId);

/// Assorted object reference properties.
#[derive(Clone, Debug)]
pub struct ObjectProperties {
    pub lock: Option<ObjectLockData>,
}

#[derive(Copy, Clone, Debug)]
pub struct ObjectLockData {
    pub level: Option<ObjectLockLevel>,
    pub key: Option<RecordId>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ObjectLockLevel {
    Noivce,
    Advanced,
    Expert,
    Master,
    Barred,
    Chained,
    Inaccessible,
    RequiresTerminal,
    RequiresKey,
}

/// Component attached to entities that are on the ground.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Grounded;

#[derive(Copy, Clone, Debug, Default)]
pub struct MovementState {
    pub is_moving: bool,
    pub is_sneaking: bool,
    pub is_sprinting: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sex {
    Male,
    Female,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct EditorLocation {
    pub worldspace: WorldSpace,
    pub cell: CellId,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlayerPerspective {
    First,
    #[default]
    Third,
}

/// The position where the camera of this player is located.
#[derive(Copy, Clone, Debug)]
pub struct PlayerCameraTransform(pub Transform);

#[derive(Clone, Debug)]
pub(crate) struct FurnitureMarkers(pub Vec<FurnitureMarker>);

#[derive(Clone, Debug)]
pub(crate) struct FurnitureMarker {
    pub offset: Transform,
}

/// The furniture that the actor is using.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ActorFurniture {
    /// The furniture object.
    pub furniture: Entity,
}
