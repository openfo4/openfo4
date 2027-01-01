pub mod actions;
pub mod actor;
pub mod anim_starter;
pub mod animation;
pub mod equipment;
pub mod esp;
pub mod globals;
pub mod hardcoded;
pub mod inputs;
pub mod level;
pub mod npc;
pub mod terrain;

use std::mem::DropGuard;
use std::pin::pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use esp::EspLoader;
use futures::{FutureExt, select_biased};
use level::Level;
use openfo4_asset::AssetLoader;
use openfo4_audio::AudioManager;
use openfo4_common::components::Transform;
use openfo4_core::ecs::{Entity, World};
use openfo4_core::events::EventBus;
use openfo4_core::record::RecordId;
use openfo4_physics::PhysicsPipeline;
use openfo4_tracing::trace_span;
use parking_lot::Mutex;

use crate::TaskPoolSet;
use crate::assets::init_asset_loader;
use crate::components::{Player, PlayerPerspective, WorldSpace};
use crate::config::Config;
use crate::interval::Interval;
use crate::loader::FileLoader;
use crate::render::{RenderState, Renderer, despawn_expired};
use crate::save::SaveDriver;
use crate::shared::SharedState;
use crate::state::anim_starter::AnimationSystem;
use crate::state::animation::{drive_animations, update_actor_animation_graphs};
use crate::state::hardcoded::PLACED_ACTOR_PLAYER_REF;
use crate::state::inputs::ActorInputEvent;
use crate::state::level::Streamer;
use crate::state::level::partial::PartialEntityFlags;
use crate::state::terrain::TerrainManager;
use crate::systems::accel::AccelerationStructure;
use crate::systems::activation::update_player_looking_at_target;
use crate::systems::ai::AiSystem;
use crate::systems::animation_sync::{bounce_animation_events, update_animation_parameters};
use crate::systems::conditions::ConditionCompiler;
use crate::systems::controller::{InputControllerMask, apply_player_movements};
use crate::systems::door::DoorSystem;
use crate::systems::equipment::EquipmentSystem;
use crate::systems::furniture::{handle_furniture_activations, start_furniture_animation_events};
use crate::systems::global::{
    Difficulty, GameRules, GameSettings, GlobalProperties, PlayTime, WeatherEvent,
};
use crate::systems::hierarchy::TransformHierarchyCache;
use crate::systems::inventory::InventorySystem;
use crate::systems::movement::apply_movement;
use crate::systems::quests::QuestManager;
use crate::systems::scripting::{Executor, ExecutorBuilder};
use crate::systems::time::{init_time, update_time};
use crate::systems::trigger_box::update_trigger_box_contacts;
use crate::systems::weapon::{
    handle_targeted_gun_fire_events, handle_weapon_draw_events, handle_weapon_fire_events,
    handle_weapon_fire_requests, handle_weapon_hit_damage, handle_weapon_reload_events,
    handle_weapon_reload_requests,
};
use crate::systems::weather::WeatherSystem;
use crate::systems::{self, PlayerControlState, combat};
use crate::time::Time;

pub const UPS: u32 = 60;

/// The main simulation structure of a game world.
pub struct GameState<R>
where
    R: Renderer,
{
    pub world: World,
    shared: Arc<SharedState>,
    pub level: Level,
    pub physics: PhysicsPipeline,
    asset_loader: AssetLoader,
    pub event_bus: EventBus,
    animation: AnimationSystem,
    interval: Interval,
    pub esp_loader: Arc<EspLoader>,
    weather: WeatherSystem,
    inventory: InventorySystem,
    pub executor: Executor,
    pub quests: QuestManager,
    pub globals: Arc<GlobalProperties>,
    pub ai: AiSystem,
    real_time_elapsed: Duration,
    transform_hierarchy_cache: TransformHierarchyCache,
    door: DoorSystem,
    audio: AudioManager,
    time: Time,
    pool: TaskPoolSet,
    db: Arc<dyn SaveDriver>,
    terrain: TerrainManager,
    render: RenderState<R>,
    equipment: EquipmentSystem,
}

impl<R> GameState<R>
where
    R: Renderer,
{
    pub async fn new(
        shared: Arc<SharedState>,
        pool: TaskPoolSet,
        file_loader: Arc<FileLoader>,
        loader: Arc<EspLoader>,
        config: Config,
        audio: AudioManager,
        db: impl SaveDriver,
        renderer: R,
    ) -> Self {
        let db = Arc::new(db);

        let asset_loader = init_asset_loader(&file_loader, &shared.entities);

        let global_variables = globals::load_global_variables(&loader).await;
        let form_lists = globals::load_form_lists(&loader).await;
        let factions = globals::load_factions(&loader).await;
        let globals = Arc::new(GlobalProperties {
            variables: Mutex::new(global_variables),
            form_lists: Mutex::new(form_lists),
            game_rules: GameRules {
                difficulty: Difficulty::Survival,
                fast_travel_enabled: true,
            },
            factions: Mutex::new(factions),
            mods: Default::default(),
            playtime: PlayTime::default(),
            settings: GameSettings::load(&loader).await.unwrap(),
            voice_types: globals::load_voice_types(&loader).await,
            quests: Default::default(),
            actor_base: Default::default(),
            weather: Default::default(),
        });

        let executor = ExecutorBuilder::new(
            loader.clone(),
            file_loader.clone(),
            pool.deferred.clone(),
            config.scripting,
        )
        .await;

        let level = Level::new(
            loader.clone(),
            asset_loader.clone(),
            pool.deferred.clone(),
            file_loader.clone(),
            shared.clone(),
            executor.loader(),
            config.streaming,
            db.clone(),
        );

        let mut executor = executor.build(globals.clone(), level.loader().clone());

        let mut world = World::new();
        init_time(&mut world);

        world.spawn_one(AccelerationStructure::default());

        let conditions = Arc::new(ConditionCompiler::new(
            loader.clone(),
            executor.loader().clone(),
        ));

        let quests = QuestManager::new(
            pool.deferred.clone(),
            &loader,
            &mut executor,
            &level.loader(),
            conditions.clone(),
            asset_loader.clone(),
        );
        let door = DoorSystem::new(pool.deferred.clone(), level.loader().clone());

        let animation = AnimationSystem::new(&loader, &conditions).await;
        let ai = AiSystem::new(
            loader.clone(),
            conditions,
            pool.deferred.clone(),
            level.loader().clone(),
        );

        let terrain = TerrainManager::new(
            shared.entities.clone(),
            loader.clone(),
            asset_loader.clone(),
            pool.deferred.clone(),
        );

        let equipment =
            EquipmentSystem::new(loader.clone(), asset_loader.clone(), pool.deferred.clone());

        Self {
            weather: WeatherSystem::new(loader.clone(), &asset_loader, &shared).await,
            inventory: InventorySystem::new(
                pool.deferred.clone(),
                asset_loader.clone(),
                loader.clone(),
            ),
            pool,
            world,
            shared,
            level,
            physics: PhysicsPipeline::new(),
            asset_loader,
            event_bus: EventBus::new(),
            animation,
            interval: Interval::new(Duration::from_secs(1) / UPS),
            esp_loader: loader,
            executor,
            quests,
            globals,
            real_time_elapsed: Duration::ZERO,
            transform_hierarchy_cache: TransformHierarchyCache::default(),
            door,
            audio,
            time: Time::new(),
            ai,
            db,
            terrain,
            render: RenderState::new(renderer),
            equipment,
        }
    }

    pub async fn update(&mut self) {
        let _span = trace_span!("GameState::update").entered();

        self.interval.wait(Instant::now()).await;
        self.real_time_elapsed += self.interval.timestep();
        self.globals.playtime.increase(self.interval.timestep());

        self.level.update(
            &mut self.world,
            &mut self.event_bus,
            self.executor.entities(),
            &self.globals,
        );
        self.terrain.update(&mut self.world);
        self.ai.run_events(&mut self.world, &mut self.event_bus);

        update_time(&mut self.world, Duration::from_secs_f32(1.0 / UPS as f32));
        self.weather.update(
            &mut self.world,
            &self.pool.deferred,
            &self.asset_loader,
            &self.globals,
            self.interval.timestep(),
        );

        despawn_expired(&mut self.world);

        apply_player_movements(&mut self.world);
        update_trigger_box_contacts(&mut self.world, &mut self.event_bus);

        apply_movement(
            &mut self.world,
            &mut self.physics,
            &mut self.executor,
            &mut self.event_bus,
            &mut self.animation,
        );

        self.executor.update(
            &mut self.world,
            &mut self.event_bus,
            Duration::from_millis(1),
        );
        self.quests.update(
            &mut self.world,
            &mut self.event_bus,
            &mut self.executor,
            &mut self.audio,
            &self.globals,
        );

        systems::nif_animation::update_nif_animations(
            &mut self.world,
            &self.shared.entities,
            self.real_time_elapsed,
            self.interval.timestep(),
        );

        systems::lights::update_flickering_lights(&mut self.world, self.time.delta());

        self.inventory.handle_inventory_events(
            &mut self.world,
            &mut self.event_bus,
            &mut self.executor,
        );
        self.equipment
            .process_equipment_events(&mut self.world, &mut self.event_bus);

        handle_furniture_activations(&mut self.world, &mut self.event_bus);

        update_actor_animation_graphs(&mut self.world, &self.asset_loader, &self.pool.deferred);
        update_animation_parameters(&mut self.world);

        start_furniture_animation_events(
            &mut self.world,
            &mut self.event_bus,
            &self.animation,
            &mut self.executor,
        );

        drive_animations(&self.world, &mut self.event_bus, &self.pool.compute);

        bounce_animation_events(&mut self.event_bus);
        systems::attachments::sync_skeleton_anchors(&mut self.world);

        handle_weapon_fire_requests(
            &mut self.world,
            &mut self.event_bus,
            &self.animation,
            &mut self.executor,
        );
        handle_weapon_reload_requests(
            &mut self.world,
            &mut self.event_bus,
            &self.animation,
            &mut self.executor,
        );
        handle_weapon_fire_events(&mut self.world, &self.physics, &mut self.event_bus);
        handle_targeted_gun_fire_events(&mut self.world, &mut self.event_bus, &self.physics);
        handle_weapon_reload_events(&mut self.world, &mut self.event_bus);
        handle_weapon_hit_damage(&mut self.world, &mut self.event_bus, &self.globals);
        handle_weapon_draw_events(&mut self.world, &mut self.event_bus);

        combat::handle_zero_health_events(&mut self.world, &mut self.event_bus);

        self.door.update(&mut self.world, &mut self.event_bus);

        update_player_looking_at_target(&mut self.world, &self.physics);

        self.ai
            .update(&mut self.world, &mut self.event_bus, &mut self.executor);

        systems::hierarchy::compute_global_transform(
            &mut self.world,
            &mut self.transform_hierarchy_cache,
        );
        self.physics.step(&mut self.world);

        systems::nif_animation::start_nif_animation_sequences(&mut self.world, &self.event_bus);

        self.executor
            .pump_events(&mut self.world, &mut self.event_bus);

        self.render.update(&mut self.world);

        self.world.clear_trackers();
        self.event_bus.clear();
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn get_player(&self) -> Option<Entity> {
        for (entity, _) in self.world.query::<(Entity, &Player)>().iter() {
            return Some(entity);
        }

        None
    }

    pub fn renderer(&self) -> &R {
        &self.render.renderer
    }

    pub fn renderer_mut(&mut self) -> &mut R {
        &mut self.render.renderer
    }

    /// Register an input from the given `actor`.
    pub fn send_actor_input(&mut self, actor: Entity, event: ActorInputEvent) {
        systems::controller::handle_inputs(
            &mut self.world,
            &mut self.event_bus,
            &self.animation,
            &mut self.executor,
            actor,
            event,
        );

        if matches!(event, ActorInputEvent::Activate) {
            systems::activation::handle_activation_inputs(
                &mut self.world,
                &mut self.event_bus,
                &self.physics,
            );
        }
    }

    pub async fn spawn_player(&mut self, worldspace: WorldSpace, transform: Transform) -> Entity {
        let loader = self.level.loader().clone();
        let fut = loader.load(PLACED_ACTOR_PLAYER_REF, PartialEntityFlags::ALL);
        let mut fut = pin!(fut.fuse());

        let res = loop {
            select_biased! {
                res = fut => break res,
                _ = self.update().fuse() => {}
            }
        };

        let entity = res.unwrap();
        let e = entity.entity();

        self.world
            .insert(
                entity.entity(),
                (
                    Player,
                    PlayerControlState::default(),
                    Streamer,
                    InputControllerMask::default(),
                    worldspace,
                    transform,
                    DropGuard::new((), |()| panic!()),
                    PlayerPerspective::First,
                ),
            )
            .unwrap();

        // When the `EntityRef` is dropped, the player is unloaded,
        // we do not want to ever unload the player.
        core::mem::forget(entity);

        e
    }

    pub async fn save(&mut self) {
        self.level.save_all(&self.world);
        self.db.commit();
    }

    /// Forcefully set the active weather.
    ///
    /// When `instant` is `true` no transition will happen and the new weather will be set
    /// instantly. The [`RecordId`] must refer to a [`Weather`] record.
    ///
    /// [`Weather`]: openfo4_esp::Weather
    pub fn set_weather(&mut self, weather: RecordId, instant: bool) {
        self.globals.weather.events.push(WeatherEvent::SetWeather {
            id: weather,
            instant,
        });
    }
}
