use openfo4_esp::SubField;
use openfo4_esp::records::misc_object::MiscObject;
use openfo4_esp::records::{PlacedObject, Quest, QuestAliasExternalAlias, QuestReferenceAlias};
use openfo4_game::systems::scripting::invocations::Value;
use openfo4_game::systems::scripting::loader::AliasKey;

use crate::runner::{DefaultExt, TestRunner};

#[test]
fn quest_alias_out_of_order_depenencies() {
    let mut builder = TestRunner::builder();

    let item = builder.add_record(MiscObject::default());
    let ref1 = builder.add_reference_record(PlacedObject::default_with(|obj| {
        obj.base_object = item.form;
    }));
    let quest = builder.add_record_with(|id| {
        Quest::default_with(|quest| {
            quest
                .aliases
                .references
                .push(QuestReferenceAlias::default_with(|alias| {
                    alias.id = 2;
                    alias.external_alias_reference = Some(SubField(QuestAliasExternalAlias {
                        quest: id.form,
                        alias: 1,
                    }));
                }));
            quest
                .aliases
                .references
                .push(QuestReferenceAlias::default_with(|alias| {
                    alias.id = 1;
                    alias.forced_reference = Some(ref1.form);
                }));
        })
    });

    let mut runner = builder.build();

    let mut res = runner.load_with_aliases(quest);
    let alias1 = res
        .aliases
        .remove(&AliasKey {
            accessor: quest,
            owner: quest,
            id: 1,
        })
        .unwrap();
    let alias2 = res
        .aliases
        .remove(&AliasKey {
            accessor: quest,
            owner: quest,
            id: 2,
        })
        .unwrap();

    let quest = res.object;

    let ref1 = runner.load(ref1);
    let ref1 = runner.script(&ref1, "ObjectReference");

    runner.call(&quest, "Start", []);
    runner.call_assert(&alias1, "GetReference", [], ref1.clone());
    runner.call_assert(&alias2, "GetReference", [], ref1);
}

#[test]
fn quest_alias_external_from_running_quest() {
    let mut builder = TestRunner::builder();

    let item = builder.add_record(MiscObject::default());
    let ref1 = builder.add_reference_record(PlacedObject::default_with(|obj| {
        obj.base_object = item.form;
    }));
    let ref2 = builder.add_reference_record(PlacedObject::default_with(|obj| {
        obj.base_object = item.form;
    }));

    let quest1 = builder.add_record(Quest::default_with(|quest| {
        quest
            .aliases
            .references
            .push(QuestReferenceAlias::default_with(|alias| {
                alias.id = 1;
                alias.forced_reference = Some(ref1.form);
            }));
    }));
    let quest2 = builder.add_record(Quest::default_with(|quest| {
        quest
            .aliases
            .references
            .push(QuestReferenceAlias::default_with(|alias| {
                alias.id = 2;
                alias.external_alias_reference = Some(SubField(QuestAliasExternalAlias {
                    quest: quest1.form,
                    alias: 1,
                }));
            }));
    }));

    let mut runner = builder.build();

    let mut res = runner.load_with_aliases(quest1);
    let alias1 = res
        .aliases
        .remove(&AliasKey {
            accessor: quest1,
            owner: quest1,
            id: 1,
        })
        .unwrap();
    let quest1 = res.object;

    let mut res = runner.load_with_aliases(quest2);
    let alias2 = res
        .aliases
        .remove(&AliasKey {
            accessor: quest2,
            owner: quest2,
            id: 2,
        })
        .unwrap();
    let quest2 = res.object;

    let ref2 = runner.load(ref2);
    let ref2 = runner.script(&ref2, "ObjectReference");

    runner.call(&quest1, "Start", []);
    runner.call(&alias1, "ForceRefTo", [Value::Object(ref2.clone())]);

    runner.call(&quest2, "Start", []);
    runner.call_assert(&alias2, "GetReference", [], ref2);
}
