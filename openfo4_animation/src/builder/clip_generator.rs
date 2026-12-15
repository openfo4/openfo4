use std::time::Duration;

use openfo4_hkx::behavior::{ClipGenerator, PlaybackMode};

use crate::builder::{BuildNode, BuilderContext, Error, UnknownVariableName, parse_event};
use crate::nodes::clip::{Clip, ClipPlayMode};
use crate::nodes::{Node, NodeInner};
use crate::{ClipTrigger, Value, ValueExpression};

impl BuildNode for ClipGenerator {
    fn build(&self, ctx: &mut BuilderContext<'_>) -> Result<Option<Node>, Error> {
        let mut speed = ValueExpression::Const(Value::F32(self.playback_speed));
        let mut user_controlled_time_fraction =
            ValueExpression::Const(Value::F32(self.user_controlled_time_fraction));

        if let Some(set) = &self.parent.node.bindable.variable_binding_set {
            for binding in &*set.bindings {
                let variable = ctx
                    .get_variable(binding.binding_type, binding.variable_index)
                    .unwrap();

                match &*binding.member_path {
                    "playbackSpeed" => {
                        speed = ValueExpression::Variable(variable);
                    }
                    "userControlledTimeFraction" => {
                        user_controlled_time_fraction = ValueExpression::Variable(variable);
                    }
                    name => {
                        return Err(Error::UnknownVariableName(UnknownVariableName {
                            class: "hkbClipGenerator",
                            name: name.to_owned(),
                        }));
                    }
                }
            }
        }

        let mut triggers = Vec::new();
        if let Some(t) = &self.triggers {
            for trigger in &*t.triggers {
                let Some(event) = parse_event(ctx, &trigger.event) else {
                    continue;
                };

                let local_time = if trigger.relative_to_end_of_clip {
                    // The offset is from the end of the clip.
                    // If the `local_time` is > 0, then the trigger happens
                    // after the end of the clip, but such a case can never happen!
                    if trigger.local_time > 0.0 {
                        continue;
                    }

                    trigger.local_time.abs()
                } else {
                    // The offset is from the start of the clip.
                    // If the `local_time` is < 0, then the trigger happens
                    // before the end of the clip, but such a case can never happen!
                    if trigger.local_time < 0.0 {
                        continue;
                    }

                    trigger.local_time.abs()
                };

                triggers.push(ClipTrigger {
                    local_time: Duration::from_secs_f32(local_time),
                    from_end: trigger.relative_to_end_of_clip,
                    event,
                });
            }
        }

        let animation_name = self.animation_name.replace("\\", "/");

        let crop_start = Duration::from_secs_f32(self.crop_start_amount_local_time);
        let crop_end = Duration::from_secs_f32(self.crop_end_amount_local_time);

        let mode = match self.mode {
            PlaybackMode::Single => ClipPlayMode::Once,
            PlaybackMode::Looping => ClipPlayMode::Looping,
            PlaybackMode::UserControlled => ClipPlayMode::UserControlled {
                fraction: user_controlled_time_fraction,
            },
            x => todo!("{:?}", x),
        };

        Ok(Some(Node {
            name: format!("{} {}", self.parent.node.name, animation_name),
            inner: NodeInner::Clip(Clip {
                path: self.animation_name.clone(),
                triggers,
                speed,
                time: Duration::ZERO,
                crop_start,
                crop_end,
                mode,
            }),
        }))
    }
}
