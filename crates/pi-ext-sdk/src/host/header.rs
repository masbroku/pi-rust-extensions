use serde_json::{Value, json};

use super::{Host, lines};
use crate::error::Result;

/// The startup header (surface `header`, feature `ui.setHeader`). pi draws it in `tui` mode only.
impl Host {
    /// Replaces the logo, version, and key hints with lines.
    pub async fn set_header<I, S>(&self, lines_: I) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let params = json!({ "lines": lines(lines_) });
        self.call("ui.setHeader", params).await.map(drop)
    }

    /// `set_header` with different lines while tool output is expanded.
    pub async fn set_header_with_expanded<I, S, J, T>(&self, lines_: I, expanded: J) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
        J: IntoIterator<Item = T>,
        T: Into<String>,
    {
        let params = json!({ "lines": lines(lines_), "expandedLines": lines(expanded) });
        self.call("ui.setHeader", params).await.map(drop)
    }

    /// Restores the built-in header; a header that another extension set stays.
    pub async fn clear_header(&self) -> Result<()> {
        let params = json!({ "lines": Value::Null });
        self.call("ui.setHeader", params).await.map(drop)
    }
}
