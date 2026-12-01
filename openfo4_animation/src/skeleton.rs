use std::collections::{HashMap, HashSet, VecDeque};
use std::range::Range;

use openfo4_common::components::Transform;
use openfo4_core::ecs::Entity;

#[derive(Clone, Debug, Default)]
pub struct Skeleton {
    bones: Vec<Bone>,
    bind_poses: Vec<Transform>,
    root_bones: Vec<usize>,
}

impl Skeleton {
    pub fn new(bones: Vec<Bone>) -> Self {
        for (index, bone) in bones.iter().enumerate() {
            assert_eq!(
                bone.index, index,
                "inconsistent bone order (this is not yet supported)"
            );
        }

        let mut parents = HashMap::new();
        let mut root_bones = Vec::new();

        for bone in &bones {
            for child in &bone.children {
                parents.insert(child, bone.index);
            }
        }

        let mut transforms = HashMap::new();
        let mut queue = VecDeque::new();

        for bone in &bones {
            if !parents.contains_key(&bone.index) {
                root_bones.push(bone.index);
                queue.push_back(bone.index);
                transforms.insert(bone.index, bone.transform);
            }
        }

        while let Some(index) = queue.pop_front() {
            let bone = &bones[index];
            let mut transform = bone.transform;

            if let Some(parent) = parents.get(&index) {
                let parent_transform = *transforms.get(parent).unwrap();
                transform = parent_transform * transform;
            }

            transforms.insert(index, transform);
            queue.extend(&bone.children);
        }

        let bind_poses: Vec<Transform> = bones
            .iter()
            .map(|bone| *transforms.get(&bone.index).unwrap())
            .collect();

        debug_assert_eq!(bones.len(), bind_poses.len());

        Self {
            bones,
            bind_poses,
            root_bones,
        }
    }

    pub fn bones(&self) -> &[Bone] {
        &self.bones
    }

    /// Returns the bind pose transformation for the given `bone`.
    pub fn bind_pose(&self, bone: usize) -> Option<Transform> {
        self.bind_poses.get(bone).copied()
    }
}

#[derive(Clone, Debug)]
pub struct Bone {
    pub index: usize,
    pub name: String,
    pub children: Vec<usize>,
    /// Transformation of the bone relative to the parent.
    pub transform: Transform,
}

#[derive(Copy, Clone, Debug)]
pub struct SkeletonMarker;

#[derive(Copy, Clone, Debug)]
pub struct BoneMarker;

#[derive(Clone, Debug)]
pub struct SkeletonInstance {
    pub skeleton: Skeleton,
    pub bones: HashMap<usize, Entity>,
    pub culled: HashSet<usize>,
    pub transforms: BoneTransformHierarchy,
}

impl SkeletonInstance {
    pub fn new(skeleton: Skeleton, bones: HashMap<usize, Entity>) -> Self {
        let transforms = BoneTransformHierarchy::new(&skeleton);

        Self {
            skeleton,
            bones,
            culled: HashSet::new(),
            transforms,
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct Culled;

#[derive(Clone, Debug, Default)]
pub struct BoneTransformHierarchy {
    // Our skeleton is a tree, i.e. each node has at most one parent.
    // When we update the local transform of a bone we need to update
    // the transform of all children recursively.
    // We can order the bones in a DFS preorder-like structure where each node
    // is always followed by its children to avoid having to allocate
    // extra memory for this step.
    bones: Box<[Range<usize>]>,
    parents: Box<[Option<usize>]>,
    local: Box<[Transform]>,
    global: Box<[Transform]>,
    updated: Vec<usize>,
}

impl BoneTransformHierarchy {
    fn new(skeleton: &Skeleton) -> Self {
        let mut bones = vec![Range { start: 0, end: 0 }; skeleton.bones.len()];
        let mut local = Vec::with_capacity(skeleton.bones.len());
        let mut global = Vec::with_capacity(skeleton.bones.len());
        let mut parents = Vec::with_capacity(skeleton.bones.len());

        let mut visited = vec![false; skeleton.bones.len()];
        let mut stack = Vec::new();

        for index in &skeleton.root_bones {
            stack.push((*index, None));
        }

        while let Some((index, parent)) = stack.pop() {
            let bone = &skeleton.bones[index];

            if visited[index] {
                let end = local.len();
                bones[bone.index].end = end;
                continue;
            }

            visited[bone.index] = true;

            let index = local.len();
            local.push(bone.transform);
            global.push(Transform::IDENTITY);
            parents.push(parent);
            bones[bone.index].start = index;

            // Visit the node again after visiting all children.
            stack.push((bone.index, parent));

            for child in &bone.children {
                stack.push((*child, Some(index)));
            }
        }

        // Set global transform for all bones.
        for index in 0..local.len() {
            match parents[index] {
                Some(parent) => global[index] = global[parent] * local[index],
                None => global[index] = local[index],
            }
        }

        Self {
            bones: bones.into_boxed_slice(),
            parents: parents.into_boxed_slice(),
            local: local.into_boxed_slice(),
            global: global.into_boxed_slice(),
            updated: Vec::new(),
        }
    }

    pub fn local(&self, bone: usize) -> Transform {
        let Range { start, end: _ } = *self.bones.get(bone).unwrap();
        self.local[start]
    }

    /// Returns the global [`Transform`] of the given `bone` relative to the skeleton root.
    pub fn global(&self, bone: usize) -> Transform {
        let Range { start, end: _ } = *self.bones.get(bone).unwrap();
        self.global[start]
    }

    pub(crate) fn set_local(&mut self, bone: usize, transform: Transform) {
        self.set_local_untracked(bone, transform);
        self.updated.push(bone);
    }

    pub fn set_local_untracked(&mut self, bone: usize, transform: Transform) {
        let Range { start, end } = *self.bones.get(bone).unwrap();
        self.local[start] = transform;

        match self.parents[start] {
            Some(parent) => self.global[start] = self.global[parent] * transform,
            None => self.global[start] = transform,
        }

        for index in start + 1..end {
            let parent = self.parents[index].unwrap();
            self.global[index] = self.global[parent] * self.local[index];
        }
    }

    pub(crate) fn drain_updated_local(&mut self) -> impl Iterator<Item = (usize, Transform)> {
        self.updated.drain(..).map(|index| {
            let Range { start, end: _ } = *self.bones.get(index).unwrap();
            let transform = self.local[start];

            (index, transform)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::range::Range;

    use glam::Vec3;
    use openfo4_common::components::Transform;

    use crate::skeleton::{Bone, BoneTransformHierarchy, Skeleton};

    fn make_bone<const N: usize>(index: usize, children: [usize; N]) -> Bone {
        Bone {
            index,
            name: "".to_owned(),
            children: children.into(),
            transform: Transform::from_translation(Vec3::new(1.0, index as f32, 0.0)),
        }
    }

    #[test]
    fn bone_transform_hierarchy() {
        let skeleton = Skeleton::new(vec![
            make_bone(0, [1, 2, 3]),
            make_bone(1, [4, 5]),
            make_bone(2, []),
            make_bone(3, [10]),
            make_bone(4, []),
            make_bone(5, [6, 7, 8]),
            make_bone(6, []),
            make_bone(7, [9]),
            make_bone(8, []),
            make_bone(9, []),
            make_bone(10, [11, 12]),
            make_bone(11, []),
            make_bone(12, []),
        ]);

        let mut hierarchy = BoneTransformHierarchy::new(&skeleton);
        assert_eq!(
            *hierarchy.bones,
            [
                Range { start: 0, end: 13 },
                Range { start: 6, end: 13 },
                Range { start: 5, end: 6 },
                Range { start: 1, end: 5 },
                Range { start: 12, end: 13 },
                Range { start: 7, end: 12 },
                Range { start: 11, end: 12 },
                Range { start: 9, end: 11 },
                Range { start: 8, end: 9 },
                Range { start: 10, end: 11 },
                Range { start: 2, end: 5 },
                Range { start: 4, end: 5 },
                Range { start: 3, end: 4 },
            ]
        );

        for index in 0..skeleton.bones.len() {
            assert_eq!(hierarchy.local(index).translation.y, index as f32);
        }

        assert_eq!(hierarchy.global(0).translation.x, 1.0);
        assert_eq!(hierarchy.global(1).translation.x, 2.0);
        assert_eq!(hierarchy.global(2).translation.x, 2.0);
        assert_eq!(hierarchy.global(3).translation.x, 2.0);
        assert_eq!(hierarchy.global(4).translation.x, 3.0);
        assert_eq!(hierarchy.global(5).translation.x, 3.0);
        assert_eq!(hierarchy.global(6).translation.x, 4.0);
        assert_eq!(hierarchy.global(7).translation.x, 4.0);
        assert_eq!(hierarchy.global(8).translation.x, 4.0);
        assert_eq!(hierarchy.global(9).translation.x, 5.0);
        assert_eq!(hierarchy.global(10).translation.x, 3.0);
        assert_eq!(hierarchy.global(11).translation.x, 4.0);
        assert_eq!(hierarchy.global(12).translation.x, 4.0);

        hierarchy.set_local(5, Transform::from_translation(Vec3::Z));
        for index in 0..skeleton.bones.len() {
            if index >= 5 && index <= 9 {
                assert_eq!(hierarchy.global(index).translation.z, 1.0);
            } else {
                assert_eq!(hierarchy.global(index).translation.z, 0.0);
            }
        }
    }
}
