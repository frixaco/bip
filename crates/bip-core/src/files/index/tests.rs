use super::*;
use std::fs;

#[test]
fn only_metadata_affects_the_index_even_for_ambiguous_extensions() {
    let temp = tempfile::tempdir().unwrap();
    let base = super::super::canonical(temp.path()).unwrap();
    let root = base.join("tree");
    for dir in [
        ".git/objects",
        ".git/refs",
        ".git/info",
        "drafts/.private",
        "ignore-me",
    ] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(root.join(".git/info/exclude"), "trace-excluded.*\n").unwrap();
    fs::write(root.join(".gitignore"), "ignore-me/\ntrace-ignored.*\n").unwrap();
    fs::write(root.join("drafts/.ignore"), "trace-local.*\n").unwrap();
    for ext in ["txt", "blp"] {
        for (name, content) in [("text", "test"), ("binary", "te\0t")] {
            fs::write(root.join(format!("trace-{name}.{ext}")), content).unwrap();
        }
    }
    for path in [
        "trace-excluded.txt",
        "ignore-me/trace-hidden.blp",
        "drafts/trace-local.txt",
        "drafts/.private/trace-ignored.blp",
        "drafts/.private/trace-kept.txt",
    ] {
        fs::write(root.join(path), "nonempty").unwrap();
    }

    let index = Root::open(root.clone(), &base.join("state"), None).unwrap();
    let current = index.index.read().unwrap();
    let picker = &current.picker;
    assert_eq!(picker.get_files().len(), 4);
    for ext in ["txt", "blp"] {
        let file = |name| {
            picker
                .get_file_by_path(root.join(format!("trace-{name}.{ext}")))
                .unwrap()
        };
        assert_eq!(file("text").size, 4);
        assert_eq!(
            file("text").is_binary(),
            file("binary").is_binary(),
            "{ext}"
        );
    }
    let mut hits = Vec::new();
    current.search("*.blp", true, &mut hits);
    assert_eq!(hits.len(), 2);
    hits.clear();
    current.search("*.txt", true, &mut hits);
    assert_eq!(hits.len(), 3);
    assert!(
        hits.iter()
            .any(|h| h.path == root.join("drafts/.private/trace-kept.txt"))
    );
}

#[test]
fn warm_index_preserves_nested_names_and_metadata_across_both_partitions() {
    let temp = tempfile::tempdir().unwrap();
    let base = super::super::canonical(temp.path()).unwrap();
    let root = base.join("tree");
    let data = base.join("state");
    let folder = root.join("long shared prefix/文書");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir(&data).unwrap();
    let small = folder.join("trace-document.txt");
    let large = folder.join("trace-large.txt");
    let binary = root.join("trace-picture.blp");
    let large_size = fff_search::constants::MAX_INDEXABLE_FILE_SIZE as u64 + 1;
    fs::write(&small, "text").unwrap();
    fs::File::create(&large)
        .unwrap()
        .set_len(large_size)
        .unwrap();
    fs::write(&binary, "image").unwrap();
    let open = || Root::open(root.clone(), &data, None).unwrap();
    drop(open());
    let path = fs::read_dir(&data).unwrap().next().unwrap().unwrap().path();
    let saved = LayerSnapshot::load(path).unwrap();
    assert_eq!((saved.indexable_count(), saved.file_count()), (1, 3));

    let warm = open();
    let current = warm.index.read().unwrap();
    for (path, size) in [(&small, 4), (&large, large_size), (&binary, 5)] {
        let file = current.picker.get_file_by_path(path).unwrap();
        assert_eq!(file.size, size);
        assert_eq!(file.absolute_path(&current.picker, &root), *path);
        let modified = fs::metadata(path).unwrap().modified().unwrap();
        assert_eq!(
            file.modified,
            modified
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        );
    }
}
