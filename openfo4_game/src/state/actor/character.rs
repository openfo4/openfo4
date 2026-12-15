use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use glam::Vec3;
use openfo4_animation::skeleton::BoneId;
use openfo4_animation::{BoneMap, Value};
use openfo4_asset::AssetLoader;
use openfo4_common::components::{Axis, Transform};
use openfo4_core::ecs::{Entity, World};
use openfo4_core::hierarchy::Children;
use openfo4_core::path::{DataPath, DataPathBuf};
use openfo4_esp::records::Race;
use openfo4_hkx::behavior::VariableType;
use openfo4_hkx::character::CharacterData;
use openfo4_hkx::{HkObject, HkxFile};
use openfo4_physics::components::{Capsule, ColliderShape};
use thiserror::Error;

use crate::assets;
use crate::assets::data_file::DataFile;
use crate::assets::nif::NIF_TO_METERS;
use crate::state::actor::skeleton::{ActorSkeleton, SkeletonConfig};
use crate::state::hardcoded::{FIRST_PERSON_DIR, FIRST_PERSON_PROJECT_FILE_SUFFIX};
use crate::state::npc::BodyPartBone;

#[derive(Clone, Debug)]
pub struct SkinInstance {
    pub entity: Entity,
    pub bones: Vec<BoneId>,
}

#[derive(Clone, Debug)]
pub enum Error {
    NoNifSkeleton,
    NoHkxProject,
    NoProjectData,
    NoCharacterFilenames,
}

pub async fn load_character(
    race: &Race,
    female: bool,
    loader: &AssetLoader,
) -> Result<ActorCharacter, Error> {
    let nif_skeleton;
    let hkx_project;

    if female {
        nif_skeleton = race
            .female_skeletal_model
            .as_ref()
            .ok_or(Error::NoNifSkeleton)?;

        hkx_project = race
            .behavior_graph
            .as_ref()
            .map(|g| g.0.female.as_ref())
            .flatten()
            .ok_or(Error::NoHkxProject)?;
    } else {
        nif_skeleton = race
            .male_skeletal_model
            .as_ref()
            .ok_or(Error::NoNifSkeleton)?;

        hkx_project = race
            .behavior_graph
            .as_ref()
            .map(|g| g.0.male.as_ref())
            .flatten()
            .ok_or(Error::NoHkxProject)?;
    };

    let nif_skeleton = DataPathBuf::new(nif_skeleton.0.path.as_ref().unwrap());
    let hkx_project = DataPathBuf::new(hkx_project.0.model.as_ref().ok_or(Error::NoHkxProject)?);

    let skeleton = ActorSkeleton::load(
        loader,
        SkeletonConfig {
            nif_skeleton: &nif_skeleton,
            hkx_project: &hkx_project,
        },
    )
    .await;

    let mut project_path = hkx_project.to_owned();
    project_path.push_front("meshes");

    let project = Project::load(loader, &project_path).await.unwrap();
    let character_path = project.character_path.ok_or(Error::NoCharacterFilenames)?;

    let mut character = Character::load(loader, &character_path).await;

    let height = character.controller_capsule_height / NIF_TO_METERS;
    let radius = character.controller_capsule_radius / NIF_TO_METERS;

    let controller_offset = Transform {
        translation: Vec3::new(0.0, 0.0, height / 2.0),
        ..Default::default()
    };

    let controller_shape = ColliderShape::Capsule(Capsule {
        axis: Axis::Z,
        // It seems that the height already includes the radius
        // at the top and bottom hemispheres.
        half_height: (height - radius) / 2.0,
        radius: radius / 2.0,
    });

    let root_path = project_path.parent().unwrap();
    let behavior_path = root_path.join(&*character.behavior_filename);

    let name = root_path.file_name().unwrap();

    // The first person project will be at `_1stperson/NAME_firstpersonbase.hkx` where
    // `NAME` is name of the directory that the non-first person project is.
    // For example: `meshes/actors/character/_1stperson/character_firstpersonbase.hkx`.
    let filename = format!("{}{}", name, FIRST_PERSON_PROJECT_FILE_SUFFIX);
    let fps_project_path = root_path.join(FIRST_PERSON_DIR).join(&*filename);

    let mut first_person_bonemap = None;
    match Project::load(loader, &fps_project_path).await {
        Ok(proj) => {
            if let Some(path) = proj.character_path {
                let char = Character::load(loader, &path).await;
                character.props.extend(char.props);

                let fps_root = fps_project_path.parent().unwrap();
                let mut skeleton_path = fps_root.join(&*char.skeleton_filename);
                skeleton_path.set_extension("hkx");

                let fps_skeleton = loader
                    .load::<DataFile<HkxFile>, _>(&skeleton_path)
                    .await
                    .unwrap();
                for obj in fps_skeleton.iter() {
                    if let HkObject::Skeleton(obj) = obj
                        && obj.name == "Root"
                    {
                        let mut bonemap = BoneMap::new();

                        for (index, bone) in obj.bones.iter().enumerate() {
                            let Some(bone) = skeleton
                                .skeleton
                                .bones()
                                .iter()
                                .find(|b| b.name.to_lowercase() == bone.name.to_lowercase())
                            else {
                                continue;
                            };

                            bonemap.insert(index, bone.id);
                        }

                        first_person_bonemap = Some(bonemap);
                    }
                }
            }
        }
        Err(ProjectError::Io(assets::Error::NotFound)) => {}
        Err(err) => {
            todo!("{}", err);
        }
    }

    Ok(ActorCharacter {
        first_person_bonemap: Arc::new(
            first_person_bonemap.unwrap_or_else(|| skeleton.bonemap.clone()),
        ),
        third_person_bonemap: Arc::new(skeleton.bonemap.clone()),
        behavior_filename: behavior_path,
        skeleton,
        controller_offset,
        controller_shape,
        props: character.props,
        root_path: root_path.to_owned(),
        body_parts: Vec::new(),
    })
}

fn extract_character_properties(
    file: &HkxFile,
    char: &CharacterData,
    path: &DataPath,
) -> HashMap<String, Value> {
    let vals = char.character_property_values.as_ref().unwrap();

    let names = char.string_data.character_property_names.iter();
    let infos = char.character_property_infos.iter();
    let words = char
        .character_property_values
        .as_ref()
        .unwrap()
        .word_variable_values
        .iter();

    let mut props = HashMap::new();

    for ((name, info), data) in names.zip(infos).zip(words) {
        let value = match info.type_ {
            VariableType::Invalid => Value::None,
            VariableType::Bool => Value::Bool(data.value == 0),
            VariableType::Int16 => Value::I16(data.value as i16),
            VariableType::Int32 => Value::I32(data.value),
            VariableType::Real => Value::F32(f32::from_bits(data.value as u32)),
            VariableType::Pointer => {
                let ptr = &vals.variant_variable_values[data.value as usize];

                match file.get(ptr.unwrap()) {
                    Some(HkObject::BoneWeightArray(weights)) => {
                        Value::BoneWeights(weights.bone_weights.to_vec())
                    }
                    Some(object) => {
                        tracing::warn!(
                            "unknown character pointer property {:?} in {}; ignoring",
                            object,
                            path,
                        );

                        continue;
                    }
                    None => todo!(),
                }
            }
            _ => todo!(),
        };

        props.insert(name.clone(), value);
    }

    props
}

#[derive(Clone, Debug)]
pub struct ActorCharacter {
    pub behavior_filename: DataPathBuf,
    pub controller_offset: Transform,
    pub controller_shape: ColliderShape,
    pub props: HashMap<String, Value>,
    pub root_path: DataPathBuf,
    pub body_parts: Vec<BodyPartBoneProps>,
    pub skeleton: ActorSkeleton,
    pub third_person_bonemap: Arc<BoneMap>,
    pub first_person_bonemap: Arc<BoneMap>,
}

impl ActorCharacter {
    pub fn instantiate(&self, root: Entity, world: &mut World) {
        let (skeleton, anchors) = self.skeleton.instantiate(root, world);

        let body_parts = self.build_body_parts(root);

        for bone in skeleton.skeleton.bones() {
            let Some(body_part) = body_parts.get(&bone.id) else {
                continue;
            };

            let Some(anchor) = anchors.0.values().find(|b| b.bone == bone.id) else {
                continue;
            };

            // A bone tagged body part must include all recursive
            // children since colliders may be children.
            // We skip children entities that are other bones.
            let mut queue = VecDeque::from(vec![anchor.entity]);

            while let Some(entity) = queue.pop_front() {
                world.insert_one(entity, *body_part).unwrap();

                if let Ok(children) = world.get::<&Children>(entity) {
                    queue.extend(&children.0);
                }
            }
        }

        world.insert(root, (skeleton, anchors)).unwrap();
    }

    /// Returns the body parts for each bone.
    fn build_body_parts(&self, actor: Entity) -> HashMap<BoneId, BodyPartBone> {
        let mut body_parts = HashMap::new();
        for body_part in &self.body_parts {
            let mut bones = Vec::new();

            let Some(root_bone) = self
                .skeleton
                .skeleton
                .bones()
                .iter()
                .find(|bone| bone.name.to_lowercase() == body_part.start_bone.to_lowercase())
            else {
                continue;
            };

            let mut queue = VecDeque::new();
            queue.push_back(root_bone);

            while let Some(bone) = queue.pop_front() {
                bones.push(bone.id);

                for children in &bone.children {
                    let b = &self.skeleton.skeleton.bones()[children.0];

                    if !self
                        .body_parts
                        .iter()
                        .any(|v| v.start_bone.to_lowercase() == b.name.to_lowercase())
                    {
                        queue.push_back(b);
                    }
                }
            }

            for bone in bones {
                body_parts.insert(
                    bone,
                    BodyPartBone {
                        actor,
                        id: body_part.id,
                    },
                );
            }
        }

        body_parts
    }
}

#[derive(Clone, Debug)]
pub struct BodyPartBoneProps {
    pub id: u32,
    pub start_bone: String,
}

/// A hkx project file.
#[derive(Clone, Debug)]
struct Project {
    character_path: Option<DataPathBuf>,
}

impl Project {
    pub async fn load(loader: &AssetLoader, path: &DataPath) -> Result<Self, ProjectError> {
        let project = loader
            .load::<DataFile<HkxFile>, _>(path)
            .await
            .map_err(ProjectError::Io)?;

        let data = project
            .iter()
            .find_map(|data| match data {
                HkObject::ProjectData(data) => Some(data),
                _ => None,
            })
            .ok_or(ProjectError::NoProjectData)?;

        let root = path.parent().unwrap();
        let character_path = match data.string_data.character_filenames.first() {
            Some(filename) => Some(root.join(&**filename)),
            None => None,
        };

        Ok(Self { character_path })
    }
}

#[derive(Debug, Error)]
enum ProjectError {
    #[error("{0}")]
    Io(assets::Error),
    #[error("file has no project data")]
    NoProjectData,
}

/// A hkx character file.
#[derive(Clone, Debug)]
struct Character {
    props: HashMap<String, Value>,
    controller_capsule_height: f32,
    controller_capsule_radius: f32,
    behavior_filename: String,
    skeleton_filename: String,
}

impl Character {
    pub async fn load(loader: &AssetLoader, path: &DataPath) -> Self {
        let file = loader.load::<DataFile<HkxFile>, _>(path).await.unwrap();

        let data = file
            .iter()
            .find_map(|obj| match obj {
                HkObject::CharacterData(data) => Some(data),
                _ => None,
            })
            .unwrap();

        let props = extract_character_properties(&file, data, path);

        let controller = &data.character_controller_setup.rigid_body_setup;
        let controller_capsule_height = controller.shape_setup.capsule_height;
        let controller_capsule_radius = controller.shape_setup.capsule_radius;

        Self {
            props,
            controller_capsule_height,
            controller_capsule_radius,
            behavior_filename: data.string_data.behavior_filename.clone(),
            skeleton_filename: data.string_data.rig_name.clone(),
        }
    }
}
