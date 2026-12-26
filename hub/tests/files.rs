mod common;

use aws_lc_rs::digest::{SHA256, digest};
use common::{Connection, start_hub};
use futures_util::SinkExt;
use oxideck_hub::identity::hex;
use serde_json::{Value, json};
use std::fs;
use tokio_tungstenite::tungstenite::Message;

fn sha256(data: &[u8]) -> String {
    hex(digest(&SHA256, data).as_ref())
}

/// Big enough to need many pieces, and not a multiple of the piece size.
fn large_file() -> Vec<u8> {
    (0..5_000_001u32).map(|n| (n * 7 / 3) as u8).collect()
}

async fn upload(connection: &mut Connection, name: &str, data: &[u8], replace: bool) -> Value {
    let ready = connection
        .ask(json!({
            "type": "upload", "folder": "Documents", "name": name,
            "size": data.len(), "replace": replace,
        }))
        .await;
    if ready["type"] != "upload_ready" {
        return ready;
    }
    for chunk in data.chunks(64 * 1024) {
        connection
            .socket
            .send(Message::binary(chunk.to_vec()))
            .await
            .unwrap();
    }
    connection.receive().await
}

#[tokio::test]
async fn a_large_file_downloads_correctly() {
    let hub = start_hub().await;
    let (_device, mut connection) = hub.pair().await;
    let data = large_file();
    fs::write(hub.home().join("big.bin"), &data).unwrap();

    let started = connection
        .ask(json!({"type": "download", "path": "big.bin"}))
        .await;
    assert_eq!(
        started,
        json!({"type": "download_started", "name": "big.bin", "size": data.len()})
    );
    let mut received = Vec::new();
    let finished: Value = loop {
        match connection.next().await {
            Message::Binary(chunk) => received.extend_from_slice(&chunk),
            other => break serde_json::from_str(other.to_text().unwrap()).unwrap(),
        }
    };

    assert!(received == data);
    assert_eq!(
        finished,
        json!({"type": "download_finished", "sha256": sha256(&data)})
    );
}

#[tokio::test]
async fn a_large_file_uploads_correctly() {
    let hub = start_hub().await;
    let (_device, mut connection) = hub.pair().await;
    fs::create_dir(hub.home().join("Documents")).unwrap();
    let data = large_file();

    let reply = upload(&mut connection, "big.bin", &data, false).await;

    assert_eq!(
        reply,
        json!({"type": "uploaded", "path": "Documents/big.bin", "sha256": sha256(&data)})
    );
    assert!(fs::read(hub.home().join("Documents/big.bin")).unwrap() == data);
}

#[tokio::test]
async fn an_existing_file_is_only_replaced_when_asked() {
    let hub = start_hub().await;
    let (device, mut first) = hub.pair().await;
    fs::create_dir(hub.home().join("Documents")).unwrap();
    let path = hub.home().join("Documents/notes.txt");
    fs::write(&path, "old").unwrap();

    let reply = upload(&mut first, "notes.txt", b"new", false).await;
    assert_eq!(reply, json!({"type": "file_exists"}));
    assert_eq!(fs::read(&path).unwrap(), b"old");

    let mut second = hub.log_in(&device).await;
    let reply = upload(&mut second, "notes.txt", b"new", true).await;
    assert_eq!(reply["type"], "uploaded");
    assert_eq!(fs::read(&path).unwrap(), b"new");
}

#[tokio::test]
async fn a_broken_upload_leaves_nothing_behind() {
    let hub = start_hub().await;
    let (_device, mut connection) = hub.pair().await;
    let folder = hub.home().join("Documents");
    fs::create_dir(&folder).unwrap();
    let mut connected = hub.hub.connected();

    connection
        .ask(json!({
            "type": "upload", "folder": "Documents", "name": "half.bin",
            "size": 1000, "replace": false,
        }))
        .await;
    connection
        .socket
        .send(Message::binary(vec![0; 500]))
        .await
        .unwrap();
    drop(connection);
    connected.wait_for(|c| c.is_empty()).await.unwrap();

    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

#[tokio::test]
async fn blocked_places_stay_blocked() {
    let hub = start_hub().await;
    let (device, mut connection) = hub.pair().await;
    fs::create_dir(hub.home().join(".ssh")).unwrap();
    fs::write(hub.home().join(".ssh/id"), "secret").unwrap();

    for path in [".ssh", "/etc", "../"] {
        let reply = connection
            .ask(json!({"type": "list_files", "path": path}))
            .await;
        assert_eq!(reply["type"], "error", "{path}: {reply}");
    }
    for path in [".ssh/id", "/etc/passwd", "../hub.json"] {
        let mut connection = hub.log_in(&device).await;
        let reply = connection
            .ask(json!({"type": "download", "path": path}))
            .await;
        assert_eq!(reply["type"], "error", "{path}: {reply}");
    }
    for (folder, name) in [
        ("", ".bashrc"),
        ("", "../x"),
        (".ssh", "key"),
        ("/tmp", "x"),
    ] {
        let mut connection = hub.log_in(&device).await;
        let reply = connection
            .ask(json!({
                "type": "upload", "folder": folder, "name": name, "size": 1, "replace": true,
            }))
            .await;
        assert_eq!(reply["type"], "error", "{folder}/{name}: {reply}");
    }
}
