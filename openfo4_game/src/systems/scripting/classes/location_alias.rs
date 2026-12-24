use openfo4_script::engine::Engine;
use openfo4_script::runtime::{Caller, Error};

use crate::systems::global::{AliasData, QuestEvent};
use crate::systems::scripting::EngineExt;
use crate::systems::scripting::classes::Object;
use crate::systems::scripting::state::State;

#[rustfmt::skip]
pub fn register(engine: &mut Engine) {
    engine.register_if_exists("LocationAlias", "Clear", clear);
    engine.register_if_exists("LocationAlias", "GetLocation", get_location);
    engine.register_if_exists("LocationAlias", "ForceLocationTo", force_location_to);
}

/// `Clear`
///
/// ```text
/// Function Clear() native
/// ```
fn clear(caller: Caller<'_, State>, self_ptr: Object) -> Result<(), Error> {
    let alias = caller.data().objects.get_by_addr(self_ptr).unwrap();
    let key = alias.data().alias().unwrap();

    let mut aliases = caller.data().globals.quests.aliases.lock();
    let alias = aliases.get_mut(key).unwrap();

    if !alias.is_optional {
        return Err(Error::msg("cannot clear non-optional alias"));
    }

    caller
        .data()
        .globals
        .quests
        .events
        .push(QuestEvent::UpdateAlias(*key));

    alias.data.clear();
    Ok(())
}

/// `GetLocation`
///
/// ```text
/// Location Function GetLocation() native
/// ```
async fn get_location(caller: Caller<'_, State>, self_ptr: Object) -> Result<Object, Error> {
    let alias = caller.data().objects.get_by_addr(self_ptr).unwrap();
    let alias = alias.data().alias().unwrap();

    let id = {
        let aliases = caller.data().globals.quests.aliases.lock();

        // The quest did not fill the alias yet.
        let Some(alias) = aliases.get(alias) else {
            return Ok(Object::NULL);
        };

        let AliasData::Location(Some(id)) = alias.data else {
            return Ok(Object::NULL);
        };

        id
    };

    let script = caller
        .data()
        .get_or_create_record_class(id, "Location")
        .await?;
    Ok(script.get().object.addr())
}

/// `ForceLocationTo`
///
/// ```text
/// Function ForceLocationTo(Location akNewLocation) native
/// ```
fn force_location_to(
    caller: Caller<'_, State>,
    self_ptr: Object,
    new_location: Object,
) -> Result<(), Error> {
    if new_location.is_null() {
        return clear(caller, self_ptr);
    }

    let new_location = caller.data().record(new_location);

    let alias = caller.data().objects.get_by_addr(self_ptr).unwrap();
    let key = alias.data().alias().unwrap();

    let mut aliases = caller.data().globals.quests.aliases.lock();
    let alias = aliases.get_mut(key).unwrap();

    alias.data = AliasData::Location(Some(new_location));

    caller
        .data()
        .globals
        .quests
        .events
        .push(QuestEvent::UpdateAlias(*key));

    Ok(())
}
