use std::collections::HashMap;
use std::fmt::Display;
use std::time::Duration;

use openfo4_animation::AnimationProvider;
use openfo4_animation::animation::{AnimationClip, AnimationClipFlags, Annotation, BlendMode};
use openfo4_asset::{Asset, AssetLoader, Handle};
use openfo4_common::components::Transform;
use openfo4_core::path::{DataPath, DataPathBuf};
use openfo4_hkx::animation::{BlendHint, CompressedAnimation};
use openfo4_hkx::{HkObject, HkxFile};
use tracing::instrument;

use crate::assets::Error;
use crate::assets::data_file::DataFile;

/// An [`AnimationClip`] loaded from a data file.
#[derive(Clone, Debug)]
pub struct FileAnimationClip(pub AnimationClip);

impl Asset for FileAnimationClip {
    type Key = DataPathBuf;
    type Error = Error;
    type Context = ();

    #[instrument(name = "FileAnimationClip::load", skip_all)]
    async fn load(
        loader: &AssetLoader,
        key: &Self::Key,
        _ctx: &Self::Context,
    ) -> Result<Self, Self::Error> {
        let mut clip = AnimationClip {
            duration: Duration::ZERO,
            num_bones: 0,
            num_frames: 0,
            keyframes: Vec::new(),
            skeleton_bone_to_animation_bone: HashMap::new(),
            annotations: Vec::new(),
            flags: AnimationClipFlags::TRIM_LAST_FRAME_IF_LOOPING,
            blend_mode: BlendMode::default(),
        };

        let file = loader.load::<DataFile<HkxFile>, _>(key).await?;

        for object in file.iter() {
            match object {
                HkObject::SplineCompressedAnimation(anim) => {
                    read_anim(&mut clip, anim, key);
                }
                HkObject::LosslessCompressedAnimation(anim) => {
                    read_anim(&mut clip, anim, key);
                }
                HkObject::AnimationBinding(binding) => {
                    for (index, bone) in binding.transform_track_to_bone_indices.iter().enumerate()
                    {
                        clip.skeleton_bone_to_animation_bone
                            .insert(*bone as usize, index);
                    }

                    clip.blend_mode = match binding.blend_hint {
                        BlendHint::Normal => BlendMode::Normal,
                        BlendHint::Additive | BlendHint::AdditiveDeprecated => BlendMode::Additive,
                    };
                }
                _ => (),
            }
        }

        Ok(Self(clip))
    }
}

#[derive(Clone, Debug)]
pub struct AnimationSet(pub HashMap<String, Handle<FileAnimationClip>>);

impl AnimationProvider for AnimationSet {
    fn get(&self, name: &str) -> Option<&AnimationClip> {
        self.0.get(name).map(|v| &v.0)
    }
}

fn read_anim<T>(clip: &mut AnimationClip, anim: &T, path: &DataPath)
where
    T: CompressedAnimation,
    T::Error: Display,
{
    let Ok(keyframes) = anim.decompress().inspect_err(|err| {
        tracing::error!("compressed animation in {path} is invalid: {err}");
    }) else {
        return;
    };

    clip.duration = Duration::from_secs_f32(anim.animation().duration);
    clip.num_bones = anim.animation().num_of_transform_tracks;
    clip.num_frames = anim.num_frames();
    clip.keyframes = keyframes
        .into_iter()
        .map(|t| Transform {
            translation: t.translation,
            rotation: t.rotation,
            scale: t.scale,
        })
        .collect();

    for track in &*anim.animation().annotation_tracks {
        for annotation in &*track.annotations {
            let (event, payload) = annotation
                .text
                .split_once(".")
                .unwrap_or((&annotation.text, ""));

            clip.annotations.push(Annotation {
                time: Duration::from_secs_f32(annotation.time),
                event: event.to_owned(),
                payload: payload.to_owned(),
            });
        }
    }
}
