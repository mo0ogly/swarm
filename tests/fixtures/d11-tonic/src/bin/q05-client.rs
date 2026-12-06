//! Témoin client Q05 : exécuté sous un compte système précis par le harnais.
//! Chaque appel correspond à une étape de qualification et imprime son issue.
#![forbid(unsafe_code)]

use tokio::net::UnixStream;

use swarm_d11_tonic_fixture::wire::{ReadRequest, SubmitRequest, fixture_client::FixtureClient};
use tonic::{
    Code,
    transport::{Channel, Endpoint},
};
use tower::service_fn;

const Q05_SOCKET: &str = "/run/swarm-q05/rpc.sock";

/// Ouvre le canal gRPC vers la socket Q05 (chemin absolu).
async fn connect() -> FixtureClient<Channel> {
    let connection = Endpoint::from_static("http://q05.invalid")
        .connect_with_connector(service_fn(|_| async move {
            UnixStream::connect(Q05_SOCKET)
                .await
                .map(hyper_util::rt::TokioIo::new)
        }))
        .await
        .expect("connect over q05 uds");
    FixtureClient::new(connection)
}

fn submit(payload: &[u8], mode: u32) -> SubmitRequest {
    SubmitRequest {
        id: "one".into(),
        revision: 1,
        payload: payload.into(),
        mode,
    }
}

#[tokio::main]
async fn main() {
    let action = std::env::args().nth(1).unwrap_or_default();
    let mut client = connect().await;
    match action.as_str() {
        // Dépôt nominal sous l'identité noyau du compte courant.
        "submit" => {
            let reply = client.submit(submit(b"q05", 0)).await.expect("submit");
            println!("OK {}", String::from_utf8_lossy(&reply.into_inner().payload));
        }
        // Relecture pure.
        "read" => {
            let reply = client
                .read(ReadRequest {
                    id: "one".into(),
                    revision: 1,
                })
                .await
                .expect("read");
            println!("OK {}", String::from_utf8_lossy(&reply.into_inner().payload));
        }
        // Témoin de perte de réponse : le serveur enregistre puis coupe.
        "submit-and-lose" => {
            let error = client.submit(submit(b"q05", 2)).await.unwrap_err();
            assert!(
                matches!(
                    error.code(),
                    Code::Unavailable | Code::Unknown | Code::Cancelled
                ),
                "unexpected loss code: {error}"
            );
            println!("OK lost-after-commit");
        }
        // Attente d'un refus applicatif (identité noyau inattendue).
        "expect-peer-refusal" => {
            let error = client.submit(submit(b"q05", 0)).await.unwrap_err();
            assert_eq!(error.code(), Code::PermissionDenied, "{error}");
            println!("OK peer-refused");
        }
        other => panic!("unknown q05-client action: {other}"),
    }
}
