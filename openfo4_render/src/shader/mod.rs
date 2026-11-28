mod spirv;

use std::marker::PhantomData;
use std::num::NonZeroU32;

use bitflags::bitflags;
use hashbrown::HashMap;

use crate::backend::{DescriptorType, ShaderStage};

pub use spirv::Error;

#[derive(Clone, Debug)]
pub struct Shader {
    module: spirv::Module,
}

impl Shader {
    pub fn from_spirv(bytes: &[u8]) -> Result<Self, Error> {
        let module = spirv::Module::new(bytes)?;
        Ok(Self { module })
    }

    #[track_caller]
    pub fn instantiate(&self, options: &Options<'_>) -> ShaderInstance<'_> {
        let instance = self.module.instantiate(options).unwrap();
        ShaderInstance {
            instance,
            _marker: PhantomData,
        }
    }

    pub fn bindings(&self) -> Vec<ShaderBinding> {
        self.module.bindings()
    }

    pub fn set_binding_location(&mut self, id: BindingId, location: BindingLocation) {
        self.module.set_binding_location(id, location);
    }

    pub fn spec_constants(&self) -> Vec<SpecConstant> {
        self.module.spec_constants()
    }
}

#[derive(Clone, Debug)]
pub struct Options<'a> {
    pub entry_point: &'a str,
    pub stage: ShaderStage,
    pub bindings: HashMap<BindingId, BindingInfo>,
    pub spec_constants: HashMap<SpecConstantId, SpecConstantValue>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BindingId(u32);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BindingLocation {
    pub group: u32,
    pub binding: u32,
}

#[derive(Clone, Debug)]
pub struct ShaderBinding {
    pub id: BindingId,
    pub name: Option<String>,
    pub location: Option<BindingLocation>,
    pub kind: DescriptorType,
    pub access: ShaderAccess,
    /// If the binding point is an binding array this will be greater than 1.
    ///
    /// This is always 1 for non-array types.
    ///
    /// `None` indicates that the count is still undefined and needs to specialized on
    /// instantiation.
    pub count: Option<NonZeroU32>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SpecConstantId(u32);

#[derive(Clone, Debug)]
pub struct SpecConstant {
    pub id: SpecConstantId,
    pub name: Option<String>,
    pub ty: SpecConstantType,
}

/// The type of a [`SpecConstant`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpecConstantType {
    Bool,
    Int { bits: u32, signed: bool },
    Float { bits: u32 },
}

/// A concrete value for a [`SpecConstant`].
///
/// Use [`Into`] to create this value from common primitive types.
#[derive(Clone, Debug)]
pub struct SpecConstantValue {
    ty: SpecConstantType,
    value: u32,
}

impl SpecConstantValue {
    fn int(bits: u32, signed: bool, value: u32) -> Self {
        Self {
            ty: SpecConstantType::Int { bits, signed },
            value,
        }
    }

    fn float(bits: u32, value: u32) -> Self {
        Self {
            ty: SpecConstantType::Float { bits },
            value,
        }
    }
}

impl From<u8> for SpecConstantValue {
    fn from(value: u8) -> Self {
        Self::int(8, false, value as u32)
    }
}

impl From<u16> for SpecConstantValue {
    fn from(value: u16) -> Self {
        Self::int(16, false, value as u32)
    }
}

impl From<u32> for SpecConstantValue {
    fn from(value: u32) -> Self {
        Self::int(32, false, value as u32)
    }
}

impl From<f32> for SpecConstantValue {
    fn from(value: f32) -> Self {
        Self::float(32, value.to_bits() as u32)
    }
}

#[derive(Clone, Debug)]
pub struct BindingInfo {
    pub location: Option<BindingLocation>,
    pub count: NonZeroU32,
}

/// A shader module ready to be passed to the backend API.
#[derive(Clone, Debug)]
pub struct ShaderInstance<'a> {
    instance: spirv::Instance,
    _marker: PhantomData<&'a Shader>,
}

impl<'a> ShaderInstance<'a> {
    pub fn bindings(&self) -> &[ShaderInstanceBinding] {
        self.instance.bindings()
    }

    pub fn to_spirv(&self) -> Vec<u32> {
        self.instance.to_spirv()
    }

    /// Returns the local workgroup size defined.
    pub fn workgroup_size(&self) -> Option<[u32; 3]> {
        self.instance.workgroup_size()
    }
}

#[derive(Clone, Debug)]
pub struct ShaderInstanceBinding {
    pub id: BindingId,
    pub location: BindingLocation,
    pub kind: DescriptorType,
    pub access: ShaderAccess,
    pub count: NonZeroU32,
}

bitflags! {
    #[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
    pub struct ShaderAccess: u8 {
        /// The resource will be read from.
        const READ = 1 << 0;
        /// The resource will be written to.
        const WRITE = 1 << 1;
    }
}
