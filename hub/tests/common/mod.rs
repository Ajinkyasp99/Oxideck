//! A real hub on a random port, and a test device that talks to it over real encryption.
#![allow(dead_code)] // each test file uses a part of this

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use futures_util::{SinkExt, StreamExt};
use oxideck_hub::hub::{Hub, Places};
use oxideck_hub::protocol::proof_text;
use oxideck_hub::server;
use rustix::process::{Signal, set_parent_process_death_signal};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::crypto::{aws_lc_rs::default_provider, verify_tls13_signature};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme,
};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

/// A private virtual screen.
pub struct Screen {
    pub display: String,
}

impl Screen {
    #[allow(clippy::zombie_processes)] // it ends together with the test's thread
    pub fn start() -> Self {
        let mut server = Command::new("Xvfb");
        // It has to outlive the hub's capture, which only ends together with the test's runtime. So
        // it stops when the test's own thread ends.
        // SAFETY: a plain system call, which is allowed between fork and exec.
        unsafe {
            server.pre_exec(|| Ok(set_parent_process_death_signal(Some(Signal::KILL))?));
        }
        let mut server = server
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1600x900x24",
                "-nolisten",
                "tcp",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb is installed");
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap())
            .read_line(&mut number)
            .unwrap();
        Self {
            display: format!(":{}", number.trim()),
        }
    }
}

/// A private message bus.
pub struct TestBus {
    daemon: std::process::Child,
    pub address: String,
}

impl TestBus {
    pub fn start() -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon is installed");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let address = address.trim().to_owned();
        Self { daemon, address }
    }
}

impl Drop for TestBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

pub struct TestHub {
    pub hub: Arc<Hub>,
    pub address: SocketAddr,
    pub dir: TempDir,
}

pub fn places(dir: &Path, display: &str) -> Places {
    Places {
        settings: dir.join("hub.json"),
        home: dir.join("home"),
        display: display.into(),
        shelf: dir.join("shelf"),
        oxishell: dir.join("oxishell.sock"),
        input_system: dir.join("ibus"),
    }
}

pub async fn start_hub() -> TestHub {
    start_hub_with_display("none").await
}

pub async fn start_hub_with_display(display: &str) -> TestHub {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("home")).unwrap();
    let hub = Hub::open(places(dir.path(), display)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(server::serve(listener, hub.clone()));
    TestHub { hub, address, dir }
}

impl TestHub {
    pub fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    pub fn new_code(&self) -> String {
        let (link, _) = self.hub.new_pairing_link();
        link.split("code=").nth(1).unwrap().to_owned()
    }

    pub async fn connect(&self) -> Connection {
        Connection::open(self.address, &self.hub.id).await.unwrap()
    }

    /// Pairs a new device and leaves it connected.
    pub async fn pair(&self) -> (TestDevice, Connection) {
        let mut device = TestDevice::new();
        let mut connection = self.connect().await;
        let reply = connection.pair(&device, &self.new_code()).await;
        assert_eq!(reply["type"], "welcome", "{reply}");
        device.id = reply["device_id"].as_str().unwrap().to_owned();
        (device, connection)
    }

    pub async fn log_in(&self, device: &TestDevice) -> Connection {
        let mut connection = self.connect().await;
        let reply = connection.auth(device).await;
        assert_eq!(reply["type"], "welcome", "{reply}");
        connection
    }
}

pub struct TestDevice {
    key: EcdsaKeyPair,
    pub id: String,
}

impl TestDevice {
    pub fn new() -> Self {
        let random = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
        let key =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref()).unwrap();
        Self {
            key,
            id: String::new(),
        }
    }

    pub fn sign(&self, text: &str) -> String {
        let signature = self
            .key
            .sign(&SystemRandom::new(), text.as_bytes())
            .unwrap();
        BASE64.encode(signature)
    }

    pub fn public_key(&self) -> String {
        BASE64.encode(self.key.public_key())
    }
}

pub struct Connection {
    pub socket: WebSocketStream<TlsStream<TcpStream>>,
    pub hub_id: String,
    pub nonce: String,
}

impl Connection {
    /// Connects only if the hub has the expected certificate, like the app does.
    pub async fn open(address: SocketAddr, hub_id: &str) -> anyhow::Result<Self> {
        let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned(hub_id.to_owned())))
            .with_no_client_auth();
        let stream = TcpStream::connect(address).await?;
        let stream = TlsConnector::from(Arc::new(config))
            .connect(ServerName::try_from("oxideck")?, stream)
            .await?;
        let (socket, _) = tokio_tungstenite::client_async("ws://oxideck/", stream).await?;
        let mut connection = Self {
            socket,
            hub_id: hub_id.to_owned(),
            nonce: String::new(),
        };
        let hello = connection.receive().await;
        assert_eq!(hello["type"], "hello");
        assert_eq!(hello["hub_id"], hub_id);
        connection.nonce = hello["nonce"].as_str().unwrap().to_owned();
        Ok(connection)
    }

    pub fn proof(&self) -> String {
        proof_text(&self.hub_id, &self.nonce)
    }

    pub async fn pair(&mut self, device: &TestDevice, code: &str) -> Value {
        let signature = device.sign(&self.proof());
        self.ask(json!({
            "type": "pair", "code": code, "name": "Test phone", "kind": "phone",
            "public_key": device.public_key(), "signature": signature,
        }))
        .await
    }

    pub async fn auth(&mut self, device: &TestDevice) -> Value {
        let signature = device.sign(&self.proof());
        self.ask(json!({"type": "auth", "device_id": device.id, "signature": signature}))
            .await
    }

    pub async fn send(&mut self, message: Value) {
        self.socket
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }

    pub async fn ask(&mut self, message: Value) -> Value {
        self.send(message).await;
        self.receive().await
    }

    /// The next message that isn't a ping.
    pub async fn next(&mut self) -> Message {
        loop {
            let message = timeout(Duration::from_secs(8), self.socket.next())
                .await
                .expect("the hub answers in time")
                .expect("the connection is still open")
                .unwrap();
            if !message.is_ping() {
                return message;
            }
        }
    }

    pub async fn receive(&mut self) -> Value {
        serde_json::from_str(self.next().await.to_text().unwrap()).unwrap()
    }

    /// Waits for the hub to close the connection.
    pub async fn expect_closed(mut self) {
        timeout(Duration::from_secs(5), async {
            while let Some(Ok(message)) = self.socket.next().await {
                assert!(
                    message.is_close() || message.is_ping(),
                    "unexpected {message}"
                );
            }
        })
        .await
        .expect("the hub closes the connection");
    }
}

#[derive(Debug)]
struct Pinned(String);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let found: String = digest(&SHA256, certificate)
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if found == self.0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::General("expected TLS 1.3".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(
            message,
            certificate,
            signature,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
