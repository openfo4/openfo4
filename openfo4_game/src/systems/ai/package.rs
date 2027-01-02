mod combinators;
mod eat;
mod sandbox;
mod sit;
mod travel;
mod unlock_doors;
mod use_weapon;
mod wait;

use std::sync::Arc;

use hashbrown::HashMap;
use openfo4_common::components::Transform;
use openfo4_core::record::RecordId;
use openfo4_esp::records::package::{
    ObjectType, Package, PackageDataInputValue, PackageDataLocationValue, PackageFlags,
    PackageProcedureId, PackageTargetDataValue, PackageTreeBehavior, PackageTreeNode,
};
use openfo4_esp::{RecordData, RecordKind};
use openfo4_tasks::Task;
use openfo4_tracing::trace_span;
use parking_lot::Mutex;

use crate::assets::nif::NIF_TO_METERS;
use crate::components::NiTransform;
use crate::state::esp::{self, EspLoader};
use crate::state::level::loader::EntityRef;
use crate::state::level::partial::PartialEntityFlags;
use crate::systems::ai::package::combinators::{Sequence, Simultaneous, Stacked};
use crate::systems::ai::package::eat::Eat;
use crate::systems::ai::package::sandbox::Sandbox;
use crate::systems::ai::package::sit::Sit;
use crate::systems::ai::package::travel::Travel;
use crate::systems::ai::package::unlock_doors::UnlockDoors;
use crate::systems::ai::package::use_weapon::UseWeapon;
use crate::systems::ai::package::wait::Wait;
use crate::systems::ai::shared::weapon::{DrawWeapon, EquipWeapon, SelectWeaponCriteria};
use crate::systems::ai::{Behavior, Context, Status};
use crate::systems::conditions::{CompiledCondition, ConditionCompiler, EvalProps};

#[derive(Debug)]
pub struct PackageLoader {
    conditions: Arc<ConditionCompiler>,
    esp: Arc<EspLoader>,
}

impl PackageLoader {
    pub fn new(esp: Arc<EspLoader>, conditions: Arc<ConditionCompiler>) -> Self {
        Self { esp, conditions }
    }

    pub async fn load(&self, id: RecordId) -> Result<PackageBehavior, esp::Error> {
        let mut next_package = Some(id);

        let mut root_package = None;
        let mut values = HashMap::new();

        let mut conditions = Vec::new();
        let mut flags = PackageBehaviorFlags::default();

        while let Some(id) = next_package.take() {
            let record = self.esp.lookup(Some(RecordKind::Package), id).await?;

            let RecordData::Package(package) = record.local.data else {
                todo!();
            };

            flags.equip_weapon |= package.data.flags.contains(PackageFlags::WEAPON_DRAWN);
            flags.draw_weapon |= package.data.flags.contains(PackageFlags::WEAPON_DRAWN);

            let template = match package.counter {
                Some(c) if !c.package_template.is_null() => Some(c.package_template),
                _ => None,
            };

            conditions.extend(package.conditions.conditions.clone());

            for (value, index) in package.data_input_values.iter().zip(&*package.data_inputs) {
                // Value was already overriden by another package that inherits from this package.
                if values.contains_key(&index.index) {
                    continue;
                }

                let value = match value {
                    PackageDataInputValue::Bool(val) => Value::Bool(*val),
                    PackageDataInputValue::Int(val) => Value::I32(*val),
                    PackageDataInputValue::Float(val) => Value::F32(*val),
                    PackageDataInputValue::Location(location) => {
                        let radius = location.radius as f32 * NIF_TO_METERS;

                        match location.value {
                            PackageDataLocationValue::Reference(target) => {
                                let target = self.esp.resolve_form(target, id).unwrap();
                                Value::Location(LocationValue::Reference { target, radius })
                            }
                            PackageDataLocationValue::Cell(cell) => {
                                let cell = self.esp.resolve_form(cell, id).unwrap();
                                Value::Location(LocationValue::Cell { cell })
                            }
                            PackageDataLocationValue::NearEditorLocation(_) => {
                                Value::Location(LocationValue::EditorLocation { radius })
                            }
                            PackageDataLocationValue::NearLinkedReference(keyword) => {
                                let keyword = (keyword.is_null())
                                    .then(|| self.esp.resolve_form(keyword, id).unwrap());
                                Value::Location(LocationValue::LinkedReference { keyword, radius })
                            }
                            PackageDataLocationValue::EditorLocationCell => {
                                Value::Location(LocationValue::EditorLocationCell)
                            }
                            PackageDataLocationValue::Self_ => {
                                Value::Location(LocationValue::Self_)
                            }
                            x => {
                                tracing::warn!("location value not implemented: {x:?}");
                                Value::None
                            }
                        }
                    }
                    PackageDataInputValue::SingleRef(target) => match target.value {
                        PackageTargetDataValue::SpecificReference(target) => {
                            let target = self.esp.resolve_form(target, id).unwrap();
                            Value::Target(TargetValue::Reference { target })
                        }
                        PackageTargetDataValue::LinkedReference(keyword) => {
                            let keyword = (!keyword.is_null())
                                .then(|| self.esp.resolve_form(keyword, id).unwrap());
                            Value::Target(TargetValue::LinkedRef { keyword })
                        }
                        PackageTargetDataValue::Self_ => Value::Target(TargetValue::SelfActor),
                        x => {
                            tracing::warn!("target value not implemented: {x:?}");
                            Value::None
                        }
                    },
                    PackageDataInputValue::TargetSelector(selector) => match selector.value {
                        PackageTargetDataValue::ObjectType(ty) => {
                            Value::Target(TargetValue::Type(ty))
                        }
                        PackageTargetDataValue::ObjectId(target) => {
                            let target = self.esp.resolve_form(target, id).unwrap();
                            Value::Target(TargetValue::Reference { target })
                        }
                        PackageTargetDataValue::Self_ => Value::Target(TargetValue::SelfActor),
                        x => {
                            tracing::warn!("target value not implemented: {x:?}");
                            Value::None
                        }
                    },
                    x => {
                        tracing::warn!("package value not implemented: {x:?}");
                        Value::None
                    }
                };

                values.insert(index.index, value);
            }

            if let Some(template) = template {
                let template = self.esp.resolve_form(template, id).unwrap();
                next_package = Some(template);
            } else {
                root_package = Some((id, package));
            }
        }

        let Some((root_id, package)) = root_package else {
            todo!();
        };

        let mut variables = Vec::new();
        let mut mappings = HashMap::new();

        for index in &*package.data_inputs {
            let variable = variables.len();
            mappings.insert(index.index, VariableId(variable));

            let value = values.remove(&index.index).unwrap();
            variables.push(value);
        }

        let tree = self
            .build_procedure_tree(root_id, &package, &mappings)
            .await;

        // Use `usize::MAX` as our index here to avoid colliding with the
        // indices given to conditions of the procedure tree nodes.
        let condition = self.conditions.compile(id, usize::MAX, &conditions).await;

        Ok(PackageBehavior {
            tree,
            variables: PackageVariableSet(Arc::new(VariablesInner {
                vars: Mutex::new(variables),
                indices: mappings,
            })),
            condition,
            general: GeneralBehaviors::new(flags),
        })
    }

    async fn build_procedure_tree(
        &self,
        id: RecordId,
        package: &Package,
        mappings: &HashMap<u8, VariableId>,
    ) -> Option<Box<dyn Behavior>> {
        let tree = package.procedure_tree.as_ref()?;
        if tree.0.nodes.is_empty() {
            return None;
        }

        let mut conditions = Vec::new();
        for (index, node) in tree.0.nodes.iter().enumerate() {
            let condition = self
                .conditions
                .compile(id, index, &node.conditions.conditions)
                .await;
            conditions.push(condition);
        }

        Some(build_procedure_tree_recursive(
            &tree.0.nodes,
            &conditions,
            mappings,
            0,
        ))
    }
}

fn build_procedure_tree_recursive(
    nodes: &[PackageTreeNode],
    conditions: &[CompiledCondition],
    mappings: &HashMap<u8, VariableId>,
    index: usize,
) -> Box<dyn Behavior> {
    let node = &nodes[index];
    let condition = &conditions[index];

    let node: Box<dyn Behavior> = match &node.behavior {
        PackageTreeBehavior::Procedure { procedure, inputs } => {
            let inputs = inputs.iter().map(|index| mappings.get(index).copied());

            match procedure {
                PackageProcedureId::UseWeapon => Box::new(UseWeapon::load(inputs)),
                PackageProcedureId::Travel => Box::new(Travel::load(inputs)),
                PackageProcedureId::Sit => Box::new(Sit::load(inputs)),
                PackageProcedureId::Wait => Box::new(Wait::load(inputs)),
                PackageProcedureId::UnlockDoors => Box::new(UnlockDoors::load(inputs)),
                PackageProcedureId::Eat => Box::new(Eat::load(inputs)),
                PackageProcedureId::Sandbox => Box::new(Sandbox::load(inputs)),
                x => {
                    tracing::warn!("procedure not implemented: {x:?}");
                    Box::new(NullBehavior)
                }
            }
        }
        PackageTreeBehavior::Sequence { children } => {
            let children = children
                .iter()
                .map(|index| build_procedure_tree_recursive(nodes, conditions, mappings, *index))
                .collect();

            Box::new(Sequence::new(children))
        }
        PackageTreeBehavior::Simultaneous { children } => {
            let children = children
                .iter()
                .map(|index| build_procedure_tree_recursive(nodes, conditions, mappings, *index))
                .collect();

            Box::new(Simultaneous::new(children))
        }
        PackageTreeBehavior::Stacked { children } => {
            let children = children
                .iter()
                .map(|index| build_procedure_tree_recursive(nodes, conditions, mappings, *index))
                .collect();

            Box::new(Stacked::new(children))
        }
        _ => todo!(),
    };

    if !condition.is_empty() {
        Box::new(Conditional::new(node, condition.clone()))
    } else {
        node
    }
}

trait Procedure {
    fn load<T>(inputs: T) -> Self
    where
        T: Iterator<Item = Option<VariableId>>;
}

#[derive(Clone, Debug)]
pub enum Value {
    Bool(bool),
    I32(i32),
    F32(f32),
    Location(LocationValue),
    Target(TargetValue),
    None,
}

impl Value {
    pub const fn to_bool(self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(v),
            _ => None,
        }
    }

    pub const fn to_f32(self) -> Option<f32> {
        match self {
            Self::Bool(v) => Some(v as i32 as f32),
            Self::I32(v) => Some(v as f32),
            Self::F32(v) => Some(v),
            _ => None,
        }
    }

    pub const fn to_location(self) -> Option<LocationValue> {
        match self {
            Self::Location(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum LocationValue {
    /// The location of this specific reference.
    Reference { target: RecordId, radius: f32 },
    /// Any point within the cell.
    Cell { cell: RecordId },
    /// Near the editor location of this reference.
    EditorLocation { radius: f32 },
    /// In the cell where this object was placed.
    EditorLocationCell,
    LinkedReference {
        keyword: Option<RecordId>,
        radius: f32,
    },
    /// The actor itself.
    Self_,
}

impl LocationValue {
    fn load(&self, ctx: &mut Context<'_>) -> Option<Task<Option<Location>>> {
        let task = match self {
            Self::Reference { target, radius: _ } => {
                let target = *target;
                let loader = ctx.entity_loader.clone();

                ctx.pool.spawn(async move {
                    loader
                        .load(target, PartialEntityFlags::NONE)
                        .await
                        .inspect_err(|err| {
                            tracing::error!("failed to load entity {:?}", err);
                        })
                        .ok()
                        .map(Location::Reference)
                })
            }
            Self::EditorLocation { radius: _ } => {
                let Some(id) = ctx.placed_id() else {
                    tracing::debug!(
                        "cannot use editor location as location for dynamically spawned entity"
                    );
                    return None;
                };

                let loader = ctx.esp.clone();
                ctx.pool.spawn(async move {
                    let Ok(record) = loader
                        .lookup(Some(RecordKind::PlacedNpc), id)
                        .await
                        .inspect_err(|err| {
                            tracing::error!("failed to load editor location for {id}: {err}");
                        })
                    else {
                        return None;
                    };

                    let RecordData::PlacedNpc(data) = record.local.data else {
                        return None;
                    };

                    let position = data.position?;
                    let transform = NiTransform::from(position);
                    Some(Location::Static(transform.into()))
                })
            }
            _ => return None,
            x => todo!("{:?}", x),
        };

        Some(task)
    }
}

enum Location {
    Static(Transform),
    Reference(EntityRef),
}

#[derive(Clone, Debug)]
pub enum TargetValue {
    Reference { target: RecordId },
    LinkedRef { keyword: Option<RecordId> },
    SelfActor,
    Type(ObjectType),
}

impl TargetValue {
    fn load(&self, ctx: &mut Context<'_>) -> Option<Task<Option<EntityRef>>> {
        let task = match self {
            Self::Reference { target } => {
                let target = *target;
                let loader = ctx.entity_loader.clone();

                ctx.pool.spawn(async move {
                    loader
                        .load(target, PartialEntityFlags::NONE)
                        .await
                        .inspect_err(|err| {
                            tracing::error!("failed to load entity {:?}", err);
                        })
                        .ok()
                })
            }
            _ => return None,
        };

        Some(task)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct VariableId(usize);

#[derive(Debug)]
pub struct PackageBehavior {
    tree: Option<Box<dyn Behavior>>,
    variables: PackageVariableSet,
    pub condition: CompiledCondition,
    general: GeneralBehaviors,
}

impl Behavior for PackageBehavior {
    fn is_valid(&mut self, ctx: &mut Context<'_>) -> bool {
        self.condition.eval_entity(
            ctx.executor,
            ctx.world,
            ctx.tx_events,
            ctx.entity,
            None,
            EvalProps {
                package_data: Some(self.variables.clone()),
            },
        )
    }

    fn start(&mut self, ctx: &mut Context<'_>) {
        let _span = trace_span!("PackageBehavior::start").entered();

        ctx.set_data(self.variables.clone());

        self.general.start(ctx);

        if let Some(inner) = &mut self.tree {
            inner.start(ctx);
        }
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        let _span = trace_span!("PackageBehavior::update").entered();

        ctx.set_data(self.variables.clone());

        self.general.update(ctx);

        if let Some(inner) = &mut self.tree {
            inner.update(ctx)
        } else {
            Status::Success
        }
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {
        let _span = trace_span!("PackageBehavior::finish").entered();

        ctx.set_data(self.variables.clone());

        self.general.finish(ctx);

        if let Some(inner) = &mut self.tree {
            inner.finish(ctx);
        }
    }
}

#[derive(Debug)]
struct Conditional {
    inner: Box<dyn Behavior>,
    condition: CompiledCondition,
    started: bool,
}

impl Conditional {
    fn new(inner: Box<dyn Behavior>, condition: CompiledCondition) -> Self {
        Self {
            inner,
            condition,
            started: false,
        }
    }
}

impl Behavior for Conditional {
    fn is_valid(&mut self, ctx: &mut Context<'_>) -> bool {
        let vars = ctx.data::<PackageVariableSet>();

        self.condition.eval_entity(
            ctx.executor,
            ctx.world,
            ctx.tx_events,
            ctx.entity,
            None,
            EvalProps {
                package_data: Some((*vars).clone()),
            },
        )
    }

    fn start(&mut self, ctx: &mut Context<'_>) {
        if self.is_valid(ctx) {
            self.inner.start(ctx);
            self.started = false;
        }
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        self.inner.update(ctx)
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {
        if self.started {
            self.started = false;
            self.inner.finish(ctx);
        }
    }
}

#[derive(Clone, Debug)]
pub struct PackageVariableSet(Arc<VariablesInner>);

#[derive(Debug)]
struct VariablesInner {
    vars: Mutex<Vec<Value>>,
    indices: HashMap<u8, VariableId>,
}

impl PackageVariableSet {
    pub fn get(&self, var: VariableId) -> Value {
        let locked = self.0.vars.lock();
        locked[var.0].clone()
    }

    pub fn set(&self, var: VariableId, value: Value) {
        let mut locked = self.0.vars.lock();
        locked[var.0] = value;
    }

    pub fn lookup(&self, index: u8) -> Option<VariableId> {
        self.0.indices.get(&index).copied()
    }
}

#[derive(Copy, Clone, Debug, Default)]
struct PackageBehaviorFlags {
    equip_weapon: bool,
    draw_weapon: bool,
}

#[derive(Debug)]
struct GeneralBehaviors {
    flags: PackageBehaviorFlags,
    equip_weapon: Option<EquipWeapon>,
    draw_weapon: Option<DrawWeapon>,
}

impl GeneralBehaviors {
    fn new(flags: PackageBehaviorFlags) -> Self {
        Self {
            flags,
            equip_weapon: None,
            draw_weapon: None,
        }
    }

    fn reset(&mut self) {
        if self.flags.equip_weapon {
            self.equip_weapon = Some(EquipWeapon::new(SelectWeaponCriteria::HighestDps));
        }

        if self.flags.draw_weapon {
            self.draw_weapon = Some(DrawWeapon::new());
        }
    }
}

impl Behavior for GeneralBehaviors {
    fn start(&mut self, ctx: &mut Context<'_>) {
        self.finish(ctx);
        self.reset();

        if let Some(bh) = &mut self.equip_weapon {
            bh.start(ctx);
        }

        if let Some(bh) = &mut self.draw_weapon {
            bh.start(ctx);
        }
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        if let Some(bh) = &mut self.equip_weapon
            && bh.update(ctx) != Status::Running
        {
            bh.finish(ctx);
            self.equip_weapon = None;
        }

        if let Some(bh) = &mut self.draw_weapon
            && bh.update(ctx) != Status::Running
        {
            bh.finish(ctx);
            self.draw_weapon = None;
        }

        Status::Running
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {
        if let Some(mut bh) = self.equip_weapon.take() {
            bh.finish(ctx);
        }

        if let Some(mut bh) = self.draw_weapon.take() {
            bh.finish(ctx);
        }
    }
}

#[derive(Debug)]
struct NullBehavior;

impl Behavior for NullBehavior {
    fn start(&mut self, _ctx: &mut Context<'_>) {}
    fn update(&mut self, _ctx: &mut Context<'_>) -> Status {
        Status::Success
    }
    fn finish(&mut self, _ctx: &mut Context<'_>) {}
}
