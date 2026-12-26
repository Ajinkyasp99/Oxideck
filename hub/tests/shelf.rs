//! The shared shelf, from one device to another and to an agent.

mod common;

use aws_lc_rs::digest::{SHA256, digest};
use common::{Connection, TestHub, start_hub};
use futures_util::SinkExt;
use oxideck_hub::sessions::SessionInfo;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

/// The next list of things on the shelf.
async fn shelf(connection: &mut Connection) -> Vec<Value> {
    loop {
        let message = connection.receive().await;
        if message["type"] == "shelf" {
            return message["items"].as_array().unwrap().clone();
        }
    }
}

async fn follow(connection: &mut Connection) -> Vec<Value> {
    connection.send(json!({"type": "follow"})).await;
    shelf(connection).await
}

async fn add_picture(test: &TestHub, content: &[u8]) -> Value {
    let (_, mut connection) = test.pair().await;
    let add = json!({"type": "shelf_add", "name": "shot.png", "size": content.len()});
    assert_eq!(connection.ask(add).await["type"], "upload_ready");
    connection
        .socket
        .send(Message::binary(content.to_vec()))
        .await
        .unwrap();
    let added = connection.receive().await;
    assert_eq!(added["type"], "shelf_added", "{added}");
    connection.expect_closed().await;
    added
}

fn sha256(content: &[u8]) -> String {
    let hash = digest(&SHA256, content);
    hash.as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[tokio::test]
async fn a_text_from_one_device_appears_on_the_other() {
    let test = start_hub().await;
    let (_, mut phone) = test.pair().await;
    let (_, mut tablet) = test.pair().await;
    assert!(follow(&mut tablet).await.is_empty());

    let add = json!({"type": "shelf_add_text", "text": "https://example.com"});
    assert_eq!(phone.ask(add).await["type"], "done");

    let items = shelf(&mut tablet).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "text");
    assert_eq!(items[0]["text"], "https://example.com");
    assert_eq!(items[0]["from"], "Test phone");
}

#[tokio::test]
async fn a_picture_arrives_unchanged_and_can_be_deleted() {
    let test = start_hub().await;
    let picture = vec![7; 200_000];
    let added = add_picture(&test, &picture).await;
    assert_eq!(added["sha256"], sha256(&picture));

    let (_, mut tablet) = test.pair().await;
    let items = follow(&mut tablet).await;
    assert_eq!(
        (&items[0]["kind"], &items[0]["id"]),
        (&json!("image"), &added["id"])
    );

    let (_, mut getting) = test.pair().await;
    let started = getting
        .ask(json!({"type": "shelf_get", "id": added["id"]}))
        .await;
    assert_eq!(started["name"], "shot.png");
    let mut got = Vec::new();
    while let Message::Binary(part) = getting.next().await {
        got.extend_from_slice(&part);
    }
    assert_eq!(got, picture);

    tablet
        .send(json!({"type": "shelf_delete", "id": added["id"]}))
        .await;
    assert!(shelf(&mut tablet).await.is_empty());
}

#[tokio::test]
async fn clear_removes_everything_and_paths_are_refused() {
    let test = start_hub().await;
    std::fs::write(test.dir.path().join("secret"), "x").unwrap();
    add_picture(&test, b"one").await;
    add_picture(&test, b"two").await;
    let (_, mut phone) = test.pair().await;
    for kind in ["shelf_delete", "shelf_get"] {
        let (_, mut other) = test.pair().await;
        let answer = other.ask(json!({"type": kind, "id": "../secret"})).await;
        assert_eq!(answer["type"], "error");
    }
    assert!(test.dir.path().join("secret").exists());

    assert_eq!(
        phone.ask(json!({"type": "shelf_clear"})).await["type"],
        "done"
    );

    assert!(follow(&mut phone).await.is_empty());
}

#[tokio::test]
async fn a_picture_can_be_given_to_an_agent_with_a_message() {
    let test = start_hub().await;
    let added = add_picture(&test, b"picture").await;
    let mut typed = test.hub.open_session(SessionInfo {
        id: "s".into(),
        program: "claude".into(),
        folder: "/work".into(),
    });
    let (_, mut phone) = test.pair().await;

    let give = json!({
        "type": "shelf_to_session", "id": added["id"], "session": "s", "message": "What is wrong?",
    });
    assert_eq!(phone.ask(give).await["type"], "done");

    let path = test
        .dir
        .path()
        .join("shelf")
        .join(added["id"].as_str().unwrap());
    assert_eq!(typed.try_recv().unwrap(), path.to_str().unwrap().as_bytes());
    assert_eq!(typed.try_recv().unwrap(), b" What is wrong?");
    assert_eq!(typed.try_recv().unwrap(), b"\r");
}
