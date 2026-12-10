use std::pin::pin;

use futures::{FutureExt, select};
use futures_lite::future::block_on;
use glam::Vec3;
use openfo4_common::assert_approx_eq;
use openfo4_common::components::Transform;
use openfo4_esp::records::PlacedObject;
use openfo4_esp::records::misc_object::MiscObject;
use openfo4_game::cell::CellId;
use openfo4_game::components::NiTransform;
use openfo4_game::save::LivenessState;
use openfo4_game::state::level::loader::EntityRef;
use openfo4_game::state::level::partial::PartialEntityFlags;

use crate::runner::{DefaultExt, TestRunner};

#[test]
fn save_and_load() {
    let mut builder = TestRunner::builder();

    let item = builder.add_record(MiscObject::default());
    let refr = builder.add_reference_record(PlacedObject::default_with(|refr| {
        refr.base_object = item.form;
    }));

    let mut runner = builder.build();

    {
        let loader = runner.game.level.loader().clone();
        let entity = block_on(async {
            let mut fut = pin!(loader.load(refr, PartialEntityFlags::NONE).fuse());
            loop {
                select! {
                    entity = &mut fut => {
                        break entity;
                    }
                    _ = runner.game.update().fuse() => {}
                }
            }
        })
        .unwrap();

        let transform = Transform::from_translation(Vec3::new(1.0, 2.0, 3.0));
        runner
            .game
            .world
            .insert_one(entity.entity(), transform)
            .unwrap();

        block_on(runner.game.save());
    }

    // Drop entity and update once for the game to remove the entity
    // from the simulation.
    block_on(runner.game.update());

    {
        let loader = runner.game.level.loader().clone();
        let entity = block_on(async {
            let mut fut = pin!(loader.load(refr, PartialEntityFlags::NONE).fuse());
            loop {
                select! {
                    entity = &mut fut => {
                        break entity;
                    }
                    _ = runner.game.update().fuse() => {}
                }
            }
        })
        .unwrap();

        let transform = *runner
            .game
            .world
            .get::<&Transform>(entity.entity())
            .unwrap();
        assert_approx_eq!(transform.translation, Vec3::new(1.0, 2.0, 3.0), 0.0001);
    }
}

#[test]
fn save_sync_cell_state() {
    let mut builder = TestRunner::builder();

    let item = builder.add_record(MiscObject::default());
    let refr = builder.add_reference_record(PlacedObject::default_with(|refr| {
        refr.base_object = item.form;
    }));

    let worldspace = builder.worldspace().unwrap();
    let mut runner = builder.build();

    let loader = runner.game.level.loader().clone();
    let entity = block_on(async {
        let mut fut = pin!(loader.load(refr, PartialEntityFlags::NONE).fuse());
        loop {
            select! {
                entity = &mut fut => {
                    break entity;
                }
                _ = runner.game.update().fuse() => {}
            }
        }
    })
    .unwrap();

    let origin = CellId::new(0, 0);

    {
        let transform = NiTransform::from_translation(Vec3::new(20_000.0, -10_000.0, 0.0));
        let cell = CellId::from(transform);
        set_transform(&mut runner, &entity, transform);
        let transform = Transform::from(transform);

        block_on(runner.game.save());

        let storage = runner.db.storage.read();
        let id = storage.by_record.get(&refr).unwrap();
        let object = storage.objects.get(id).unwrap();

        assert_eq!(object.record, Some(refr));
        assert_eq!(object.worldspace, worldspace);
        assert_eq!(object.cell, cell);
        assert_eq!(object.transform, Some(transform));

        let state = storage.cells.get(&(worldspace, origin)).unwrap();
        assert_eq!(state.liveness.get(&refr), Some(&LivenessState::Displaced));
    }

    {
        let transform = NiTransform::from_translation(Vec3::new(1.0, 0.0, 0.0));
        let cell = CellId::from(transform);
        set_transform(&mut runner, &entity, transform);
        let transform = Transform::from(transform);

        block_on(runner.game.save());

        let storage = runner.db.storage.read();
        let id = storage.by_record.get(&refr).unwrap();
        let object = storage.objects.get(id).unwrap();

        assert_eq!(object.record, Some(refr));
        assert_eq!(object.worldspace, worldspace);
        assert_eq!(object.cell, cell);
        assert_eq!(object.transform, Some(transform));

        let state = storage.cells.get(&(worldspace, origin)).unwrap();
        assert_eq!(state.liveness.get(&refr), Some(&LivenessState::Live));
    }
}

fn set_transform(runner: &mut TestRunner, entity: &EntityRef, transform: impl Into<Transform>) {
    let transform = transform.into();
    runner
        .game
        .world
        .insert_one(entity.entity(), transform)
        .unwrap();

    block_on(runner.game.update());
}
