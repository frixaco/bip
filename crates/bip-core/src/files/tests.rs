use super::*;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn configured(text: &str) -> Result<Option<FileSource>, String> {
    let doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let settings = crate::config::Settings::from_doc(&doc)?;
    FileSource::from_settings(&settings.files)
}

fn source(tmp: &Path, roots: &[&Path], settings: &str) -> FileSource {
    let roots = roots
        .iter()
        .map(|p| format!("'{}'", p.display()))
        .collect::<Vec<_>>()
        .join(",");
    configured(&format!("[files]\nroots = [{roots}]\n{settings}"))
        .unwrap()
        .unwrap()
        .with_data(&tmp.join("profile"))
}

fn create(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "").unwrap();
}

fn targets(rows: Vec<Row>) -> Vec<PathBuf> {
    rows.into_iter()
        .map(|row| PathBuf::from(row.target))
        .collect()
}

#[test]
fn home_requires_an_explicit_opt_in_and_configuration_never_walks() {
    for empty in [
        "",
        "[files]",
        "[files]\nroots=[]",
        "[files]\nenabled=false\nroots=['~']",
    ] {
        assert!(configured(empty).unwrap().is_none());
    }
    for invalid in [
        "roots=['~//Library']",
        "roots=['relative']",
        "roots=['/']",
        "hidden=1",
        "enter='finder'",
    ] {
        assert!(configured(&format!("[files]\n{invalid}")).is_err());
    }
    let source = configured("[files]\nroots=['~']").unwrap().unwrap();
    assert_eq!(source.roots, [std::env::home_dir().unwrap()]);
    assert!(source.index.lock().unwrap().is_none());
}

#[test]
fn excludes_hidden_and_generated_entries_before_limiting() {
    let dir = tempfile::tempdir().unwrap();
    let root = canonical(dir.path()).unwrap().join("work");
    fs::create_dir_all(root.join(".git/objects")).unwrap();
    fs::create_dir_all(root.join(".git/refs")).unwrap();
    fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    for path in [
        ".zshrc",
        ".private/quartz.md",
        "project/.secret",
        "Tools/Editor.app/Contents/quartz.md",
        "Pictures/Album.photoslibrary/quartz.md",
        "Pictures/Legacy.photolibrary/quartz.md",
        "Library/Caches/quartz.md",
        "project/cache/quartz.md",
        "project/__pycache__/quartz.md",
        "node_modules/pkg/quartz.md",
        "project/Node_Modules/pkg/quartz.md",
        "project/quartz-notes.md",
    ] {
        create(&root.join(path));
    }
    // More exact matches in an excluded tree than the whole candidate page.
    for n in 0..210 {
        create(&root.join(format!("cache/{n}/quartz.md")));
    }
    let files = source(dir.path(), &[&root], "");
    let expected = [root.join("project/quartz-notes.md")];
    assert_eq!(targets(files.browse("", false).unwrap()), expected);
    assert_eq!(targets(files.search("*.md").unwrap()), expected);
    assert_eq!(targets(files.search("quartz.md").unwrap()), expected);
    assert!(files.browse("private", false).unwrap().is_empty());
    assert_eq!(files.browse("private", true).unwrap()[0].kind, "Folder");
    let mut all = targets(files.browse("", true).unwrap());
    all.sort();
    assert_eq!(
        all,
        [
            ".private/quartz.md",
            ".zshrc",
            "project/.secret",
            "project/quartz-notes.md"
        ]
        .map(|p| root.join(p))
    );
    assert_eq!(targets(files.browse("", false).unwrap()), expected);
}

#[test]
fn prunes_directories_and_literal_profile_path_from_the_saved_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = canonical(dir.path()).unwrap();
    let profile_name = if cfg!(windows) { "data[1]" } else { "data[1]*?" };
    let profile = root.join(profile_name);
    let data = profile.join("profile/files-v1");
    create(&data.join("internal/private.txt"));
    let kept = root.join("data123/profile/files-v1/notes.txt");
    create(&kept);
    for path in [
        "work/Editor.ApP/Contents/file.txt",
        "work/Album.PhotosLibrary/file.txt",
        "work/Legacy.PhotoLibrary/file.txt",
        "work/CACHES/file.txt",
        "work/Node_Modules/package/file.txt",
        "work/.hidden/file.txt",
        "work/.hidden/.cache/file.txt",
    ] {
        create(&root.join(path));
    }

    let open = || source(&profile, &[&root], "");
    assert_eq!(
        targets(open().browse("", false).unwrap()),
        std::slice::from_ref(&kept)
    );
    let snapshot = fs::read_dir(&data)
        .unwrap()
        .flatten()
        .find(|e| e.path().extension().is_some_and(|ext| ext == "fff"))
        .unwrap();
    let layer = fff_search::LayerSnapshot::load(snapshot.path()).unwrap();
    // Tombstoning after the walk hides files, but leaves the directory table intact.
    assert_eq!(
        layer
            .dir_paths()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>(),
        [
            "data123/",
            "data123/profile/",
            "data123/profile/files-v1/",
            &format!("{profile_name}/"),
            &format!("{profile_name}/profile/"),
            "work/",
        ]
    );
    let warm = open();
    let mut all = targets(warm.browse("", true).unwrap());
    all.sort();
    assert_eq!(all, [kept.clone(), root.join("work/.hidden/file.txt")]);
    assert_eq!(targets(warm.browse("", false).unwrap()), [kept]);
}

#[test]
fn rejects_old_snapshot_directories_and_skips_state_under_a_hidden_parent() {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let dir = tempfile::tempdir().unwrap();
    let root = canonical(dir.path()).unwrap();
    let profile = root.join(".bip");
    let data = profile.join("profile/files-v1");
    create(&data.join("private.txt"));
    let kept = root.join(".notes.txt");
    create(&kept);
    create(&root.join("Editor.app/Contents/.internal.txt"));

    // The old key was just the root. Even an empty app bundle in its
    // directory table would let the opt-in dotfile scan back inside.
    let mut key = DefaultHasher::new();
    root.hash(&mut key);
    let mut legacy = fff_search::FilePicker::new(fff_search::FilePickerOptions {
        base_path: root.to_str().unwrap().to_owned(),
        watch: false,
        ..Default::default()
    })
    .unwrap();
    legacy.collect_files().unwrap();
    assert!(
        legacy
            .get_dirs()
            .iter()
            .any(|d| d.relative_path(&legacy) == "Editor.app/Contents/")
    );
    legacy
        .save_layer(0, data.join(format!("{:016x}.fff", key.finish())))
        .unwrap();

    let files = source(&profile, &[&root], "hidden=true");
    assert_eq!(targets(files.browse("", false).unwrap()), [kept]);
    assert!(files.browse("editor", false).unwrap().is_empty());
}

#[test]
fn returns_ranked_absolute_paths_and_honors_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let root = canonical(dir.path()).unwrap().join("documents");
    let expected = [root.join("quartz.md"), root.join("quartz-notes.md")];
    for path in &expected {
        create(path);
    }
    create(&root.join("Studio/Calendar reminders.txt"));
    create(&root.join(".zshrc"));
    for n in 0..125 {
        create(&root.join(format!("calendar-{n}.pdf")));
    }
    let files = source(dir.path(), &[&root], "hidden=true\nenter='open'");
    assert!(files.search(" ca ").unwrap().is_empty());
    assert!(files.index.lock().unwrap().is_none());
    assert_eq!(targets(files.search("quartz").unwrap()), expected);
    assert_eq!(targets(files.search("quartz.md").unwrap()), expected);
    assert_eq!(
        files.search("quatz.md").unwrap()[0].target,
        expected[0].to_str().unwrap()
    );
    assert!(files.search("unrelated").unwrap().is_empty());
    assert_eq!(files.search("cal").unwrap().len(), 5);
    assert_eq!(files.browse("ca", false).unwrap().len(), 100);
    assert_eq!(files.browse("", false).unwrap().len(), 20);
    assert_eq!(files.browse("q", false).unwrap().len(), 2);
    assert_eq!(files.search("zshrc").unwrap()[0].label, ".zshrc");
    assert!(files.query("zshrc", None, true, false).unwrap().is_empty());
    assert!(files.query("ca", None, false, true).unwrap().is_empty());
    let folder = files.search("studio").unwrap().remove(0);
    assert_eq!((folder.kind, folder.label.as_str()), ("Folder", "Studio"));
    assert_eq!(folder.actions, ["open", "reveal", "path", "name"]);
    assert!(
        source(dir.path(), &[&expected[0]], "")
            .search("quartz")
            .is_err()
    );
}

#[test]
fn ranks_both_keyboard_layouts_before_limiting_and_deduplicates_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = canonical(dir.path()).unwrap().join("work");
    for n in 0..8 {
        create(&root.join(format!("quartz-{n}.md")));
    }
    create(&root.join("auqrtw.md"));
    create(&root.join("quartz-auqrtw.md"));
    let files = source(dir.path(), &[&root], "");
    let hits = files.query("quartz", Some("auqrtw"), false, false).unwrap();
    assert_eq!(hits.len(), 5);
    assert_eq!(hits[0].label, "auqrtw.md");
    let all = files.query("quartz", Some("auqrtw"), true, false).unwrap();
    assert_eq!(all.len(), 10);
    assert_eq!(
        all.iter().filter(|r| r.label == "quartz-auqrtw.md").count(),
        1
    );
}

#[test]
fn merges_overlapping_roots_and_learns_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let base = canonical(dir.path()).unwrap();
    let docs = base.join("A/Documents");
    let other = base.join("B/Library");
    let roots = [&base.join("A"), &docs, &base.join("B")];
    create(&docs.join("notes.md"));
    create(&other.join("notes.md"));
    create(&other.join("notes.bin"));
    let open = || source(&base, &roots.map(PathBuf::as_path), "");
    let files = open();
    let hits = targets(files.search("notes").unwrap());
    assert_eq!(
        hits,
        [
            docs.join("notes.md"),
            other.join("notes.md"),
            other.join("notes.bin")
        ]
    );
    for _ in 0..2 {
        files.picked(hits[1].to_str().unwrap(), " NOTES ").unwrap();
    }
    assert_eq!(targets(files.search("notes").unwrap())[0], hits[1]);
    drop(files);
    assert_eq!(targets(open().search("notes").unwrap())[0], hits[1]);
}

#[test]
fn frecency_survives_a_restart_even_when_the_query_changes() {
    let dir = tempfile::tempdir().unwrap();
    let base = canonical(dir.path()).unwrap();
    let root = base.join("work");
    let first = root.join("a/Invoices.pdf");
    let second = root.join("b/Invoices.pdf");
    create(&first);
    create(&second);
    let files = source(&base, &[&root], "");
    assert_eq!(targets(files.search("invoice").unwrap())[0], first);
    for _ in 0..2 {
        files.picked(second.to_str().unwrap(), "invoice").unwrap();
    }
    drop(files);
    let files = source(&base, &[&root], "");
    assert_eq!(targets(files.search("invoices").unwrap())[0], second);
    files.picked(first.to_str().unwrap(), "invoice").unwrap();
    assert_eq!(targets(files.search("invoice").unwrap())[0], first);
    assert_eq!(targets(files.search("invoices").unwrap())[0], second);
}

fn eventually(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "file index did not converge"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn follows_live_changes_and_reconciles_a_saved_base_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = canonical(dir.path()).unwrap().join("tree");
    fs::create_dir(&root).unwrap();
    let open = || source(dir.path(), &[&root], "");
    let files = open();
    let (tx, rx) = async_channel::unbounded();
    files.subscribe(&tx);
    let first = root.join("First.txt");
    let second = root.join("Second.txt");
    assert!(files.browse("", false).unwrap().is_empty());
    create(&first);
    eventually(|| rx.try_recv() == Ok(crate::api::Event::Files));
    assert_eq!(
        targets(files.browse("", false).unwrap()),
        std::slice::from_ref(&first)
    );
    fs::rename(&first, &second).unwrap();
    eventually(|| targets(files.browse("", false).unwrap()) == [second.clone()]);
    fs::remove_file(&second).unwrap();
    eventually(|| files.browse("", false).unwrap().is_empty());
    create(&first);
    eventually(|| targets(files.browse("", false).unwrap()) == [first.clone()]);
    drop(files);
    let saved = fs::read_dir(dir.path().join("profile/files-v1"))
        .unwrap()
        .flatten()
        .find(|file| file.path().extension().is_some_and(|ext| ext == "fff"))
        .unwrap();
    assert_eq!(
        fff_search::LayerSnapshot::load(saved.path())
            .unwrap()
            .file_count(),
        1
    );
    fs::rename(&first, &second).unwrap();
    let files = open();
    eventually(|| targets(files.browse("", false).unwrap()) == [second.clone()]);
}
