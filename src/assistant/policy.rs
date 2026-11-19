//! The assistant's request loop, as `spec/Assistant.agda` states it
//! (docs/requirements/assistant.md, AS-6 and AS-20): a content edit is
//! checked before the answer is accepted, and the answer's record lists
//! exactly the steps that succeeded.

use serde_json::Value;

/// What happened in the loop (spec/Assistant.agda `Event`).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A content edit succeeded (remove_object, generate): the History
    /// steps it made, which must be checked before the answer.
    Edit(Vec<String>),
    /// Any other successful step, by History name: recorded, not checked.
    Adjust(Vec<String>),
    /// A call failed or changed nothing.
    Fail,
    /// The editor showed the assistant the changed area.
    Check,
    /// The model answered in words.
    Answer,
    /// AS-112: the person's spoken words were put into the input box; they
    /// are read there before anything is sent, so nothing in the loop
    /// changes.
    Heard,
}

/// The wire tags of the events (spec/Oracle.agda), in the spec's order.
pub const TAGS: [&str; 6] = ["edit:", "adjust:", "fail", "check", "answer", "heard"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Policy {
    /// A content edit waits for its check.
    pub pending: bool,
    /// The steps made, oldest first.
    pub record: Vec<String>,
    /// The answer was accepted.
    pub answered: bool,
    /// The last call failed (AS-57): what the answer says may not be so.
    pub last_failed: bool,
}

impl Policy {
    pub fn step(&mut self, e: Event) {
        match e {
            Event::Edit(labels) => {
                self.pending = true;
                self.last_failed = false;
                self.record.extend(labels);
            }
            Event::Adjust(labels) => {
                self.record.extend(labels);
                self.last_failed = false;
            }
            Event::Fail => self.last_failed = true,
            Event::Check => self.pending = false,
            // AS-20: an answer while a check is pending is not accepted.
            Event::Answer => {
                if !self.pending {
                    self.answered = true;
                }
            }
            Event::Heard => {}
        }
    }

    /// The spec's word for an event (one label per word; the oracle takes
    /// labels without spaces).
    pub fn words(e: &Event) -> Vec<String> {
        match e {
            Event::Edit(ls) => ls.iter().map(|l| format!("edit:{l}")).collect(),
            Event::Adjust(ls) => ls.iter().map(|l| format!("adjust:{l}")).collect(),
            Event::Fail => vec!["fail".into()],
            Event::Check => vec!["check".into()],
            Event::Answer => vec!["answer".into()],
            Event::Heard => vec!["heard".into()],
        }
    }

    /// AS-6: the line the editor appends to the answer.
    pub fn record_line(&self) -> String {
        let mut line = self.done_line();
        // AS-57: a run that ended on a failed step, after something was
        // done (with nothing done, the line already says so).
        if self.last_failed && self.record.iter().any(|l| !is_selection_step(l)) {
            line.push('\n');
            line.push_str(&failed_last());
        }
        // AS-46: a selection the assistant made is still there.
        let last = self
            .record
            .iter()
            .rfind(|l| is_selection_step(l) && l.as_str() != "Select all");
        match last {
            Some(l) if l.as_str() != "Deselect" => {
                format!("{line}\n{}", selection_stays())
            }
            _ => line,
        }
    }

    fn done_line(&self) -> String {
        use crate::i18n::{tr, tr_args};
        // The steps are shown in the person's language, as History shows them.
        let steps = || {
            self.record
                .iter()
                .map(|l| crate::ui::history_shown(l))
                .collect::<Vec<_>>()
                .join(", ")
        };
        if self.record.is_empty() {
            tr("Nothing was changed.").into()
        } else if self.record.iter().all(|l| is_selection_step(l)) {
            // AS-43: a selection is not an edit; the picture is as it was.
            tr_args(
                "Nothing was changed in the picture, only selected: {steps}.",
                &[("steps", &steps())],
            )
        } else {
            tr_args("Done: {steps}.", &[("steps", &steps())])
        }
    }
}

/// AS-57: said under the answer when the run ended on a failed step.
pub fn failed_last() -> String {
    crate::i18n::tr("The last step it tried failed, so what is said above may not have happened.")
        .into()
}

/// AS-46: said under the answer when the assistant leaves a selection.
pub fn selection_stays() -> String {
    crate::i18n::tr(
        "The selection is still active, so the next edit applies only inside it. Select › None clears it.",
    )
    .into()
}

/// AS-12: a removal covering more than this share of the picture is
/// refused: one thing is rarely that much, so the points were off.
pub const MAX_REMOVAL_PERCENT: f64 = 35.0;

/// AS-12: the word to the model when a removal is refused.
pub fn too_much(selected: f64) -> String {
    format!(
        "Not done: the selection covers {selected:.0}% of the picture, far more than one thing; the points were off and removing it would wreck the picture. Look at the selection (view_image), then select again with points only on the thing, and remove."
    )
}

/// A History label without its parameters (AS-13): "Remove object
/// {\"expand\":12}" is the engine's label; the record names the step.
pub fn clean(label: &str) -> String {
    match label.find(" {") {
        Some(k) if label.ends_with('}') => label[..k].to_string(),
        _ => label.to_string(),
    }
}

/// A History step that only made or changed the selection.
pub(crate) fn is_selection_step(label: &str) -> bool {
    label.starts_with("Select ") || label == "Deselect" || label == "Select all"
}

/// Tools whose success is a content edit (AS-20).
pub fn is_content_edit(tool: &str, args: &Value) -> bool {
    match tool {
        // The operation's name as the tool (the editor applies it).
        "generate" | "generate_place" | "remove_object" | "remove_text" => true,
        // A stroke is drawn where the model pointed: it is shown the result
        // (AS-69), as after a removal.
        "apply" => matches!(
            args["operation"].as_str(),
            Some("remove_object" | "remove_text" | "stroke")
        ),
        _ => false,
    }
}

/// The event of one tool call: `steps` are the History steps the editor
/// reports it made (`structuredContent.steps`).
pub fn event_of(tool: &str, args: &Value, steps: &[String], error: bool) -> Option<Event> {
    if error {
        return Some(Event::Fail);
    }
    if steps.is_empty() {
        // A look, a list, a question: nothing happened to the picture.
        return None;
    }
    let steps: Vec<String> = steps.iter().map(|s| clean(s)).collect();
    Some(if is_content_edit(tool, args) {
        Event::Edit(steps)
    } else {
        Event::Adjust(steps)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// AS-57: a run that ends on a failed step says what is said may not be so.
    #[test]
    fn a_run_that_ends_on_a_failure_says_so() {
        let mut p = Policy::default();
        p.step(Event::Adjust(vec!["Light".into()]));
        p.step(Event::Fail);
        assert!(
            p.record_line().contains("may not have happened"),
            "{}",
            p.record_line()
        );
        p.step(Event::Adjust(vec!["Vibrance".into()]));
        assert!(!p.record_line().contains("may not have happened"));
        // Nothing done, or only selected: the line already says so.
        let mut q = Policy::default();
        q.step(Event::Fail);
        assert_eq!(q.record_line(), "Nothing was changed.");
    }

    /// AS-46: a selection left active is said; deselecting or selecting
    /// all is not a selection to warn about.
    #[test]
    fn a_selection_left_active_is_said() {
        let mut p = Policy::default();
        p.step(Event::Adjust(vec!["Select polygon".into()]));
        p.step(Event::Adjust(vec!["White balance".into()]));
        assert!(
            p.record_line().ends_with("Select › None clears it."),
            "{}",
            p.record_line()
        );
        p.step(Event::Adjust(vec!["Deselect".into()]));
        assert_eq!(
            p.record_line(),
            "Done: Select polygon, White balance, Deselect."
        );
        let mut q = Policy::default();
        q.step(Event::Adjust(vec!["Select all".into()]));
        q.step(Event::Adjust(vec!["Invert".into()]));
        assert_eq!(q.record_line(), "Done: Select all, Invert.");
    }

    /// AS-43: a record of selections alone says the picture is unchanged.
    #[test]
    fn selections_alone_are_not_an_edit() {
        let mut p = Policy::default();
        p.step(Event::Adjust(vec!["Select subject".into()]));
        p.step(Event::Adjust(vec!["Select similar color".into()]));
        assert_eq!(
            p.record_line(),
            format!(
                "Nothing was changed in the picture, only selected: Select subject, Select similar color.\n{}",
                selection_stays()
            )
        );
        p.step(Event::Adjust(vec!["Hue/Saturation".into()]));
        assert!(p.record_line().starts_with("Done: "));
    }

    #[test]
    fn an_answer_waits_for_the_check_and_the_record_lists_the_steps() {
        let mut p = Policy::default();
        p.step(Event::Adjust(vec!["Select object".into()]));
        p.step(Event::Edit(vec!["Remove object".into()]));
        p.step(Event::Answer);
        assert!(!p.answered, "no answer before the check");
        p.step(Event::Check);
        p.step(Event::Fail);
        p.step(Event::Answer);
        assert!(p.answered && !p.pending);
        assert_eq!(
            p.record_line(),
            format!(
                "Done: Select object, Remove object.\n{}\n{}",
                failed_last(),
                selection_stays()
            )
        );
        assert_eq!(Policy::default().record_line(), "Nothing was changed.");
    }

    /// AS-69: a stroke is a content edit: the result is checked before the
    /// answer.
    #[test]
    fn a_stroke_is_checked_like_a_removal() {
        assert!(is_content_edit("apply", &json!({"operation": "stroke"})));
        assert!(is_content_edit(
            "apply",
            &json!({"operation": "remove_object"})
        ));
        assert!(!is_content_edit("apply", &json!({"operation": "light"})));
    }

    #[test]
    fn events_come_from_the_steps_a_call_made() {
        let steps = vec!["Remove object".to_string()];
        assert_eq!(
            event_of(
                "apply",
                &json!({"operation": "remove_object"}),
                &steps,
                false
            ),
            Some(Event::Edit(steps.clone()))
        );
        assert_eq!(
            event_of("apply", &json!({"operation": "light"}), &steps, false),
            Some(Event::Adjust(steps.clone()))
        );
        assert_eq!(event_of("view_image", &json!({}), &[], false), None);
        let with = vec![
            "Remove object {\"expand\":12}".to_string(),
            "Look: Matte".into(),
        ];
        assert_eq!(
            event_of(
                "apply",
                &json!({"operation": "remove_object"}),
                &with,
                false
            ),
            Some(Event::Edit(vec![
                "Remove object".into(),
                "Look: Matte".into()
            ]))
        );
        assert!(too_much(49.2).contains("49%"));
        assert_eq!(event_of("apply", &json!({}), &[], true), Some(Event::Fail));
        assert!(is_content_edit("generate", &json!({})));
        assert!(is_content_edit("remove_object", &json!({"expand": 12})));
        assert_eq!(
            Policy::words(&Event::Edit(vec!["A".into(), "B".into()])),
            ["edit:A", "edit:B"]
        );
    }
}
