use std::time::Duration;

use serde_json::json;

use super::{MAX_BACKLOG, Peer, read_message};

#[tokio::test]
async fn a_hello_line_without_an_end_fails_at_the_limit() {
    let mut endless = tokio::io::BufReader::new(tokio::io::repeat(b'x'));
    let err = read_message(&mut endless).await.unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

#[tokio::test]
async fn a_hello_line_reads_one_message() {
    let mut reader = tokio::io::BufReader::new(&b"{\"id\":0}\n{\"id\":1}\n"[..]);
    let first = read_message(&mut reader).await.unwrap().unwrap();
    assert_eq!(first["id"], 0);
    let second = read_message(&mut reader).await.unwrap().unwrap();
    assert_eq!(second["id"], 1);
}

#[tokio::test]
async fn a_side_that_stops_reading_is_disconnected_past_the_backlog() {
    let (ours, _theirs) = tokio::io::duplex(64);
    let (reader, writer) = tokio::io::split(ours);
    let peer = Peer::start(reader, writer, None, None);
    let text = "x".repeat(4 << 20);
    let mut queued = 0;
    while peer.notify("event", json!({ "text": text })) {
        queued += text.len();
        assert!(queued <= MAX_BACKLOG, "the backlog grew past its limit");
    }
    tokio::time::timeout(Duration::from_secs(5), peer.closed())
        .await
        .expect("the connection should close");
    assert!(!peer.notify("event", json!({})));
}
