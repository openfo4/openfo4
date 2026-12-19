use std::ops::{Add, AddAssign, Sub, SubAssign};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PartialEntityFlags {
    base: bool,
    /// Graphics related components.
    pub graphics: bool,
    /// Physics related components.
    pub physics: bool,
    pub actor: bool,
    pub scene: bool,
    pub script: bool,
    pub lod: LodLevel,
    /// AI data and packages.
    pub ai: bool,
}

impl PartialEntityFlags {
    pub const NONE: Self = Self {
        base: true,
        graphics: false,
        physics: false,
        actor: false,
        scene: false,
        script: false,
        lod: LodLevel::Normal,
        ai: false,
    };

    pub const ALL: Self = Self {
        base: true,
        graphics: true,
        physics: true,
        actor: true,
        scene: true,
        script: true,
        lod: LodLevel::Normal,
        ai: true,
    };

    /// Returns `true` if `other` is a subset of `self`.
    pub fn is_subset(&self, other: &Self) -> bool {
        let mut res = true;
        res &= self.graphics == other.graphics || !other.graphics;
        res &= self.physics == other.physics || !other.physics;
        res &= self.actor == other.actor || !other.actor;
        res &= self.scene == other.scene || !other.scene;
        res &= self.script == other.script || !other.script;
        res &= self.lod <= other.lod;
        res &= self.ai == other.ai || !other.ai;
        res
    }
}

impl Default for PartialEntityFlags {
    fn default() -> Self {
        Self::NONE
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LodLevel {
    Normal,
    Distant0,
}

#[derive(Copy, Clone, Debug, Default)]
pub(super) struct PartialEntityFlagCounts {
    base: usize,
    pub graphics: usize,
    pub physics: usize,
    pub actor: usize,
    pub scene: usize,
    pub script: usize,
    pub lod_normal: usize,
    pub lod_distant0: usize,
    pub ai: usize,
}

impl PartialEntityFlagCounts {
    pub fn flags(&self) -> PartialEntityFlags {
        PartialEntityFlags {
            base: self.base > 0,
            graphics: self.graphics > 0,
            physics: self.physics > 0,
            actor: self.actor > 0,
            scene: self.scene > 0,
            script: self.script > 0,
            lod: if self.lod_normal > 0 {
                LodLevel::Normal
            } else if self.lod_distant0 > 0 {
                LodLevel::Distant0
            } else {
                // Does't matter
                LodLevel::Normal
            },
            ai: self.ai > 0,
        }
    }

    /// Returns the highest count of any flag.
    pub fn max(&self) -> usize {
        // Current every set of flags also includes the `base` flag.
        self.base
    }
}

impl AddAssign<PartialEntityFlags> for PartialEntityFlagCounts {
    fn add_assign(&mut self, flags: PartialEntityFlags) {
        self.base += usize::from(flags.base);
        self.graphics += usize::from(flags.graphics);
        self.physics += usize::from(flags.physics);
        self.actor += usize::from(flags.actor);
        self.scene += usize::from(flags.scene);
        self.script += usize::from(flags.script);
        self.lod_normal += usize::from(flags.lod == LodLevel::Normal);
        self.lod_distant0 += usize::from(flags.lod == LodLevel::Distant0);
        self.ai += usize::from(flags.ai);
    }
}

impl Add<PartialEntityFlags> for PartialEntityFlagCounts {
    type Output = Self;

    fn add(mut self, rhs: PartialEntityFlags) -> Self::Output {
        self += rhs;
        self
    }
}

impl SubAssign<PartialEntityFlags> for PartialEntityFlagCounts {
    fn sub_assign(&mut self, flags: PartialEntityFlags) {
        self.base -= usize::from(flags.base);
        self.graphics -= usize::from(flags.graphics);
        self.physics -= usize::from(flags.physics);
        self.actor -= usize::from(flags.actor);
        self.scene -= usize::from(flags.scene);
        self.script -= usize::from(flags.script);
        self.lod_normal -= usize::from(flags.lod == LodLevel::Normal);
        self.lod_distant0 -= usize::from(flags.lod == LodLevel::Distant0);
        self.ai -= usize::from(flags.ai);
    }
}

impl Sub<PartialEntityFlags> for PartialEntityFlagCounts {
    type Output = Self;

    fn sub(mut self, rhs: PartialEntityFlags) -> Self::Output {
        self -= rhs;
        self
    }
}
