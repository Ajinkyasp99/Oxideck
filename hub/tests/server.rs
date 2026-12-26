mod common;

use common::{Connection, TestDevice, start_hub};
use futures_util::SinkExt;
use oxideck_hub::hub::Hub;
use oxideck_hub::local::{self, Answer, Request};
use oxideck_hub::server::MAX_MESSAGE_BYTES;
use oxideck_hub::shelf::Shelf;
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

#[tokio::test]
async fn a_paired_device_can_come_back_and_ask_for_status() {
    let hub = start_hub().await;
    let (device, first) = hub.pair().await;
    drop(first);

    let mut connection = hub.log_in(&device).await;
    let status = connection.ask(json!({"type": "get_status"})).await;

    assert_eq!(status["type"], "status");
    assert_eq!(status["hub_version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn wrong_and_reused_codes_are_refused() {
    let hub = start_hub().await;
    let code = hub.new_code();
    let bad_code = json!({"type": "denied", "reason": "bad_code"});

    let mut wrong = hub.connect().await;
    assert_eq!(wrong.pair(&TestDevice::new(), "0123").await, bad_code);
    wrong.expect_closed().await;

    let mut first = hub.connect().await;
    assert_eq!(
        first.pair(&TestDevice::new(), &code).await["type"],
        "welcome"
    );
    let mut second = hub.connect().await;
    assert_eq!(second.pair(&TestDevice::new(), &code).await, bad_code);
    second.expect_closed().await;

    assert_eq!(hub.hub.devices().len(), 1);
}

#[tokio::test]
async fn knowing_a_device_id_is_not_enough() {
    let hub = start_hub().await;
    let (device, _connection) = hub.pair().await;
    let mut thief = TestDevice::new();
    thief.id.clone_from(&device.id);

    let mut connection = hub.connect().await;
    let reply = connection.auth(&thief).await;

    assert_eq!(reply, json!({"type": "denied", "reason": "bad_signature"}));
    connection.expect_closed().await;
}

#[tokio::test]
async fn a_recorded_login_does_not_work_again() {
    let hub = start_hub().await;
    let (device, connection) = hub.pair().await;
    let recorded = device.sign(&connection.proof());

    let mut replay = hub.connect().await;
    let reply = replay
        .ask(json!({"type": "auth", "device_id": device.id, "signature": recorded}))
        .await;

    assert_eq!(reply["reason"], "bad_signature");
}

#[tokio::test]
async fn a_removed_device_is_disconnected_and_refused() {
    let hub = start_hub().await;
    let (device, connection) = hub.pair().await;
    let (_other, mut other_connection) = hub.pair().await;

    assert!(hub.hub.remove_device(&device.id).unwrap());

    let denied = json!({"type": "denied", "reason": "unknown_device"});
    connection.expect_closed().await;
    assert_eq!(hub.connect().await.auth(&device).await, denied);
    let status = other_connection.ask(json!({"type": "get_status"})).await;
    assert_eq!(status["type"], "status");
}

#[tokio::test]
async fn devices_survive_a_hub_restart() {
    let hub = start_hub().await;
    let (device, _connection) = hub.pair().await;

    let reopened = Hub::open(common::places(hub.dir.path(), "none")).unwrap();

    assert_eq!(reopened.id, hub.hub.id);
    assert!(reopened.is_paired(&device.id));
}

#[tokio::test]
async fn the_app_refuses_a_hub_with_another_certificate() {
    let hub = start_hub().await;
    let other = start_hub().await;

    assert!(Connection::open(hub.address, &other.hub.id).await.is_err());
}

#[tokio::test]
async fn unencrypted_connections_get_nothing() {
    let hub = start_hub().await;
    let mut stream = TcpStream::connect(hub.address).await.unwrap();
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();

    let mut answer = Vec::new();
    let _ = timeout(Duration::from_secs(5), stream.read_to_end(&mut answer))
        .await
        .expect("the hub hangs up");

    assert!(!String::from_utf8_lossy(&answer).contains("HTTP"));
}

#[tokio::test]
async fn bad_messages_get_an_error_and_the_connection_stays_open() {
    let hub = start_hub().await;
    let (_device, mut connection) = hub.pair().await;

    for bad in [
        Message::text("not json"),
        Message::text(r#"{"type":"fly"}"#),
        Message::binary(vec![1, 2, 3]),
    ] {
        connection.socket.send(bad).await.unwrap();
        assert_eq!(connection.receive().await["type"], "error");
    }

    let status = connection.ask(json!({"type": "get_status"})).await;
    assert_eq!(status["type"], "status");
}

#[tokio::test]
async fn an_oversized_message_closes_only_that_device() {
    let hub = start_hub().await;
    let (_big, mut big) = hub.pair().await;
    let (_other, mut other) = hub.pair().await;
    let mut connected = hub.hub.connected();

    let huge = Message::text("x".repeat(MAX_MESSAGE_BYTES + 1));
    let _ = big.socket.send(huge).await;

    timeout(Duration::from_secs(5), connected.wait_for(|c| c.len() == 1))
        .await
        .expect("the big sender is dropped")
        .unwrap();
    let status = other.ask(json!({"type": "get_status"})).await;
    assert_eq!(status["type"], "status");
}

#[tokio::test]
async fn knows_which_devices_are_connected() {
    let hub = start_hub().await;
    let mut connected = hub.hub.connected();
    let (device, first) = hub.pair().await;
    let second = hub.log_in(&device).await;
    assert_eq!(connected.borrow_and_update().get(&device.id), Some(&2));

    drop(first); // vanishes without saying goodbye
    drop(second);

    timeout(Duration::from_secs(5), connected.wait_for(|c| c.is_empty()))
        .await
        .expect("the device counts as gone")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn programs_on_this_laptop_can_list_and_remove_devices() {
    let hub = start_hub().await;
    let (device, _connection) = hub.pair().await;
    let path = hub.dir.path().join("oxideck.sock");
    let listener = local::listen(&path).unwrap();
    tokio::spawn(local::serve(listener, hub.hub.clone()));
    let ask = async |request: Request| {
        let path = path.clone();
        tokio::task::spawn_blocking(move || local::ask_at(&path, &request))
            .await
            .unwrap()
    };

    let Answer::Devices { devices, pairing } = ask(Request::Devices).await.unwrap() else {
        panic!("expected a device list");
    };
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "Test phone");
    assert!(devices[0].connected);
    assert!(!pairing);

    let remove = Request::RemoveDevice { id: device.id };
    assert_eq!(ask(remove.clone()).await.unwrap(), Answer::Done);
    assert!(ask(remove).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_laptop_app_sees_agents_and_the_shelf() {
    let hub = start_hub().await;
    let path = hub.dir.path().join("oxideck.sock");
    tokio::spawn(local::serve(local::listen(&path).unwrap(), hub.hub.clone()));
    let ask = async |request: Request| {
        let path = path.clone();
        tokio::task::spawn_blocking(move || local::ask_at(&path, &request))
            .await
            .unwrap()
    };
    let hook = json!({"agent": "claude", "event": {
        "hook_event_name": "UserPromptSubmit", "session_id": "1", "cwd": "/work", "prompt": "Fix it"
    }});
    let hook = Request::Hook(serde_json::from_value(hook).unwrap());
    ask(hook).await.unwrap();

    let Answer::Tasks { tasks } = ask(Request::Tasks).await.unwrap() else {
        panic!("expected tasks");
    };
    assert_eq!(tasks[0].title, "Fix it");

    let mut changes = hub.hub.shelf_items();
    changes.mark_unchanged();
    let Answer::Shelf { folder } = ask(Request::Shelf).await.unwrap() else {
        panic!("expected the shelf");
    };
    // The app adds to the folder itself, because large files take long.
    Shelf { folder }.add_text("Laptop", "hello").unwrap();
    assert_eq!(ask(Request::ShelfChanged).await.unwrap(), Answer::Done);
    assert!(changes.has_changed().unwrap());
    assert_eq!(changes.borrow()[0].text.as_deref(), Some("hello"));

    let unknown = Request::Decide {
        approval: "unknown".into(),
        allow: true,
    };
    assert!(ask(unknown).await.is_err());
}
