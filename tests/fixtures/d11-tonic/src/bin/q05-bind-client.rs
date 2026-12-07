//! Témoin client du raccord lot 46 (`q05-engine-server`).
//!
//! FR — Usage : `q05-bind-client SOCKET ACTION AGENT_ID`, avec ACTION parmi
//! `submit` (mode 0), `submit-and-lose` (mode 2 : le serveur abandonne la
//! réponse après un effet enregistré) et `read` (relecture sans mutation).
//! Imprime une seule ligne JSON : `{"action","ok","code","message","payload"}`
//! où `code` est le code gRPC (`OK` en cas de succès). Sortie 0 si l'appel
//! gRPC a abouti à une réponse ou à un statut, 2 pour un usage invalide,
//! 1 si la connexion échoue. Le témoin n'interprète pas l'issue métier : le
//! harnais compare l'état relu.
//!
//! EN — Usage: `q05-bind-client SOCKET ACTION AGENT_ID`; ACTION is `submit`,
//! `submit-and-lose` or `read`. Prints one JSON line with the gRPC code and
//! reply. Exit 0 when the call produced a reply or a status, 2 on usage error,
//! 1 on connection failure. Business outcome is judged by the harness.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use swarm_d11_tonic_fixture::wire::{ReadRequest, SubmitRequest, fixture_client::FixtureClient};
use tokio::net::UnixStream;
use tonic::transport::Endpoint;
use tower::service_fn;

/// Révision du protocole attendue par le serveur de raccord.
const PROTOCOL_REVISION: u64 = 1;

/// Écrit la ligne de résultat JSON (valeurs échappées par serde_json).
fn emit(action: &str, result: Result<Vec<u8>, tonic::Status>) {
    let line = match result {
        Ok(payload) => serde_json::json!({
            "action": action, "ok": true, "code": "OK", "message": "",
            "payload": String::from_utf8_lossy(&payload),
        }),
        Err(status) => serde_json::json!({
            "action": action, "ok": false, "code": format!("{:?}", status.code()),
            "message": status.message(), "payload": "",
        }),
    };
    println!("{line}");
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [socket, action, agent] = args.as_slice() else {
        eprintln!("usage: q05-bind-client SOCKET submit|submit-and-lose|read AGENT_ID");
        return ExitCode::from(2);
    };
    let mode = match action.as_str() {
        "submit" => Some(0),
        "submit-and-lose" => Some(2),
        "read" => None,
        _ => {
            eprintln!("unknown action: {action}");
            return ExitCode::from(2);
        }
    };
    let path = socket.clone();
    let channel = Endpoint::from_static("http://q05-bind.invalid")
        .connect_with_connector(service_fn(move |_| {
            let path = path.clone();
            async move { UnixStream::connect(path).await.map(hyper_util::rt::TokioIo::new) }
        }))
        .await;
    let mut client = match channel {
        Ok(channel) => FixtureClient::new(channel),
        Err(cause) => {
            eprintln!("q05-bind-client: connection failed: {cause}");
            return ExitCode::from(1);
        }
    };
    let result = match mode {
        Some(mode) => client
            .submit(SubmitRequest {
                id: agent.clone(),
                revision: PROTOCOL_REVISION,
                payload: Vec::new(),
                mode,
            })
            .await
            .map(|reply| reply.into_inner().payload),
        None => client
            .read(ReadRequest { id: agent.clone(), revision: PROTOCOL_REVISION })
            .await
            .map(|reply| reply.into_inner().payload),
    };
    emit(action, result);
    ExitCode::SUCCESS
}
