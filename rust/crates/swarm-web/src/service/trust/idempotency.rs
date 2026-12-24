//! HTTP binding for Trust request admission. The engine's action key, event
//! fingerprint and simulated receipt remain the authoritative durable state.

use super::HttpServiceError;
use http::{Method, Request};
use serde::Deserialize;

/// Extract only the required key using the same wire decoder as Trust. Serde
/// rejects a duplicate or non-string key. Full command/schema validation stays
/// with the engine, which will receive the original unmodified bytes.
#[derive(Deserialize)]
struct RequestKey {
    idempotency_key: String,
}

/// If the caller supplies the optional HTTP Idempotency-Key, admit it only on
/// POST request and only when its single quoted ASCII identifier exactly
/// matches the command's internal key. Invalid form, multiple occurrences,
/// unsupported operation or disagreement refuse before opening the Root.
/// Returns `Ok(true)` when a valid header was supplied and bound, or
/// `Ok(false)` when absent (preserving legacy JSON clients). This pure binding
/// neither authenticates the caller nor performs replay, IO, mutation or effect.
pub(super) fn validate(
    request: &Request<Vec<u8>>,
    operation: &str,
) -> Result<bool, HttpServiceError> {
    let values = request.headers().get_all("idempotency-key");
    let mut values = values.iter();
    let Some(value) = values.next() else {
        return Ok(false);
    };
    if values.next().is_some() {
        return Err(HttpServiceError::Refused(
            "trust-idempotency-header-duplicate",
        ));
    }
    if request.method() != Method::POST || operation != "request" {
        return Err(HttpServiceError::Refused(
            "trust-idempotency-header-operation",
        ));
    }
    // Reuse the single authoritative RFC 8941 quoted-string parser shared with
    // the loopback IETF HTTPAPI -09 connector (trims RFC 9110 OWS outside quotes
    // only; rejects parameters, lists, bare tokens, inner whitespace and non-ASCII).
    let key = value
        .to_str()
        .ok()
        .and_then(|raw| crate::trust_http_connector::parse_idempotency_key_header(raw).ok())
        .ok_or(HttpServiceError::Refused(
            "trust-idempotency-header-invalid",
        ))?;
    let body: RequestKey =
        swarm_wire_json::decode(request.body()).map_err(HttpServiceError::Json)?;
    if key != body.idempotency_key {
        return Err(HttpServiceError::Refused(
            "trust-idempotency-header-mismatch",
        ));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::validate;
    use http::{header::HeaderValue, Method, Request};
    use std::error::Error;

    fn req(method: Method, headers: &[HeaderValue], body: &[u8]) -> Request<Vec<u8>> {
        let mut builder = Request::builder()
            .method(method)
            .uri("/api/v1/trust-actions");
        for header in headers {
            builder = builder.header("idempotency-key", header.clone());
        }
        builder.body(body.to_vec()).unwrap()
    }

    #[test]
    fn absent_header_preserves_legacy_callers() {
        assert_eq!(
            validate(&req(Method::POST, &[], b"{}"), "request").unwrap(),
            false
        );
        assert_eq!(
            validate(&req(Method::POST, &[], b"{}"), "commit").unwrap(),
            false
        );
        assert_eq!(
            validate(&req(Method::GET, &[], b""), "show").unwrap(),
            false
        );
    }

    #[test]
    fn valid_quoted_identifiers_bind_exact_json_key_including_bounds() {
        let max_key = "a".repeat(100);
        for key in ["k", "http-intent_1", max_key.as_str()] {
            let header = HeaderValue::from_str(&format!("\"{key}\"")).unwrap();
            let body = format!("{{\"idempotency_key\":\"{key}\",\"amount_minor\":450}}");
            assert_eq!(
                validate(&req(Method::POST, &[header], body.as_bytes()), "request").unwrap(),
                true
            );
        }
        // RFC 9110 OWS (SP / HTAB) outside the quotes is accepted via the shared parser.
        let ows_header = HeaderValue::from_static(" \t \"http-intent_1\" \t ");
        let body = br#"{"idempotency_key":"http-intent_1","amount_minor":450}"#;
        assert_eq!(
            validate(&req(Method::POST, &[ows_header], body), "request").unwrap(),
            true
        );
    }

    #[test]
    fn rejects_duplicate_operation_syntax_mismatch_and_json_errors_with_stable_codes() {
        let valid_body = br#"{"idempotency_key":"http-intent-1"}"#;
        let valid_header = HeaderValue::from_static("\"http-intent-1\"");

        let err = validate(
            &req(
                Method::POST,
                &[valid_header.clone(), valid_header.clone()],
                valid_body,
            ),
            "request",
        )
        .unwrap_err();
        assert_eq!(err.code(), "trust-idempotency-header-duplicate");

        for (method, op) in [
            (Method::POST, "commit"),
            (Method::POST, "reconcile"),
            (Method::POST, "approve"),
            (Method::GET, "show"),
            (Method::HEAD, "show"),
        ] {
            let err = validate(&req(method, &[valid_header.clone()], valid_body), op).unwrap_err();
            assert_eq!(err.code(), "trust-idempotency-header-operation");
        }

        let too_long = format!("\"{}\"", "a".repeat(101));
        for raw in [
            b"http-intent-1".as_slice(),
            b"\"\"",
            b"\"",
            b"",
            b"\"http-intent-1\";p=1",
            b"\"http-intent-1\", \"http-intent-1\"",
            b"\" http-intent-1 \"",
            b"\"\xff\"",
            too_long.as_bytes(),
        ] {
            let header = HeaderValue::from_bytes(raw).unwrap();
            let err = validate(&req(Method::POST, &[header], valid_body), "request").unwrap_err();
            assert_eq!(err.code(), "trust-idempotency-header-invalid");
        }

        let other = HeaderValue::from_static("\"http-intent-2\"");
        let err = validate(&req(Method::POST, &[other], valid_body), "request").unwrap_err();
        assert_eq!(err.code(), "trust-idempotency-header-mismatch");

        for bad_body in [
            b"".as_slice(),
            b"{}",
            b"[]",
            br#"{"idempotency_key":123}"#,
            br#"{"idempotency_key":null}"#,
            br#"{"idempotency_key":"http-intent-1","idempotency_key":"http-intent-1"}"#,
        ] {
            let err = validate(
                &req(Method::POST, &[valid_header.clone()], bad_body),
                "request",
            )
            .unwrap_err();
            assert_eq!(err.code(), "web-document-invalid");
            assert!(err.source().is_some());
        }
    }
}
