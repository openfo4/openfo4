use std::time::Duration;

use openfo4_common::utils::DurationExt;

use crate::animation::AnimationClipFlags;
use crate::nodes::{Context, GraphNode};
use crate::{ClipTrigger, Event, Value, ValueExpression};

#[derive(Clone, Debug)]
pub struct Clip {
    pub path: String,
    pub triggers: Vec<ClipTrigger>,
    pub speed: ValueExpression,
    pub time: Duration,
    pub crop_start: Duration,
    pub crop_end: Duration,
    pub mode: ClipPlayMode,
}

impl GraphNode for Clip {
    fn activate<T>(&mut self, _ctx: T)
    where
        T: Context,
    {
        self.time = Duration::ZERO;
    }

    fn update<T>(&mut self, mut ctx: T)
    where
        T: Context,
    {
        let Some(anim) = ctx.animations().get(&self.path) else {
            return;
        };

        let speed = self.speed.eval(ctx.variables()).to_f32().unwrap();
        let delta = ctx.delta().mul_f32(speed);

        let looping = matches!(self.mode, ClipPlayMode::Looping);

        let mut anim_duration = anim.duration.saturating_sub(self.crop_end);
        if anim
            .flags
            .contains(AnimationClipFlags::TRIM_LAST_FRAME_IF_LOOPING)
            && looping
        {
            anim_duration = anim_duration.saturating_sub(anim.frame_duration());
        }

        let start_time = self.time;

        match &self.mode {
            ClipPlayMode::Once => {
                // Clamp at the maximum time.
                self.time = Duration::min(self.time + delta, anim_duration);
            }
            ClipPlayMode::Looping => {
                self.time = (self.time + delta)
                    .checked_rem(anim_duration)
                    .unwrap_or_default();
            }
            ClipPlayMode::UserControlled { fraction } => {
                let fraction = fraction.eval(ctx.variables()).to_f32().unwrap();
                self.time = anim_duration.mul_f32(fraction.clamp(0.0, 1.0));
            }
        }

        self.time = Duration::max(self.time, self.crop_start);

        let end_time = self.time;

        // Defer `ctx.send_event` calls until any access of `anim` is done,
        // so we don't have to clone due to borrows.
        let mut events = Vec::new();

        for trigger in &self.triggers {
            let trigger_time = if trigger.from_end {
                // We will clamp the time at 0, if the would go negative.
                anim.duration.saturating_sub(trigger.local_time)
            } else {
                trigger.local_time
            };

            // Only activate the trigger if the time was reached in the current frame.
            if trigger_time > start_time && trigger_time <= end_time {
                events.push(trigger.event.clone());
            }
        }

        for annotation in &anim.annotations {
            if annotation.time >= start_time && annotation.time <= end_time {
                let Some(id) = ctx.events().lookup_name(&annotation.event.to_lowercase()) else {
                    continue;
                };

                events.push(Event {
                    id,
                    payload: Value::String(annotation.payload.clone()),
                });
            }
        }

        for event in events {
            ctx.send_event(event);
        }
    }
}

#[derive(Clone, Debug)]
pub enum ClipPlayMode {
    Once,
    Looping,
    UserControlled { fraction: ValueExpression },
}
