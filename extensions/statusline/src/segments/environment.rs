use std::sync::OnceLock;

pub(super) fn dir_name(path: &std::path::Path, home: Option<&std::path::Path>) -> String {
    if home.is_some_and(|home| home == path) {
        return "~".to_string();
    }
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

pub(super) fn user_and_host() -> &'static (Option<String>, Option<String>) {
    static CELL: OnceLock<(Option<String>, Option<String>)> = OnceLock::new();
    CELL.get_or_init(|| {
        let env = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        };
        let host = env(&["HOSTNAME", "COMPUTERNAME"]).or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|name| name.trim().to_string())
                .filter(|n| !n.is_empty())
        });
        (
            env(&["USER", "USERNAME"]),
            host.map(|host| host.split('.').next().unwrap_or(&host).to_string()),
        )
    })
}
