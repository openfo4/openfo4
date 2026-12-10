use bitflags::bitflags;
use bstr::ByteSlice;
use bytes::Buf;
use openfo4_esp_derive::{BinaryStruct, Record};

use crate::conditions::Conditions;
use crate::fields::{FieldMap, Read, SubField, SubRecordArray};
use crate::records::{Array, impl_decode_bitflags};
use crate::vmad::VirtualMachineAdapter;
use crate::{BString, Decode, FormError, FormId, Text};

/// An AI package.
#[derive(Clone, Debug, Record)]
#[record(ordered)]
pub struct Package {
    #[record("EDID")]
    pub id: Option<BString>,
    #[record("VMAD")]
    pub virtual_machine_adapter: Option<VirtualMachineAdapter>,
    #[record("PKDT")]
    pub data: PackageData,
    #[record("PSDT")]
    pub schedule: Option<PackageSchedule>,
    #[record("CTDA")]
    pub conditions: Conditions,
    // IDLE ANIMATIONS
    #[record("CNAM")]
    pub combat_style: Option<FormId>,
    #[record("QNAM")]
    pub owner_quest: Option<FormId>,
    #[record("PKCU")]
    pub counter: Option<PackageCounter>,
    #[record("ANAM")]
    pub data_input_values: SubRecordArray<PackageDataInputValue>,
    #[record("UNAM")]
    pub data_inputs: SubRecordArray<PackageDataInput>,
    #[record("XNAM")]
    _marker: Option<()>,
    #[record("ANAM")]
    pub procedure_tree: Option<SubField<PackageProcedureTree>>,
    #[record("UNAM")]
    pub data_input_named: SubRecordArray<PackageDataInput>,
    // TODO: OnBegin
    // TODO: OnEnd
    // TODO: OnChange
}

#[derive(Copy, Clone, Debug, BinaryStruct)]
pub struct PackageData {
    pub flags: PackageFlags,
    pub ty: PackageType,
    pub interrupt_override: PackageInterruptOverride,
    /// The preferred movement speed mode while executing this [`Package`]
    pub preferred_speed: PackagePreferredSpeed,
    _pad0: u8,
    pub interrupt_flags: u16,
    _pad1: u16,
}

bitflags! {
    #[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
    pub struct PackageFlags: u32 {
        const OFFERS_SERVICES = 1 << 0;
        const MUST_COMPLETE = 1 << 2;
        const MAINTAIN_SPEED_AT_GOAL = 1 << 3;
        const TREAT_AS_PLAYER_FOLLOWER = 1 << 4;
        const UNLOCK_DOORS_AT_PACKAGE_START = 1 << 6;
        const UNLOCK_DOORS_AT_PACKAGE_END = 1 << 7;
        const CONTINUE_IF_PC_NEAR = 1 << 9;
        const ONCE_PER_DAY = 1 << 10;
        const ALWAYS_SNEAK = 1 << 17;
        const ALWAYS_SWIM = 1 << 18;
        const IGNORE_COMBAT = 1 << 20;
        const WEAPONS_UNEQUIPPED = 1 << 21;
        const WEAPON_DRAWN = 1 << 23;
    }
}

impl_decode_bitflags!(PackageFlags: u32);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
#[primitive(u8)]
pub enum PackageType {
    Package = 18,
    PackageTemplate = 19,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
#[primitive(u8)]
pub enum PackageInterruptOverride {
    None = 0,
    Spectator = 1,
    ObserveDead = 2,
    GuardWarn = 3,
    Combat = 4,
    CommandTravel = 5,
    CommandActivate = 6,
    LeaveWorkstation = 7,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
#[primitive(u8)]
pub enum PackagePreferredSpeed {
    Walk = 0,
    Jog = 1,
    Run = 2,
    FastWalk = 3,
}

#[derive(Copy, Clone, Debug, BinaryStruct)]
pub struct PackageSchedule {
    pub month: PackageScheduleMonth,
    pub day_of_week: PackageScheduleDayOfWeek,
    pub date: u8,
    pub hour: u8,
    pub minute: u8,
    pub duration: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
#[primitive(u8)]
pub enum PackageScheduleMonth {
    January = 0,
    February = 1,
    March = 2,
    April = 3,
    May = 4,
    June = 5,
    July = 6,
    August = 7,
    September = 8,
    October = 9,
    November = 10,
    December = 11,
    /// March, April, May
    Spring = 12,
    /// June, July, August
    Summer = 13,
    /// September, October, November
    Autumn = 14,
    /// December, January, February
    Winter = 15,
    Any = 255,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
#[primitive(u8)]
pub enum PackageScheduleDayOfWeek {
    Sunday = 0,
    Monday = 1,
    Tuesday = 2,
    Wednesday = 3,
    Thursday = 4,
    Friday = 5,
    Saturday = 6,
    Weekdays = 7,
    Weekends = 8,
    MondayWednesdayFriday = 9,
    TuesdayThursday = 10,
    Any = 255,
}

#[derive(Copy, Clone, Debug, BinaryStruct)]
pub struct PackageCounter {
    pub data_input_count: u32,
    pub package_template: FormId,
    pub version_counter: u32,
}

#[derive(Clone, Debug)]
pub enum PackageDataInputValue {
    Bool(bool),
    Int(i32),
    Float(f32),
    Location(PackageDataLocation),
    TargetSelector(PackageTargetData),
    SingleRef(PackageTargetData),
    ObjectList(f32),
    Topic(Array<TopicData>),
}

impl Read for PackageDataInputValue {
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        Self::read_next(map, key)
    }

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        let data = RawPackageDataInputValue::read_next(map, key)?;

        match data.ty {
            ty if ty.eq_ignore_ascii_case(b"Bool") => {
                let value = data.value.ok_or(FormError::MissingField("CNAM"))?;
                let value = *value.get(0).ok_or(FormError::Eof)?;
                Ok(Self::Bool(value != 0))
            }
            ty if ty.eq_ignore_ascii_case(b"Int") => {
                let value = data.value.ok_or(FormError::MissingField("CNAM"))?;
                let value = value.get(0..4).ok_or(FormError::Eof)?;
                let value = i32::from_le_bytes(value.try_into().unwrap());
                Ok(Self::Int(value))
            }
            ty if ty.eq_ignore_ascii_case(b"Float") => {
                let value = data.value.ok_or(FormError::MissingField("CNAM"))?;
                let value = value.get(0..4).ok_or(FormError::Eof)?;
                let value = f32::from_le_bytes(value.try_into().unwrap());
                Ok(Self::Float(value))
            }
            ty if ty.eq_ignore_ascii_case(b"Location") => {
                let value = data.location.ok_or(FormError::MissingField("PLDT"))?;
                Ok(Self::Location(value))
            }
            ty if ty.eq_ignore_ascii_case(b"TargetSelector") => {
                let value = data.target.ok_or(FormError::MissingField("PTDA"))?;
                Ok(Self::TargetSelector(value))
            }
            ty if ty.eq_ignore_ascii_case(b"SingleRef") => {
                let value = data.target.ok_or(FormError::MissingField("PTDA"))?;
                Ok(Self::SingleRef(value))
            }
            ty if ty.eq_ignore_ascii_case(b"ObjectList") => {
                let value = data.value.ok_or(FormError::MissingField("CNAM"))?;
                let value = value.get(0..4).ok_or(FormError::Eof)?;
                let value = f32::from_le_bytes(value.try_into().unwrap());
                Ok(Self::ObjectList(value))
            }
            ty if ty.eq_ignore_ascii_case(b"Topic") => {
                let value = data.topics.ok_or(FormError::MissingField("PDTO"))?;
                Ok(Self::Topic(value))
            }
            _ => Err(FormError::Other(format!(
                "unknown package input value type: {0}",
                data.ty.to_str_lossy()
            ))),
        }
    }
}

#[derive(Clone, Debug, Record)]
struct RawPackageDataInputValue {
    #[record("ANAM")]
    ty: BString,
    #[record("CNAM")]
    value: Option<Array<u8>>,
    #[record("BNAM")]
    _bnam: Option<()>,
    #[record("PDTO")]
    topics: Option<Array<TopicData>>,
    #[record("PLDT")]
    location: Option<PackageDataLocation>,
    #[record("PTDA")]
    target: Option<PackageTargetData>,
    #[record("TPIC")]
    _dialogue_topic: Option<FormId>,
}

#[derive(Clone, Debug)]
pub enum TopicData {
    Ref(FormId),
    Subtype(Text<4>),
}

impl Decode for TopicData {
    fn decode<B>(mut buf: B) -> Result<Self, FormError>
    where
        B: Buf,
    {
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
        #[primitive(u32)]
        enum TopicDataType {
            Ref = 0,
            Subtype = 1,
        }

        let ty = TopicDataType::decode(&mut buf)?;
        match ty {
            TopicDataType::Ref => {
                let value = FormId::decode(&mut buf)?;
                Ok(Self::Ref(value))
            }
            TopicDataType::Subtype => {
                let value = Text::decode(&mut buf)?;
                Ok(Self::Subtype(value))
            }
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct PackageDataLocation {
    pub value: PackageDataLocationValue,
    pub radius: i32,
    pub collection_index: Option<u32>,
}

impl Decode for PackageDataLocation {
    fn decode<B>(mut buf: B) -> Result<Self, FormError>
    where
        B: Buf,
    {
        let value = PackageDataLocationValue::decode(&mut buf)?;
        let radius = i32::decode(&mut buf)?;
        // This is sometimes missing?
        let collection_index = (buf.remaining() >= 4)
            .then(|| u32::decode(&mut buf))
            .transpose()?;

        Ok(Self {
            value,
            radius,
            collection_index,
        })
    }
}

#[derive(Copy, Clone, Debug)]
pub enum PackageDataLocationValue {
    Reference(FormId),
    Cell(FormId),
    NearPackageStartLocation([u8; 4]),
    NearEditorLocation([u8; 4]),
    ObjectId(FormId),
    ObjectType(ObjectType),
    NearLinkedReference(FormId),
    RefAlias(u32),
    LocationAlias(u32),
    InterruptData(u32),
    PackageDataTarget(u32),
    RefCollectionAlias(u32),
    Self_,
    EditorLocationCell,
    PackageLocation,
}

impl Decode for PackageDataLocationValue {
    fn decode<B>(mut buf: B) -> Result<Self, FormError>
    where
        B: Buf,
    {
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
        #[primitive(u32)]
        enum PackageDataLocationType {
            Reference = 0,
            Cell = 1,
            NearPackageStartLocation = 2,
            NearEditorLocation = 3,
            ObjectId = 4,
            ObjectType = 5,
            Keyword = 6,
            PackageLocation = 7,
            RefAlias = 8,
            LocationAlias = 9,
            InterruptData = 10,
            PackageDataTarget = 11,
            Self_ = 12,
            EditorLocationCell = 13,
            RefCollectionAlias = 14,
        }

        let ty = PackageDataLocationType::decode(&mut buf)?;
        match ty {
            PackageDataLocationType::Reference => {
                let value = FormId::decode(buf)?;
                Ok(Self::Reference(value))
            }
            PackageDataLocationType::Cell => {
                let value = FormId::decode(buf)?;
                Ok(Self::Cell(value))
            }
            PackageDataLocationType::NearPackageStartLocation => {
                let value = <[u8; 4]>::decode(buf)?;
                Ok(Self::NearPackageStartLocation(value))
            }
            PackageDataLocationType::NearEditorLocation => {
                let value = <[u8; 4]>::decode(buf)?;
                Ok(Self::NearEditorLocation(value))
            }
            PackageDataLocationType::ObjectId => {
                let value = FormId::decode(buf)?;
                Ok(Self::ObjectId(value))
            }
            PackageDataLocationType::ObjectType => {
                let value = ObjectType::decode(buf)?;
                Ok(Self::ObjectType(value))
            }
            PackageDataLocationType::Keyword => {
                let value = FormId::decode(buf)?;
                Ok(Self::NearLinkedReference(value))
            }
            PackageDataLocationType::PackageLocation => {
                <[u8; 4]>::decode(buf)?;
                Ok(Self::PackageLocation)
            }
            PackageDataLocationType::RefAlias => {
                let value = u32::decode(buf)?;
                Ok(Self::RefAlias(value))
            }
            PackageDataLocationType::LocationAlias => {
                let value = u32::decode(buf)?;
                Ok(Self::LocationAlias(value))
            }
            PackageDataLocationType::InterruptData => {
                let value = u32::decode(buf)?;
                Ok(Self::InterruptData(value))
            }
            PackageDataLocationType::PackageDataTarget => {
                let value = u32::decode(buf)?;
                Ok(Self::InterruptData(value))
            }
            PackageDataLocationType::Self_ => {
                <[u8; 4]>::decode(buf)?;
                Ok(Self::Self_)
            }
            PackageDataLocationType::EditorLocationCell => {
                <[u8; 4]>::decode(buf)?;
                Ok(Self::EditorLocationCell)
            }
            PackageDataLocationType::RefCollectionAlias => {
                let value = u32::decode(buf)?;
                Ok(Self::RefCollectionAlias(value))
            }
        }
    }
}

#[derive(Copy, Clone, Debug, BinaryStruct)]
pub struct PackageTargetData {
    pub value: PackageTargetDataValue,
    pub count: i32,
}

#[derive(Copy, Clone, Debug)]
pub enum PackageTargetDataValue {
    SpecificReference(FormId),
    ObjectId(FormId),
    ObjectType(ObjectType),
    /// Keyword
    LinkedReference(FormId),
    RefAlias(u32),
    InterruptData(u32),
    Self_,
    Keyword(FormId),
    Unknown,
}

impl Decode for PackageTargetDataValue {
    fn decode<B>(mut buf: B) -> Result<Self, FormError>
    where
        B: Buf,
    {
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
        #[primitive(u32)]
        enum PackageTargetDataType {
            SpecificReference = 0,
            ObjectId = 1,
            ObjectType = 2,
            LinkedReference = 3,
            RefAlias = 4,
            InterruptData = 5,
            Self_ = 6,
            Keyword = 7,
            Unknown8 = 8,
        }

        let ty = PackageTargetDataType::decode(&mut buf)?;
        match ty {
            PackageTargetDataType::SpecificReference => {
                let value = FormId::decode(buf)?;
                Ok(Self::SpecificReference(value))
            }
            PackageTargetDataType::ObjectId => {
                let value = FormId::decode(buf)?;
                Ok(Self::ObjectId(value))
            }
            PackageTargetDataType::ObjectType => {
                let value = ObjectType::decode(buf)?;
                Ok(Self::ObjectType(value))
            }
            PackageTargetDataType::LinkedReference => {
                let value = FormId::decode(buf)?;
                Ok(Self::LinkedReference(value))
            }
            PackageTargetDataType::RefAlias => {
                let value = u32::decode(buf)?;
                Ok(Self::RefAlias(value))
            }
            PackageTargetDataType::InterruptData => {
                let value = u32::decode(buf)?;
                Ok(Self::InterruptData(value))
            }
            PackageTargetDataType::Self_ => {
                <[u8; 4]>::decode(buf)?;
                Ok(Self::Self_)
            }
            PackageTargetDataType::Keyword => {
                let value = FormId::decode(buf)?;
                Ok(Self::Keyword(value))
            }
            PackageTargetDataType::Unknown8 => {
                <[u8; 4]>::decode(buf)?;
                Ok(Self::Unknown)
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, BinaryStruct)]
#[primitive(u32)]
pub enum ObjectType {
    None = 0,
    Activators = 1,
    Armor = 2,
    Books = 3,
    Containers = 4,
    Doors = 5,
    Ingredients = 6,
    Lights = 7,
    Miscellaneous = 8,
    Flora = 9,
    Furniture = 10,
    WeaponsAny = 11,
    Ammo = 12,
    Keys = 13,
    Alchemy = 14,
    Food = 15,
    Clothing = 16,
    AllWearable = 17,
    WeaponsNone = 18,
    WeaponsMelee = 19,
    WeaponsRanged = 20,
    SpellsAny = 21,
    SpellsRangeTarget = 22,
    SpellsRangeTouch = 23,
    SpellsRangeSelf = 24,
    ActorsAny = 25,
    FurnitureBeds = 26,
    FurnitureChairs = 27,
    Shouts = 28,
    HeadtrackMarkers = 29,
}

#[derive(Clone, Debug, Record)]
pub struct PackageDataInput {
    #[record("UNAM")]
    pub index: u8,
    #[record("BNAM")]
    pub name: Option<BString>,
    #[record("PNAM")]
    pub flags: Option<PackageDataInputFlags>,
}

bitflags! {
    #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
    pub struct PackageDataInputFlags: u32 {
        const PUBLIC = 1;
    }
}

impl_decode_bitflags!(PackageDataInputFlags: u32);

#[derive(Clone, Debug)]
pub struct PackageProcedureTree {
    pub nodes: Vec<PackageTreeNode>,
}

impl Read for PackageProcedureTree {
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        Self::read_next(map, key)
    }

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        let mut nodes = Vec::<PackageTreeNode>::new();

        #[derive(Copy, Clone, Debug)]
        struct Entry {
            index: usize,
            count: u32,
        }

        let mut stack = Vec::<Entry>::new();

        while map.next_key() == Some(Text(*b"ANAM")) {
            let data = RawPackageProcedureNode::read_next(map, key)?;
            let (behavior, num_children) = match data.ty {
                ty if ty.eq_ignore_ascii_case(b"Procedure") => {
                    let procedure = data.procedure.ok_or(FormError::MissingField("PNAM"))?;

                    (
                        PackageTreeBehavior::Procedure {
                            procedure,
                            inputs: data.data_inputs,
                        },
                        None,
                    )
                }
                ty if ty.eq_ignore_ascii_case(b"Stacked") => {
                    let children = data.children.ok_or(FormError::MissingField("PRCB"))?;

                    (
                        PackageTreeBehavior::Stacked {
                            children: Vec::new(),
                        },
                        Some(children.count),
                    )
                }
                ty if ty.eq_ignore_ascii_case(b"Simultaneous") => {
                    let children = data.children.ok_or(FormError::MissingField("PRCB"))?;

                    (
                        PackageTreeBehavior::Simultaneous {
                            children: Vec::new(),
                        },
                        Some(children.count),
                    )
                }
                ty if ty.eq_ignore_ascii_case(b"Sequence") => {
                    let children = data.children.ok_or(FormError::MissingField("PRCB"))?;

                    (
                        PackageTreeBehavior::Sequence {
                            children: Vec::new(),
                        },
                        Some(children.count),
                    )
                }
                ty if ty.eq_ignore_ascii_case(b"Random") => {
                    let children = data.children.ok_or(FormError::MissingField("PRCB"))?;

                    (
                        PackageTreeBehavior::Random {
                            children: Vec::new(),
                        },
                        Some(children.count),
                    )
                }
                _ => {
                    return Err(FormError::Other(format!(
                        "unknown package procedure node type: {0}",
                        data.ty.to_str_lossy()
                    )));
                }
            };

            let index = nodes.len();
            if let Some(entry) = stack.last_mut() {
                match &mut nodes[entry.index].behavior {
                    PackageTreeBehavior::Stacked { children } => children.push(index),
                    PackageTreeBehavior::Simultaneous { children } => children.push(index),
                    PackageTreeBehavior::Sequence { children } => children.push(index),
                    PackageTreeBehavior::Random { children } => children.push(index),
                    _ => unreachable!(),
                };

                entry.count -= 1;
                if entry.count == 0 {
                    stack.pop();
                }
            }

            nodes.push(PackageTreeNode {
                conditions: data.conditions,
                behavior,
                flags: data.flags.unwrap_or_default(),
                flags_override: data.flags_override,
            });

            if let Some(count) = num_children {
                stack.push(Entry { index, count });
            }
        }

        Ok(Self { nodes })
    }
}

#[derive(Clone, Debug)]
pub struct PackageTreeNode {
    pub conditions: Conditions,
    pub behavior: PackageTreeBehavior,
    pub flags_override: Option<PackageProcedureNodeOverride>,
    pub flags: PackageProcedureNodeFlags,
}

#[derive(Clone, Debug)]
pub enum PackageTreeBehavior {
    Procedure {
        procedure: PackageProcedureId,
        inputs: Vec<u8>,
    },
    Stacked {
        children: Vec<usize>,
    },
    /// Execute all children nodes concurrently.
    Simultaneous {
        children: Vec<usize>,
    },
    /// Execute all children nodes in sequence.
    Sequence {
        children: Vec<usize>,
    },
    /// Execute any node at random.
    Random {
        children: Vec<usize>,
        // TODO: flags: Repeat When Complete
    },
}

/// A game-builtin procedure.
#[derive(Clone, Debug)]
pub enum PackageProcedureId {
    UseWeapon,
    Travel,
    Hover,
    Sit,
    Wait,
    Range,
    Headtrack,
    Follow,
    Eat,
    Sandbox,
    Escort,
    ForceGreet,
    UnlockDoors,
    Patrol,
    GuardArea,
    HoldPosition,
    Find,
    Sleep,
    Guard,
    UseMagic,
    UseIdleMarker,
    KeepAnEyeOn,
    Activate,
    Orbit,
    Acquire,
    Flee,
    LockDoors,
    FollowTo,
}

impl Decode for PackageProcedureId {
    fn decode<B>(buf: B) -> Result<Self, FormError>
    where
        B: Buf,
    {
        let name = BString::decode(buf)?;
        match name {
            name if name.eq_ignore_ascii_case(b"UseWeapon") => Ok(Self::UseWeapon),
            name if name.eq_ignore_ascii_case(b"Travel") => Ok(Self::Travel),
            name if name.eq_ignore_ascii_case(b"Hover") => Ok(Self::Hover),
            name if name.eq_ignore_ascii_case(b"Sit") => Ok(Self::Sit),
            name if name.eq_ignore_ascii_case(b"Wait") => Ok(Self::Wait),
            name if name.eq_ignore_ascii_case(b"Range") => Ok(Self::Range),
            name if name.eq_ignore_ascii_case(b"Headtrack") => Ok(Self::Headtrack),
            name if name.eq_ignore_ascii_case(b"Follow") => Ok(Self::Follow),
            name if name.eq_ignore_ascii_case(b"Eat") => Ok(Self::Eat),
            name if name.eq_ignore_ascii_case(b"Sandbox") => Ok(Self::Sandbox),
            name if name.eq_ignore_ascii_case(b"Escort") => Ok(Self::Escort),
            name if name.eq_ignore_ascii_case(b"ForceGreet") => Ok(Self::ForceGreet),
            name if name.eq_ignore_ascii_case(b"UnlockDoors") => Ok(Self::UnlockDoors),
            name if name.eq_ignore_ascii_case(b"Patrol") => Ok(Self::Patrol),
            name if name.eq_ignore_ascii_case(b"GuardArea") => Ok(Self::GuardArea),
            name if name.eq_ignore_ascii_case(b"HoldPosition") => Ok(Self::HoldPosition),
            name if name.eq_ignore_ascii_case(b"Find") => Ok(Self::Find),
            name if name.eq_ignore_ascii_case(b"Sleep") => Ok(Self::Sleep),
            name if name.eq_ignore_ascii_case(b"Guard") => Ok(Self::Guard),
            name if name.eq_ignore_ascii_case(b"UseMagic") => Ok(Self::UseMagic),
            name if name.eq_ignore_ascii_case(b"UseIdleMarker") => Ok(Self::UseIdleMarker),
            name if name.eq_ignore_ascii_case(b"KeepAnEyeOn") => Ok(Self::KeepAnEyeOn),
            name if name.eq_ignore_ascii_case(b"Activate") => Ok(Self::Activate),
            name if name.eq_ignore_ascii_case(b"Orbit") => Ok(Self::Orbit),
            name if name.eq_ignore_ascii_case(b"Acquire") => Ok(Self::Acquire),
            name if name.eq_ignore_ascii_case(b"Flee") => Ok(Self::Flee),
            name if name.eq_ignore_ascii_case(b"LockDoors") => Ok(Self::LockDoors),
            name if name.eq_ignore_ascii_case(b"FollowTo") => Ok(Self::FollowTo),
            _ => Err(FormError::Other(format!(
                "unknown PackageProcedureId value: {}",
                name.to_str_lossy()
            ))),
        }
    }
}

#[derive(Clone, Debug, Record)]
struct RawPackageProcedureNode {
    #[record("ANAM")]
    pub ty: BString,
    #[record("CITC")]
    _condition_count: u32,
    #[record("CTDA")]
    pub conditions: Conditions,
    #[record("PRCB")]
    pub children: Option<PackageProcedureNodeChildren>,
    #[record("PNAM")]
    pub procedure: Option<PackageProcedureId>,
    #[record("FNAM")]
    pub flags: Option<PackageProcedureNodeFlags>,
    #[record("PKC2")]
    pub data_inputs: Vec<u8>,
    #[record("PFO2")]
    pub flags_override: Option<PackageProcedureNodeOverride>,
    #[record("PFOR")]
    _unknown0: Option<()>,
}

#[derive(Copy, Clone, Debug, BinaryStruct)]
pub struct PackageProcedureNodeChildren {
    /// The number of child nodes following this node.
    pub count: u32,
    pub flags: u32,
}

bitflags! {
    #[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
    pub struct PackageProcedureNodeFlags: u32 {
        const SUCCESS_COMPLETES_PACKAGE = 1;
    }
}

impl_decode_bitflags!(PackageProcedureNodeFlags: u32);

#[derive(Copy, Clone, Debug, BinaryStruct)]
pub struct PackageProcedureNodeOverride {
    pub set_general_flags: u32,
    pub clear_general_flags: u32,
    pub set_interrupt_flags: u16,
    pub clear_interrupt_flags: u16,
    pub preferred_speed_override: PackagePreferredSpeed,
    _pad0: [u8; 3],
}
