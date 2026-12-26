use std::time::Duration;

use pi_ext_sdk::Key;
use serde_json::json;
use tokio::io::BufReader;
use tokio::net::UnixListener;
use tokio::sync::oneshot;

use super::{Agents, AgentsView, End};
use crate::config::Config;
use crate::paths::Paths;
use crate::peer::{read_message, write_message};
use crate::proto::{PROTOCOL_VERSION, methods as m};
use crate::tui::View;

#[tokio::test]
async fn a_slow_preview_does_not_block_navigation_or_exit() {
    let root = tempfile::tempdir().unwrap();
    let mut paths = Paths::for_agent_dir(root.path());
    paths.endpoint = root
        .path()
        .join("daemon.sock")
        .to_string_lossy()
        .into_owned();
    let listener = UnixListener::bind(&paths.endpoint).unwrap();
    let (started, wait) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let (reader, mut writer) = socket.into_split();
        let mut reader = BufReader::new(reader);
        let mut started = Some(started);
        while let Some(req) = read_message(&mut reader).await.unwrap() {
            let result = match req["method"].as_str().unwrap() {
                m::HELLO => json!({"protocol": PROTOCOL_VERSION, "daemon": {}}),
                m::SUBSCRIBE => json!({}),
                m::LIST => json!([{"id":"a"}, {"id":"b"}]),
                m::TRANSCRIPT if req["params"]["id"] == "a" => {
                    started.take().unwrap().send(()).unwrap();
                    continue;
                }
                m::TRANSCRIPT => json!([]),
                method => panic!("unexpected method {method}"),
            };
            let reply = json!({"jsonrpc":"2.0", "id":req["id"], "result":result});
            write_message(&mut writer, &reply).await.unwrap();
        }
    });
    let exercise = async {
        let mut view =
            AgentsView::open(paths, Agents::new(String::new()), &Config::default()).await;
        view.key(Key::Char(' ')).await;
        tokio::select! {
            result = wait => result.unwrap(),
            _ = view.next_event() => panic!("the first preview should still be pending"),
        }
        view.key(Key::Down).await;
        let update = view.next_event().await;
        view.on_event(update).await;
        assert_eq!(view.state.transcript.as_ref().unwrap().0, "b");
        view.key(Key::Up).await;
        assert_eq!(view.key(Key::Ctrl('d')).await, Some(End::Shell));
        drop(view);
        server.await.unwrap();
    };
    tokio::time::timeout(Duration::from_secs(2), exercise)
        .await
        .unwrap();
}
