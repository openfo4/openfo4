use glam::{Quat, Vec3};
use thiserror::Error;

use crate::Transform;
use crate::animation::{Animation, CompressedAnimation, LosslessCompressedAnimation};

#[derive(Clone, Debug, Error)]
pub enum Error {
    #[error("invalid translation value: {0}")]
    Translation(TrackError),
    #[error("invalid rotation value: {0}")]
    Rotation(TrackError),
    #[error("invalid scale value: {0}")]
    Scale(TrackError),
}

#[derive(Clone, Debug, Error)]
pub enum TrackError {
    #[error("static index out of bounds: {0}")]
    Static(u16),
    #[error("dynamic index out of bounds: {0}")]
    Dynamic(u16),
}

impl CompressedAnimation for LosslessCompressedAnimation {
    type Error = Error;

    fn animation(&self) -> &Animation {
        &self.animation
    }

    fn num_frames(&self) -> u32 {
        self.num_frames
    }

    fn decompress(&self) -> Result<Vec<Transform>, Error> {
        let num_dynamic_translations = self
            .translation_type_and_offsets
            .iter()
            .flatten()
            .filter(|i| TrackType::new(**i) == TrackType::Dynamic)
            .count();
        let num_dynamic_rotations = self
            .rotation_type_and_offsets
            .iter()
            .filter(|i| TrackType::new(**i) == TrackType::Dynamic)
            .count();
        let num_dynamic_scales = self
            .scale_type_and_offsets
            .iter()
            .flatten()
            .filter(|i| TrackType::new(**i) == TrackType::Dynamic)
            .count();

        let num_transforms = self
            .translation_type_and_offsets
            .len()
            .max(self.rotation_type_and_offsets.len())
            .max(self.scale_type_and_offsets.len())
            * self.num_frames as usize;

        let mut transforms = Vec::with_capacity(num_transforms);

        for frame in 0..self.num_frames {
            let frame = frame as usize;

            for ((translation, rotation), scale) in self
                .translation_type_and_offsets
                .iter()
                .zip(&*self.rotation_type_and_offsets)
                .zip(&*self.scale_type_and_offsets)
            {
                let translation = translation
                    .lookup(
                        frame * num_dynamic_translations,
                        &self.static_translations,
                        &self.dynamic_translations,
                        Vec3::ZERO,
                    )
                    .map_err(Error::Translation)?;
                let rotation = rotation
                    .lookup(
                        frame * num_dynamic_rotations,
                        &self.static_rotations,
                        &self.dynamic_rotations,
                        Quat::IDENTITY,
                    )
                    .map_err(Error::Rotation)?;
                let scale = scale
                    .lookup(
                        frame * num_dynamic_scales,
                        &self.static_scales,
                        &self.dynamic_scales,
                        Vec3::ONE,
                    )
                    .map_err(Error::Scale)?;

                transforms.push(Transform {
                    translation,
                    rotation,
                    scale,
                });
            }
        }

        Ok(transforms)
    }
}

trait Lookup<T> {
    type Primitive;

    fn lookup(
        &self,
        dyn_offset: usize,
        st: &[Self::Primitive],
        dy: &[Self::Primitive],
        default: T,
    ) -> Result<T, TrackError>;
}

impl<T> Lookup<T> for u16
where
    T: Copy,
{
    type Primitive = T;

    fn lookup(&self, dyn_offset: usize, st: &[T], dy: &[T], default: T) -> Result<T, TrackError> {
        let index16 = *self >> 2;
        let index = usize::from(index16);
        match TrackType::new(*self) {
            TrackType::Static => st.get(index).copied().ok_or(TrackError::Static(index16)),
            TrackType::Dynamic => dy
                .get(index + dyn_offset)
                .copied()
                .ok_or(TrackError::Dynamic(index16)),
            TrackType::Clear => Ok(default),
        }
    }
}

impl Lookup<Vec3> for [u16; 4] {
    type Primitive = f32;

    fn lookup(
        &self,
        dyn_offset: usize,
        st: &[Self::Primitive],
        dy: &[Self::Primitive],
        default: Vec3,
    ) -> Result<Vec3, TrackError> {
        let [x, y, z, _] = *self;
        let x = x.lookup(dyn_offset, st, dy, default.x)?;
        let y = y.lookup(dyn_offset, st, dy, default.y)?;
        let z = z.lookup(dyn_offset, st, dy, default.z)?;
        Ok(Vec3::new(x, y, z))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum TrackType {
    Clear,
    Static,
    Dynamic,
}

impl TrackType {
    fn new(bits: u16) -> Self {
        match bits & 3 {
            1 => Self::Static,
            2 => Self::Dynamic,
            _ => Self::Clear,
        }
    }
}
