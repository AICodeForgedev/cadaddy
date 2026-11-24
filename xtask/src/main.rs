//! Workspace tooling: `cargo xtask <command>`.
//!
//! Pure Rust (std + serde_json). External tools (`cargo`, `curl`, `tar`) are
//! invoked through `std::process::Command`.

mod assets;
mod casefs;
mod commanddocs;
mod ico;
mod installtest;
mod layers;
mod mcptest;
mod mepfix;
mod mergecheck;
mod parity;
#[cfg(feature = "app")]
mod pdfstats;
mod perf;
mod pubcost;
mod release;
mod release_cmd;
#[cfg(feature = "app")]
mod repro;
mod secrets;
mod signing;
mod smoke;
mod soak;
mod srcsize;
mod stats;
mod supplychain;
mod updategate;
mod version;
mod webtest;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  assets          check that every icon/image/font/asset is attributed in ATTRIBUTION.md
  layers          enforce the crate dependency layering (plan/architecture.md §3)
  wasm            cargo check --target wasm32-unknown-unknown for the wasm-safe crates
  ci              fmt --check, clippy -D warnings, test, assets, layers, source-size, wasm, perf, web,
                  soak (2 min headless), supplychain, advisories, corpus (stops at first failure)
  corpus [--download]
                  show where test corpora live; --download fetches PngSuite into corpus/pngsuite
  corpus synthetic [--sizes 10000,100000] [--seed N] [--out DIR] [--keep] [--strict]
                  made-up floor plans of 10k-500k objects (seeded) round-tripped through DXF, DWG
                  and .cdy: exact differences and save/open/regen times against budgets (warnings; --strict exits 1 on a DWG scaling flag);
                  report in target/corpus/report.md
  merge-check <base> <head> [--stage merge|after|all] [--dry-run] [--slow-secs S] [--cap-gb N] ...
                  verify a merge batch: clippy once for the packages the batch can affect (changed +
                  their dependents), their tests with cargo-nextest (slow tests by recorded time in a
                  later --stage after), doc-tests; warm build cache with a size cap (docs/merge-check.md;
                  light build: `cargo merge-check`)
  roundtrip [DIR] [--out DIR] [--keep-saved] [--same-format]
                  open -> save -> reopen every DXF/DWG of a real-file corpus (DIR, default
                  $CADADDY_CORPUS_DIR or ../cadaddy-corpus) and write report.md + report.json
                  (default DIR/report); runs `cadaddy-cli roundtrip` in release mode
  pdfstats FILE.pdf [FILE2.pdf ...]
                  print PDF import statistics: entity counts, scale, layers, quality metrics
  stats [--exact] count tests and lines per crate (--exact: ask the test harness via `-- --list`)
  parity          recompute the AutoCAD menu-breadth checklist in docs/parity-checklist.md
  ico <out.ico> <in.png>...
                  pack square PNGs (<= 256 px) into a Windows .ico (see packaging/icons.sh)
  casefs [--size 8g] [-- <cargo test args>]
                  run the workspace tests on a case-sensitive disk image (macOS), so Linux-only
                  failures show up on a Mac; the image is deleted afterwards
  compare-facts   docs/compare-facts.json (and an llms.txt block) from what the code proves; the
                  website's claims (docs/website-claims.json) are tested against it
  smoke <CADaddy-Mac.dmg | CADaddy.app | app executable | CADaddy.mcpb | cadaddy-cli> [--version X.Y.Z] [--out DIR] [--keep]
                  release smoke test: version, draw, save DWG/DXF/.cdy, reopen, plot PDF, sheet set
                  publish, Walk on/off and update check (app); report in target/smoke/report.json
  mcptest [--port 47820] [--cli PATH] [--mcpb PATH]
                  the MCP suite against the running app (start it with --control 47820): every
                  tool normal and bad, the app's tools, the agent guard, and the .mcpb's server
  mep-fixtures [--seed N] [--count K] [--out DIR]
                  made-up MEP print sets (M/P/FP/RCP/S sheets as vector PDF + DXF, set.pdf) with a
                  JSON ground truth of every run, size, height, fitting, terminal and piece of
                  equipment, for scoring print readers; default out target/mep-fixtures/seed-N
  perf [--full] [--update-budget]
                  performance budgets (perf/budget.json): open/save DWG/DXF/.cdy, regen, select and
                  move all, zoom extents, 3D build, plot PDF on 1k/10k objects (--full: 100k, 500k
                  too); warns over budget, fails over 2x; trend in target/perf/history.jsonl
  webtest         the web build in a headless browser (open DXF/DWG, draw, undo, save, recovery,
                  Walk, autosave); skipped without a Chromium-family browser or a matching wasm-bindgen
  installtest --new DIR [--old DIR]
                  install, upgrade and uninstall checks of release files: MSI tables (msitools in
                  Docker), the DMG (Mac), the .deb and AppImage (Docker); --old for the upgrade
  soak [--minutes N] [--mode headless|window|both] [--app PATH] [--cli PATH] [--out DIR] [--profile release|dev]
       [--leak [--passes N]]
                  long-session soak: a mixed workload for N minutes (default 2, headless); memory,
                  handles, GPU buffers and frame times sampled; fails on a leak or a stall;
                  report in target/soak/report.md. --leak: fixed counts instead (200 drawings
                  opened and closed, 10,000 commands, 50 sheets published; in the window Walk
                  toggled 100 times and every language and theme), memory after each phase, which
                  must end within a margin of the warm-up's; --passes repeats the phases
  supplychain     offline: shipped crates' licences (deny.toml; no GPL/AGPL/unknown), sources
                  (crates.io, the workspace, pinned allowed git), banned crates, and a secrets scan
  advisories [--fix]
                  RustSec advisories: cargo deny check + cargo audit (needs both tools and the network);
                  a failure names the `cargo update -p` for each yanked or patched crate, --fix runs them
  command-docs [--check]
                  generate docs/guide/command-reference.md from the live command registry;
                  --check regenerates and fails on any diff (used by `cargo xtask ci`)
  sbom [--out FILE]
                  CycloneDX 1.5 SBOM of the shipped crates (default target/sbom/cadaddy-<version>.cdx.json),
                  to attach to the release
  source-size     no file under crates/engine/src/cmd over 8,000 lines (split by stage, as
                  cmd/guided/); today's other big files are allowed in xtask/src/srcsize.rs
  secrets         scan the tree for credentials (keys, tokens, private keys); exceptions in .secrets-allow
  signing [--require]
                  what a release built now would be signed with on each platform (Windows Authenticode,
                  macOS Developer ID + notarization, Linux GPG, the updater's SHA256SUMS.sig);
                  --require fails if any would ship unsigned (docs/code-signing.md)
  fetch-pubcost    validate and package the public MEP cost data (assets/public-cost-data/)
                  [--area <BLS area code, default 38060>] [--occupation <SOC, default 47-2061>];
                  generates the baseline/ folder for estimate.import; enforces source+licence
                  on every row and refuses any electrical labor
  fuzz [TARGET|all] [seconds]
                  mutation-fuzz the readers (default all, 60 s each): dxf dwg dwgnative pdf svg image
                  cdy shx las pts xyz cdywalk markups stl obj gltf ifc xlsx zip lisp; crashes and hangs are
                  saved in target/fuzz-findings/ (coverage-guided targets: fuzz/, nightly)
  repro FILE [--save OUT]
                  replay a recorded journal (.scr) or action macro (.actm) headless through
                  cadaddy-cli, to reproduce a crash or verify a workflow
  release <version> [--dry-run] [--step STEP]... [--update-from OLD] [--dist DIR]
          [--skip-build] [--skip-smoke] [--skip-sign]
                  one-command release: bump (committed), build (from a git archive export),
                  mcpb, smoke, update-gate, sign, notes, checklist; --step runs single steps
                  (per machine; sign once over a --dist folder gathered from all machines);
                  stops at the first failure; no network writes
  release-key --out FILE
                  make a release signing key: the secret to FILE (keep it off the repository), the
                  public key line for apps/cadaddy/src/release_keys.txt printed
  sign-release DIR [--version X.Y.Z]
                  write SHA256SUMS and SHA256SUMS.sig for the installers in DIR, signed with the key
                  file named by CADADDY_RELEASE_KEY (the updater refuses unsigned releases)
  verify-release DIR [--version X.Y.Z]
                  check DIR's signature and hashes as the updater will
  update-gate --from <old installer> --to <new installer>
                  the real update path as a release gate: install the old release, serve the new
                  one from a local fake server, launch, update via Restart Now, verify the new
                  version runs, files replaced, temp clean, settings kept; must fail on 0.7.8's
                  updater bugs (run before every release; docs/releasing.md)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    let result = match args.first().map(String::as_str) {
        Some("assets") => assets::run(&root()),
        Some("layers") => cmd_layers(),
        Some("wasm") => cmd_wasm(),
        Some("ci") => cmd_ci(),
        Some("corpus") if rest.first() == Some(&"synthetic") => cmd_corpus_synthetic(rest.get(1..).unwrap_or_default()),
        Some("corpus") => cmd_corpus(rest.contains(&"--download")),
        Some("roundtrip") => cmd_roundtrip(&rest),
        Some("stats") => stats::run(&root(), rest.contains(&"--exact")),
        Some("parity") => parity::run(&root()),
        Some("command-docs") => commanddocs::run(&root(), rest.contains(&"--check")),
        Some("ico") => ico::run(&rest),
        Some("version") => version::run(&root(), &rest),
        Some("fuzz") => cmd_fuzz(&rest),
        Some("casefs") => casefs::run(&root(), &rest),
        Some("smoke") => smoke::run(&root(), &rest),
        Some("compare-facts") => cmd_compare_facts(),
        Some("mcptest") => mcptest::run(&root(), &rest),
        Some("perf") => perf::run(&root(), &rest),
        #[cfg(feature = "app")]
        Some("repro") => repro::run_repro(&rest),
        #[cfg(not(feature = "app"))]
        Some("repro" | "pdfstats") => Err("this xtask was built without the `app` feature (--no-default-features); use `cargo xtask`".into()),
        Some("merge-check") => mergecheck::run(&root(), &rest),
        Some("mep-fixtures") => mepfix::run(&root(), &rest),
        Some("webtest" | "web") => webtest::run(&root(), &rest),
        Some("installtest") => installtest::run(&root(), &rest),
        Some("release") => release_cmd::run(&root(), &rest),
        Some("release-key") => release::key_cmd(&rest),
        Some("sign-release") => release::sign_cmd(&root(), &rest),
        Some("verify-release") => release::verify_cmd(&root(), &rest),
        Some("soak") => soak::run(&root(), &rest),
        Some("fetch-pubcost") => pubcost::run(&root(), &args),
        #[cfg(feature = "app")]
        Some("pdfstats") => pdfstats::run(&root(), &rest),
        Some("supplychain") => supplychain::run(&root()),
        Some("advisories") => supplychain::advisories(&root(), &rest),
        Some("sbom") => supplychain::sbom(&root(), &rest),
        Some("secrets") => secrets::run(&root()),
        Some("source-size") => srcsize::run(&root()),
        Some("signing") => signing::run(&rest),
        Some("update-gate") => updategate::run(&root(), &rest),
        Some("-h" | "--help" | "help") | None => {
            print!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Workspace root (parent of the xtask crate).
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask has a parent dir").to_path_buf()
}

pub fn cargo() -> Command {
    let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.current_dir(root());
    c
}

fn run(mut cmd: Command, what: &str) -> Result<(), String> {
    eprintln!("$ {what}");
    let status = cmd.status().map_err(|e| format!("{what}: failed to spawn: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{what}: exited with {status}")) }
}

pub fn metadata() -> Result<serde_json::Value, String> {
    let out = cargo().args(["metadata", "--format-version", "1", "--no-deps"]).output().map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata failed:\n{}", String::from_utf8_lossy(&out.stderr)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: bad JSON: {e}"))
}

/// `compare-facts`: docs/compare-facts.json and docs/compare-facts-llms.txt from what the code
/// proves (apps/cadaddy-cli/facts.rs); the claims the website makes are checked against them by
/// apps/cadaddy-cli/tests/compare_facts.rs.
fn cmd_compare_facts() -> Result<(), String> {
    let mut c = cargo();
    c.args(["run", "-q", "-p", "cadaddy-cli", "--example", "compare_facts", "--"]).arg(root());
    run(c, "cargo run -p cadaddy-cli --example compare_facts")
}

/// `fuzz [target|all] [seconds]`: the stable mutation fuzzer over the file readers
/// (crates/io/examples/fuzz.rs); findings land in target/fuzz-findings/<target>/. The
/// coverage-guided cargo-fuzz targets are in fuzz/ (nightly: `cargo +nightly fuzz run dxf`).
/// The engine's own readers; every other target is a file format `cadaddy-io` reads.
const ENGINE_FUZZ: [&str; 3] = ["xlsx", "zip", "lisp"];

fn cmd_fuzz(rest: &[&str]) -> Result<(), String> {
    let target = rest.first().copied().unwrap_or("all");
    let secs = rest.get(1).copied().unwrap_or("60");
    let out = root().join("target").join("fuzz-findings");
    let crates: &[&str] = match target {
        "all" => &["cadaddy-io", "cadaddy-engine"],
        t if ENGINE_FUZZ.contains(&t) => &["cadaddy-engine"],
        _ => &["cadaddy-io"],
    };
    for krate in crates {
        let mut c = cargo();
        c.args(["run", "--release", "-p", krate, "--example", "fuzz", "--", target, secs]).arg(&out);
        run(c, &format!("cargo run --release -p {krate} --example fuzz -- {target} {secs}"))?;
    }
    Ok(())
}

fn cmd_layers() -> Result<(), String> {
    let crates = layers::from_metadata(&metadata()?)?;
    println!("Dependency layering (plan/architecture.md §3)\n");
    println!("{:<28} {:<14} workspace deps", "crate", "layer");
    for c in &crates {
        let ws: Vec<String> = c
            .deps
            .iter()
            .filter(|d| d.workspace)
            .map(|d| {
                let k = match d.kind {
                    layers::DepKind::Normal => "",
                    layers::DepKind::Dev => " (dev)",
                    layers::DepKind::Build => " (build)",
                };
                format!("{}{k}", layers::short_name(&d.name))
            })
            .collect();
        println!("{:<28} {:<14} {}", c.name, layers::describe(layers::classify(&c.name)), ws.join(", "));
    }
    let violations = layers::check(&crates);
    println!();
    if violations.is_empty() {
        println!("OK: {} crates, no layering violations.", crates.len());
        Ok(())
    } else {
        println!("{} violation(s):", violations.len());
        for v in &violations {
            println!("  - {v}");
        }
        Err(format!("{} layering violation(s)", violations.len()))
    }
}

/// Workspace packages that must build for wasm32: all L0–L5 crates plus
/// the egui shell.
fn wasm_set() -> Result<Vec<String>, String> {
    let crates = layers::from_metadata(&metadata()?)?;
    Ok(crates
        .into_iter()
        .filter(|c| match layers::classify(&c.name) {
            Some(layers::Class::Layer(l)) => l <= 5 || layers::short_name(&c.name) == "ui-egui",
            Some(layers::Class::Standalone) => true,
            _ => false,
        })
        .map(|c| c.name)
        .collect())
}

fn cmd_wasm() -> Result<(), String> {
    let set = wasm_set()?;
    let mut results = Vec::new();
    for pkg in &set {
        let mut c = cargo();
        c.args(["check", "--target", "wasm32-unknown-unknown", "-p", pkg]);
        let ok = run(c, &format!("cargo check --target wasm32-unknown-unknown -p {pkg}")).is_ok();
        results.push((pkg.clone(), ok));
    }
    println!("\nwasm32-unknown-unknown check:");
    for (p, ok) in &results {
        println!("  {:<6} {p}", if *ok { "ok" } else { "FAIL" });
    }
    let failed = results.iter().filter(|r| !r.1).count();
    if failed == 0 { Ok(()) } else { Err(format!("{failed} crate(s) failed the wasm check")) }
}

fn cmd_ci() -> Result<(), String> {
    type Step = (&'static str, Box<dyn Fn() -> Result<(), String>>);
    let steps: Vec<Step> = vec![
        (
            "fmt",
            Box::new(|| {
                let mut c = cargo();
                c.args(["fmt", "--all", "--", "--check"]);
                run(c, "cargo fmt --all -- --check")
            }),
        ),
        (
            "clippy",
            Box::new(|| {
                let mut c = cargo();
                c.args(["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
                run(c, "cargo clippy --workspace --all-targets -- -D warnings")
            }),
        ),
        (
            "test",
            Box::new(|| {
                let mut c = cargo();
                c.args(["test", "--workspace"]);
                run(c, "cargo test --workspace")
            }),
        ),
        ("assets", Box::new(|| assets::run(&root()))),
        ("layers", Box::new(cmd_layers)),
        ("source-size", Box::new(|| srcsize::run(&root()))),
        ("wasm", Box::new(cmd_wasm)),
        ("perf", Box::new(|| perf::run(&root(), &[]))),
        // The web build in a headless browser (skipped where there is none).
        ("web", Box::new(|| webtest::run(&root(), &[]))),
        // Two minutes of the headless app under a mixed workload: a leak or a stall fails.
        ("soak", Box::new(|| soak::run(&root(), &["--minutes", "2", "--profile", "dev"]))),
        ("command-docs", Box::new(|| commanddocs::run(&root(), true))),
        ("supplychain", Box::new(|| supplychain::run(&root()))),
        ("advisories", Box::new(|| supplychain::advisories(&root(), &[]))),
    ];
    let mut done = Vec::new();
    for (name, f) in &steps {
        eprintln!("\n=== ci: {name} ===");
        if let Err(e) = f() {
            println!("\nCI summary:");
            for d in &done {
                println!("  ok    {d}");
            }
            println!("  FAIL  {name}: {e}");
            for (n, _) in steps.iter().skip(done.len() + 1) {
                println!("  skip  {n}");
            }
            return Err(format!("ci failed at `{name}`"));
        }
        done.push(*name);
    }
    println!("\nCI summary: all {} steps passed ({})", done.len(), done.join(", "));
    Ok(())
}

/// The synthetic corpus (`crates/engine/examples/corpus.rs`), built and run in release.
fn cmd_corpus_synthetic(args: &[&str]) -> Result<(), String> {
    const FLAGS: &[&str] = &["--sizes", "--seed", "--out", "--keep", "--strict"];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if !FLAGS.contains(a) {
            return Err(format!("corpus synthetic: unknown option {a}\n{USAGE}"));
        }
        if *a != "--keep" && *a != "--strict" && it.next().is_none() {
            return Err(format!("corpus synthetic: {a} needs a value"));
        }
    }
    let status = Command::new(env!("CARGO"))
        .current_dir(root())
        .args(["run", "--release", "-p", "cadaddy-engine", "--example", "corpus", "--"])
        .args(args)
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("corpus synthetic: {status}")) }
}

/// `roundtrip [DIR] [options]`: the round-trip report over a real-file corpus (gaps FF1, FF5).
/// The corpus lives outside this repo; its files are never committed here.
fn cmd_roundtrip(args: &[&str]) -> Result<(), String> {
    // `cadaddy-cli` runs from the repository root: relative paths are made absolute against the
    // folder `cargo xtask` was run from first, so they mean what the user typed.
    let here = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let mut pass: Vec<String> = Vec::new();
    let mut dir: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match *a {
            "--out" => {
                let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
                pass.extend([a.to_string(), here.join(v).display().to_string()]);
            }
            "--tolerance" => {
                let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
                pass.extend([a.to_string(), v.to_string()]);
            }
            s if s.starts_with("--out=") => {
                let v = s.trim_start_matches("--out=");
                pass.extend(["--out".to_string(), here.join(v).display().to_string()]);
            }
            s if s.starts_with("--") => pass.push(s.to_string()),
            s if dir.is_none() => dir = Some(s.to_string()),
            _ => return Err("roundtrip takes one DIR".into()),
        }
    }
    let dir = dir
        .or_else(|| std::env::var("CADADDY_CORPUS_DIR").ok())
        .unwrap_or_else(|| root().parent().map(|p| p.join("cadaddy-corpus").display().to_string()).unwrap_or_else(|| "../cadaddy-corpus".into()));
    let dir = here.join(&dir);
    if !dir.is_dir() {
        return Err(format!(
            "no corpus at `{}`: put the corpus next to this repo as cadaddy-corpus, set CADADDY_CORPUS_DIR or pass DIR \
             (never commit corpus files to this repo)",
            dir.display()
        ));
    }
    let dir = dir.display().to_string();
    let mut c = Command::new(env!("CARGO"));
    c.current_dir(root()).args(["run", "--release", "-q", "-p", "cadaddy-cli", "--", "roundtrip", &dir]).args(&pass);
    run(c, &format!("cadaddy-cli roundtrip {dir} {}", pass.join(" ")))
}

fn cmd_corpus(_download: bool) -> Result<(), String> {
    println!("Test corpora live in cadaddy-corpus (planned); never commit large binaries here.");
    Ok(())
}
