//! OxiShell's projects, tabs and terminals on a device.

mod common;

use common::{Connection, TestHub, start_hub};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

/// Answers like OxiShell's own control socket.
struct State {
    text: String,
    allow_send: bool,
    agent: Value,
    typed: Vec<String>,
}

fn start_oxishell(hub: &TestHub) -> Arc<Mutex<State>> {
    let state = Arc::new(Mutex::new(State {
        text: "$ ls".into(),
        allow_send: true,
        agent: Value::Null,
        typed: Vec::new(),
    }));
    let listener = UnixListener::bind(&hub.hub.places.oxishell).unwrap();
    let shared = state.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            let answer = match answer(&mut shared.lock().unwrap(), &request) {
                Ok(result) => json!({"id": 1, "ok": true, "result": result}),
                Err(error) => json!({"id": 1, "ok": false, "error": error}),
            };
            let _ = writeln!(stream, "{answer}");
        }
    });
    state
}

fn answer(state: &mut State, request: &Value) -> Result<Value, String> {
    let params = &request["params"];
    match request["method"].as_str().unwrap() {
        "workspace.list" => Ok(json!([{
            "id": 1, "index": 0, "name": "shop-app", "active": true, "branch": "main",
            "cwd": "/work/shop-app", "unread": 2, "layout": {"Leaf": 4}, "color": null,
            "tabs": [{"id": 9, "label": "claude", "name": null, "panes": [4, 5]}],
        }])),
        "pane.list" => Ok(json!([
            {"id": 4, "workspace": 1, "tab": 9, "title": "Fix the total", "cwd": "/work/shop-app",
             "agent": state.agent, "detected_agent": null, "agent_summary": null, "ports": [3000]},
            {"id": 5, "workspace": 1, "tab": 9, "title": null, "cwd": null, "agent": null,
             "detected_agent": "codex", "agent_summary": null, "ports": []},
        ])),
        "tab.new" => Ok(json!({"tab": 10, "pane": params["workspace"].as_u64().unwrap() + 40})),
        "pane.send" if !state.allow_send => Err("sending input is disabled; enable it".into()),
        method if params["pane"] != 4 => Err(format!("no such pane for {method}")),
        "pane.read" => Ok(json!({"pane": 4, "text": state.text})),
        "pane.send" => {
            state.typed.push(params["text"].as_str().unwrap().into());
            Ok(json!({}))
        }
        method => Err(format!("unknown method {method}")),
    }
}

async fn next_json(connection: &mut Connection) -> Value {
    loop {
        if let Message::Text(text) = connection.next().await {
            break serde_json::from_str(&text).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_sees_every_project_and_can_open_a_new_tab() {
    let hub = start_hub().await;
    let (_device, mut connection) = hub.pair().await;

    let closed = connection.ask(json!({"type": "open_oxishell"})).await;
    assert_eq!(
        closed,
        json!({"type": "oxishell", "running": false, "projects": []})
    );

    let state = start_oxishell(&hub);
    state.lock().unwrap().agent = json!({"agent": "claude", "state": "waiting", "message": "?"});
    assert_eq!(
        next_json(&mut connection).await,
        json!({"type": "oxishell", "running": true, "projects": [{
            "id": 1, "name": "shop-app", "branch": "main", "unread": 2,
            "tabs": [{"id": 9, "name": "claude", "panes": [
                {"id": 4, "title": "Fix the total", "agent": "claude", "state": "waiting", "ports": [3000]},
                {"id": 5, "title": "", "agent": "codex", "ports": []},
            ]}],
        }]})
    );

    connection
        .send(json!({"type": "new_tab", "project": 1}))
        .await;
    assert_eq!(
        next_json(&mut connection).await,
        json!({"type": "tab_opened", "pane": 41})
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_can_be_read_and_typed_into() {
    let hub = start_hub().await;
    let state = start_oxishell(&hub);
    let (_device, mut connection) = hub.pair().await;

    let opened = connection.ask(json!({"type": "open_pane", "id": 4})).await;
    assert_eq!(opened, json!({"type": "pane_opened", "can_type": true}));
    assert_eq!(
        next_json(&mut connection).await,
        json!({"type": "session_text", "text": "$ ls"})
    );

    connection
        .send(json!({"type": "reply", "text": "git\nstatus\u{3}"}))
        .await;
    connection.send(json!({"type": "press", "key": "up"})).await;
    connection
        .send(json!({"type": "press", "key": "self_destruct"}))
        .await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(
        state.lock().unwrap().typed,
        ["git status", "\r", "\u{1b}[A"]
    );

    state.lock().unwrap().text = "$ git status".into();
    assert_eq!(next_json(&mut connection).await["text"], "$ git status");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_gets_several_lines_as_one_message() {
    let hub = start_hub().await;
    let state = start_oxishell(&hub);
    state.lock().unwrap().agent = json!({"agent": "claude", "state": "idle", "message": null});
    let (_device, mut connection) = hub.pair().await;
    connection.ask(json!({"type": "open_pane", "id": 4})).await;

    connection
        .send(json!({"type": "reply", "text": "one\ntwo\u{1b}[201~"}))
        .await;
    tokio::time::sleep(Duration::from_millis(700)).await;

    assert_eq!(
        state.lock().unwrap().typed,
        ["\u{1b}[200~one\ntwo[201~\u{1b}[201~", "\r"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn says_when_typing_is_off_and_when_a_terminal_is_gone() {
    let hub = start_hub().await;
    let state = start_oxishell(&hub);
    state.lock().unwrap().allow_send = false;

    let (_device, mut connection) = hub.pair().await;
    let opened = connection.ask(json!({"type": "open_pane", "id": 4})).await;
    assert_eq!(opened, json!({"type": "pane_opened", "can_type": false}));

    let (_device, mut connection) = hub.pair().await;
    connection.ask(json!({"type": "open_pane", "id": 77})).await;
    let ended = timeout(Duration::from_secs(3), next_json(&mut connection)).await;
    assert_eq!(ended.unwrap(), json!({"type": "session_ended"}));
}
