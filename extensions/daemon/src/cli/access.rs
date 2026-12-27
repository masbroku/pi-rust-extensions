//! The folder access line of `pi daemon doctor`. The check runs in the daemon, whose folder
//! access on macOS can differ from this terminal's.

use serde_json::json;

use crate::client::Client;
use crate::proto::methods;

/// The level (0 ok, 1 warning, 2 problem), title, and detail of the folder access check.
pub async fn folder_check(client: &Client) -> (u8, String, String) {
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(err) => return (1, "cannot check folder access".into(), err.to_string()),
    };
    let path = cwd.to_string_lossy().into_owned();
    let answer = client
        .call_value(methods::DAEMON_ACCESS, json!({ "path": path }))
        .await;
    match answer {
        Ok(answer) => match answer["error"].as_str() {
            None => (
                0,
                "the daemon can read this folder".into(),
                crate::util::tilde(&path),
            ),
            Some(error) => (2, "the daemon cannot read this folder".into(), error.into()),
        },
        Err(err) if err.code == -32601 => (
            1,
            "this daemon cannot check folder access".into(),
            format!("`{}` updates it", super::daemon_hint("restart")),
        ),
        Err(err) => (1, "cannot check folder access".into(), err.message),
    }
}
