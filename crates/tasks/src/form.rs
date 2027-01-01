use std::mem::discriminant;

use markdown::Date;
use notes_index::Schedule;
use settings::TasksSettings;

use crate::{
    days::{RemindMe, ScheduleChange, ScheduleField},
    quick_add_text::QuickAddText,
};

/// What a person answered in a form about a task, besides its text.
#[derive(Clone, Debug, Default)]
pub struct TaskForm {
    picked: Vec<ScheduleField>,
}

impl TaskForm {
    /// A later answer to a question takes the place of the earlier one.
    pub fn pick(&mut self, field: ScheduleField) {
        let fields = match field {
            // Nothing else can be said about a task without a day.
            ScheduleField::Due(None) => vec![
                field,
                ScheduleField::Time(None),
                ScheduleField::Repeat(None),
                ScheduleField::Remind(None),
            ],
            _ => vec![field],
        };
        for field in fields {
            self.picked
                .retain(|picked| discriminant(picked) != discriminant(&field));
            self.picked.push(field);
        }
    }

    pub fn change(&self, today: Date, settings: &TasksSettings) -> ScheduleChange {
        ScheduleChange {
            fields: self.picked.clone(),
            today,
            morning: settings.untimed_reminder,
        }
    }

    /// When a new task is due. One with a time reminds as the settings say, unless the person
    /// answered that.
    pub fn new_schedule(
        &self,
        text: &QuickAddText,
        today: Date,
        settings: &TasksSettings,
    ) -> Schedule {
        let mut schedule = self.change(today, settings).apply(Schedule {
            due: text.due,
            time: text.time,
            repeat: text.repeat,
            ..Schedule::default()
        });
        let mut picked = self.picked.iter();
        if !picked.any(|field| matches!(field, ScheduleField::Remind(_))) {
            let choice = RemindMe::from(settings.default_reminder);
            let timed = schedule.due.zip(schedule.time);
            schedule.reminder = timed
                .map(|(due, time)| choice.reminder(due, Some(time), settings.untimed_reminder));
        }
        schedule
    }
}
