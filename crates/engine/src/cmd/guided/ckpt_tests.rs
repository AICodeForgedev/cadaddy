use super::*;

fn pf(name: &str, size: u64, hash: &str) -> PrintFile {
    PrintFile { name: name.into(), size, hash: hash.into() }
}

/// Q6156: a difference names the file and says how it differs; the same files are none.
#[test]
fn prints_diff_names_each_file_that_differs() {
    let saved = vec![pf("A-101.pdf", 10, "aa"), pf("Mech/M-1.pdf", 20, "bb"), pf("E-1.pdf", 30, "cc"), pf("Old.pdf", 5, "dd")];
    assert!(prints_diff(&saved, &saved).is_empty());
    let now = vec![pf("A-101.pdf", 10, "aa"), pf("Mech/M-1.pdf", 21, "bx"), pf("E-1.pdf", 30, "cx"), pf("New.pdf", 1, "ee")];
    let d = prints_diff(&saved, &now);
    assert_eq!(
        d,
        vec![
            "Mech/M-1.pdf changed (21 bytes, was 20)".to_string(),
            "E-1.pdf changed (same size, other content)".into(),
            "Old.pdf is missing".into(),
            "New.pdf is new".into()
        ]
    );
    // A long list is capped and counted.
    let many: Vec<PrintFile> = (0..40).map(|i| pf(&format!("S-{i}.pdf"), 1, "x")).collect();
    let d = prints_diff(&[], &many);
    assert_eq!(d.len(), MAX_PRINT_DIFFS + 1);
    assert_eq!(d.last().map(String::as_str), Some("and 28 more"));
}

/// Q6156: the stamp is the files' names, sizes and contents: not where they are or when they
/// were written, and stable (no per-process hasher keys).
#[test]
fn prints_stamp_is_content_only_and_stable() {
    let a = vec![pf("A-101.pdf", 10, "00000000000000aa")];
    assert_eq!(prints_stamp(&a), prints_stamp(&a.clone()));
    assert!(prints_stamp(&a).starts_with("content:"));
    assert_ne!(prints_stamp(&a), prints_stamp(&[pf("A-101.pdf", 10, "00000000000000ab")]));
    assert_ne!(prints_stamp(&a), prints_stamp(&[pf("A-102.pdf", 10, "00000000000000aa")]));
    assert_ne!(prints_stamp(&a), prints_stamp(&[pf("A-101.pdf", 11, "00000000000000aa")]));
    // A known value: the same on every machine and build.
    assert_eq!(prints_stamp(&[]), "content:cbf29ce484222325");
}

/// A set given as one combined PDF: its sheets' file is that PDF, beside it (not inside it,
/// as a folder); a set given as a folder: in it.
#[test]
fn a_sets_files_are_found_whether_it_is_a_folder_or_one_pdf() {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("cadaddy_onepdf_unit_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(root.join("Sub")).unwrap();
    let pdf = root.join("Bid Set.pdf");
    std::fs::write(&pdf, b"%PDF-1.4 set").unwrap();
    assert_eq!(set_file_path(&pdf.display().to_string(), "Bid Set.pdf"), pdf);
    assert_eq!(set_file_path(&root.display().to_string(), "Bid Set.pdf"), pdf);
    assert_eq!(set_file_path(&root.display().to_string(), "Sub/E.pdf"), root.join("Sub/E.pdf"));
    let abs = root.join("Sub").join("E.pdf");
    assert_eq!(set_file_path(&pdf.display().to_string(), &abs.display().to_string()), abs);
    let _ = std::fs::remove_dir_all(&root);
}

/// Q6156: the same files in two folders with other change times are the same prints; one
/// changed byte is named.
#[test]
fn print_files_match_by_content_across_folders() {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("cadaddy_ckptany_unit_{}_{nanos}", std::process::id()));
    let (a, b) = (root.join("a"), root.join("b"));
    for dir in [&a, &b] {
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("One.pdf"), b"%PDF-1.4 one").unwrap();
        std::fs::write(dir.join("Sub").join("Two.pdf"), b"%PDF-1.4 two").unwrap();
    }
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(7200);
    std::fs::File::options().write(true).open(b.join("One.pdf")).unwrap().set_modified(later).unwrap();
    let (fa, fb) = (print_files(&a.display().to_string()), print_files(&b.display().to_string()));
    assert_eq!(fa.len(), 2);
    assert_eq!(fa.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), vec!["One.pdf", "Sub/Two.pdf"]);
    assert_eq!(fa, fb);
    let mut job = GuidedJob::new(&a.display().to_string(), JobGoal::Bim);
    job.prints_files = fa;
    assert_eq!(check_prints(&job, &a.display().to_string(), &fb), PrintsCheck::Same { moved: false });
    assert_eq!(check_prints(&job, &b.display().to_string(), &fb), PrintsCheck::Same { moved: true });
    std::fs::write(b.join("Sub").join("Two.pdf"), b"%PDF-1.4 tw0").unwrap();
    let fb = print_files(&b.display().to_string());
    assert_eq!(
        check_prints(&job, &b.display().to_string(), &fb),
        PrintsCheck::Differs(vec!["Sub/Two.pdf changed (same size, other content)".into()])
    );
    // One print file, not a folder.
    let one = print_files(&a.join("One.pdf").display().to_string());
    assert_eq!(one.len(), 1);
    assert_eq!(one.first().map(|f| f.name.as_str()), Some("One.pdf"));
    let _ = std::fs::remove_dir_all(&root);
}

/// Q6156: a checkpoint made before content stamps, from another folder (a Windows path), can't
/// be checked: the sheet files it read that aren't here are named.
#[test]
fn a_checkpoint_without_content_stamps_is_unchecked() {
    let mut job = GuidedJob::new("C:\\Jobs\\Sample\\prints", JobGoal::Bim);
    job.prints_stamp = "0123456789abcdef".into();
    job.sheets = Some(json!({"sheets": [{"file": "One.pdf"}, {"file": "Sub/Gone.pdf"}, {"file": "One.pdf"}]}));
    let here = vec![pf("One.pdf", 3, "aa")];
    match check_prints(&job, "/made-up/prints", &here) {
        PrintsCheck::Unchecked { why, missing } => {
            assert!(why.contains("C:\\Jobs\\Sample\\prints"), "{why}");
            assert_eq!(missing, vec!["Sub/Gone.pdf".to_string()]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn path_leaf_reads_windows_and_unix_paths() {
    assert_eq!(path_leaf("C:\\Jobs\\Sub\\Lighting.pdf"), "Lighting.pdf");
    assert_eq!(path_leaf("/mnt/jobs/Sub/Lighting.pdf"), "Lighting.pdf");
    assert_eq!(path_leaf("C:\\Jobs\\Sub\\"), "Sub");
    assert_eq!(path_leaf("Lighting.pdf"), "Lighting.pdf");
}
