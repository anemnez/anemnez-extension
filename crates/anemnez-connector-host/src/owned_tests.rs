//! The owner's rows: an ask runs on the log, a closed log opens again at once and refuses its old handle, and an entry
//! reads back only as its own kind.

use hydramq_log::Append;

use super::*;

#[tokio::test]
async fn a_closed_log_opens_again_and_its_old_handle_is_refused() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let (log, cuts) = Owned::open(dir.path(), "calls", Settings::default()).expect("opened");
    assert!(cuts.is_empty());
    let entry = encode("a.kind", "hello").expect("encoded");
    let at = log.with(move |p| p.append(&[entry.as_slice()], Append::default())).await.expect("ran");
    assert_eq!(at.expect("appended"), 0..1);
    log.close().await;
    assert!(log.with(|p| p.start()).await.is_err(), "a closed log's handle is refused");
    let (again, _) = Owned::open(dir.path(), "calls", Settings::default()).expect("opened again at once");
    let read = again.with(|p| p.read(0, 10)).await.expect("ran").expect("read");
    assert_eq!(decode("a.kind", &read[0].message).expect("its kind"), "hello");
    assert!(decode("another.kind", &read[0].message).is_err(), "an entry reads only as its own kind");
}
