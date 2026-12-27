use super::connect;

#[cfg(unix)]
#[tokio::test]
async fn a_client_connects_to_an_endpoint_of_this_user() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("daemon.sock");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let accept = tokio::spawn(async move { listener.accept().await.map(|_| ()) });
    assert!(connect(&path.to_string_lossy()).await.is_ok());
    accept.await.unwrap().unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn a_client_connects_to_an_endpoint_of_this_user() {
    let name = format!(r"\\.\pipe\pi-daemon-test-{}", std::process::id());
    let server = crate::sys::windows::create_pipe_server(&name, true).unwrap();
    let accept = tokio::spawn(async move { server.connect().await });
    assert!(connect(&name).await.is_ok());
    accept.await.unwrap().unwrap();
}
