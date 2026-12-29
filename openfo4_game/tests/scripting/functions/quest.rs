use openfo4_esp::records::{Quest, QuestObjective, QuestStage};
use openfo4_game::systems::scripting::invocations::Value;

use crate::runner::{DefaultExt, TestRunner};

#[test]
fn quest_start_twice() {
    let mut builder = TestRunner::builder();

    let id = builder.add_record(Quest::default());

    let mut runner = builder.build();
    let quest = runner.load(id);

    runner.call_assert(&quest, "Start", [], true);
    runner.call_assert(&quest, "IsRunning", [], true);

    runner.call_assert(&quest, "Start", [], true);
    runner.call_assert(&quest, "IsRunning", [], true);
}

#[test]
fn quest_start_and_stop() {
    let mut builder = TestRunner::builder();

    let id = builder.add_record(Quest::default());

    let mut runner = builder.build();
    let quest = runner.load(id);

    runner.call_assert(&quest, "IsRunning", [], false);
    runner.call_assert(&quest, "Start", [], true);
    runner.call_assert(&quest, "IsRunning", [], true);
    runner.call(&quest, "Stop", []);
    runner.call_assert(&quest, "IsRunning", [], false);
}

#[test]
fn quest_set_stage_starting() {
    let mut builder = TestRunner::builder();

    let id = builder.add_record(Quest::default_with(|quest| {
        let mut stage = QuestStage::default();
        stage.index.stage_index = 20;
        quest.stages.push(stage);
    }));

    let mut runner = builder.build();
    let quest = runner.load(id);

    runner.call_assert(&quest, "SetCurrentStageID", [Value::Int(20)], true);
    runner.call_assert(&quest, "IsRunning", [], true);
    runner.call_assert(&quest, "GetCurrentStageID", [], 20);
}

#[test]
fn quest_set_stage_invalid() {
    let mut builder = TestRunner::builder();

    let id = builder.add_record(Quest::default());

    let mut runner = builder.build();
    let quest = runner.load(id);

    runner.call_assert(&quest, "SetCurrentStageID", [Value::Int(10)], false);
}

#[test]
fn quest_has_objective() {
    let mut builder = TestRunner::builder();

    let quest = builder.add_record(Quest::default_with(|quest| {
        quest.objectives.push(QuestObjective::default_with(|obj| {
            obj.objective_index = 1;
        }));
    }));

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "HasObjective", [Value::Int(0)], false);
    runner.call_assert(&quest, "HasObjective", [Value::Int(1)], true);
}

#[test]
fn quest_set_objective_displayed() {
    let mut builder = TestRunner::builder();

    let quest = builder.add_record(Quest::default_with(|quest| {
        quest.objectives.push(QuestObjective::default_with(|obj| {
            obj.objective_index = 1;
        }));
    }));

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "IsObjectiveDisplayed", [Value::Int(1)], false);
    runner.call(
        &quest,
        "SetObjectiveDisplayed",
        [Value::Int(1), Value::Bool(true), Value::Bool(false)],
    );
    runner.call_assert(&quest, "IsObjectiveDisplayed", [Value::Int(1)], true);
    runner.call(
        &quest,
        "SetObjectiveDisplayed",
        [Value::Int(1), Value::Bool(false), Value::Bool(false)],
    );
    runner.call_assert(&quest, "IsObjectiveDisplayed", [Value::Int(1)], false);
}

#[test]
fn quest_set_objective_displayed_invalid() {
    let mut builder = TestRunner::builder();
    let quest = builder.add_record(Quest::default());

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "IsObjectiveDisplayed", [Value::Int(0)], false);
    runner.call(
        &quest,
        "SetObjectiveDisplayed",
        [Value::Int(0), Value::Bool(true), Value::Bool(false)],
    );
    runner.call_assert(&quest, "IsObjectiveDisplayed", [Value::Int(0)], false);
}

#[test]
fn quest_set_objective_completed() {
    let mut builder = TestRunner::builder();

    let quest = builder.add_record(Quest::default_with(|quest| {
        quest.objectives.push(QuestObjective::default_with(|obj| {
            obj.objective_index = 1;
        }));
    }));

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(1)], false);
    runner.call(
        &quest,
        "SetObjectiveCompleted",
        [Value::Int(1), Value::Bool(true)],
    );
    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(1)], true);
    runner.call(
        &quest,
        "SetObjectiveCompleted",
        [Value::Int(1), Value::Bool(false)],
    );
    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(1)], false);
}

#[test]
fn quest_set_objective_completed_invalid() {
    let mut builder = TestRunner::builder();
    let quest = builder.add_record(Quest::default());

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(0)], false);
    runner.call(
        &quest,
        "SetObjectiveCompleted",
        [Value::Int(0), Value::Bool(true)],
    );
    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(0)], false);
}

#[test]
fn quest_set_objective_failed() {
    let mut builder = TestRunner::builder();

    let quest = builder.add_record(Quest::default_with(|quest| {
        quest.objectives.push(QuestObjective::default_with(|obj| {
            obj.objective_index = 1;
        }));
    }));

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(1)], false);
    runner.call(
        &quest,
        "SetObjectiveFailed",
        [Value::Int(1), Value::Bool(true)],
    );
    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(1)], true);
    runner.call(
        &quest,
        "SetObjectiveFailed",
        [Value::Int(1), Value::Bool(false)],
    );
    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(1)], false);
}

#[test]
fn quest_set_objective_failed_invalid() {
    let mut builder = TestRunner::builder();
    let quest = builder.add_record(Quest::default());

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(0)], false);
    runner.call(
        &quest,
        "SetObjectiveFailed",
        [Value::Int(0), Value::Bool(true)],
    );
    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(0)], false);
}

#[test]
fn quest_complete_all_objectives() {
    let mut builder = TestRunner::builder();
    let quest = builder.add_record(Quest::default_with(|quest| {
        quest.objectives.push(QuestObjective::default_with(|obj| {
            obj.objective_index = 1;
        }));
        quest.objectives.push(QuestObjective::default_with(|obj| {
            obj.objective_index = 2;
        }));
    }));

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(1)], false);
    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(2)], false);
    runner.call(&quest, "CompleteAllObjectives", []);
    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(1)], true);
    runner.call_assert(&quest, "IsObjectiveCompleted", [Value::Int(2)], true);
}

#[test]
fn quest_fail_all_objectives() {
    let mut builder = TestRunner::builder();
    let quest = builder.add_record(Quest::default_with(|quest| {
        quest.objectives.push(QuestObjective::default_with(|obj| {
            obj.objective_index = 1;
        }));
        quest.objectives.push(QuestObjective::default_with(|obj| {
            obj.objective_index = 2;
        }));
    }));

    let mut runner = builder.build();
    let quest = runner.load(quest);

    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(1)], false);
    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(2)], false);
    runner.call(&quest, "FailAllObjectives", []);
    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(1)], true);
    runner.call_assert(&quest, "IsObjectiveFailed", [Value::Int(2)], true);
}
