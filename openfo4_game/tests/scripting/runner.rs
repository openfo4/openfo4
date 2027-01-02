use std::borrow::Borrow;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock};
use std::task::Poll;
use std::time::Instant;

use futures::FutureExt;
use futures_lite::future::block_on;
use hashbrown::HashMap;
use openfo4_audio::AudioManager;
use openfo4_audio::backend::{DefaultBackend, StubBackend};
use openfo4_common::assert_approx_eq;
use openfo4_common::components::{AmbientLight, DirectionalLight, PointLight, Transform};
use openfo4_core::ecs::Entity;
use openfo4_core::path::DataPathBuf;
use openfo4_core::record::{ModuleId, RecordId};
use openfo4_core_pipeline::entities::Entities;
use openfo4_esp::records::Cell;
use openfo4_esp::{FormId, Record, RecordChildren, RecordData, RecordHeaderFlags};
use openfo4_game::TaskPoolSet;
use openfo4_game::components::WorldSpace;
use openfo4_game::config::Config;
use openfo4_game::loader::FileLoader;
use openfo4_game::render::{RenderObject, Renderer};
use openfo4_game::save::MemorySaveDriver;
use openfo4_game::shared::SharedState;
use openfo4_game::state::GameState;
use openfo4_game::state::esp::{EspLoader, EspLoaderBuilder};
use openfo4_game::systems::scripting::invocations::{EventInvocation, ExtraData, Value};
use openfo4_game::systems::scripting::loader::{LoadResult, ScriptObject};
use openfo4_script::runtime::object::ObjectHandle;
use pscc::Compiler;

pub struct TestRunnerBuilder {
    compiler: ScriptCompiler,
    esp: StaticEspLoaderBuilder,
    cell: Option<RecordId>,
}

impl TestRunnerBuilder {
    pub fn add_record<T>(&mut self, data: T) -> RecordId
    where
        T: Into<RecordData>,
    {
        self.esp.insert(data)
    }

    pub fn add_record_with<T, F>(&mut self, f: F) -> RecordId
    where
        T: Into<RecordData>,
        F: FnOnce(RecordId) -> T,
    {
        self.esp.insert_with(f)
    }

    pub fn add_reference_record<T>(&mut self, data: T) -> RecordId
    where
        T: Into<RecordData>,
    {
        let cell = *self
            .cell
            .get_or_insert_with(|| self.esp.insert(Cell::default()));
        self.add_record_with_parent(data, cell, RecordChildren::TemporaryEntities)
    }

    pub fn add_record_with_parent<T>(
        &mut self,
        data: T,
        parent: RecordId,
        ty: RecordChildren,
    ) -> RecordId
    where
        T: Into<RecordData>,
    {
        let id = self.add_record(data);
        self.esp.parents.insert(id, parent);
        self.esp.children.entry((parent, ty)).or_default().push(id);
        id
    }

    /// Returns the the worldspace where all records added with [`add_reference_record`] will be
    /// located.
    ///
    /// If [`add_reference_record`] was never call, `None` is returned.
    ///
    /// [`add_reference_record`]: Self::add_reference_record
    pub fn worldspace(&self) -> Option<RecordId> {
        self.cell
    }

    pub fn build(self) -> TestRunner {
        let entities = Entities::dummy();
        let shared = Arc::new(SharedState { entities });
        let pool = TaskPoolSet::new_single_threaded();

        let file_loader = create_file_loader(self.compiler);
        let loader = self.esp.build();

        let audio = AudioManager::new(DefaultBackend::Stub(StubBackend));

        let db = Arc::new(MemorySaveDriver::default());

        let game = block_on(GameState::new(
            shared,
            pool,
            file_loader,
            loader,
            Config::default(),
            audio,
            db.clone(),
            StubRenderer,
        ));

        TestRunner { game, db }
    }
}

pub struct TestRunner {
    pub game: GameState<StubRenderer>,
    pub db: Arc<MemorySaveDriver>,
}

impl TestRunner {
    pub fn builder() -> TestRunnerBuilder {
        TestRunnerBuilder {
            compiler: ScriptCompiler::new(),
            esp: StaticEspLoaderBuilder::default(),
            cell: None,
        }
    }

    pub fn load(&mut self, id: RecordId) -> ScriptObject {
        self.load_with_aliases(id).object
    }

    pub fn load_with_aliases(&mut self, id: RecordId) -> LoadResult {
        block_on(self.game.executor.loader().load(id)).unwrap()
    }

    pub fn script(&mut self, object: &ScriptObject, class: &str) -> ObjectHandle {
        let scripts = self.game.executor.objects().get_by_id(object.id()).unwrap();
        scripts.get(class).unwrap().get().object.clone()
    }

    pub fn call<T, R>(&mut self, receiver: R, func: &str, args: T) -> Vec<Value>
    where
        T: Into<Vec<Value>>,
        R: Borrow<ScriptObject>,
    {
        self.call_fallible(receiver, func, args).unwrap()
    }

    /// Calls a function that may return with an error.
    ///
    /// On error `None` is returned.
    pub fn call_fallible<T, R>(&mut self, receiver: R, func: &str, args: T) -> Option<Vec<Value>>
    where
        T: Into<Vec<Value>>,
        R: Borrow<ScriptObject>,
    {
        let mut invocation = self.game.executor.invoke(EventInvocation {
            receiver: receiver.borrow().clone(),
            name: func.to_owned().into(),
            args: args.into(),
            extra: ExtraData::default(),
        });

        let start = Instant::now();

        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        loop {
            match invocation.poll_unpin(&mut cx) {
                Poll::Pending => {
                    block_on(self.game.update());
                    if start.elapsed().as_secs() > 30 {
                        panic!("{func} did not complete in 30s");
                    }
                }
                Poll::Ready(res) => return res,
            }
        }
    }

    #[track_caller]
    pub fn call_assert<T, U, R>(&mut self, receiver: R, func: &str, args: T, expect: U)
    where
        T: Into<Vec<Value>>,
        U: Into<Value>,
        R: Borrow<ScriptObject>,
    {
        let res = self.call(receiver, func, args);
        assert_eq!(
            res,
            vec![expect.into()],
            "unexpected return value in function {func}"
        );
    }

    #[track_caller]
    pub fn call_assert_approx<T, R>(&mut self, receiver: R, func: &str, args: T, expect: f32)
    where
        T: Into<Vec<Value>>,
        R: Borrow<ScriptObject>,
    {
        let res = self.call(receiver, func, args);
        if let Some(Value::Float(val)) = res.first()
            && res.len() == 1
        {
            assert_approx_eq!(*val, expect, 0.001);
            return;
        }

        assert_eq!(
            res,
            vec![expect.into()],
            "unexpected return value in function {func}"
        );
        unreachable!();
    }
}

fn create_file_loader(scripts: ScriptCompiler) -> Arc<FileLoader> {
    let mut loader = FileLoader::new::<_, Vec<PathBuf>>(vec![]);
    for (filename, module) in &scripts.modules {
        loader.add_memory(
            DataPathBuf::new(&*format!("scripts/{filename}.pex")),
            module.write(),
        );
    }

    Arc::new(loader)
}

const MODULE_ID: ModuleId = ModuleId(NonZeroU32::MIN);

#[derive(Clone, Debug, Default)]
struct StaticEspLoaderBuilder {
    records: HashMap<RecordId, Record>,
    parents: HashMap<RecordId, RecordId>,
    children: HashMap<(RecordId, RecordChildren), Vec<RecordId>>,
    next_id: u32,
}

impl StaticEspLoaderBuilder {
    pub fn insert<T>(&mut self, data: T) -> RecordId
    where
        T: Into<RecordData>,
    {
        self.insert_with(|_| data)
    }

    pub fn insert_with<T, F>(&mut self, f: F) -> RecordId
    where
        T: Into<RecordData>,
        F: FnOnce(RecordId) -> T,
    {
        let form = FormId(self.next_id + 1);
        self.next_id += 1;
        let id = RecordId::new(MODULE_ID, form);

        self.records.insert(
            id,
            Record {
                id: form,
                flags: RecordHeaderFlags::empty(),
                data: f(id).into(),
            },
        );

        id
    }

    pub fn build(self) -> Arc<EspLoader> {
        let mut builder = EspLoaderBuilder::new();
        builder.set_hardcoded(self.records);
        builder.set_hardcoded_parents(self.parents);
        builder.set_hardcoded_children(self.children);
        Arc::new(block_on(builder.finalize()))
    }
}

fn workspace_dir() -> &'static Path {
    static DIR: LazyLock<PathBuf> = LazyLock::new(|| {
        let path = Command::new(env!("CARGO"))
            .arg("locate-project")
            .arg("--workspace")
            .arg("--message-format=plain")
            .output()
            .unwrap()
            .stdout;

        let path = Path::new(std::str::from_utf8(&path).unwrap().trim());
        path.parent().unwrap().to_owned()
    });

    &*DIR
}

struct ScriptCompiler {
    modules: HashMap<String, pex::Module>,
}

impl ScriptCompiler {
    fn new() -> Self {
        let srcdir = workspace_dir().join("assets/papyrus");

        let mut compiler = Compiler::new();
        let mut files = Vec::new();

        for entry in std::fs::read_dir(srcdir).unwrap() {
            let entry = entry.unwrap();

            // Already registered by the game itself.
            if entry.file_name() == "_openfo4_internal.psc" {
                continue;
            }

            if entry.file_type().unwrap().is_file() {
                compiler.add_file_source(entry.path()).unwrap();
                files.push(entry.path());
            }
        }

        let mut modules = HashMap::new();
        for path in files {
            let module = compiler.compile_file(&path).unwrap();
            modules.insert(
                path.file_stem().unwrap().to_str().unwrap().to_owned(),
                module,
            );
        }

        Self { modules }
    }
}

pub trait DefaultExt: Default {
    fn default_with<F>(f: F) -> Self
    where
        F: FnOnce(&mut Self),
    {
        let mut value = Self::default();
        f(&mut value);
        value
    }
}

impl<T: Default> DefaultExt for T {}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct StubRenderer;

impl Renderer for StubRenderer {
    type ObjectId = ();
    type LightId = ();

    fn create_object(
        &mut self,
        _entity: Entity,
        _transform: Transform,
        _worldspace: WorldSpace,
        _object: &RenderObject,
    ) -> Self::ObjectId {
    }

    fn update_object_transform(&mut self, _id: &Self::ObjectId, _transform: Transform) {}

    fn destroy_object(&mut self, _entity: Entity, _id: Self::ObjectId) {}

    fn create_ambient_light(
        &mut self,
        _worldspace: WorldSpace,
        _light: AmbientLight,
    ) -> Self::LightId {
    }

    fn destroy_ambient_light(&mut self, _id: Self::LightId) {}

    fn create_point_light(
        &mut self,
        _transform: Transform,
        _worldspace: WorldSpace,
        _light: PointLight,
    ) -> Self::LightId {
    }

    fn destroy_point_light(&mut self, _id: Self::LightId) {}

    fn create_directional_light(
        &mut self,
        _transform: Transform,
        _worldspace: WorldSpace,
        _light: DirectionalLight,
    ) -> Self::LightId {
    }

    fn destroy_directional_light(&mut self, _id: Self::LightId) {}
}
