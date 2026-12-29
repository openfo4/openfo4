use openfo4_esp::records::faction::Faction;
use openfo4_esp::records::{Npc, NpcFactionMember, PlacedNpc};
use openfo4_game::systems::scripting::invocations::Value;

use crate::runner::{DefaultExt, TestRunner};

#[test]
fn actor_get_faction_rank() {
    let mut builder = TestRunner::builder();

    let faction1 = builder.add_record(Faction::default());
    let faction2 = builder.add_record(Faction::default());
    let npc = builder.add_record(Npc::default_with(|npc| {
        npc.factions.push(NpcFactionMember {
            faction: faction1.form,
            rank: 23,
        });
    }));

    let actor = builder.add_reference_record(PlacedNpc::default_with(|refr| {
        refr.base_npc = npc.form;
    }));

    let mut runner = builder.build();

    let faction1 = runner.load(faction1);
    let faction1 = runner.script(&faction1, "Faction");
    let faction2 = runner.load(faction2);
    let faction2 = runner.script(&faction2, "Faction");
    let actor = runner.load(actor);

    runner.call_assert(&actor, "GetFactionRank", [Value::Object(faction1)], 23);
    runner.call_assert(&actor, "GetFactionRank", [Value::Object(faction2)], -2);
    runner.call_assert(&actor, "GetFactionRank", [Value::Null], -2);
}

#[test]
fn actor_set_faction_rank() {
    let mut builder = TestRunner::builder();

    let faction1 = builder.add_record(Faction::default());
    let faction2 = builder.add_record(Faction::default());
    let npc = builder.add_record(Npc::default_with(|npc| {
        npc.factions.push(NpcFactionMember {
            faction: faction1.form,
            rank: 1,
        });
    }));

    let actor = builder.add_reference_record(PlacedNpc::default_with(|refr| {
        refr.base_npc = npc.form;
    }));

    let mut runner = builder.build();

    let faction1 = runner.load(faction1);
    let faction1 = runner.script(&faction1, "Faction");
    let faction2 = runner.load(faction2);
    let faction2 = runner.script(&faction2, "Faction");
    let actor = runner.load(actor);

    runner.call(
        &actor,
        "SetFactionRank",
        [Value::Object(faction1.clone()), Value::Int(2)],
    );
    runner.call(
        &actor,
        "SetFactionRank",
        [Value::Object(faction2.clone()), Value::Int(3)],
    );
    runner.call(&actor, "SetFactionRank", [Value::Null, Value::Int(4)]);

    runner.call_assert(&actor, "GetFactionRank", [Value::Object(faction1)], 2);
    runner.call_assert(&actor, "GetFactionRank", [Value::Object(faction2)], 3);
}

#[test]
fn actor_remove_from_faction() {
    let mut builder = TestRunner::builder();

    let faction = builder.add_record(Faction::default());
    let npc = builder.add_record(Npc::default_with(|npc| {
        npc.factions.push(NpcFactionMember {
            faction: faction.form,
            rank: 1,
        });
    }));

    let actor = builder.add_reference_record(PlacedNpc::default_with(|refr| {
        refr.base_npc = npc.form;
    }));

    let mut runner = builder.build();

    let actor = runner.load(actor);
    let faction = runner.load(faction);
    let faction = runner.script(&faction, "Faction");

    runner.call(
        &actor,
        "RemoveFromFaction",
        [Value::Object(faction.clone())],
    );
    runner.call_assert(&actor, "IsInFaction", [Value::Object(faction)], false);
    runner.call(&actor, "RemoveFromFaction", [Value::Null]);
}
