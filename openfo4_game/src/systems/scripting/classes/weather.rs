use std::sync::atomic::Ordering;

use openfo4_script::engine::Engine;
use openfo4_script::runtime::{Caller, Error};

use crate::systems::global::WeatherEvent;
use crate::systems::scripting::EngineExt;
use crate::systems::scripting::classes::Object;
use crate::systems::scripting::state::State;

#[rustfmt::skip]
pub fn register(engine: &mut Engine) {
    engine.register_if_exists("Weather", "EnableAmbientParticles", enable_ambient_particles);
    engine.register_if_exists("Weather", "FindWeather", find_weather);
    engine.register_if_exists("Weather", "ForceActive", force_active);
    engine.register_if_exists("Weather", "GetClassification", get_classification);
    engine.register_if_exists("Weather", "GetCurrentWeather", get_current_weather);
    engine.register_if_exists("Weather", "GetCurrentWeatherTransition", get_current_weather_transition);
    engine.register_if_exists("Weather", "GetOutgoingWeather", get_outgoing_weather);
    engine.register_if_exists("Weather", "GetSkyMode", get_sky_mode);
    engine.register_if_exists("Weather", "ReleaseOverride", release_override);
    engine.register_if_exists("Weather", "SetActive", set_active);
}

/// `EnableAmbientParticles`
///
/// ```text
/// Function EnableAmbientParticles(bool abEnable) native global
/// ```
fn enable_ambient_particles(_caller: Caller<'_, State>, _ab_enable: bool) -> Result<(), Error> {
    todo!()
}

/// `FindWeather`
///
/// ```text
/// Weather Function FindWeather(int auiType) native global
/// ```
fn find_weather(_caller: Caller<'_, State>, _aui_type: i32) -> Result<Object, Error> {
    todo!()
}

/// `ForceActive`
///
/// ```text
/// Function ForceActive(bool abOverride=false) native
/// ```
fn force_active(caller: Caller<'_, State>, self_ptr: Object, override_: bool) {
    let id = caller.data().record(self_ptr);

    let state = &caller.data().globals.weather;
    if override_ {
        state.fixed.store(true, Ordering::Relaxed);
    }

    state
        .events
        .push(WeatherEvent::SetWeather { id, instant: true });
}

/// `GetClassification`
///
/// ```text
/// int Function GetClassification() native
/// ```
fn get_classification(caller: Caller<'_, State>, self_ptr: Object) -> i32 {
    let weather = caller.data().objects.get_by_addr(self_ptr).unwrap();
    weather.data().weather().unwrap().class as i32
}

/// `GetCurrentWeather`
///
/// ```text
/// Weather Function GetCurrentWeather() native global
/// ```
async fn get_current_weather(caller: Caller<'_, State>) -> Result<Object, Error> {
    let id = { *caller.data().globals.weather.active.lock() };
    let Some(id) = id else {
        return Ok(Object::NULL);
    };

    let script = caller
        .data()
        .get_or_create_record_class(id, "Weather")
        .await?;
    Ok(script.get().object.addr())
}

/// `GetCurrentWeatherTransition`
///
/// ```text
/// float Function GetCurrentWeatherTransition() native global
/// ```
fn get_current_weather_transition(caller: Caller<'_, State>) -> f32 {
    let transition = { *caller.data().globals.weather.transition.lock() };
    // Returns 1.0 if no transition is active.
    transition.map(|trans| trans.progress).unwrap_or(1.0)
}

/// `GetOutgoingWeather`
///
/// ```text
/// Weather Function GetOutgoingWeather() native global
/// ```
async fn get_outgoing_weather(caller: Caller<'_, State>) -> Result<Object, Error> {
    let transition = { *caller.data().globals.weather.transition.lock() };
    let Some(transition) = transition else {
        return Ok(Object::NULL);
    };

    let script = caller
        .data()
        .get_or_create_record_class(transition.outgoing_weather, "Weather")
        .await?;
    Ok(script.get().object.addr())
}

/// `GetSkyMode`
///
/// ```text
/// int Function GetSkyMode() native global
/// ```
fn get_sky_mode(_caller: Caller<'_, State>) -> Result<i32, Error> {
    todo!()
}

/// `ReleaseOverride`
///
/// ```text
/// Function ReleaseOverride() native global
/// ```
fn release_override(caller: Caller<'_, State>) {
    caller
        .data()
        .globals
        .weather
        .fixed
        .store(false, Ordering::Relaxed);
}

/// `SetActive`
///
/// ```text
/// Function SetActive(bool abOverride=false, bool abAccelerate=false) native
/// ```
fn set_active(caller: Caller<'_, State>, self_ptr: Object, override_: bool, _accelerate: bool) {
    let id = caller.data().record(self_ptr);

    let state = &caller.data().globals.weather;
    if override_ {
        state.fixed.store(true, Ordering::Relaxed);
    }

    state
        .events
        .push(WeatherEvent::SetWeather { id, instant: false });
}
