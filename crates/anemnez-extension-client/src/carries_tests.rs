//! Every call rides what it is handed: a layer over the channel sees each one (METRICS.md §6's gap, Q's ask).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anemnez_clock::ManualClock;
use hydramq_events::wire::AsyncCall as _;

use super::*;

type Seen = Arc<Mutex<Vec<(String, Option<String>)>>>;

/// A channel under a layer that stamps each request, as the SDK's traced channel does: what reaches the wire is recorded
/// with its stamp, and answered unimplemented.
fn stamped(seen: &Seen) -> impl Carries {
    let seen = Arc::clone(seen);
    let wire = tower::service_fn(move |request: http::Request<tonic::body::BoxBody>| {
        let stamp = request.headers().get("traceparent").and_then(|v| v.to_str().ok()).map(str::to_owned);
        seen.lock().unwrap().push((request.uri().path().to_owned(), stamp));
        std::future::ready(Ok::<_, std::convert::Infallible>(tonic::Status::unimplemented("recorded").into_http()))
    });
    tower::ServiceBuilder::new()
        .map_request(|mut request: http::Request<tonic::body::BoxBody>| {
            request.headers_mut().insert("traceparent", http::HeaderValue::from_static("00-ab-cd-01"));
            request
        })
        .service(wire)
}

/// The five calls, each over one layered channel: every one reaches the wire stamped. Red with any call on a channel of
/// its own, since none then takes the layer at all.
#[tokio::test]
async fn every_call_rides_the_layer_it_is_handed() {
    let seen = Seen::default();
    let manual = ManualClock::new();
    let clock = manual.clock();
    let within = Duration::from_secs(5);
    let metadata = tonic::metadata::MetadataMap::new;

    assert!(unary(stamped(&seen), "/t.v1.T/Get", Vec::new(), metadata()).await.is_err());
    assert!(events_page(stamped(&seen), "/t.v1.T/Events", Vec::new(), metadata(), &clock, 1, within).await.is_err());
    assert!(health::health(stamped(&seen), &clock, within).await.is_err());
    assert!(events::EventsCall::new(stamped(&seen), clock.clone()).call(&[], within).await.is_err());
    assert!(events::EventsFrames::open(stamped(&seen), clock, &[], within).await.is_err());

    let stamp = || Some("00-ab-cd-01".to_owned());
    let want = ["/t.v1.T/Get", "/t.v1.T/Events", health::HEALTH_PATH, events::CALL_PATH, events::WATCH_PATH];
    let want: Vec<_> = want.into_iter().map(|path| (path.to_owned(), stamp())).collect();
    assert_eq!(*seen.lock().unwrap(), want);
}

/// A plain channel still carries a call, by itself and under a layer: the bound is every such service's, never a list.
#[test]
fn a_channel_and_a_layered_channel_carry() {
    fn carries(_: impl Carries) {}
    let channel = || tonic::transport::Endpoint::from_static("http://never.dialled").connect_lazy();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let _inside = runtime.enter();
    carries(channel());
    carries(tower::ServiceBuilder::new().map_request(|r: http::Request<tonic::body::BoxBody>| r).service(channel()));
}
