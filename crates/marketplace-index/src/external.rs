use serde::Deserialize;

/// An extension from another repository at its pinned commit, as `cargo xtask external` prints it.
#[derive(Debug, Clone, Deserialize)]
pub struct External {
    pub name: String,
    pub binary: String,
    pub version: String,
    /// `https` URL of the repository.
    pub repository: String,
    pub commit: String,
    pub platforms: Vec<String>,
}
