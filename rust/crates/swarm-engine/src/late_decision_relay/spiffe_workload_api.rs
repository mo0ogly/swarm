//! Native SPIFFE Workload API client over Unix Domain Socket using HTTP/2 gRPC
//! (`_LD 11 · APEX · Hamada · SPIFFE & identité fédérée`, Option C).
//!
//! # Protocol & security boundary
//! - Speaks the official `spiffe.workload.SpiffeWorkloadAPI` gRPC service over
//!   a local Unix Domain Socket (`unix:///...` or absolute socket path):
//!   - `/spiffe.workload.SpiffeWorkloadAPI/FetchX509SVID`
//!   - `/spiffe.workload.SpiffeWorkloadAPI/FetchX509Bundles`
//!   - `/spiffe.workload.SpiffeWorkloadAPI/FetchJWTSVID`
//!   - `/spiffe.workload.SpiffeWorkloadAPI/FetchJWTBundles`
//! - Sends the mandatory SPIFFE security header `workload.spiffe.io: true` and
//!   verifies HTTP `200`, gRPC framing (`compressed == 0`), and `grpc-status: 0`.
//! - Refuses symbolic links and non-socket paths before connecting; refuses
//!   responses exceeding the caller-supplied `max_response_bytes` bound.
//! - **No hidden operator policy**: socket path, timeout duration, and maximum
//!   message size are always supplied explicitly by the caller (bound to
//!   persisted `EngineSettings` when invoked from Swarm runtime/CLI/HTTP).
//! - **Honest limit**: this client speaks the exact SPIFFE Workload API wire
//!   protocol; real OS/node attestation still requires a live `spire-agent`
//!   daemon serving the socket.

#![forbid(unsafe_code)]

use base64::Engine as _;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::os::unix::fs::FileTypeExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use swarm_identity_contract::SpiffeId;
use zeroize::Zeroizing;

use super::LateDecisionError;

/// Exact gRPC service path for `FetchX509SVID`.
pub const RPC_FETCH_X509_SVID: &str = "/spiffe.workload.SpiffeWorkloadAPI/FetchX509SVID";
/// Exact gRPC service path for `FetchX509Bundles`.
pub const RPC_FETCH_X509_BUNDLES: &str = "/spiffe.workload.SpiffeWorkloadAPI/FetchX509Bundles";
/// Exact gRPC service path for `FetchJWTSVID`.
pub const RPC_FETCH_JWT_SVID: &str = "/spiffe.workload.SpiffeWorkloadAPI/FetchJWTSVID";
/// Exact gRPC service path for `FetchJWTBundles`.
pub const RPC_FETCH_JWT_BUNDLES: &str = "/spiffe.workload.SpiffeWorkloadAPI/FetchJWTBundles";

/// Mandatory SPIFFE Workload API anti-CSRF metadata header name.
pub const SPIFFE_WORKLOAD_HEADER_NAME: &str = "workload.spiffe.io";
/// Mandatory SPIFFE Workload API anti-CSRF metadata header value.
pub const SPIFFE_WORKLOAD_HEADER_VALUE: &str = "true";

/// Explicit caller-supplied configuration for connecting to a SPIFFE Workload
/// API Unix Domain Socket. Zero hidden default path, timeout, or size cap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkloadApiConfig {
    /// Absolute filesystem path or `unix:///...` URI to the SPIRE Agent socket.
    pub socket_path: String,
    /// Explicit per-RPC deadline enforced via `tokio::time::timeout`.
    pub timeout: Duration,
    /// Explicit maximum gRPC payload size in bytes accepted from the socket.
    pub max_response_bytes: usize,
}

impl WorkloadApiConfig {
    /// Validate socket path syntax, strip optional `unix://` scheme, and verify
    /// that the target exists on disk as a real Unix socket (never a symlink).
    pub fn resolve_socket_path(&self) -> Result<PathBuf, LateDecisionError> {
        if self.timeout.is_zero() {
            return Err(LateDecisionError::Spiffe("spiffe-workload-timeout-zero"));
        }
        if self.max_response_bytes < 64 {
            return Err(LateDecisionError::Spiffe("spiffe-workload-max-bytes-invalid"));
        }
        let raw = self.socket_path.trim();
        if raw.is_empty() || raw.chars().any(char::is_control) {
            return Err(LateDecisionError::Spiffe("spiffe-workload-socket-invalid"));
        }
        let stripped = raw.strip_prefix("unix://").unwrap_or(raw);
        let path = Path::new(stripped);
        if !path.is_absolute() {
            return Err(LateDecisionError::Spiffe(
                "spiffe-workload-socket-not-absolute",
            ));
        }
        // Check ancestor directories as well as the final socket component for
        // symlinks. Note: a brief OS TOCTOU window remains before connect(2).
        for ancestor in path.ancestors() {
            if ancestor == Path::new("/") || ancestor.as_os_str().is_empty() {
                break;
            }
            let ameta = std::fs::symlink_metadata(ancestor)
                .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-socket-missing"))?;
            if ameta.file_type().is_symlink() {
                return Err(LateDecisionError::Spiffe("spiffe-workload-socket-symlink"));
            }
        }
        let meta = std::fs::symlink_metadata(path)
            .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-socket-missing"))?;
        if !meta.file_type().is_socket() {
            return Err(LateDecisionError::Spiffe(
                "spiffe-workload-socket-not-unix-socket",
            ));
        }
        Ok(path.to_path_buf())
    }
}

/// One `X509SVID` entry returned by `FetchX509SVID`.
///
/// Private key bytes (`x509_svid_key_der`) are wrapped in [`Zeroizing`],
/// omitted from serialization (`#[serde(skip)]`), and redacted in `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadX509Svid {
    /// Validated workload SPIFFE ID.
    pub spiffe_id: String,
    /// Concatenated DER-encoded X.509 certificate chain (leaf first), split into
    /// individual DER certificates.
    pub x509_svid_chain_der: Vec<Vec<u8>>,
    /// DER-encoded PKCS#8 private key bytes (zeroized on drop; never logged or serialized).
    #[serde(skip)]
    pub x509_svid_key_der: Zeroizing<Vec<u8>>,
    /// Concatenated DER-encoded X.509 trust bundle for this SVID's trust domain.
    pub bundle_der: Vec<Vec<u8>>,
    /// Optional workload hint string from SPIRE.
    pub hint: String,
}

impl fmt::Debug for WorkloadX509Svid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkloadX509Svid")
            .field("spiffe_id", &self.spiffe_id)
            .field("x509_svid_chain_der_count", &self.x509_svid_chain_der.len())
            .field("x509_svid_key_der", &"<redacted>")
            .field("bundle_der_count", &self.bundle_der.len())
            .field("hint", &self.hint)
            .finish()
    }
}

/// Decoded `X509SVIDResponse` from `FetchX509SVID`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkloadX509SvidResponse {
    /// Returned workload X.509-SVIDs.
    pub svids: Vec<WorkloadX509Svid>,
    /// Optional DER-encoded CRLs returned by SPIRE.
    pub crls_der: Vec<Vec<u8>>,
    /// Federated trust domain bundles (`trust_domain -> list of root DER certs`).
    pub federated_bundles: BTreeMap<String, Vec<Vec<u8>>>,
}

/// Decoded `X509BundlesResponse` from `FetchX509Bundles`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkloadX509BundlesResponse {
    /// Optional DER-encoded CRLs.
    pub crls_der: Vec<Vec<u8>>,
    /// Map of `trust_domain -> list of DER root CA certificates`.
    pub bundles: BTreeMap<String, Vec<Vec<u8>>>,
}

/// One `JWTSVID` entry returned by `FetchJWTSVID`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadJwtSvid {
    /// Validated workload SPIFFE ID.
    pub spiffe_id: String,
    /// Compact JWS token (`header.payload.signature`).
    pub svid: String,
    /// Optional workload hint string.
    pub hint: String,
}

/// Decoded `JWTBundlesResponse` from `FetchJWTBundles`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkloadJwtBundlesResponse {
    /// Map of `trust_domain -> raw JWK Set JSON bytes`.
    pub bundles: BTreeMap<String, Vec<u8>>,
}

/// Pure-Rust SPIFFE Workload API client over HTTP/2 gRPC Unix Domain Socket.
#[derive(Clone, Debug)]
pub struct SpiffeWorkloadApiClient {
    config: WorkloadApiConfig,
}

impl SpiffeWorkloadApiClient {
    /// Create a new client bound to explicit [`WorkloadApiConfig`].
    pub fn new(config: WorkloadApiConfig) -> Self {
        Self { config }
    }

    /// Fetch the first `X509SVIDResponse` message from server-streaming `FetchX509SVID`.
    pub async fn fetch_x509_svid(&self) -> Result<WorkloadX509SvidResponse, LateDecisionError> {
        let payload = self
            .unary_or_first_stream_rpc(RPC_FETCH_X509_SVID, &[], true)
            .await?;
        decode_x509_svid_response(&payload)
    }

    /// Fetch the first `X509BundlesResponse` message from server-streaming `FetchX509Bundles`.
    pub async fn fetch_x509_bundles(
        &self,
    ) -> Result<WorkloadX509BundlesResponse, LateDecisionError> {
        let payload = self
            .unary_or_first_stream_rpc(RPC_FETCH_X509_BUNDLES, &[], true)
            .await?;
        decode_x509_bundles_response(&payload)
    }

    /// Fetch JWT-SVIDs for the requested `audiences` (unary `FetchJWTSVID`).
    pub async fn fetch_jwt_svid(
        &self,
        audiences: &[String],
        spiffe_id: Option<&str>,
    ) -> Result<Vec<WorkloadJwtSvid>, LateDecisionError> {
        if audiences.is_empty() || audiences.iter().any(|a| a.trim().is_empty()) {
            return Err(LateDecisionError::Spiffe("spiffe-jwt-audience-invalid"));
        }
        if let Some(sid) = spiffe_id {
            if !swarm_identity_contract::spiffe_id(sid.as_bytes()) {
                return Err(LateDecisionError::Spiffe("spiffe-id-invalid"));
            }
        }
        let req_proto = encode_jwt_svid_request(audiences, spiffe_id);
        let payload = self
            .unary_or_first_stream_rpc(RPC_FETCH_JWT_SVID, &req_proto, false)
            .await?;
        decode_jwt_svid_response(&payload)
    }

    /// Fetch the first `JWTBundlesResponse` message from server-streaming `FetchJWTBundles`.
    pub async fn fetch_jwt_bundles(
        &self,
    ) -> Result<WorkloadJwtBundlesResponse, LateDecisionError> {
        let payload = self
            .unary_or_first_stream_rpc(RPC_FETCH_JWT_BUNDLES, &[], true)
            .await?;
        decode_jwt_bundles_response(&payload)
    }

    /// Synchronous convenience wrapper for CLI/synchronous callers only.
    ///
    /// Precondition: MUST NOT be called from inside an active Tokio runtime
    /// (refuses with `spiffe-workload-nested-runtime` instead of panicking).
    pub fn fetch_x509_svid_blocking(&self) -> Result<WorkloadX509SvidResponse, LateDecisionError> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(LateDecisionError::Spiffe("spiffe-workload-nested-runtime"));
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-runtime-init-failed"))?;
        rt.block_on(self.fetch_x509_svid())
    }

    /// Synchronous convenience wrapper for `FetchJWTSVID` (synchronous callers only).
    ///
    /// Precondition: MUST NOT be called from inside an active Tokio runtime.
    pub fn fetch_jwt_svid_blocking(
        &self,
        audiences: &[String],
        spiffe_id: Option<&str>,
    ) -> Result<Vec<WorkloadJwtSvid>, LateDecisionError> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(LateDecisionError::Spiffe("spiffe-workload-nested-runtime"));
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-runtime-init-failed"))?;
        rt.block_on(self.fetch_jwt_svid(audiences, spiffe_id))
    }

    async fn unary_or_first_stream_rpc(
        &self,
        rpc_path: &str,
        request_proto: &[u8],
        is_server_streaming: bool,
    ) -> Result<Vec<u8>, LateDecisionError> {
        struct AbortOnDrop(tokio::task::JoinHandle<()>);
        impl Drop for AbortOnDrop {
            fn drop(&mut self) {
                self.0.abort();
            }
        }

        let socket_path = self.config.resolve_socket_path()?;
        let max_bytes = self.config.max_response_bytes;
        let fut = async move {
            let stream = tokio::net::UnixStream::connect(&socket_path)
                .await
                .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-connect-failed"))?;
            let (mut send_req, connection) = h2::client::handshake(stream)
                .await
                .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-h2-handshake-failed"))?;
            let _conn_guard = AbortOnDrop(tokio::spawn(async move {
                let _ = connection.await;
            }));

            let request = c_http::Request::builder()
                .method(c_http::Method::POST)
                .uri(format!("http://localhost{rpc_path}"))
                .header("content-type", "application/grpc")
                .header("te", "trailers")
                .header(SPIFFE_WORKLOAD_HEADER_NAME, SPIFFE_WORKLOAD_HEADER_VALUE)
                .body(())
                .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-request-build-failed"))?;

            let (response_fut, mut send_stream) = send_req
                .send_request(request, false)
                .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-send-failed"))?;

            let framed = encode_grpc_frame(request_proto)?;
            send_stream
                .send_data(Bytes::from(framed), true)
                .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-send-data-failed"))?;

            let response = response_fut
                .await
                .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-response-failed"))?;
            if response.status() != c_http::StatusCode::OK {
                return Err(LateDecisionError::Spiffe("spiffe-workload-http-status-error"));
            }
            if let Some(status_hdr) = response.headers().get("grpc-status") {
                if status_hdr.as_bytes() != b"0" {
                    return Err(LateDecisionError::Spiffe("spiffe-workload-grpc-status-error"));
                }
            }

            let mut body = response.into_body();
            let mut raw = Vec::new();
            let mut expected_total: Option<usize> = None;
            let mut got_full_frame = false;
            while let Some(chunk_res) = body.data().await {
                let chunk = chunk_res
                    .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-body-read-failed"))?;
                let _ = body.flow_control().release_capacity(chunk.len());
                if raw.len().saturating_add(chunk.len()) > max_bytes.saturating_add(5) {
                    return Err(LateDecisionError::Spiffe(
                        "spiffe-workload-response-too-large",
                    ));
                }
                raw.extend_from_slice(&chunk);
                if expected_total.is_none() && raw.len() >= 5 {
                    if raw[0] != 0 {
                        return Err(LateDecisionError::Spiffe(
                            "spiffe-workload-compression-unsupported",
                        ));
                    }
                    let msg_len = u32::from_be_bytes([raw[1], raw[2], raw[3], raw[4]]) as usize;
                    if msg_len > max_bytes {
                        return Err(LateDecisionError::Spiffe(
                            "spiffe-workload-response-too-large",
                        ));
                    }
                    expected_total = Some(5 + msg_len);
                }
                if let Some(total) = expected_total {
                    if raw.len() >= total {
                        got_full_frame = true;
                        break;
                    }
                }
            }

            // For server-streaming RPCs (FetchX509SVID / FetchX509Bundles /
            // FetchJWTBundles), a live SPIRE Agent keeps the stream open after
            // the first frame without sending END_STREAM/trailers. Only await
            // trailers on unary RPCs or if the stream closed before a full frame.
            if !is_server_streaming || !got_full_frame {
                if let Ok(Some(trailers)) = body.trailers().await {
                    if let Some(status) = trailers.get("grpc-status") {
                        if status.as_bytes() != b"0" {
                            return Err(LateDecisionError::Spiffe(
                                "spiffe-workload-grpc-status-error",
                            ));
                        }
                    }
                }
            }

            let Some(total) = expected_total else {
                return Err(LateDecisionError::Spiffe("spiffe-workload-empty-response"));
            };
            if raw.len() < total {
                return Err(LateDecisionError::Spiffe(
                    "spiffe-workload-truncated-response",
                ));
            }
            Ok(raw[5..total].to_vec())
        };

        tokio::time::timeout(self.config.timeout, fut)
            .await
            .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-timeout"))?
    }
}

/// Convert a fetched [`WorkloadX509Svid`] into a [`super::spiffe::PresentedSvid`]
/// and [`super::spiffe::SpiffeTrustBundle`] for offline mandatory hybrid
/// `Ed25519 + ML-DSA-65` verification.
pub fn workload_x509_to_presented_and_bundle(
    svid: &WorkloadX509Svid,
    bundle_version: &str,
    issued_at: &str,
) -> Result<(super::spiffe::PresentedSvid, super::spiffe::SpiffeTrustBundle), LateDecisionError> {
    let parsed_id = SpiffeId::parse(&svid.spiffe_id)
        .ok_or(LateDecisionError::Spiffe("spiffe-id-invalid"))?;
    let (leaf, intermediates) = svid
        .x509_svid_chain_der
        .split_first()
        .ok_or(LateDecisionError::Spiffe("spiffe-x509-chain-empty"))?;
    let presented = super::spiffe::PresentedSvid::X509Svid {
        leaf_der_base64: base64::engine::general_purpose::STANDARD.encode(leaf),
        intermediates_der_base64: intermediates
            .iter()
            .map(|c| base64::engine::general_purpose::STANDARD.encode(c))
            .collect(),
    };
    let bundle = super::spiffe::SpiffeTrustBundle {
        trust_domain: parsed_id.trust_domain().to_owned(),
        bundle_version: bundle_version.to_owned(),
        x509_root_authorities_der_base64: svid
            .bundle_der
            .iter()
            .map(|c| base64::engine::general_purpose::STANDARD.encode(c))
            .collect(),
        jwt_signing_keys: Vec::new(),
        revoked_x509_serials_hex: Vec::new(),
        revoked_jwt_kids: Vec::new(),
        issued_at: issued_at.to_owned(),
        refresh_hint_seconds: None,
    };
    bundle.validate()?;
    Ok((presented, bundle))
}

// ---------------------------------------------------------------------------
// Minimal deterministic gRPC framing + protobuf wire codec (zero external proc-macros)
// ---------------------------------------------------------------------------

/// Wrap a raw protobuf message in a 5-byte uncompressed gRPC frame.
pub fn encode_grpc_frame(payload: &[u8]) -> Result<Vec<u8>, LateDecisionError> {
    let len = u32::try_from(payload.len())
        .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-frame-overflow"))?;
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(0u8);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Encode `JWTSVIDRequest { repeated string audience = 1; string spiffe_id = 2; }`.
pub fn encode_jwt_svid_request(audiences: &[String], spiffe_id: Option<&str>) -> Vec<u8> {
    let mut buf = Vec::new();
    for aud in audiences {
        pb_write_bytes(&mut buf, 1, aud.as_bytes());
    }
    if let Some(sid) = spiffe_id {
        if !sid.is_empty() {
            pb_write_bytes(&mut buf, 2, sid.as_bytes());
        }
    }
    buf
}

/// Encode `X509SVIDResponse` (used by tests and mock Workload API servers).
pub fn encode_x509_svid_response(resp: &WorkloadX509SvidResponse) -> Vec<u8> {
    let mut buf = Vec::new();
    for svid in &resp.svids {
        let mut entry = Vec::new();
        pb_write_bytes(&mut entry, 1, svid.spiffe_id.as_bytes());
        let mut concat_chain = Vec::new();
        for cert in &svid.x509_svid_chain_der {
            concat_chain.extend_from_slice(cert);
        }
        pb_write_bytes(&mut entry, 2, &concat_chain);
        pb_write_bytes(&mut entry, 3, &svid.x509_svid_key_der);
        let mut concat_bundle = Vec::new();
        for cert in &svid.bundle_der {
            concat_bundle.extend_from_slice(cert);
        }
        pb_write_bytes(&mut entry, 4, &concat_bundle);
        if !svid.hint.is_empty() {
            pb_write_bytes(&mut entry, 5, svid.hint.as_bytes());
        }
        pb_write_bytes(&mut buf, 1, &entry);
    }
    for crl in &resp.crls_der {
        pb_write_bytes(&mut buf, 2, crl);
    }
    for (td, certs) in &resp.federated_bundles {
        let mut map_entry = Vec::new();
        pb_write_bytes(&mut map_entry, 1, td.as_bytes());
        let mut concat = Vec::new();
        for c in certs {
            concat.extend_from_slice(c);
        }
        pb_write_bytes(&mut map_entry, 2, &concat);
        pb_write_bytes(&mut buf, 3, &map_entry);
    }
    buf
}

/// Encode `JWTSVIDResponse` (used by tests and mock Workload API servers).
pub fn encode_jwt_svid_response(svids: &[WorkloadJwtSvid]) -> Vec<u8> {
    let mut buf = Vec::new();
    for s in svids {
        let mut entry = Vec::new();
        pb_write_bytes(&mut entry, 1, s.spiffe_id.as_bytes());
        pb_write_bytes(&mut entry, 2, s.svid.as_bytes());
        if !s.hint.is_empty() {
            pb_write_bytes(&mut entry, 3, s.hint.as_bytes());
        }
        pb_write_bytes(&mut buf, 1, &entry);
    }
    buf
}

fn decode_x509_svid_response(mut input: &[u8]) -> Result<WorkloadX509SvidResponse, LateDecisionError> {
    let mut svids = Vec::new();
    let mut crls_der = Vec::new();
    let mut federated_bundles = BTreeMap::new();
    while !input.is_empty() {
        let (field_num, wire_type, next) = pb_read_tag(input)?;
        input = next;
        let (val, rest) = pb_read_value(input, wire_type)?;
        input = rest;
        match (field_num, wire_type) {
            (1, 2) => svids.push(decode_x509_svid_entry(val)?),
            (2, 2) => crls_der.push(val.to_vec()),
            (3, 2) => {
                let (k, v) = decode_map_string_bytes(val)?;
                federated_bundles.insert(k, split_concatenated_der_certs(&v)?);
            }
            _ => {}
        }
    }
    Ok(WorkloadX509SvidResponse {
        svids,
        crls_der,
        federated_bundles,
    })
}

fn decode_x509_svid_entry(mut input: &[u8]) -> Result<WorkloadX509Svid, LateDecisionError> {
    let mut spiffe_id = String::new();
    let mut chain_raw = Vec::new();
    let mut key_raw = Vec::new();
    let mut bundle_raw = Vec::new();
    let mut hint = String::new();
    while !input.is_empty() {
        let (field_num, wire_type, next) = pb_read_tag(input)?;
        input = next;
        let (val, rest) = pb_read_value(input, wire_type)?;
        input = rest;
        match (field_num, wire_type) {
            (1, 2) => {
                spiffe_id = std::str::from_utf8(val)
                    .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-proto-utf8-invalid"))?
                    .to_owned();
            }
            (2, 2) => chain_raw = val.to_vec(),
            (3, 2) => key_raw = val.to_vec(),
            (4, 2) => bundle_raw = val.to_vec(),
            (5, 2) => {
                hint = std::str::from_utf8(val)
                    .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-proto-utf8-invalid"))?
                    .to_owned();
            }
            _ => {}
        }
    }
    if !swarm_identity_contract::spiffe_id(spiffe_id.as_bytes()) {
        return Err(LateDecisionError::Spiffe("spiffe-id-invalid"));
    }
    Ok(WorkloadX509Svid {
        spiffe_id,
        x509_svid_chain_der: split_concatenated_der_certs(&chain_raw)?,
        x509_svid_key_der: Zeroizing::new(key_raw),
        bundle_der: split_concatenated_der_certs(&bundle_raw)?,
        hint,
    })
}

fn decode_x509_bundles_response(
    mut input: &[u8],
) -> Result<WorkloadX509BundlesResponse, LateDecisionError> {
    let mut crls_der = Vec::new();
    let mut bundles = BTreeMap::new();
    while !input.is_empty() {
        let (field_num, wire_type, next) = pb_read_tag(input)?;
        input = next;
        let (val, rest) = pb_read_value(input, wire_type)?;
        input = rest;
        match (field_num, wire_type) {
            (1, 2) => crls_der.push(val.to_vec()),
            (2, 2) => {
                let (k, v) = decode_map_string_bytes(val)?;
                bundles.insert(k, split_concatenated_der_certs(&v)?);
            }
            _ => {}
        }
    }
    Ok(WorkloadX509BundlesResponse { crls_der, bundles })
}

fn decode_jwt_svid_response(mut input: &[u8]) -> Result<Vec<WorkloadJwtSvid>, LateDecisionError> {
    let mut out = Vec::new();
    while !input.is_empty() {
        let (field_num, wire_type, next) = pb_read_tag(input)?;
        input = next;
        let (val, rest) = pb_read_value(input, wire_type)?;
        input = rest;
        if field_num == 1 && wire_type == 2 {
            let mut sub = val;
            let mut spiffe_id = String::new();
            let mut svid = String::new();
            let mut hint = String::new();
            while !sub.is_empty() {
                let (fn2, wt2, n2) = pb_read_tag(sub)?;
                sub = n2;
                let (v2, r2) = pb_read_value(sub, wt2)?;
                sub = r2;
                match (fn2, wt2) {
                    (1, 2) => {
                        spiffe_id = std::str::from_utf8(v2)
                            .map_err(|_| {
                                LateDecisionError::Spiffe("spiffe-workload-proto-utf8-invalid")
                            })?
                            .to_owned();
                    }
                    (2, 2) => {
                        svid = std::str::from_utf8(v2)
                            .map_err(|_| {
                                LateDecisionError::Spiffe("spiffe-workload-proto-utf8-invalid")
                            })?
                            .to_owned();
                    }
                    (3, 2) => {
                        hint = std::str::from_utf8(v2)
                            .map_err(|_| {
                                LateDecisionError::Spiffe("spiffe-workload-proto-utf8-invalid")
                            })?
                            .to_owned();
                    }
                    _ => {}
                }
            }
            if !swarm_identity_contract::spiffe_id(spiffe_id.as_bytes()) {
                return Err(LateDecisionError::Spiffe("spiffe-id-invalid"));
            }
            out.push(WorkloadJwtSvid {
                spiffe_id,
                svid,
                hint,
            });
        }
    }
    Ok(out)
}

fn decode_jwt_bundles_response(
    mut input: &[u8],
) -> Result<WorkloadJwtBundlesResponse, LateDecisionError> {
    let mut bundles = BTreeMap::new();
    while !input.is_empty() {
        let (field_num, wire_type, next) = pb_read_tag(input)?;
        input = next;
        let (val, rest) = pb_read_value(input, wire_type)?;
        input = rest;
        if field_num == 1 && wire_type == 2 {
            let (k, v) = decode_map_string_bytes(val)?;
            bundles.insert(k, v);
        }
    }
    Ok(WorkloadJwtBundlesResponse { bundles })
}

fn decode_map_string_bytes(mut input: &[u8]) -> Result<(String, Vec<u8>), LateDecisionError> {
    let mut key = String::new();
    let mut value = Vec::new();
    while !input.is_empty() {
        let (field_num, wire_type, next) = pb_read_tag(input)?;
        input = next;
        let (val, rest) = pb_read_value(input, wire_type)?;
        input = rest;
        match (field_num, wire_type) {
            (1, 2) => {
                key = std::str::from_utf8(val)
                    .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-proto-utf8-invalid"))?
                    .to_owned();
            }
            (2, 2) => value = val.to_vec(),
            _ => {}
        }
    }
    Ok((key, value))
}

/// Split concatenated ASN.1 DER X.509 certificates (as returned by the SPIFFE
/// Workload API `x509_svid` and `bundle` fields) into individual DER byte vectors.
pub fn split_concatenated_der_certs(mut raw: &[u8]) -> Result<Vec<Vec<u8>>, LateDecisionError> {
    let mut certs = Vec::new();
    while !raw.is_empty() {
        if raw.len() < 2 || raw[0] != 0x30 {
            return Err(LateDecisionError::Spiffe("spiffe-x509-der-concat-invalid"));
        }
        let first_len = raw[1];
        let (len, header_len) = if first_len & 0x80 == 0 {
            (first_len as usize, 2usize)
        } else {
            let count = (first_len & 0x7f) as usize;
            if count == 0 || count > 4 || raw.len() < 2 + count {
                return Err(LateDecisionError::Spiffe("spiffe-x509-der-concat-invalid"));
            }
            let mut l = 0usize;
            for &b in &raw[2..2 + count] {
                l = (l << 8) | (b as usize);
            }
            (l, 2 + count)
        };
        let end = header_len
            .checked_add(len)
            .ok_or(LateDecisionError::Spiffe("spiffe-x509-der-concat-invalid"))?;
        if end > raw.len() {
            return Err(LateDecisionError::Spiffe("spiffe-x509-der-concat-invalid"));
        }
        certs.push(raw[..end].to_vec());
        raw = &raw[end..];
    }
    Ok(certs)
}

fn pb_write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn pb_write_bytes(out: &mut Vec<u8>, field_num: u32, bytes: &[u8]) {
    pb_write_varint(out, ((field_num as u64) << 3) | 2);
    pb_write_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn pb_read_varint(input: &[u8]) -> Result<(u64, &[u8]), LateDecisionError> {
    let mut result = 0u64;
    let mut shift = 0u32;
    for (idx, &byte) in input.iter().enumerate() {
        if shift >= 64 {
            return Err(LateDecisionError::Spiffe("spiffe-workload-proto-varint-overflow"));
        }
        result |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok((result, &input[idx + 1..]));
        }
        shift += 7;
    }
    Err(LateDecisionError::Spiffe("spiffe-workload-proto-truncated"))
}

fn pb_read_tag(input: &[u8]) -> Result<(u32, u8, &[u8]), LateDecisionError> {
    let (tag, rest) = pb_read_varint(input)?;
    let wire_type = (tag & 0x07) as u8;
    let field_num = u32::try_from(tag >> 3)
        .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-proto-tag-invalid"))?;
    Ok((field_num, wire_type, rest))
}

fn pb_read_value<'a>(input: &'a [u8], wire_type: u8) -> Result<(&'a [u8], &'a [u8]), LateDecisionError> {
    match wire_type {
        0 => {
            let (_, rest) = pb_read_varint(input)?;
            Ok((&[], rest))
        }
        1 => {
            if input.len() < 8 {
                return Err(LateDecisionError::Spiffe("spiffe-workload-proto-truncated"));
            }
            Ok((&input[..8], &input[8..]))
        }
        2 => {
            let (len, rest) = pb_read_varint(input)?;
            let len = usize::try_from(len)
                .map_err(|_| LateDecisionError::Spiffe("spiffe-workload-proto-length-overflow"))?;
            if len > rest.len() {
                return Err(LateDecisionError::Spiffe("spiffe-workload-proto-truncated"));
            }
            Ok((&rest[..len], &rest[len..]))
        }
        5 => {
            if input.len() < 4 {
                return Err(LateDecisionError::Spiffe("spiffe-workload-proto-truncated"));
            }
            Ok((&input[..4], &input[4..]))
        }
        _ => Err(LateDecisionError::Spiffe("spiffe-workload-proto-wire-invalid")),
    }
}
