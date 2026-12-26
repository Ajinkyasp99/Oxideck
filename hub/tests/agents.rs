//! Tasks, answers and replies, with a real device connection and the real `deck` program.

mod common;

use common::{Connection, TestHub, start_hub};
use oxideck_hub::local;
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};

const DECK: &str = env!("CARGO_BIN_EXE_deck");

/// Also listens for hooks, like the real hub does.
async fn start() -> (TestHub, Connection) {
    let test = start_hub().await;
    let socket = local::listen(&test.dir.path().join("oxideck.sock")).unwrap();
    tokio::spawn(local::serve(socket, test.hub.clone()));
    let (_, mut phone) = test.pair().await;
    phone.send(json!({"type": "follow"})).await;
    for _ in ["tasks", "sessions", "shelf"] {
        phone.receive().await; // in any order
    }
    (test, phone)
}

impl Connection {
    /// Skips other lists until this kind of message comes.
    async fn until(&mut self, kind: &str) -> Value {
        loop {
            let message = self.receive().await;
            assert!(message["type"] != "error" || kind == "error", "{message}");
            if message["type"] == kind {
                return message;
            }
        }
    }

    /// The first task, as soon as it is in this state.
    async fn task(&mut self, state: &str) -> Value {
        loop {
            let task = self.until("tasks").await["tasks"][0].clone();
            if task["state"] == state {
                return task;
            }
        }
    }
}

fn run_hook(dir: &Path, agent: &str, event: &str, extra: &Value) -> Child {
    let mut input = json!({"session_id": "s1", "cwd": "/work", "hook_event_name": event});
    for (key, value) in extra.as_object().unwrap() {
        input[key] = value.clone();
    }
    let mut child = Command::new(DECK)
        .args(["hook", agent])
        .env("XDG_RUNTIME_DIR", dir)
        .env("CODEX_HOME", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.to_string().as_bytes()).unwrap();
    child
}

/// What the agent gets from the hook.
async fn output(child: Child) -> String {
    let finished = spawn_blocking(move || child.wait_with_output().unwrap());
    let output = timeout(Duration::from_secs(8), finished)
        .await
        .expect("the hook ends")
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stderr, b"");
    String::from_utf8(output.stdout).unwrap()
}

fn command() -> Value {
    json!({"tool_name": "Bash", "tool_input": {"command": "rm -rf build"}})
}

#[tokio::test]
async fn a_task_appears_and_finishes() {
    let (test, mut phone) = start().await;
    let dir = test.dir.path();

    let prompt = run_hook(
        dir,
        "claude",
        "UserPromptSubmit",
        &json!({"prompt": "Fix it"}),
    );
    let task = phone.task("running").await;
    assert_eq!(
        (&task["title"], &task["folder"], &task["agent"]),
        (&json!("Fix it"), &json!("/work"), &json!("claude"))
    );
    assert_eq!(output(prompt).await, "");

    let stop = run_hook(
        dir,
        "claude",
        "Stop",
        &json!({"last_assistant_message": "Fixed."}),
    );
    assert_eq!(phone.task("done").await["detail"], "Fixed.");
    assert_eq!(output(stop).await, "");
}

#[tokio::test]
async fn allow_and_deny_reach_the_agent() {
    for (allow, behavior) in [(true, "allow"), (false, "deny")] {
        let (test, mut phone) = start().await;
        let hook = run_hook(test.dir.path(), "claude", "PermissionRequest", &command());
        let request = phone.task("waiting").await["approvals"][0].clone();
        assert_eq!(request["request"], "rm -rf build");
        assert_eq!(request["folder"], "/work");

        let decide = json!({"type": "decide", "approval": request["id"], "allow": allow});
        phone.send(decide.clone()).await;
        phone.until("done").await;

        let answer: Value = serde_json::from_str(&output(hook).await).unwrap();
        let answer = &answer["hookSpecificOutput"];
        assert_eq!(answer["hookEventName"], "PermissionRequest");
        assert_eq!(answer["decision"]["behavior"], behavior);

        phone.send(decide).await;
        let again = phone.until("error").await;
        assert_eq!(again["message"], "This was already answered.");
    }
}

#[tokio::test]
async fn no_answer_never_means_allow() {
    // The agent stops the hook, because the question was answered on the laptop.
    let (test, mut phone) = start().await;
    let mut hook = run_hook(test.dir.path(), "claude", "PermissionRequest", &command());
    let request = phone.task("waiting").await["approvals"][0].clone();
    hook.kill().unwrap();
    hook.wait().unwrap();
    assert_eq!(phone.task("running").await["approvals"], json!([]));
    phone
        .send(json!({"type": "decide", "approval": request["id"], "allow": true}))
        .await;
    phone.until("error").await;

    // The hub isn't there.
    let empty = tempfile::tempdir().unwrap();
    let hook = run_hook(empty.path(), "claude", "PermissionRequest", &command());
    assert_eq!(output(hook).await, "");
}

#[tokio::test]
async fn codex_asks_on_the_laptop_unless_nobody_is_there() {
    let (test, mut phone) = start().await;

    // The test hub has no screen, so it can't know that the user is away.
    let hook = run_hook(test.dir.path(), "codex", "PermissionRequest", &command());

    let task = phone.task("waiting").await;
    assert_eq!(task["approvals"], json!([]));
    assert_eq!(output(hook).await, "");
}

#[tokio::test]
async fn codex_with_its_own_reviewer_is_left_alone() {
    let (test, _phone) = start().await;
    let settings = "approvals_reviewer = \"auto_review\"\n";
    std::fs::write(test.dir.path().join("config.toml"), settings).unwrap();

    let hook = run_hook(test.dir.path(), "codex", "PermissionRequest", &command());

    assert_eq!(output(hook).await, "");
    assert_eq!(*test.hub.tasks().borrow(), []);
}

#[tokio::test]
async fn codex_working_in_its_own_folder_is_not_a_task() {
    let (test, _phone) = start().await;
    let memories = test.dir.path().join("memories");
    let event = json!({"prompt": "Consolidate memories", "cwd": memories});

    let hook = run_hook(test.dir.path(), "codex", "UserPromptSubmit", &event);

    assert_eq!(output(hook).await, "");
    assert_eq!(*test.hub.tasks().borrow(), []);
}

/// Runs `deck claude` in its own terminal, with a small script as the agent.
fn run_deck(dir: &Path, script: &str) -> Child {
    let agent = dir.join("bin/claude");
    std::fs::create_dir_all(agent.parent().unwrap()).unwrap();
    std::fs::write(&agent, format!("#!/bin/bash\n{script}\n")).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&agent, mode).unwrap();
    let path = format!("{}:/usr/bin:/bin", dir.join("bin").display());
    Command::new("script")
        .args([
            "-qec",
            &format!("stty rows 24 cols 80; '{DECK}' claude"),
            "/dev/null",
        ])
        .env("PATH", path)
        .env("XDG_RUNTIME_DIR", dir)
        .env_remove("OXIDECK_SESSION")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

async fn text_with(connection: &mut Connection, wanted: &str) -> String {
    loop {
        let text = connection.until("session_text").await["text"].clone();
        let text = text.as_str().unwrap();
        if text.contains(wanted) {
            return text.to_owned();
        }
    }
}

#[tokio::test]
async fn a_reply_reaches_an_agent_started_with_deck() {
    let (test, mut phone) = start().await;
    let script = "echo ready; read -r line; echo \"got: $line\"; read -rsn1 key; echo \"key: $key\"; sleep 0.3";
    let mut deck = run_deck(test.dir.path(), script);
    let session = phone.until("sessions").await["sessions"][0].clone();
    assert_eq!(session["program"], "claude");

    let mut view = test.connect().await;
    let mut other = common::TestDevice::new();
    let reply = view.pair(&other, &test.new_code()).await;
    other.id = reply["device_id"].as_str().unwrap().to_owned();
    view.send(json!({"type": "open_session", "id": session["id"]}))
        .await;
    text_with(&mut view, "ready").await;

    view.send(json!({"type": "reply", "text": "hello from the phone"}))
        .await;
    text_with(&mut view, "got: hello from the phone").await;
    view.send(json!({"type": "press", "key": "tab"})).await;
    text_with(&mut view, "key:").await;

    view.until("session_ended").await;
    view.expect_closed().await;
    assert_eq!(phone.until("sessions").await["sessions"], json!([]));
    let ended = spawn_blocking(move || deck.wait().unwrap()).await.unwrap();
    assert!(ended.success());
}

#[tokio::test]
async fn a_closed_session_says_so() {
    let (test, _phone) = start().await;
    let (_, mut view) = test.pair().await;

    view.send(json!({"type": "open_session", "id": "gone"}))
        .await;

    view.until("session_ended").await;
    view.expect_closed().await;
}

#[test]
fn an_idle_agent_comes_back_after_the_hub_was_restarted() {
    let runtime = || tokio::runtime::Runtime::new().unwrap();
    let first = runtime();
    let (test, phone) = first.block_on(start());
    let socket = test.dir.path().join("oxideck.sock");
    let mut deck = run_deck(test.dir.path(), "echo ready; read -r line");
    let mut sessions = test.hub.sessions();
    first.block_on(async {
        let id = sessions.wait_for(|list| !list.is_empty()).await.unwrap()[0]
            .id
            .clone();
        // From here on the agent says nothing, so only the closed connection tells `deck`.
        while test
            .hub
            .with_sessions(|sessions| sessions.text(&id))
            .as_deref()
            != Some("ready")
        {
            sleep(Duration::from_millis(10)).await;
        }
    });
    drop(phone);
    first.shutdown_background(); // closes everything, like a stopped hub

    runtime().block_on(async {
        let test = start_hub().await;
        tokio::spawn(local::serve(
            local::listen(&socket).unwrap(),
            test.hub.clone(),
        ));
        let mut sessions = test.hub.sessions();
        let back = sessions.wait_for(|list| !list.is_empty());
        let id = timeout(Duration::from_secs(6), back)
            .await
            .expect("the agent comes back")
            .unwrap()[0]
            .id
            .clone();
        sleep(Duration::from_millis(300)).await;
        let text = test.hub.with_sessions(|sessions| sessions.text(&id));
        assert_eq!(text.as_deref(), Some("ready"));
        test.hub
            .with_sessions(|sessions| sessions.press(&id, "enter"));
        spawn_blocking(move || deck.wait().unwrap()).await.unwrap();
    });
}
