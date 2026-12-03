//! Every error the Rust code can raise has a line in `shared/errors/registry.json`: the entry on the docs' error
//! page, a planned entry (`todo`), or why it needs none. The app's errorReference.test.ts checks the renderer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Errors with a hand-written `Display`, which the `#[error]` scan cannot see. Enums give a key per variant.
const HAND_WRITTEN: &[&str] = &[
    "ErrorKind",
    "FailureKind",
    "Unavailable",
    "ListError",
    "IpcError",
    "RpcError",
    "RuntimeUnavailable",
    "KeystoreError",
    "KeyError",
    "CdpError",
    "ProviderError",
];

/// The registry's keys, from both of its maps: `errors` and `todo`.
fn registry_keys() -> BTreeSet<String> {
    let registry = draggy_testkit::shared("errors/registry.json");
    ["errors", "todo"]
        .iter()
        .flat_map(|map| registry[map].as_object().expect(map).keys().cloned())
        .collect()
}

/// Each Rust source file with the crate its keys are named after: `app` for the shell, `sandbox` for its launcher.
fn sources() -> Vec<(String, String)> {
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut roots = vec![
        ("app".to_owned(), core.join("../app/src-tauri/src")),
        ("sandbox".to_owned(), core.join("../app/sandbox/src")),
    ];
    for dir in fs::read_dir(core.join("crates")).expect("crates").flatten() {
        roots.push((
            dir.file_name().to_string_lossy().into_owned(),
            dir.path().join("src"),
        ));
    }
    assert!(
        roots[0].1.is_dir(),
        "the app's Rust is not at {}",
        roots[0].1.display()
    );
    let mut found = Vec::new();
    for (krate, root) in roots {
        for file in files_with(&root, "rs") {
            let text = fs::read_to_string(&file)
                .unwrap_or_default()
                .replace("\r\n", "\n");
            let code = text
                .find("#[cfg(test)]\nmod ")
                .map_or(&text[..], |end| &text[..end]);
            found.push((krate.clone(), code.to_owned()));
        }
    }
    found
}

fn files_with(root: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == extension) {
                found.push(path);
            }
        }
    }
    found
}

/// The identifier `text` starts with, after any `pub`, `pub(crate)` or `struct`.
fn ident(text: &str) -> &str {
    let mut text = text.trim_start();
    for prefix in ["pub(crate) ", "pub ", "struct ", "enum "] {
        text = text.strip_prefix(prefix).unwrap_or(text);
    }
    let end = text
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(text.len());
    &text[..end]
}

/// Every quoted literal in `code` that follows `marker`, up to its closing quote.
fn literals<'a>(code: &'a str, marker: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    code.match_indices(marker).filter_map(move |(at, _)| {
        let rest = &code[at + marker.len()..];
        rest.find('"').map(|end| &rest[..end])
    })
}

/// The line scanner: `#[error]` variants and structs, the hand-written errors, and the kinds and codes sent to
/// the renderer. A failure kind has a dash ("load-timeout"); the one-word kinds name data ("project", "cloud").
fn raised() -> BTreeMap<String, String> {
    let mut keys = BTreeMap::new();
    for (krate, code) in sources() {
        let (mut owner, mut attribute, mut listed, mut depth) = ("", false, false, 0);
        for line in code
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
        {
            let upper = line.starts_with(|c: char| c.is_ascii_uppercase());
            if let Some(at) = line.find("enum ").or(line.find("struct ")) {
                owner = ident(&line[at..]);
                listed = HAND_WRITTEN.contains(&owner);
                depth = 0;
                if line[at..].starts_with("struct ") && (listed || attribute) {
                    keys.insert(format!("rs:{krate}::{owner}"), line.to_owned());
                    attribute = false;
                }
            } else if line.starts_with("#[error(") {
                attribute = !line.contains("transparent");
            } else if upper && (attribute || listed && depth == 1) {
                keys.insert(
                    format!("rs:{krate}::{owner}::{}", ident(line)),
                    line.to_owned(),
                );
                attribute = false;
            }
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
            listed &= depth > 0;
            let kinds = literals(line, "\"kind\": \"").filter(|kind| kind.contains('-'));
            let codes = literals(line, "code: \"").chain(literals(line, "\"code\": \""));
            let named = literals(line, "\"E_")
                .filter(|rest| rest.chars().all(|c| c.is_ascii_uppercase() || c == '_'));
            let found = kinds
                .map(|kind| format!("kind:{kind}"))
                .chain(codes.map(|code| format!("code:{code}")));
            for key in found.chain(named.map(|rest| format!("code:E_{rest}"))) {
                keys.insert(key, line.to_owned());
            }
        }
    }
    keys
}

#[test]
fn every_error_the_rust_code_raises_has_a_registry_line() {
    let registry = registry_keys();
    let raised = raised();
    assert!(
        raised.len() > 150,
        "the scanner found only {} keys",
        raised.len()
    );
    let missing: Vec<String> = raised
        .iter()
        .filter(|(key, _)| !registry.contains(key.as_str()))
        .map(|(key, line)| format!("{key}  ({line})"))
        .collect();
    assert!(
        missing.is_empty(),
        "add these to shared/errors/registry.json:\n{}",
        missing.join("\n")
    );
}

/// An error type with its own `Display` is invisible to the `#[error]` scan, so it must be in `HAND_WRITTEN`.
/// Free-form `format!` failures are not covered: finding which of those reach a person needs a reading of the code.
#[test]
fn every_hand_written_error_display_is_listed() {
    let unlisted: BTreeSet<String> = sources()
        .iter()
        .flat_map(|(_, code)| {
            code.match_indices("Display for ")
                .map(|(at, _)| ident(&code[at + 12..]))
        })
        .filter(|name| name.ends_with("Error") && !HAND_WRITTEN.contains(name))
        .map(str::to_owned)
        .collect();
    assert!(
        unlisted.is_empty(),
        "add these to HAND_WRITTEN in error_registry.rs: {unlisted:?}"
    );
}

#[test]
fn no_registry_line_names_an_error_that_is_gone() {
    let raised = raised();
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // A kind or code may also live only in the renderer's tables, so those count as still there.
    let renderer: String = ["ts", "tsx"]
        .iter()
        .flat_map(|ext| files_with(&core.join("../app/src"), ext))
        .map(|file| fs::read_to_string(file).unwrap_or_default())
        .collect();
    let rust: String = sources().into_iter().map(|(_, code)| code).collect();
    let stale: Vec<String> = registry_keys()
        .into_iter()
        .filter(|key| match key.split_once(':') {
            Some(("rs", _)) => !raised.contains_key(key),
            Some(("kind" | "code", value)) => {
                let quoted = format!("\"{value}\"");
                !rust.contains(&quoted)
                    && !renderer.contains(&quoted)
                    && !renderer.contains(&format!("{value}:"))
            }
            _ => false,
        })
        .collect();
    assert!(
        stale.is_empty(),
        "remove these from shared/errors/registry.json:\n{}",
        stale.join("\n")
    );
}
