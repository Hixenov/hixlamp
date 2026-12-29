//! What Claude Code's hook events mean, and what the light should say about
//! all sessions together. Pure logic: no files, no Windows calls.

use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Working,
    Asking,
    Finished,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Working => "working",
            Phase::Asking => "asking",
            Phase::Finished => "finished",
        }
    }

    pub fn from_name(name: &str) -> Option<Phase> {
        [Phase::Working, Phase::Asking, Phase::Finished]
            .into_iter()
            .find(|phase| phase.name() == name)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Set(Phase),
    Remove,
}

/// Decides what one hook event says about its session. `None`: nothing new.
pub fn read_event(event: &Value) -> Option<(String, Action)> {
    let text = |key: &str| event.get(key).and_then(Value::as_str).unwrap_or("");
    let session: String = text("session_id")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(100)
        .collect();
    if session.is_empty() {
        return None;
    }
    let name = text("hook_event_name");
    // A subagent's own steps say nothing about the session, but its permission
    // request does wait for the user.
    let subagent = event.get("agent_id").is_some_and(|id| !id.is_null());
    if subagent && !matches!(name, "PermissionRequest" | "Notification") {
        return None;
    }
    let action = match name {
        "UserPromptSubmit" | "PostToolUse" => Action::Set(Phase::Working),
        "PostToolUseFailure" => {
            if event.get("is_interrupt").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            Action::Set(Phase::Working)
        }
        "PermissionRequest" => Action::Set(Phase::Asking),
        "PreToolUse" if matches!(text("tool_name"), "AskUserQuestion" | "ExitPlanMode") => {
            Action::Set(Phase::Asking)
        }
        "Notification"
            if matches!(
                text("notification_type"),
                "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog"
            ) =>
        {
            Action::Set(Phase::Asking)
        }
        "Stop" if agents_still_running(event) => Action::Set(Phase::Working),
        "Stop" | "StopFailure" => Action::Set(Phase::Finished),
        "Interrupt" | "SessionEnd" => Action::Remove,
        _ => return None,
    };
    Some((session, action))
}

/// Background agents wake the session again; a dev server would never end.
fn agents_still_running(event: &Value) -> bool {
    event
        .get("background_tasks")
        .and_then(Value::as_array)
        .is_some_and(|tasks| {
            tasks.iter().any(|task| {
                matches!(
                    task.get("type").and_then(Value::as_str),
                    Some("subagent" | "workflow")
                )
            })
        })
}

/// A process id together with its start time, since Windows reuses ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub started: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub phase: Phase,
    /// When the event came, in nanoseconds. Tells a new event from a seen one.
    pub stamp: u64,
    /// Claude Code itself.
    pub agent: Option<Process>,
    /// Claude Code and everything it was started from, for finding its window.
    pub family: Vec<Process>,
}

/// In order of importance: the highest of all sessions wins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Signal {
    #[default]
    Idle,
    /// Shown on the tray icon only. The light calls just when you are needed.
    Working,
    Finished,
    Asking,
}

/// Remembers which events the user has already seen.
#[derive(Default)]
pub struct Tracker {
    seen: HashMap<String, u64>,
}

impl Tracker {
    /// Marks sessions as seen when `is_seen` says so, then sums them all up.
    pub fn signal(&mut self, sessions: &[Session], is_seen: impl Fn(&Session) -> bool) -> Signal {
        self.seen
            .retain(|id, _| sessions.iter().any(|session| session.id == *id));
        for session in sessions {
            if session.phase != Phase::Working && is_seen(session) {
                self.seen.insert(session.id.clone(), session.stamp);
            }
        }
        sessions
            .iter()
            .map(|session| {
                let seen = self.seen.get(&session.id) == Some(&session.stamp);
                match (session.phase, seen) {
                    (Phase::Asking, false) => Signal::Asking,
                    (Phase::Finished, false) => Signal::Finished,
                    (Phase::Working, _) | (Phase::Asking, true) => Signal::Working,
                    (Phase::Finished, true) => Signal::Idle,
                }
            })
            .max()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(name: &str, extra: Value) -> Option<Action> {
        let mut event = json!({"session_id": "s-1", "hook_event_name": name});
        for (key, value) in extra.as_object().unwrap() {
            event[key] = value.clone();
        }
        read_event(&event).map(|(id, action)| {
            assert_eq!(id, "s-1");
            action
        })
    }

    #[test]
    fn events_map_to_phases() {
        let set = |phase| Some(Action::Set(phase));
        assert_eq!(event("UserPromptSubmit", json!({})), set(Phase::Working));
        assert_eq!(event("PostToolUse", json!({})), set(Phase::Working));
        assert_eq!(event("PostToolUseFailure", json!({"is_interrupt": false})), set(Phase::Working));
        assert_eq!(event("PermissionRequest", json!({})), set(Phase::Asking));
        assert_eq!(event("PreToolUse", json!({"tool_name": "AskUserQuestion"})), set(Phase::Asking));
        assert_eq!(event("PreToolUse", json!({"tool_name": "ExitPlanMode"})), set(Phase::Asking));
        assert_eq!(event("Notification", json!({"notification_type": "permission_prompt"})), set(Phase::Asking));
        assert_eq!(event("Stop", json!({})), set(Phase::Finished));
        assert_eq!(event("StopFailure", json!({"error": "rate_limit"})), set(Phase::Finished));
        assert_eq!(event("Interrupt", json!({})), Some(Action::Remove));
        assert_eq!(event("SessionEnd", json!({})), Some(Action::Remove));
    }

    #[test]
    fn events_that_say_nothing_are_ignored() {
        assert_eq!(event("PreToolUse", json!({"tool_name": "Bash"})), None);
        assert_eq!(event("Notification", json!({"notification_type": "idle_prompt"})), None);
        assert_eq!(event("PostToolUseFailure", json!({"is_interrupt": true})), None);
        assert_eq!(event("SomethingNew", json!({})), None);
        assert_eq!(read_event(&json!({"hook_event_name": "Stop"})), None);
        assert_eq!(read_event(&json!([1, 2])), None);
    }

    #[test]
    fn subagents_only_count_when_they_ask() {
        assert_eq!(event("PostToolUse", json!({"agent_id": "a"})), None);
        assert_eq!(event("Stop", json!({"agent_id": "a"})), None);
        assert_eq!(
            event("PermissionRequest", json!({"agent_id": "a"})),
            Some(Action::Set(Phase::Asking))
        );
    }

    #[test]
    fn background_agents_keep_it_working_but_commands_do_not() {
        let stop = |kind: &str| event("Stop", json!({"background_tasks": [{"type": kind}]}));
        assert_eq!(stop("subagent"), Some(Action::Set(Phase::Working)));
        assert_eq!(stop("workflow"), Some(Action::Set(Phase::Working)));
        assert_eq!(stop("shell"), Some(Action::Set(Phase::Finished)));
        assert_eq!(event("Stop", json!({"background_tasks": []})), Some(Action::Set(Phase::Finished)));
    }

    #[test]
    fn session_ids_are_safe_as_file_names() {
        let event = json!({"session_id": "..\\..\\a/b:c", "hook_event_name": "Stop"});
        assert_eq!(read_event(&event).unwrap().0, "abc");
    }

    fn session(id: &str, phase: Phase, stamp: u64) -> Session {
        Session { id: id.into(), phase, stamp, agent: None, family: vec![] }
    }

    #[test]
    fn asking_beats_finished_and_finished_beats_working() {
        let mut tracker = Tracker::default();
        let all = [
            session("a", Phase::Working, 1),
            session("b", Phase::Finished, 1),
            session("c", Phase::Asking, 1),
        ];
        assert_eq!(tracker.signal(&all, |_| false), Signal::Asking);
        assert_eq!(tracker.signal(&all[..2], |_| false), Signal::Finished);
        assert_eq!(tracker.signal(&all[..1], |_| false), Signal::Working);
        assert_eq!(tracker.signal(&[], |_| false), Signal::Idle);
    }

    #[test]
    fn a_seen_answer_goes_quiet_until_the_next_event() {
        let mut tracker = Tracker::default();
        let done = [session("a", Phase::Finished, 1)];
        assert_eq!(tracker.signal(&done, |_| true), Signal::Idle);
        assert_eq!(tracker.signal(&done, |_| false), Signal::Idle);
        assert_eq!(tracker.signal(&[session("a", Phase::Finished, 2)], |_| false), Signal::Finished);
    }

    #[test]
    fn a_seen_question_counts_as_working() {
        let mut tracker = Tracker::default();
        let asking = [session("a", Phase::Asking, 1)];
        assert_eq!(tracker.signal(&asking, |_| true), Signal::Working);
        assert_eq!(tracker.signal(&asking, |_| false), Signal::Working);
    }

    #[test]
    fn looking_at_one_window_does_not_silence_another() {
        let mut tracker = Tracker::default();
        let two = [session("a", Phase::Finished, 1), session("b", Phase::Finished, 1)];
        assert_eq!(tracker.signal(&two, |s| s.id == "b"), Signal::Finished);
        assert_eq!(tracker.signal(&two, |s| s.id == "a"), Signal::Idle);
    }
}
