//! Extract the stable refusal codes written in the workspace sources.
//!
//! Output: compiler variables `SWARM_REFUSAL_CODES_0`, `_1`…, whose texts joined
//! in order give `path path…|code n:line…|code n:line…`, `n` being the rank of a
//! path. Paths are relative to `rust/crates`. No file is generated: the qualified
//! delivery build only admits source files bound before compilation, and it sees
//! each scanned file as an input. The table is rebuilt whenever one of them
//! changes, so a new refusal needs no manual registration. It lives in its own crate: scanning from `swarm-engine` would
//! rebuild the engine after every CLI edit.
//!
//! Recognized: a kebab-case literal that is the first argument of one of
//! [`CALLS`], or the value of a `match` arm. Codes assembled at run time are not
//! seen; the reader then reports them as not catalogued. Comments, test modules
//! and test-only files are skipped. Any read error stops the build.
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Path, PathBuf},
};

/// Constructors and local helpers whose first argument is a stable code.
const CALLS: [&str; 18] = [
    "Refused", "refused", "refuse", "caused", "cause", "invalid", "Invalid", "InvalidInput", "fail", "Conflict",
    "Integrity", "Spiffe", "CorruptedState", "other", "root", "root_error", "identity_error", "Err",
];

/// Linux passes at most 128 KiB per environment entry and 2 MiB in all. The
/// reader in `mechanisms.rs` names the same number of variables.
const PART_BYTES: usize = 100_000;
const PARTS: usize = 12;

fn main() -> io::Result<()> {
    let crates = PathBuf::from(env::var("CARGO_MANIFEST_DIR").map_err(io::Error::other)?).join("..").canonicalize()?;
    // The workspace manifest changes with a new crate; `mod` lines with a new file.
    println!("cargo:rerun-if-changed={}", crates.join("../Cargo.toml").canonicalize()?.display());
    let mut files = Vec::new();
    for entry in fs::read_dir(&crates)? {
        let source = entry?.path().join("src");
        if source.is_dir() {
            rust_files(&source, &mut files)?;
        }
    }
    files.sort();
    let mut paths = Vec::new();
    let mut codes: BTreeMap<String, BTreeSet<(usize, usize)>> = BTreeMap::new();
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let name = file.strip_prefix(&crates).map_err(io::Error::other)?.to_string_lossy().replace('\\', "/");
        let text = production_text(&fs::read_to_string(&file)?);
        let found = scan(&text);
        if found.is_empty() {
            continue;
        }
        if name.contains([' ', '|', ':']) || !name.is_ascii() {
            return Err(io::Error::other(format!("unsupported source name {name}")));
        }
        for (code, line) in found {
            codes.entry(code).or_default().insert((paths.len(), line));
        }
        paths.push(name);
    }
    let mut table = paths.join(" ");
    for (code, places) in &codes {
        table += &format!("|{code}");
        for (path, line) in places {
            table += &format!(" {path}:{line}");
        }
    }
    let parts: Vec<_> = table.as_bytes().chunks(PART_BYTES).collect();
    if parts.len() > PARTS {
        return Err(io::Error::other(format!("{} bytes of refusal codes exceed {PARTS} variables", table.len())));
    }
    for (index, part) in parts.iter().enumerate() {
        println!("cargo:rustc-env=SWARM_REFUSAL_CODES_{index}={}", std::str::from_utf8(part).map_err(io::Error::other)?);
    }
    Ok(())
}

/// Collect production `.rs` files; test-only files and folders are left out.
fn rust_files(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name == "tests" || name.starts_with("tests.") || name.ends_with("_tests.rs") || name.ends_with("_test.rs") {
            continue;
        }
        if path.is_dir() {
            rust_files(&path, files)?;
        } else if name.ends_with(".rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// Blank comment lines and inline `#[cfg(test)] mod … {` blocks, keeping line
/// numbers. A block ends at the first `}` in column zero.
fn production_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut inside_tests = false;
    let mut out = String::with_capacity(text.len());
    for (index, line) in lines.iter().enumerate() {
        if inside_tests {
            inside_tests = *line != "}";
        } else if line.trim() == "#[cfg(test)]"
            && lines.get(index + 1).is_some_and(|next| next.starts_with("mod ") && next.trim_end().ends_with('{'))
        {
            inside_tests = true;
        } else if !line.trim_start().starts_with("//") {
            out += line;
        }
        out.push('\n');
    }
    out
}

/// Codes of one source with their 1-based line.
fn scan(text: &str) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    let mut line = 1;
    let mut last = 0;
    for (at, _) in text.match_indices('"') {
        line += text[last..at].matches('\n').count();
        last = at;
        let Some(end) = text[at + 1..].find('"') else { break };
        let literal = &text[at + 1..at + 1 + end];
        if is_code(literal) && introduces_code(text[..at].trim_end()) {
            found.push((literal.to_owned(), line));
        }
    }
    found
}

/// At least two lower-case words joined by hyphens, starting with a letter.
fn is_code(value: &str) -> bool {
    value.contains('-')
        && value.starts_with(|c: char| c.is_ascii_lowercase())
        && value.split('-').all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// Whether the text before a literal ends with `=>` or with a known call.
fn introduces_code(before: &str) -> bool {
    if before.ends_with("=>") {
        return true;
    }
    let Some(head) = before.strip_suffix('(') else { return false };
    let start = head.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |i| i + 1);
    CALLS.contains(&&head[start..])
}
