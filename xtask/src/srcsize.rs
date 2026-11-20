//! `cargo xtask source-size`: no source file under `crates/engine/src/cmd` longer than
//! [`MAX_LINES`] lines (Q6833). One 60,000-line command file edited by five workers at once made
//! almost every merge batch conflict; files split by job stage merge cleanly.
//!
//! The files over the limit today that are not split yet are listed in [`ALLOWED`], to come off
//! the list when they are split. A new file over the limit fails.

use std::path::Path;

/// Most lines one file under `crates/engine/src/cmd` may hold.
pub const MAX_LINES: usize = 8_000;

/// The folder checked, from the workspace root.
const CHECKED: &str = "crates/engine/src/cmd";

/// Files (relative to [`CHECKED`]) let through for now: today's other big ones, to be split
/// later the way cmd/guided.rs was.
pub const ALLOWED: &[&str] = &["wallgen.rs", "propfill.rs", "conduitroute.rs"];

/// What [`check`] found: the files over the limit that fail, and the allowed ones over it.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub over: Vec<(String, usize)>,
    pub allowed_over: Vec<(String, usize)>,
}

/// The files (path relative to the checked folder, line count) judged against the limit.
pub fn check(files: &[(String, usize)], max: usize, allowed: &[&str]) -> Found {
    let mut found = Found::default();
    for (path, lines) in files {
        if *lines <= max {
            continue;
        }
        if allowed.contains(&path.as_str()) {
            found.allowed_over.push((path.clone(), *lines));
        } else {
            found.over.push((path.clone(), *lines));
        }
    }
    found.over.sort_by_key(|f| std::cmp::Reverse(f.1));
    found.allowed_over.sort_by_key(|f| std::cmp::Reverse(f.1));
    found
}

/// Every `.rs` file under `dir` (paths relative to it with `/`) and its line count.
pub fn rust_files(dir: &Path) -> Result<Vec<(String, usize)>, String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries = std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| format!("{}: {e}", d.display()))?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let lines = text.iter().filter(|&&b| b == b'\n').count();
                let rel = path.strip_prefix(dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                out.push((rel, lines));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The check over the workspace at `root`: Err names every file over the limit.
pub fn run(root: &Path) -> Result<(), String> {
    let files = rust_files(&root.join(CHECKED))?;
    let found = check(&files, MAX_LINES, ALLOWED);
    for (path, lines) in &found.allowed_over {
        println!("allowed for now: {CHECKED}/{path} {lines} lines (split it, then take it off xtask/src/srcsize.rs ALLOWED)");
    }
    for allowed in ALLOWED {
        if !found.allowed_over.iter().any(|(p, _)| p == allowed) {
            println!("{CHECKED}/{allowed} is within {MAX_LINES} lines or gone: take it off xtask/src/srcsize.rs ALLOWED");
        }
    }
    if found.over.is_empty() {
        println!("source-size: {} files under {CHECKED}, none over {MAX_LINES} lines but the allowed ones", files.len());
        return Ok(());
    }
    let list: Vec<String> = found.over.iter().map(|(p, n)| format!("  {CHECKED}/{p}: {n} lines")).collect();
    Err(format!("source-size: files over {MAX_LINES} lines (split them by stage, as cmd/guided/):\n{}", list.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, usize)]) -> Vec<(String, usize)> {
        list.iter().map(|(p, n)| (p.to_string(), *n)).collect()
    }

    #[test]
    fn a_file_over_the_limit_fails_and_an_allowed_one_is_only_listed() {
        let found = check(&files(&[("small.rs", 100), ("big.rs", 9_000), ("old.rs", 12_000), ("deep/huge.rs", 60_000)]), 8_000, &["old.rs"]);
        assert_eq!(found.over, files(&[("deep/huge.rs", 60_000), ("big.rs", 9_000)]));
        assert_eq!(found.allowed_over, files(&[("old.rs", 12_000)]));
    }

    #[test]
    fn a_file_of_exactly_the_limit_passes() {
        assert_eq!(check(&files(&[("edge.rs", 8_000)]), 8_000, &[]), Found::default());
    }

    #[test]
    fn nested_files_are_counted_by_their_lines() {
        let dir = std::env::temp_dir().join(format!("xtask-srcsize-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("stage")).unwrap();
        std::fs::write(dir.join("a.rs"), "fn a() {}\n".repeat(3)).unwrap();
        std::fs::write(dir.join("stage").join("b.rs"), "fn b() {}\n".repeat(12)).unwrap();
        std::fs::write(dir.join("notes.json"), "{}\n".repeat(50)).unwrap();
        let got = rust_files(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(got, files(&[("a.rs", 3), ("stage/b.rs", 12)]));
        let found = check(&got, 10, &[]);
        assert_eq!(found.over, files(&[("stage/b.rs", 12)]));
    }

    /// The real tree: before Q6833, cmd/guided.rs alone held 60,476 lines.
    #[test]
    fn the_engine_command_files_are_within_the_limit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let found = check(&rust_files(&root.join(CHECKED)).unwrap(), MAX_LINES, ALLOWED);
        assert!(found.over.is_empty(), "files over {MAX_LINES} lines: {:?}", found.over);
    }
}
