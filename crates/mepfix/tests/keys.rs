//! Property names are constants (Q6211): no bare copy of a `cadaddy_mepfix::key` name in the
//! engine's or this crate's non-test sources.
//!
//! `PROPKEYS_FIX=1 cargo test -p cadaddy-mepfix --test keys` rewrites every bare copy to its
//! constant (then `cargo fmt`): the merger replays a conflicting refactor commit with it.

#[path = "support/keyscan.rs"]
mod keyscan;

use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;
use std::path::{Path, PathBuf};

/// Bare copies left on purpose: (file, from its crate's `src`, and key text).
const ALLOWED: &[(&str, &str)] = &[];

fn keys() -> Vec<&'static str> {
    key::ALL.iter().map(|(_, t)| *t).collect()
}

/// Key texts that are kinds too (`room`, `panel`, `circuit`): a kind's value isn't a key.
fn kinds() -> Vec<&'static str> {
    let named: Vec<&str> = Kind::NAMED.iter().map(Kind::as_str).collect();
    keys().into_iter().filter(|k| named.contains(k)).collect()
}

fn scan(src: &str) -> Vec<String> {
    keyscan::scan(src, &keys(), &kinds()).into_iter().map(|h| h.text).collect()
}

fn roots() -> Vec<(PathBuf, &'static str, &'static str)> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    vec![(here.join("src"), "crate::key", "use crate::key;"), (here.join("../engine/src"), "cadaddy_mepfix::key", "use cadaddy_mepfix::key;")]
}

/// The files the check skips: the constants themselves and the kind list.
fn skipped(p: &Path) -> bool {
    let s = p.to_string_lossy().replace('\\', "/");
    s.ends_with("mepfix/src/key.rs") || s.ends_with("mepfix/src/kind.rs")
}

#[test]
fn no_bare_property_names_in_sources() {
    let fix = std::env::var("PROPKEYS_FIX").is_ok_and(|v| v == "1");
    let mut bad = Vec::new();
    let mut files = 0usize;
    for (root, full, use_line) in roots() {
        for p in keyscan::sources(&root) {
            if skipped(&p) {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&p) else { continue };
            files += 1;
            let rel = p.strip_prefix(&root).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let hits: Vec<keyscan::Hit> =
                keyscan::scan(&src, &keys(), &kinds()).into_iter().filter(|h| !ALLOWED.iter().any(|(f, k)| *f == rel && *k == h.text)).collect();
            if hits.is_empty() {
                continue;
            }
            if fix {
                let out = keyscan::rewrite(&src, &hits, key::ALL, full, use_line);
                if std::fs::write(&p, out).is_err() {
                    bad.push(format!("{rel}: not written"));
                }
                continue;
            }
            for h in hits.iter().take(5) {
                bad.push(format!("{}:{}: \"{}\" (key::{})", p.display(), h.line, h.text, keyscan::const_name(key::ALL, &h.text).unwrap_or("?")));
            }
            if hits.len() > 5 {
                bad.push(format!("{}: … {} in all", p.display(), hits.len()));
            }
        }
    }
    assert!(files > 500, "{files} source files found");
    assert!(bad.is_empty(), "bare property names (use the cadaddy_mepfix::key constants; PROPKEYS_FIX=1 rewrites them):\n{}", bad.join("\n"));
}

#[test]
fn the_scan_finds_bare_keys_in_code() {
    assert_eq!(scan(r#"fn f(p: &P) { p.get("level"); p.set("kind", x); }"#), ["level", "kind"]);
    assert_eq!(scan(r#"fn f() { json!({"level": 1, "room": r}) }"#), ["level", "room"]);
    assert_eq!(scan(r#"fn f(k: &str) { match k { "level" | "type_mark" => 1, _ => 2 } }"#), ["level", "type_mark"]);
    assert_eq!(scan(r#"fn f() { format!("{}", "level"); write!(w, "{}", "type_mark"); }"#), ["level", "type_mark"]);
    assert_eq!(scan(r#"fn f() { if !("level" == x) {} }"#), ["level"]);
}

#[test]
fn the_scan_skips_what_no_constant_can_stand_for() {
    // Comments, other words, longer texts, raw and byte strings.
    assert!(scan("// \"level\"\n/* \"kind\" */ fn f() { \"levels\"; \"the level\"; r\"level\"; b\"kind\"; }").is_empty());
    // Attributes and format strings.
    assert!(scan(r#"#[serde(rename = "level")] struct S; fn f() { format!("level"); writeln!(w, "kind"); }"#).is_empty());
    // Macros that need literals, and unknown ones.
    assert!(scan(r#"fn f() { concat!("level", "x"); my_macro!("kind"); }"#).is_empty());
    // A test's code.
    assert!(scan("#[cfg(test)]\nmod tests { fn t() { g(\"level\"); } }").is_empty());
    assert!(scan("#[cfg(all(test, feature = \"x\"))]\nfn t() { g(\"level\"); }").is_empty());
    assert_eq!(scan("#[cfg(not(test))]\nfn t() { g(\"level\"); }"), ["level"]);
    // A kind's value whose text is a key.
    assert!(scan(r#"fn f() { if kind == "room" {} if e.kind.as_str() != "panel" {} json!({key::KIND: "circuit"}); }"#).is_empty());
    assert_eq!(scan(r#"fn f() { json!({"kind": "circuit"}); }"#), ["kind"]);
    // Such a text names a property as an object's key or a call's argument; elsewhere it is a kind.
    assert_eq!(scan(r#"fn f(p: &P) { p.get("room"); g(x, "panel"); json!({"circuit": c}); }"#), ["room", "panel", "circuit"]);
    assert!(
        scan(r#"fn f() { matches!(t.kind.as_str(), "circuit" | "homerun"); T { kind: "circuit".into() }; ["panel", "panelboard"]; }"#).is_empty()
    );
    assert!(scan(r#"fn f() { match k { "room" => 1, _ => 2 }; Some("panel"); }"#).is_empty());
    assert!(scan(r#"fn f() { v.filter(|t| t.kind == "circuit"); item.contains("panel"); }"#).is_empty());
    assert_eq!(scan(r#"fn f(e: &mut E) { e.set("kind", "room", s); e.set(key::KIND, "panel", s); }"#), ["kind"]);
    // Char literals and lifetimes don't confuse it.
    assert_eq!(scan(r#"fn f<'a>(x: &'a str) { let q = '"'; let e = '\''; g("level"); }"#), ["level"]);
}

#[test]
fn the_rewrite_uses_the_constants() {
    let src = "//! Docs.\n\nuse std::fmt;\n\nfn f(p: &P) { p.get(\"level\"); }\nmod inner {\n    fn g() { h(\"room\"); }\n}\n";
    let hits = keyscan::scan(src, &keys(), &kinds());
    let out = keyscan::rewrite(src, &hits, key::ALL, "cadaddy_mepfix::key", "use cadaddy_mepfix::key;");
    assert_eq!(
        out,
        "//! Docs.\n\nuse cadaddy_mepfix::key;\nuse std::fmt;\n\nfn f(p: &P) { p.get(key::LEVEL); }\nmod inner {\n    fn g() { h(cadaddy_mepfix::key::ROOM); }\n}\n"
    );
    // No top-level use: after the inner docs.
    let src = "//! Docs.\n#![allow(x)]\n\nfn f() { g(\"kind\"); }\n";
    let out = keyscan::rewrite(src, &keyscan::scan(src, &keys(), &kinds()), key::ALL, "crate::key", "use crate::key;");
    assert_eq!(out, "//! Docs.\n#![allow(x)]\n\nuse crate::key;\n\nfn f() { g(key::KIND); }\n");
}
