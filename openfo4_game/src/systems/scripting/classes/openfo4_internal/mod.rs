use openfo4_script::engine::Engine;
use openfo4_script::runtime::Caller;

use crate::systems::scripting::EngineExt;
use crate::systems::scripting::state::State;

#[rustfmt::skip]
pub fn register(engine: &mut Engine) {
    engine.register_if_exists("_openfo4_internal", "__GetNumericPackageData", get_numeric_package_data);
}

fn get_numeric_package_data(caller: Caller<'_, State>, index: i32) -> f32 {
    let Some(data) = caller.data().extra_data.package_data.as_ref() else {
        return 0.0;
    };

    let Ok(index) = u8::try_from(index) else {
        return 0.0;
    };

    data.lookup(index)
        .and_then(|var| data.get(var).to_f32())
        .unwrap_or_default()
}
