//! The SWL_ catalogue for the cockpit: the document of `swarm-rust swl list
//! --json`, read only.
use super::{HttpServiceError as E, RouteBody};
use http::{Method, Request};
use swarm_engine::{swl_listing, SwlCatalogueError, SwlListing};

/// Reply with the modules declared in this binary.
///
/// GET and HEAD only, without a query: any other method or parameter is refused
/// before the catalogue is read. Opens no project, runs no recipe and activates
/// nothing; the reply states declarations, never test results. An invalid
/// embedded catalogue is a server failure with its own code, never an empty
/// list. Session and rights are checked by the shared admission before this.
pub(super) fn catalogue(request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return Err(E::Method("GET, HEAD"));
    }
    if request.uri().query().is_some() {
        return Err(E::Refused("swl-query-invalid"));
    }
    publish(swl_listing())
}

/// Encode a listing, or keep the cause of its refusal.
fn publish(listing: Result<SwlListing, SwlCatalogueError>) -> Result<RouteBody, E> {
    let listing = listing.map_err(|e| E::SwlCatalogue(Box::new(e)))?;
    serde_json::to_vec(&listing).map(RouteBody::plain).map_err(E::ResponseJson)
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::StatusCode;
    use std::error::Error;

    fn ask(method: Method, uri: &str) -> Result<RouteBody, E> {
        catalogue(&Request::builder().method(method).uri(uri).body(Vec::new()).unwrap())
    }

    #[test]
    fn read_returns_every_declared_module_and_its_evidence() {
        let body: serde_json::Value = serde_json::from_slice(&ask(Method::GET, "/api/v1/swl-catalogue").ok().unwrap().bytes).unwrap();
        let listing = swl_listing().unwrap();
        assert_eq!(body, serde_json::to_value(&listing).unwrap());
        assert_eq!(body["modules"].as_array().unwrap().len(), listing.modules.len());
        assert!(!listing.modules.is_empty());
        for key in ["kind", "stage", "lite", "swarm", "limits", "recipe", "setting"] {
            assert!(body["modules"][0].get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn writes_and_parameters_are_refused() {
        for method in [Method::POST, Method::PUT, Method::DELETE] {
            let refused = ask(method, "/api/v1/swl-catalogue").err().unwrap();
            assert_eq!((refused.code(), refused.status()), ("web-method-refused", StatusCode::METHOD_NOT_ALLOWED));
        }
        let refused = ask(Method::GET, "/api/v1/swl-catalogue?stage=attached").err().unwrap();
        assert_eq!((refused.code(), refused.status()), ("swl-query-invalid", StatusCode::BAD_REQUEST));
    }

    #[test]
    fn an_invalid_catalogue_is_a_server_failure_with_its_cause() {
        let broken = swarm_engine::swl_catalogue().unwrap().module("SWL_X_ABSENT").err().unwrap();
        let code = broken.code();
        let refused = publish(Err(broken)).err().unwrap();
        assert_eq!((refused.code(), refused.status()), (code, StatusCode::INTERNAL_SERVER_ERROR));
        assert!(refused.source().is_some());
    }
}
