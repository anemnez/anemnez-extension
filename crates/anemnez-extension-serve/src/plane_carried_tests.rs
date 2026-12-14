//! A carried GET or HEAD under a prefix its product declared (ergon:M/carried-http-reads; K m/23): the pure
//! judgement on [`HttpReads`], and through [`ApiPlaneLayer`], where it alone reaches the product's own HTTP routes.

use crate::accepted::Judged;
use crate::plane::{ApiPlaneLayer, Far, HttpReads, Reads};
use crate::plane_tests::{Seen, carried};

/// A product's declared carried reads admit a GET or HEAD at a prefix or under it by whole segments, on a plain path,
/// and nothing else: no other method, no neighbouring name, no climb out by `.` or `..`, plain or percent-encoded.
#[test]
fn a_declared_carried_read_admits_get_and_head_under_its_prefix_alone() {
    use http::Method;
    let reads = HttpReads::of(["/files/", "/api/v1"]).expect("plain prefixes");
    for path in ["/files", "/files/a", "/files/a/b.txt", "/api/v1/who"] {
        assert!(reads.admits(&Method::GET, path), "{path}");
        assert!(reads.admits(&Method::HEAD, path), "{path}");
    }
    for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH, Method::OPTIONS] {
        assert!(!reads.admits(&method, "/files/a"), "{method}: a read is GET or HEAD alone");
    }
    for path in ["/filesystem", "/api/v10", "/files/../admin", "/files/%2e%2E/admin", "/files/a%2Fb", "/other", "files"]
    {
        assert!(!reads.admits(&Method::GET, path), "{path}");
    }
    assert!(!HttpReads::default().admits(&Method::GET, "/files"), "none declared, none read");
}

/// No declared prefix can cover the root, a gRPC service path or a contract face: its first segment is neither empty
/// nor holds a `.`, so a carried GET never reaches a gRPC method through it. Refused by the prefix it names.
#[test]
fn a_prefix_that_could_cover_a_grpc_path_is_refused() {
    for prefix in ["/", "", "files", "/anemnez.extension.v1.Describe", "/minion.v1.Minion/AppsList", "/a/../b", "//x"] {
        assert_eq!(HttpReads::of([prefix]).err(), Some(prefix), "{prefix:?}");
    }
}

/// No declared prefix can open one of the SDK's own routes to a carried caller: `/~` and under it, `/metrics`, `/health`
/// (D's ruling, the SDK root is closed), said in any case or percent-encoded, are refused by the prefix they name, while
/// a product's own name that merely begins alike is its own.
#[test]
fn a_prefix_under_the_sdks_root_is_refused() {
    for prefix in ["/~", "/~/", "/~/logs", "/%7E/logs", "/metrics", "/metrics/", "/Health", "/health/live"] {
        assert_eq!(HttpReads::of([prefix]).err(), Some(prefix), "{prefix:?}");
    }
    for prefix in ["/metricsfoo", "/healthy", "/files/metrics", "/files/~"] {
        assert!(HttpReads::of([prefix]).is_ok(), "{prefix:?}: a product's own");
    }
}

/// Through the layer: a carried GET under a declared prefix reaches the product's route; a carried PUT there, a GET
/// elsewhere, and a GET under no declaration are refused carried-write-unbound before any route sees them. SEEN RED
/// with the layer's arm left out (the GET refused as today).
#[tokio::test]
async fn the_layer_lets_a_carried_get_reach_a_declared_http_read_alone() {
    use tower_layer::Layer as _;
    use tower_service::Service as _;
    async fn sent(layer: &ApiPlaneLayer, method: http::Method, path: &str) -> (http::StatusCode, bool) {
        let seen = Seen::<Judged>::default();
        let mut service = layer.layer(seen.clone());
        let mut request =
            http::Request::builder().method(method).uri(path).body(tonic::body::empty_body()).expect("a request");
        request.extensions_mut().insert(carried(Some("node-b")));
        let response = service.call(request).await.expect("answered");
        (response.status(), seen.got().is_some())
    }
    // The far rule names every path sent, so each carried call meets the HTTP reads rule this row judges (since
    // NO_FAR_RULE_ENFORCED, a plane naming none refuses it first).
    let named = || ApiPlaneLayer::new(Reads::default()).far(Far::Named(&["/files/a", "/admin", "/files/../x"]));
    let declared = named().http_reads(HttpReads::of(["/files"]).expect("plain"));
    assert_eq!(sent(&declared, http::Method::GET, "/files/a").await, (http::StatusCode::OK, true), "served");
    assert_eq!(sent(&declared, http::Method::HEAD, "/files/a").await, (http::StatusCode::OK, true), "served");
    for (method, path) in
        [(http::Method::PUT, "/files/a"), (http::Method::GET, "/admin"), (http::Method::GET, "/files/../x")]
    {
        let (status, reached) = sent(&declared, method.clone(), path).await;
        assert!(!reached, "{method} {path}: refused before any route");
        assert_ne!(status, http::StatusCode::OK, "{method} {path}");
    }
    let undeclared = named();
    assert!(!sent(&undeclared, http::Method::GET, "/files/a").await.1, "none declared: refused as today");
}
