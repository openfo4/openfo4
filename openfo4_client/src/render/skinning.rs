use hashbrown::HashMap;
use openfo4_animation::skeleton::SkeletonInstance;
use openfo4_common::components::Transform;
use openfo4_core::ecs::{Entity, World};
use openfo4_core_pipeline::entities::ObjectHandle;
use openfo4_game::shared::SharedState;
use openfo4_game::systems::attachments::Attachments;
use openfo4_tracing::trace_span;

pub fn mesh_skinning(world: &World, objects: &HashMap<Entity, ObjectHandle>, shared: &SharedState) {
    let _span = trace_span!("mesh_skinning").entered();

    for (skeleton, attachments) in world
        .query::<(&SkeletonInstance, &mut Attachments)>()
        .iter()
    {
        let mut bone_transforms = HashMap::with_capacity(skeleton.skeleton.bones().len());
        for bone in skeleton.skeleton.bones() {
            let bind_pose = skeleton.skeleton.bind_pose(bone.id).unwrap();
            let transform = skeleton.transforms.global(bone.id);

            let mat = transform.compute_matrix() * bind_pose.compute_matrix().inverse();
            let transform = Transform::from_matrix(mat);
            bone_transforms.insert(bone.id, transform);
        }

        for skin in attachments.skins() {
            let Some(handle) = objects.get(&skin.entity) else {
                continue;
            };

            let mut transforms = Vec::with_capacity(skin.bones.len());
            for bone in &skin.bones {
                let transform = *bone_transforms.get(bone).unwrap();
                transforms.push(transform);
            }

            shared.entities.update_bone_transforms(handle, transforms);
        }
    }
}
