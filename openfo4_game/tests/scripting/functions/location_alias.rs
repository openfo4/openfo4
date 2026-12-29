use openfo4_esp::records::{Location, Quest, QuestAliasFlags, QuestLocationAlias};
use openfo4_game::systems::scripting::invocations::Value;
use openfo4_game::systems::scripting::loader::AliasKey;

use crate::runner::{DefaultExt, TestRunner};

#[test]
fn location_alias_get_location() {
    let mut builder = TestRunner::builder();

    let location = builder.add_record(Location::default());
    let quest_id = builder.add_record(Quest::default_with(|quest| {
        let mut alias = QuestLocationAlias::default();
        alias.id = 1;
        alias.specific_location = Some(location.form);
        quest.aliases.locations.push(alias);
    }));

    let mut runner = builder.build();

    let location = runner.load(location);
    let mut quest = runner.load_with_aliases(quest_id);
    let alias = quest
        .aliases
        .remove(&AliasKey {
            accessor: quest_id,
            owner: quest_id,
            id: 1,
        })
        .unwrap();
    let quest = quest.object;

    runner.call_assert(&alias, "GetLocation", [], Value::Null);

    // Start the quest to fill aliases.
    runner.call(&quest, "Start", []);

    let location = runner.script(&location, "Location");
    runner.call_assert(&alias, "GetLocation", [], location);

    // Stopping the quest will clear aliases.
    runner.call(&quest, "Stop", []);
    runner.call_assert(&alias, "GetLocation", [], Value::Null);
}

#[test]
fn location_alias_clear() {
    let mut builder = TestRunner::builder();

    let location = builder.add_record(Location::default());
    let quest_id = builder.add_record(Quest::default_with(|quest| {
        let mut alias = QuestLocationAlias::default();
        alias.id = 1;
        alias.specific_location = Some(location.form);
        alias.flags |= QuestAliasFlags::OPTIONAL;
        quest.aliases.locations.push(alias);
    }));

    let mut runner = builder.build();

    let location = runner.load(location);
    let mut quest = runner.load_with_aliases(quest_id);
    let alias = quest
        .aliases
        .remove(&AliasKey {
            accessor: quest_id,
            owner: quest_id,
            id: 1,
        })
        .unwrap();
    let quest = quest.object;

    runner.call(&quest, "Start", []);

    let location = runner.script(&location, "Location");
    runner.call_assert(&alias, "GetLocation", [], location);

    runner.call(&alias, "Clear", []);
    runner.call_assert(&alias, "GetLocation", [], Value::Null);
}

#[test]
fn location_alias_clear_non_optional() {
    let mut builder = TestRunner::builder();

    let location = builder.add_record(Location::default());
    let quest_id = builder.add_record(Quest::default_with(|quest| {
        let mut alias = QuestLocationAlias::default();
        alias.id = 1;
        alias.specific_location = Some(location.form);
        quest.aliases.locations.push(alias);
    }));

    let mut runner = builder.build();

    let location = runner.load(location);
    let mut quest = runner.load_with_aliases(quest_id);
    let alias = quest
        .aliases
        .remove(&AliasKey {
            accessor: quest_id,
            owner: quest_id,
            id: 1,
        })
        .unwrap();
    let quest = quest.object;

    runner.call(&quest, "Start", []);

    let location = runner.script(&location, "Location");
    runner.call_assert(&alias, "GetLocation", [], location.clone());

    runner.call_fallible(&alias, "Clear", []);
    runner.call_assert(&alias, "GetLocation", [], location);
}

#[test]
fn location_alias_force_location_to() {
    let mut builder = TestRunner::builder();

    let location = builder.add_record(Location::default());
    let quest_id = builder.add_record(Quest::default_with(|quest| {
        let mut alias = QuestLocationAlias::default();
        alias.id = 1;
        alias.flags |= QuestAliasFlags::OPTIONAL;
        quest.aliases.locations.push(alias);
    }));

    let mut runner = builder.build();

    let location = runner.load(location);
    let mut quest = runner.load_with_aliases(quest_id);
    let alias = quest
        .aliases
        .remove(&AliasKey {
            accessor: quest_id,
            owner: quest_id,
            id: 1,
        })
        .unwrap();
    let quest = quest.object;

    runner.call(&quest, "Start", []);

    let location = runner.script(&location, "Location");

    runner.call_assert(&alias, "GetLocation", [], Value::Null);
    runner.call(&alias, "ForceLocationTo", [Value::Object(location.clone())]);
    runner.call_assert(&alias, "GetLocation", [], location);
}
