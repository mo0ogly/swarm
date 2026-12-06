//! Exercise the generated client against an owned child and a private Unix socket.
#![forbid(unsafe_code)]

use hyper_util::rt::TokioIo;
use std::{
    fs::{self, File},
    io::Read,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::Path,
    process::{self, Child, Command, Stdio},
    sync::Arc,
};
use swarm_d11_tonic_fixture::wire::{ReadRequest, SubmitRequest, fixture_client::FixtureClient};
use tokio::net::UnixStream;
use tonic::{
    Code,
    transport::{Channel, Endpoint},
};
use tower::service_fn;

const PAYLOAD: &[u8] = b"recorded";

struct Server(Child);

impl Server {
    /// Start a fixture child and wait for its socket-ready protocol marker.
    /// The guard cleans up the child even if readiness validation fails.
    /// The child's stdout is kept open for the process lifetime: the fixture
    /// writes its structured journal lines there, and dropping the pipe early
    /// would turn every later journal write into a broken pipe.
    ///
    /// FR — But : démarrer l'enfant fixture et attendre le marqueur READY. Le
    /// stdout de l'enfant reste ouvert jusqu'à la fin du processus (le journal
    /// structuré y est écrit ; fermer le tube plus tôt transformerait chaque
    /// écriture suivante en pipe cassé). Entrées : `root` (cwd privé),
    /// `pid` (principal attendu). Sorties : enfant démarré. Erreurs : panique
    /// sur échec de spawn ou de lecture READY. Limites : le journal fixture
    /// n'est pas relu par ce harnais (q05_journey le fait).
    ///
    /// EN — Purpose: start the fixture child and wait for the READY marker.
    /// The child's stdout stays open for the process lifetime (the structured
    /// journal is written there; dropping the pipe early would break every
    /// later write). Inputs: `root` (private cwd), `pid` (expected principal).
    /// Output: started child. Errors: panic on spawn or READY-read failure.
    /// Limits: this harness does not re-read the fixture journal (q05_journey
    /// does).
    fn start(root: &Path, pid: u32) -> Self {
        let mut server = Self(
            Command::new(env!("CARGO_BIN_EXE_swarm-d11-tonic-fixture"))
                .arg(pid.to_string())
                .current_dir(root)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .expect("start owned fixture server"),
        );
        let mut line = Vec::new();
        // Une copie du descripteur lit READY ; l'original reste dans Child :
        // les lignes de journal ultérieures du serveur trouvent un tube vivant.
        // Lecture Read (octet à octet) : ChildStdout n'implémente que Read,
        // pas BufRead.
        // EN: a duplicate descriptor reads READY; the original stays in
        // Child: later server journal lines find a live pipe. Plain Read
        // (byte at a time): ChildStdout implements Read, not BufRead.
        let mut ready = server.0.stdout.as_mut().expect("ready pipe");
        loop {
            let mut byte = [0u8; 1];
            ready.read_exact(&mut byte).expect("read readiness marker");
            if byte[0] == b'\n' {
                break;
            }
            line.push(byte[0]);
        }
        assert_eq!(String::from_utf8_lossy(&line), "READY");
        server
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

/// Dial only the private directory's UDS, keeping its descriptor alive for reconnects.
async fn connect(root: &Path) -> FixtureClient<Channel> {
    let directory = Arc::new(File::open(root).expect("open private fixture directory"));
    let connection = Endpoint::from_static("http://fixture.invalid")
        .connect_with_connector(service_fn(move |_| {
            let directory = Arc::clone(&directory);
            async move {
                let socket = format!("/proc/self/fd/{}/rpc.sock", directory.as_raw_fd());
                UnixStream::connect(socket).await.map(TokioIo::new)
            }
        }))
        .await
        .expect("connect over the fixture UDS");
    FixtureClient::new(connection)
}

fn submit(payload: &[u8], revision: u64, mode: u32) -> SubmitRequest {
    SubmitRequest {
        id: "one".into(),
        revision,
        payload: payload.into(),
        mode,
    }
}

fn read() -> ReadRequest {
    ReadRequest {
        id: "one".into(),
        revision: 1,
    }
}

/// Compare both inode and bytes to catch a replay that rewrites the same result.
fn recorded(root: &Path) -> (u64, Vec<u8>) {
    let path = root.join("record");
    assert!(!root.join("record.tmp").exists());
    (fs::metadata(&path).unwrap().ino(), fs::read(&path).unwrap())
}

#[tokio::test]
async fn nominal_replay_and_invalid_terms() {
    let root = tempfile::tempdir().unwrap();
    let _server = Server::start(root.path(), process::id());
    let mut client = connect(root.path()).await;
    assert_eq!(
        client
            .submit(submit(PAYLOAD, 2, 0))
            .await
            .unwrap_err()
            .code(),
        Code::OutOfRange
    );
    assert_eq!(
        client
            .submit(submit(b"too large", 1, 0))
            .await
            .unwrap_err()
            .code(),
        Code::InvalidArgument
    );
    assert_eq!(
        client.read(read()).await.unwrap_err().code(),
        Code::NotFound
    );
    assert_eq!(
        client
            .submit(submit(PAYLOAD, 1, 0))
            .await
            .unwrap()
            .into_inner()
            .payload,
        PAYLOAD
    );
    let original = recorded(root.path());
    assert_eq!(
        client
            .submit(submit(PAYLOAD, 1, 0))
            .await
            .unwrap()
            .into_inner()
            .payload,
        PAYLOAD
    );
    assert_eq!(
        client
            .submit(submit(b"other", 1, 0))
            .await
            .unwrap_err()
            .code(),
        Code::AlreadyExists
    );
    assert_eq!(
        client.read(read()).await.unwrap().into_inner().payload,
        PAYLOAD
    );
    assert_eq!(recorded(root.path()), original);
}

#[tokio::test]
async fn wrong_peer_denied_on_submit_and_read() {
    let root = tempfile::tempdir().unwrap();
    let _server = Server::start(root.path(), process::id() + 1);
    let mut client = connect(root.path()).await;
    assert_eq!(
        client
            .submit(submit(PAYLOAD, 1, 0))
            .await
            .unwrap_err()
            .code(),
        Code::PermissionDenied
    );
    assert_eq!(
        client.read(read()).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    assert!(!root.path().join("record").exists());
}

#[tokio::test]
async fn cancelled_before_commit_and_reconcile_after_transport_loss() {
    let root = tempfile::tempdir().unwrap();
    let mut server = Server::start(root.path(), process::id());
    let mut client = connect(root.path()).await;
    assert_eq!(
        client
            .submit(submit(PAYLOAD, 1, 1))
            .await
            .unwrap_err()
            .code(),
        Code::Cancelled
    );
    assert_eq!(
        client.read(read()).await.unwrap_err().code(),
        Code::NotFound
    );

    let lost = client.submit(submit(PAYLOAD, 1, 2)).await.unwrap_err();
    assert!(
        matches!(
            lost.code(),
            Code::Unavailable | Code::Unknown | Code::Cancelled
        ),
        "{lost}"
    );
    drop(client);
    assert!(server.0.wait().unwrap().success());
    let original = recorded(root.path());
    fs::remove_file(root.path().join("rpc.sock")).unwrap();

    let _recovered = Server::start(root.path(), process::id());
    let mut client = connect(root.path()).await;
    assert_eq!(
        client.read(read()).await.unwrap().into_inner().payload,
        PAYLOAD
    );
    assert_eq!(
        client
            .submit(submit(PAYLOAD, 1, 0))
            .await
            .unwrap()
            .into_inner()
            .payload,
        PAYLOAD
    );
    assert_eq!(recorded(root.path()), original);
}
