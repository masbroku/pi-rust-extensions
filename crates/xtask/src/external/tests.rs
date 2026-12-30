use super::*;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const CATALOG: &str = r#"{"extensions":[
    {"name":"todo","version":"1.0.0"},
    {"name":"outside","external":true,"binary":"pi-ext-outside","platforms":["x86_64-unknown-linux-musl"]}
]}"#;

fn pins(path: &str) -> BTreeMap<String, String> {
    parse_pins(&format!(
        "100644 {COMMIT} 0\t{DIR}README.md\n160000 {COMMIT} 0\t{path}\n"
    ))
}

fn modules(url: &str, update: &str) -> BTreeMap<String, Module> {
    parse_modules(&format!(
        "submodule.a.b.path=external/outside\nsubmodule.a.b.url={url}\nsubmodule.a.b.update={update}\n"
    ))
}

fn resolved(catalog: &str, pin: &str, url: &str, update: &str) -> Result<Vec<External>, String> {
    let found = |_: &str, commit: &str, binary: &str| {
        assert_eq!((commit, binary), (COMMIT, "pi-ext-outside"));
        Ok(Crate {
            package: "outside-crate".into(),
            version: "2.3.4".into(),
        })
    };
    resolve(&entries(catalog)?, &pins(pin), &modules(url, update), found)
}

#[test]
fn a_pin_gives_the_commit_version_and_builds() {
    let url = "https://github.com/acme/outside.git";
    let externals = resolved(CATALOG, "external/outside", url, "none").unwrap();
    let platforms = vec!["x86_64-unknown-linux-musl".to_string()];
    assert_eq!(
        externals,
        [External {
            name: "outside".into(),
            binary: "pi-ext-outside".into(),
            args: Vec::new(),
            package: "outside-crate".into(),
            version: "2.3.4".into(),
            repository: "https://github.com/acme/outside".into(),
            commit: COMMIT.into(),
            platforms,
        }]
    );
    assert_eq!(
        builds(&externals),
        json!([{
            "name": "outside", "target": "x86_64-unknown-linux-musl", "os": "ubuntu-latest", "zig": true
        }])
    );
    assert_eq!(builds(&[]), json!([]));
}

#[test]
fn extensions_build_for_every_target_by_default() {
    let catalog = CATALOG.replace(r#","platforms":["x86_64-unknown-linux-musl"]"#, "");
    let externals = resolved(&catalog, "external/outside", "https://x.test/a", "none").unwrap();
    assert_eq!(builds(&externals).as_array().unwrap().len(), TARGETS.len());
}

#[test]
fn rejects_entries_and_submodules_that_do_not_match() {
    let url = "https://github.com/acme/outside";
    for (catalog, pin, url, update, expected) in [
        (
            r#"{"extensions":[]}"#,
            "external/outside",
            url,
            "none",
            "no external entry",
        ),
        (
            r#"{"extensions":[]}"#,
            "external/a/b",
            url,
            "none",
            "external/a/b: marketplace.json",
        ),
        (
            CATALOG,
            "elsewhere/outside",
            url,
            "none",
            "no external entry",
        ),
        (
            CATALOG,
            "external/outside",
            "git@github.com:acme/outside",
            "none",
            "must start with https",
        ),
        (
            CATALOG,
            "external/outside",
            url,
            "checkout",
            "update = none",
        ),
    ] {
        let error = resolved(catalog, pin, url, update).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let missing = resolve(
        &entries(CATALOG).unwrap(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        |_, _, _| unreachable!(),
    );
    assert_eq!(missing.unwrap_err(), "external/outside is not a submodule");
}

#[test]
fn finds_the_crate_of_a_binary_target() {
    let metadata = json!({ "packages": [
        { "name": "lib", "version": "0.1.0", "targets": [{ "name": "outside", "kind": ["lib"] }] },
        { "name": "app", "version": "0.2.0", "targets": [{ "name": "outside", "kind": ["bin"] }] },
    ]});
    assert_eq!(find_binary(&metadata, "outside").unwrap().package, "app");
    assert!(find_binary(&metadata, "other").is_none());
}
