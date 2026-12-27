use super::read_message;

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
