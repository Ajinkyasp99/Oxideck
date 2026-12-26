//! What Claude Code and Codex are doing, learned from their hooks.

use crate::identity::random_id;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use tokio::sync::oneshot;

const MAX_TASKS: usize = 30;
const MAX_AGE_SECONDS: u64 = 24 * 60 * 60;
const MAX_TITLE: usize = 120;
const MAX_DETAIL: usize = 2_000;
/// A longer request can't be read properly on a phone, so it has to be answered on the laptop.
const MAX_REQUEST: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Claude,
    Codex,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Running,
    /// Needs the user.
    Waiting,
    Done,
    Failed,
    /// The user stopped it, so there is nothing to tell them.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub agent: Agent,
    pub folder: String,
    /// What the user asked for.
    pub title: String,
    pub state: TaskState,
    /// The question, the last answer or the error.
    pub detail: String,
    /// Seconds since 1970.
    pub updated: u64,
    /// Requests that can be answered from a device.
    pub approvals: Vec<Approval>,
    /// Set if it runs inside `deck`, so a device can reply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The OxiShell terminal it runs in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    pub tool: String,
    /// The full command, or the full input of another tool.
    pub request: String,
    pub folder: String,
}

/// What a hook reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookEvent {
    pub agent: Agent,
    /// The JSON the agent gave to the hook.
    pub event: Value,
    #[serde(default)]
    pub session: Option<String>,
    /// The OxiShell terminal the agent runs in.
    #[serde(default)]
    pub pane: Option<u64>,
}

impl HookEvent {
    fn text(&self, field: &str) -> &str {
        self.event[field].as_str().unwrap_or_default()
    }

    pub fn name(&self) -> &str {
        self.text("hook_event_name")
    }

    /// Where the agent works.
    pub fn folder(&self) -> &str {
        self.text("cwd")
    }
}

struct Waiting {
    /// The tool's name and input, to notice when it was answered on the laptop.
    call: (Value, Value),
    answer: oneshot::Sender<bool>,
}

#[derive(Default)]
pub struct Tasks {
    tasks: Vec<Task>,
    waiting: HashMap<String, Waiting>,
}

impl Tasks {
    /// Newest first.
    pub fn list(&self) -> Vec<Task> {
        let mut tasks = self.tasks.clone();
        tasks.sort_by_key(|task| std::cmp::Reverse(task.updated));
        tasks
    }

    /// Applies anything except a request for permission. Returns whether something changed.
    pub fn apply(&mut self, hook: &HookEvent, now: u64) -> bool {
        let id = hook.text("session_id");
        if id.is_empty() {
            return false;
        }
        let known = self.tasks.iter().any(|task| task.id == id);
        let (state, detail) = match hook.name() {
            "UserPromptSubmit" => (TaskState::Running, String::new()),
            "PreToolUse" => (TaskState::Waiting, question(&hook.event)),
            "PostToolUse" | "PostToolUseFailure" => {
                return known && self.tool_finished(id, &hook.event, now);
            }
            "Stop" => (
                TaskState::Done,
                shorten(hook.text("last_assistant_message"), MAX_DETAIL),
            ),
            "StopFailure" => {
                let reason = ["error_details", "last_assistant_message", "error"]
                    .map(|field| hook.text(field))
                    .into_iter()
                    .find(|text| !text.is_empty());
                (
                    TaskState::Failed,
                    shorten(reason.unwrap_or("It stopped with an error."), MAX_DETAIL),
                )
            }
            "Interrupt" => (TaskState::Stopped, String::new()),
            // Claude Code is back at its prompt. Refusing something there gives no other sign.
            "Notification" if hook.text("notification_type") == "idle_prompt" => {
                return known && self.went_idle(id, now);
            }
            "SessionEnd" => {
                let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) else {
                    return false;
                };
                task.session = None;
                if !matches!(task.state, TaskState::Running | TaskState::Waiting) {
                    return true;
                }
                (TaskState::Stopped, String::new())
            }
            _ => return false,
        };
        // Without a prompt there is nothing to show yet.
        if !known && hook.name() != "UserPromptSubmit" && state != TaskState::Waiting {
            return false;
        }
        self.drop_approvals(id);
        let task = self.task(hook, now);
        if hook.name() == "UserPromptSubmit" {
            task.title = shorten(hook.text("prompt"), MAX_TITLE);
        }
        task.state = state;
        task.detail = detail;
        self.prune(now);
        true
    }

    /// Adds a request for permission. The receiver gets the answer, or an error if the request
    /// went away. Nothing for requests that have to be answered on the laptop, which are all of
    /// them if `can_wait` is false.
    pub fn ask(
        &mut self,
        hook: &HookEvent,
        can_wait: bool,
        now: u64,
    ) -> Option<(String, oneshot::Receiver<bool>)> {
        if hook.text("session_id").is_empty() {
            return None;
        }
        let tool = hook.text("tool_name").to_owned();
        let request = describe(&hook.event["tool_input"]);
        let answerable =
            can_wait && tool != "AskUserQuestion" && request.chars().count() <= MAX_REQUEST;
        let detail = if tool == "AskUserQuestion" {
            question(&hook.event)
        } else {
            format!("Wants to use {tool}")
        };
        let task = self.task(hook, now);
        task.state = TaskState::Waiting;
        task.detail = detail;
        if !answerable {
            return None;
        }
        let approval = Approval {
            id: random_id(),
            tool: visible(&tool),
            request,
            folder: visible(hook.text("cwd")),
        };
        let id = approval.id.clone();
        task.approvals.push(approval);
        let (answer, receiver) = oneshot::channel();
        self.waiting.insert(
            id.clone(),
            Waiting {
                call: call_of(&hook.event),
                answer,
            },
        );
        Some((id, receiver))
    }

    /// False if the request was already answered or is gone.
    pub fn decide(&mut self, approval: &str, allow: bool) -> bool {
        let Some(waiting) = self.waiting.remove(approval) else {
            return false;
        };
        let delivered = waiting.answer.send(allow).is_ok();
        self.withdraw(approval, TaskState::Running);
        delivered
    }

    /// Removes a request that can't be answered from a device any more. It is `Waiting` if the
    /// laptop now asks instead, and `Running` if the laptop already has the answer.
    pub fn withdraw(&mut self, approval: &str, next: TaskState) {
        self.waiting.remove(approval);
        for task in &mut self.tasks {
            let before = task.approvals.len();
            task.approvals.retain(|a| a.id != approval);
            if task.approvals.len() < before && task.approvals.is_empty() {
                task.state = next;
                if next == TaskState::Running {
                    task.detail.clear();
                }
            }
        }
    }

    fn went_idle(&mut self, id: &str, now: u64) -> bool {
        let running = |task: &&mut Task| task.id == id && task.state == TaskState::Running;
        let Some(task) = self.tasks.iter_mut().find(running) else {
            return false;
        };
        task.state = TaskState::Stopped;
        task.updated = now;
        true
    }

    fn tool_finished(&mut self, id: &str, event: &Value, now: u64) -> bool {
        // This tool ran, so its question was answered on the laptop.
        let call = call_of(event);
        let answered: Vec<_> = self
            .tasks
            .iter()
            .filter(|task| task.id == id)
            .flat_map(|task| &task.approvals)
            .filter(|a| self.waiting.get(&a.id).is_some_and(|w| w.call == call))
            .map(|a| a.id.clone())
            .collect();
        for approval in &answered {
            self.withdraw(approval, TaskState::Running);
        }
        let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) else {
            return false;
        };
        task.updated = now;
        if task.state == TaskState::Running || !task.approvals.is_empty() {
            return !answered.is_empty();
        }
        task.state = TaskState::Running;
        task.detail.clear();
        true
    }

    fn drop_approvals(&mut self, id: &str) {
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) {
            for approval in task.approvals.drain(..) {
                self.waiting.remove(&approval.id);
            }
        }
    }

    fn task(&mut self, hook: &HookEvent, now: u64) -> &mut Task {
        let id = hook.text("session_id");
        let position = self
            .tasks
            .iter()
            .position(|task| task.id == id)
            .unwrap_or_else(|| {
                self.tasks.push(Task {
                    id: id.to_owned(),
                    agent: hook.agent,
                    folder: String::new(),
                    title: String::new(),
                    state: TaskState::Running,
                    detail: String::new(),
                    updated: now,
                    approvals: Vec::new(),
                    session: None,
                    pane: None,
                });
                self.tasks.len() - 1
            });
        let task = &mut self.tasks[position];
        task.updated = now;
        task.folder = hook.text("cwd").to_owned();
        task.session.clone_from(&hook.session);
        task.pane = hook.pane;
        task
    }

    fn prune(&mut self, now: u64) {
        self.tasks
            .retain(|task| now.saturating_sub(task.updated) < MAX_AGE_SECONDS);
        while self.tasks.len() > MAX_TASKS {
            let oldest = (0..self.tasks.len()).min_by_key(|i| self.tasks[*i].updated);
            let removed = self.tasks.remove(oldest.expect("the list is not empty"));
            for approval in removed.approvals {
                self.waiting.remove(&approval.id);
            }
        }
    }
}

fn call_of(event: &Value) -> (Value, Value) {
    (event["tool_name"].clone(), event["tool_input"].clone())
}

/// The command or plan first, then everything else, because an option can matter as much as the
/// command itself.
fn describe(input: &Value) -> String {
    let Some(fields) = input.as_object() else {
        return input.to_string();
    };
    let main = ["command", "plan"]
        .into_iter()
        .find(|name| fields.get(*name).is_some_and(Value::is_string));
    let mut lines: Vec<String> = Vec::new();
    if let Some(text) = main.and_then(|name| fields[name].as_str()) {
        lines.push(text.to_owned());
    }
    for (name, value) in fields {
        if Some(name.as_str()) != main && !value.is_null() {
            let value = value.as_str().map_or_else(|| value.to_string(), Into::into);
            lines.push(format!("{name}: {value}"));
        }
    }
    visible(&lines.join("\n"))
}

/// Shows characters that are invisible or change the reading direction as codes. Otherwise a
/// request could look different from what it does.
fn visible(text: &str) -> String {
    let is_hidden = |c: char| {
        (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(c,
                '\u{a0}' | '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}'
                | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
                | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}')
    };
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    shown
}

fn question(event: &Value) -> String {
    let questions: Vec<_> = event["tool_input"]["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|question| question["question"].as_str())
        .collect();
    if questions.is_empty() {
        "It has a question.".into()
    } else {
        shorten(&questions.join("\n"), MAX_DETAIL)
    }
}

fn shorten(text: &str, limit: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hook(name: &str, extra: Value) -> HookEvent {
        let mut event = json!({"session_id": "s1", "cwd": "/work", "hook_event_name": name});
        for (key, value) in extra.as_object().unwrap() {
            event[key] = value.clone();
        }
        HookEvent {
            agent: Agent::Claude,
            event,
            session: None,
            pane: None,
        }
    }

    #[test]
    fn characters_that_hide_or_reorder_text_are_shown_as_codes() {
        let input = json!({"command": "rm a\u{202e}b\u{200b}\u{1b}[2K\r\n\tnext ünï 🎉"});

        assert_eq!(
            describe(&input),
            "rm a\\u{202e}b\\u{200b}\\u{1b}[2K\\u{d}\n\tnext ünï 🎉"
        );
    }

    fn started() -> Tasks {
        let mut tasks = Tasks::default();
        tasks.apply(
            &hook("UserPromptSubmit", json!({"prompt": "Fix the bug"})),
            1,
        );
        tasks
    }

    fn command(text: &str) -> Value {
        json!({"tool_name": "Bash", "tool_input": {"command": text}})
    }

    #[test]
    fn follows_a_task_from_prompt_to_answer() {
        let mut tasks = started();
        let task = &tasks.list()[0];
        assert_eq!(
            (task.title.as_str(), task.state),
            ("Fix the bug", TaskState::Running)
        );
        assert_eq!(task.folder, "/work");

        tasks.apply(
            &hook("Stop", json!({"last_assistant_message": "Fixed it."})),
            2,
        );

        let task = &tasks.list()[0];
        assert_eq!(
            (task.detail.as_str(), task.state),
            ("Fixed it.", TaskState::Done)
        );
    }

    #[test]
    fn an_error_shows_as_failed() {
        let mut tasks = started();

        tasks.apply(&hook("StopFailure", json!({"error": "rate_limit"})), 2);

        let task = &tasks.list()[0];
        assert_eq!(
            (task.detail.as_str(), task.state),
            ("rate_limit", TaskState::Failed)
        );
    }

    #[test]
    fn a_question_waits_until_it_is_answered() {
        let mut tasks = started();
        let input = json!({"questions": [{"question": "Which colour?"}]});
        let event = json!({"tool_name": "AskUserQuestion", "tool_input": input});

        tasks.apply(&hook("PreToolUse", event.clone()), 2);
        let task = &tasks.list()[0];
        assert_eq!(
            (task.detail.as_str(), task.state),
            ("Which colour?", TaskState::Waiting)
        );

        // The agent may also ask for permission to ask. That can't be allowed from a phone.
        assert!(
            tasks
                .ask(&hook("PermissionRequest", event.clone()), true, 2)
                .is_none()
        );

        tasks.apply(&hook("PostToolUse", event), 3);
        assert_eq!(tasks.list()[0].state, TaskState::Running);
    }

    #[test]
    fn a_decision_reaches_the_agent_once() {
        for allow in [true, false] {
            let mut tasks = started();
            let (id, mut answer) = tasks
                .ask(&hook("PermissionRequest", command("rm -rf build")), true, 2)
                .unwrap();
            let task = &tasks.list()[0];
            assert_eq!(task.state, TaskState::Waiting);
            assert_eq!(task.approvals[0].request, "rm -rf build");

            assert!(tasks.decide(&id, allow));

            assert_eq!(answer.try_recv(), Ok(allow));
            assert!(!tasks.decide(&id, true));
            assert!(tasks.list()[0].approvals.is_empty());
            assert_eq!(tasks.list()[0].state, TaskState::Running);
        }
    }

    #[test]
    fn answering_on_the_laptop_takes_the_request_away() {
        let mut tasks = started();
        let (first, mut answer) = tasks
            .ask(&hook("PermissionRequest", command("one")), true, 2)
            .unwrap();
        let (second, _keep) = tasks
            .ask(&hook("PermissionRequest", command("two")), true, 2)
            .unwrap();

        tasks.apply(&hook("PostToolUse", command("one")), 3);

        assert!(answer.try_recv().is_err());
        assert!(!tasks.decide(&first, true));
        assert_eq!(tasks.list()[0].state, TaskState::Waiting);
        assert!(tasks.decide(&second, true));
    }

    #[test]
    fn a_new_prompt_or_the_end_takes_requests_away() {
        for event in [
            hook("UserPromptSubmit", json!({"prompt": "Next"})),
            hook("Stop", json!({})),
            hook("SessionEnd", json!({})),
        ] {
            let mut tasks = started();
            let (id, _answer) = tasks
                .ask(&hook("PermissionRequest", command("one")), true, 2)
                .unwrap();

            tasks.apply(&event, 3);

            assert!(!tasks.decide(&id, true), "{}", event.name());
        }
    }

    #[test]
    fn a_request_too_long_to_read_can_only_be_answered_on_the_laptop() {
        let mut tasks = started();

        let asked = tasks.ask(
            &hook("PermissionRequest", command(&"x".repeat(MAX_REQUEST + 1))),
            true,
            2,
        );

        assert!(asked.is_none());
        assert_eq!(tasks.list()[0].state, TaskState::Waiting);
    }

    #[test]
    fn a_request_released_to_the_laptop_still_waits() {
        let mut tasks = started();
        let (id, _answer) = tasks
            .ask(&hook("PermissionRequest", command("one")), true, 2)
            .unwrap();

        tasks.withdraw(&id, TaskState::Waiting);

        assert!(!tasks.decide(&id, true));
        assert_eq!(tasks.list()[0].state, TaskState::Waiting);
        assert_eq!(tasks.list()[0].detail, "Wants to use Bash");
    }

    #[test]
    fn an_agent_back_at_its_prompt_without_an_answer_was_stopped() {
        let mut tasks = started();

        tasks.apply(
            &hook("Notification", json!({"notification_type": "idle_prompt"})),
            2,
        );

        assert_eq!(tasks.list()[0].state, TaskState::Stopped);
    }

    #[test]
    fn a_request_shows_its_options_too() {
        let input = json!({"description": "Clean", "command": "rm x", "no_sandbox": true});

        assert_eq!(
            describe(&input),
            "rm x\ndescription: Clean\nno_sandbox: true"
        );
    }

    #[test]
    fn a_task_knows_its_latest_oxishell_terminal() {
        let mut tasks = started();
        assert_eq!(tasks.list()[0].pane, None);

        let mut stop = hook("Stop", json!({}));
        stop.pane = Some(7);
        tasks.apply(&stop, 2);

        assert_eq!(tasks.list()[0].pane, Some(7));
    }

    #[test]
    fn old_and_surplus_tasks_go_away() {
        let mut tasks = started();
        for n in 0..=MAX_TASKS as u64 {
            let prompt = json!({"prompt": "x", "session_id": format!("n{n}")});
            tasks.apply(&hook("UserPromptSubmit", prompt), 10 + n);
        }
        assert_eq!(tasks.list().len(), MAX_TASKS);
        assert!(tasks.list().iter().all(|task| task.id != "s1"));

        let late = 50 + MAX_AGE_SECONDS;
        tasks.apply(&hook("UserPromptSubmit", json!({"prompt": "y"})), late);
        assert_eq!(tasks.list().len(), 1);
    }
}
