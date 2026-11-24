//! fix-job-checkpoint-full-rewrite (Q6576): a job's checkpoints after the first append only the
//! parts of the drawing that changed. Each used to encode the whole .cdy again; on a four-storey
//! print set the one after the 3D build added 1.06 GB on top of the build's 4.4 GB, the job's
//! peak, and cost 3-4 s a stage.
use super::*;
use cadaddy_doc::{Common, EntityKind, Line, Space};
use cadaddy_geom::Vec3;

fn hooks() {
    crate::cmd::file::set_io(crate::cmd::file::IoHooks {
        read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
        read_pdf: None,
        read_dwf: None,
        write_dwfx: None,
    });
}

/// `n` made-up lines in model space, from `at` on.
fn lines(d: &mut cadaddy_doc::Drawing, at: usize, n: usize) {
    for i in at..at + n {
        let (x, y) = ((i % 997) as f64 * 3.7, (i / 997) as f64 * 2.9);
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, y, 0.0), b: Vec3::new(x + 1.5, y + 0.5, 0.0) })).unwrap();
    }
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("cadaddy-q6576-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("job checkpoint.cdy").to_string_lossy().into_owned()
}

/// A session holding a 60,000-line drawing and a job checkpointing to `path`.
fn job_session(path: &str) -> (Session, GuidedJob) {
    let mut s = crate::Session::new();
    lines(s.doc_mut().unwrap(), 0, 60_000);
    let mut job = GuidedJob::new("/made-up/prints", JobGoal::Takeoff);
    job.checkpoint = Some(path.to_string());
    (s, job)
}

fn len(path: &str) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

/// The job id of the checkpoint at `path`, read as the job reads it (without its drawing).
fn job_id(path: &str) -> Option<String> {
    checkpoint_agent(path)?.get("guided_job")?.get("id")?.as_str().map(str::to_string)
}

#[test]
fn a_jobs_next_checkpoint_appends_only_what_changed() {
    hooks();
    let path = scratch("append");
    let (mut s, mut job) = job_session(&path);
    write_checkpoint(&mut s, &job);
    let first = std::fs::read(&path).unwrap();
    // A stage adds a few objects and moves the job on.
    lines(s.doc_mut().unwrap(), 60_000, 25);
    job.id = "second".into();
    write_checkpoint(&mut s, &job);
    let now = std::fs::read(&path).unwrap();
    // The first checkpoint is kept byte for byte and the change is appended after it: a
    // small part of the file, not the whole drawing encoded again.
    assert!(
        now.len() > first.len() && now.starts_with(&first),
        "the second checkpoint was written whole ({} bytes, first {})",
        now.len(),
        first.len()
    );
    let appended = now.len() - first.len();
    assert!(appended * 10 < first.len(), "{appended} bytes appended to a {}-byte checkpoint", first.len());
    // It reads as the drawing and job it was written from.
    let d = cadaddy_io::cdy::read_cdy(&now).unwrap();
    assert_eq!(d.model.len(), 60_025);
    assert_eq!(job_id(&path).as_deref(), Some("second"));
    let _ = std::fs::remove_dir_all(std::path::Path::new(&path).parent().unwrap());
}

#[test]
fn a_checkpoint_cut_short_while_appending_reads_as_the_one_before() {
    hooks();
    let path = scratch("cut");
    let (mut s, mut job) = job_session(&path);
    job.id = "first".into();
    write_checkpoint(&mut s, &job);
    let first = len(&path);
    lines(s.doc_mut().unwrap(), 60_000, 2_000);
    job.id = "second".into();
    write_checkpoint(&mut s, &job);
    let second = len(&path);
    assert!(second > first);
    // The machine stopped halfway through appending the second one.
    let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    f.set_len(first + (second - first) / 2).unwrap();
    drop(f);
    // A resume finds the first: its job (read without the drawing) and its drawing.
    assert_eq!(job_id(&path).as_deref(), Some("first"));
    assert!(is_job_checkpoint(&path));
    let d = cadaddy_io::cdy::read_cdy(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(d.model.len(), 60_000);
    // The job's next checkpoint isn't appended to the cut file: it is written whole.
    job.id = "third".into();
    write_checkpoint(&mut s, &job);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(cadaddy_io::cdy::verify(&bytes).unwrap()["ok"], serde_json::json!(true));
    assert_eq!(cadaddy_io::cdy::read_cdy(&bytes).unwrap().model.len(), 62_000);
    assert_eq!(job_id(&path).as_deref(), Some("third"));
    let _ = std::fs::remove_dir_all(std::path::Path::new(&path).parent().unwrap());
}

#[test]
fn a_job_resumed_from_its_checkpoint_appends_to_it() {
    hooks();
    let path = scratch("resume");
    let (mut s, job) = job_session(&path);
    write_checkpoint(&mut s, &job);
    let first = std::fs::read(&path).unwrap();
    // Another run reads the checkpoint (as `job.start` resuming does) and goes on.
    let (d, seed) = checkpoint_drawing(&path).unwrap();
    assert!(seed.is_some(), "a checkpoint this build wrote matches the drawing read from it");
    let mut s = crate::Session::new();
    *s.doc_mut().unwrap() = d;
    s.state_mut().unwrap().job_checkpoint = seed.and_then(|seed| crate::cmd::file::CdySaved::new(&path, std::sync::Arc::new(seed)));
    lines(s.doc_mut().unwrap(), 60_000, 25);
    assert!(matches!(store_checkpoint(&mut s, &path), Ok(Stored::Appended(_))));
    let now = std::fs::read(&path).unwrap();
    assert!(now.starts_with(&first) && (now.len() - first.len()) * 10 < first.len());
    assert_eq!(cadaddy_io::cdy::read_cdy(&now).unwrap().model.len(), 60_025);
    let _ = std::fs::remove_dir_all(std::path::Path::new(&path).parent().unwrap());
}
