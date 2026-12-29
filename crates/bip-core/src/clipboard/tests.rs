use super::*;
use bip_platform::pasteboard::Item;
use std::fs;
use tempfile::tempdir;
use url::Url;

mod image_text;

#[derive(Default)]
struct Fake {
    allowed: bool,
    count: isize,
    checks: usize,
    reads: usize,
    image_reads: Vec<PathBuf>,
    app: Option<String>,
    items: Vec<Item>,
    written: Vec<Item>,
    paste_error: Option<String>,
    paste_attempts: usize,
    change_during_read: bool,
    notify: Option<mpsc::Sender<()>>,
}

#[derive(Clone, Default)]
struct Board(Arc<Mutex<Fake>>);

impl Pasteboard for Board {
    fn always_allowed(&self) -> bool {
        self.0.lock().unwrap().allowed
    }

    fn change_count(&self) -> Option<isize> {
        let mut board = self.0.lock().unwrap();
        assert!(board.allowed);
        board.checks += 1;
        Some(board.count)
    }

    fn frontmost_bundle_id(&self) -> Option<String> {
        self.0.lock().unwrap().app.clone()
    }

    fn read(&self, _: usize) -> Option<Vec<Item>> {
        let mut board = self.0.lock().unwrap();
        assert!(board.allowed);
        board.reads += 1;
        if board.change_during_read {
            board.count += 1;
        }
        if let Some(tx) = board.notify.take() {
            tx.send(()).unwrap();
        }
        Some(board.items.clone())
    }

    fn write(&self, items: &[Item]) -> Result<(), String> {
        self.0.lock().unwrap().written = items.to_vec();
        Ok(())
    }

    fn paste(&self) -> Result<(), String> {
        let mut board = self.0.lock().unwrap();
        assert!(!board.written.is_empty());
        board.paste_attempts += 1;
        board.paste_error.take().map_or(Ok(()), Err)
    }
}

impl Board {
    fn copy(&self, service: &Clipboard, app: &str, items: Vec<Item>) {
        let mut state = service.lock().unwrap();
        let mut board = self.0.lock().unwrap();
        board.app = Some(app.into());
        board.count += 1;
        board.items = items;
        drop(board);
        state.tick(now()).unwrap();
    }
}

fn text(value: &str) -> Vec<Item> {
    vec![vec![(
        "public.utf8-plain-text".into(),
        value.as_bytes().to_vec(),
    )]]
}

#[test]
fn quicklinks_read_only_permitted_plain_text_without_recording_it() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    let template = "https://example.com/?q={clipboard}";
    assert!(service.quicklink(template).is_err());
    assert_eq!(board.0.lock().unwrap().reads, 0);
    board.0.lock().unwrap().allowed = true;
    board.copy(&service, "app", text("Ч & +"));
    assert_eq!(
        service.quicklink(template).unwrap(),
        "https://example.com/?q=%D0%A7+%26+%2B"
    );
    board.0.lock().unwrap().items[0].push(("org.nspasteboard.ConcealedType".into(), vec![]));
    assert!(service.quicklink(template).is_err());
    assert!(service.search("", None, 10).unwrap().is_empty());
}

#[test]
fn requires_a_persisted_opt_in_and_live_permission_even_for_the_count() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    let open = || Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    let service = open();
    assert!(service.start().is_err());
    board.0.lock().unwrap().allowed = true;
    board.copy(&service, "app", text("before consent"));
    assert_eq!(board.0.lock().unwrap().checks, 0);
    service.start().unwrap();
    service.lock().unwrap().tick(now()).unwrap();
    assert_eq!(board.0.lock().unwrap().reads, 0);
    board.copy(&service, "app", text("allowed"));
    drop(service);
    let service = open();
    assert!(service.status().unwrap().running);
    board.0.lock().unwrap().allowed = false;
    board.copy(&service, "app", text("revoked"));
    assert!(!service.status().unwrap().running);
    board.0.lock().unwrap().allowed = true;
    service.lock().unwrap().tick(now()).unwrap();
    board.copy(&service, "app", text("after regrant"));
    {
        let mut fake = board.0.lock().unwrap();
        fake.allowed = false;
        fake.count += 1;
        fake.items = text("revoked between polls");
    }
    assert!(!service.status().unwrap().always_allowed);
    board.0.lock().unwrap().allowed = true;
    service.lock().unwrap().tick(now()).unwrap();
    service.stop().unwrap();
    drop(service);
    let service = open();
    assert!(!service.status().unwrap().consented);
    board.copy(&service, "app", text("stopped"));
    let rows = service.search("", None, 100).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.preview.as_str()).collect::<Vec<_>>(),
        ["after regrant", "allowed"]
    );
}

#[test]
fn the_worker_observes_changes_and_disabling_it_keeps_history() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    board.0.lock().unwrap().allowed = true;
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    service.start().unwrap();
    let (tx, rx) = mpsc::channel();
    {
        let mut fake = board.0.lock().unwrap();
        fake.notify = Some(tx);
        fake.count += 1;
        fake.app = Some("app".into());
        fake.items = text("observed");
    }
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    service
        .set_filters(Filters {
            enabled: false,
            ..Filters::default()
        })
        .unwrap();
    assert!(!service.status().unwrap().running);
    board.copy(&service, "app", text("disabled"));
    service.set_filters(Filters::default()).unwrap();
    service.lock().unwrap().tick(now()).unwrap();
    let rows = service.search("", None, 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].preview, "observed");
}

#[test]
fn privacy_filters_reject_the_whole_copy_before_any_row_or_image_is_written() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    board.0.lock().unwrap().allowed = true;
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    service.start().unwrap();
    let image = vec![("public.png".into(), vec![1, 2, 3])];
    for app in [
        "com.apple.Passwords",
        "com.apple.KeychainAccess",
        "com.1password.1password",
        "com.1password.safari",
        "com.agilebits.onepassword7",
    ] {
        board.copy(&service, app, vec![image.clone()]);
    }
    board.0.lock().unwrap().app = Some("app".into());
    service.lock().unwrap().tick(now()).unwrap();
    assert_eq!(board.0.lock().unwrap().reads, 0);
    for marker in [
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
        "org.nspasteboard.AutoGeneratedType",
        "com.apple.is-sensitive",
        "com.agilebits.onepassword",
        "com.frixaco.bip.history",
    ] {
        board.copy(
            &service,
            "app",
            vec![image.clone(), vec![(marker.into(), vec![])]],
        );
    }
    board.copy(
        &service,
        "app",
        vec![
            image.clone(),
            vec![(
                "org.nspasteboard.source".into(),
                b"com.apple.Passwords".to_vec(),
            )],
        ],
    );
    board.0.lock().unwrap().change_during_read = true;
    board.copy(&service, "app", vec![image.clone()]);
    assert!(service.search("", None, 10).unwrap().is_empty());
    assert_eq!(
        fs::read_dir(dir.path().join("clipboard/images"))
            .unwrap()
            .count(),
        0
    );
    board.0.lock().unwrap().change_during_read = false;
    service
        .set_filters(Filters {
            ignore_apps: vec![],
            ..Filters::default()
        })
        .unwrap();
    board.copy(&service, "com.apple.Passwords", vec![image]);
    let entry = service.search("", None, 1).unwrap().remove(0);
    assert!(entry.image.unwrap().exists());
}

#[test]
fn size_limit_is_inclusive_across_formats_but_file_references_are_free() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    board.0.lock().unwrap().allowed = true;
    let service = Clipboard::open(
        board.clone(),
        dir.path(),
        Filters {
            max_item: 5,
            ..Filters::default()
        },
    )
    .unwrap();
    service.start().unwrap();
    for ty in ["public.utf8-plain-text", "public.png"] {
        for size in 4..=6 {
            let items = vec![vec![(ty.into(), vec![b'a'; size])]];
            assert_eq!(recordable(&items, 5), size <= 5);
            board.copy(&service, "app", items);
        }
    }
    let mut styled = text("123");
    styled[0].push(("public.rtf".into(), vec![0; 3]));
    board.copy(&service, "app", styled);
    assert_eq!(service.search("", None, 10).unwrap().len(), 4);
    assert!(recordable(
        &[vec![(
            "public.file-url".into(),
            b"file:///example".to_vec()
        )]],
        0
    ));
}

#[test]
fn all_formats_round_trip_and_the_copy_fallback_explains_why() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    let mut items = text("styled");
    items[0].push(("public.rtf".into(), br"{\rtf1\b styled}".to_vec()));
    items[0].push(("custom.type".into(), vec![0, 255, 0]));
    items.push(vec![
        ("public.png".into(), vec![5; 4096]),
        ("public.tiff".into(), vec![1; 50]),
    ]);
    let empty = service.disk_usage().unwrap();
    service.lock().unwrap().store.capture(&items, 1).unwrap();
    let row = service.search("", Some("image"), 1).unwrap().remove(0);
    assert!(service.disk_usage().unwrap() >= empty + 4146);
    assert_eq!(service.restore(row.id, false).unwrap(), "Copied");
    assert_eq!(board.0.lock().unwrap().written, items);
    assert_eq!(board.0.lock().unwrap().paste_attempts, 0);
    board.0.lock().unwrap().written.clear();
    board.0.lock().unwrap().paste_error = Some("Copied. The original app quit.".into());
    assert!(
        service
            .restore(row.id, true)
            .unwrap()
            .contains("original app")
    );
    assert_eq!(board.0.lock().unwrap().written, items);
    assert!(service.restore(row.id, true).unwrap().is_empty());
    service.delete(row.id).unwrap();
    assert!(!row.image.unwrap().exists());
    assert!(service.restore(row.id, false).is_err());
    assert!(service.restore(row.id, true).is_err());
    assert_eq!(board.0.lock().unwrap().paste_attempts, 2);
    assert!(service.search("Image", None, 1).unwrap().is_empty());
}

#[test]
fn markdown_only_copies_preview_the_source_and_restore_the_original_format() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let items = vec![vec![("net.daringfireball.markdown".into(), b"# Notes".to_vec())]];
    store.capture(&items, 1).unwrap();
    let rows = store.search("Notes", Some("text"), 1).unwrap();
    assert_eq!(rows[0].preview, "# Notes");
    assert_eq!(store.restore(rows[0].id).unwrap(), items);
}

#[test]
fn file_preview_reads_a_bounded_live_excerpt_without_changing_history() {
    let dir = tempdir().unwrap();
    let service = Clipboard::open(Board::default(), dir.path(), Filters::default()).unwrap();
    let path = dir.path().join("notes.md");
    let url = Url::from_file_path(&path).unwrap();
    let items = vec![vec![(
        "public.file-url".into(),
        url.as_str().as_bytes().to_vec(),
    )]];
    fs::write(&path, "\u{feff}# Private notes").unwrap();
    service.lock().unwrap().store.capture(&items, 1).unwrap();
    let id = service.search("", None, 1).unwrap()[0].id;
    let preview = service.file_preview(id).unwrap().unwrap();
    assert_eq!(preview.text, "# Private notes");
    assert!(!preview.truncated);
    assert!(service.search("Private", None, 1).unwrap().is_empty());
    assert_eq!(service.lock().unwrap().store.restore(id).unwrap(), items);

    let prefix = "a".repeat(16 * 1024 - 1);
    fs::write(&path, format!("{prefix}🌱more")).unwrap();
    let preview = service.file_preview(id).unwrap().unwrap();
    assert_eq!(preview.text, prefix);
    assert!(preview.truncated);
    for binary in [b"abc\0", b"abc\xff"] {
        fs::write(&path, binary).unwrap();
        assert!(service.file_preview(id).unwrap().is_none());
    }
    fs::remove_file(&path).unwrap();
    assert!(service.file_preview(id).unwrap().is_none());
}

#[test]
fn multiple_files_are_one_reference_entry_and_a_missing_file_blocks_restore() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let paths = [dir.path().join("file 1"), dir.path().join("file 2")];
    let items: Vec<_> = paths
        .iter()
        .map(|path| {
            fs::write(path, "not indexed").unwrap();
            let url = Url::from_file_path(path).unwrap();
            vec![
                ("public.utf8-plain-text".into(), b"label".to_vec()),
                ("public.file-url".into(), url.as_str().as_bytes().to_vec()),
            ]
        })
        .collect();
    store.capture(&items, 1).unwrap();
    let rows = store.search("file 1", Some("files"), 100).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].files, paths);
    assert!(!rows[0].missing);
    assert_eq!(store.restore(rows[0].id).unwrap(), items);
    fs::remove_file(&paths[1]).unwrap();
    assert!(store.search("", None, 1).unwrap()[0].missing);
    assert!(store.restore(rows[0].id).is_err());
    assert!(store.search("not indexed", None, 1).unwrap().is_empty());
}

#[test]
fn text_kinds_require_a_whole_match() {
    for (value, kind) in [
        ("https://example.org/path", "link"),
        ("see https://example.org", "text"),
        ("first+tag@example.org", "email"),
        ("bad@@example.org", "text"),
        ("#aBC", "color"),
        ("#ff770099", "color"),
        ("#00ffgg", "text"),
    ] {
        assert_eq!(format::describe(&text(value)).unwrap().0, kind, "{value}");
    }
}

#[test]
fn duplicates_move_but_pins_stay_in_pin_order() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    for name in ["a", "b", "c", "d", "a"] {
        store.capture(&text(name), 1).unwrap();
    }
    let rows = store.search("", None, 10).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].preview, "a");
    for row in &rows[1..3] {
        store.pin(row.id, true, 1).unwrap();
    }
    for name in ["d", "c", "b"] {
        store.capture(&text(name), 2).unwrap();
    }
    let rows = store.search("", None, 10).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.preview.as_str()).collect::<Vec<_>>(),
        ["d", "c", "b", "a"]
    );
    assert!(rows[0].pinned && rows[1].pinned && !rows[2].pinned);
}

#[test]
fn retention_respects_exact_boundaries_and_removes_images_but_not_pins() {
    for (keep, days) in [
        ("1d", 1),
        ("3d", 3),
        ("1w", 7),
        ("2w", 14),
        ("1mo", 30),
        ("3mo", 90),
        ("1y", 365),
    ] {
        let doc = format!("[clipboard]\nkeep='{keep}'\nmax_item='2KB'")
            .parse()
            .unwrap();
        let settings = crate::config::Settings::from_doc(&doc).unwrap();
        let filters = Filters::from_settings(&settings.clipboard).unwrap();
        assert_eq!(filters.max_item, 2000);
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        for time in 1..=4 {
            store
                .capture(&[vec![("public.png".into(), vec![time as u8])]], time)
                .unwrap();
        }
        let rows = store.search("", None, 10).unwrap();
        store.pin(rows[3].id, true, 4).unwrap();
        store.expire(None, i64::MAX).unwrap();
        store.expire(filters.keep_days, days * 86_400 + 3).unwrap();
        assert_eq!(store.search("", None, 10).unwrap().len(), 3);
        for row in rows {
            assert_eq!(row.image.unwrap().exists(), row.copied_at != 2);
        }
    }
}

#[test]
fn confirmed_ranges_apply_to_every_kind_but_never_to_pins() {
    let now = 100_000;
    for (range, seconds) in [
        ("5m", 300),
        ("15m", 900),
        ("30m", 1800),
        ("1h", 3600),
        ("24h", 86400),
    ] {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        store.capture(&text("outside"), now - seconds - 1).unwrap();
        store.capture(&text("boundary"), now - seconds).unwrap();
        store.capture(&text("future"), now + 1).unwrap();
        store.capture(&text("pinned"), now).unwrap();
        let pin = store.search("pinned", None, 1).unwrap()[0].id;
        store.pin(pin, true, now).unwrap();
        store
            .capture(&[vec![("public.png".into(), vec![1])]], now)
            .unwrap();
        let image = store.search("", Some("image"), 1).unwrap().remove(0);
        store.rename(image.id, "screenshot").unwrap();
        for invalid in ["", "5", "ALL", "1d"] {
            assert!(store.delete_range(invalid, now).is_err());
        }
        assert_eq!(store.search("", None, 10).unwrap().len(), 5);
        assert_eq!(store.delete_range(range, now).unwrap(), 2);
        assert!(!image.image.unwrap().exists());
        assert!(store.restore(image.id).is_err());
        assert!(store.search("screenshot", None, 1).unwrap().is_empty());
        assert!(store.search("boundary", None, 1).unwrap().is_empty());
        assert_eq!(store.delete_range("all", now).unwrap(), 2);
        assert_eq!(store.delete_range("all", now).unwrap(), 0);
        assert_eq!(store.search("", None, 1).unwrap()[0].id, pin);
    }
}

#[test]
fn names_migrate_and_edit_reindexes_only_the_selected_copy() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    let open = || Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    let service = open();
    service
        .lock()
        .unwrap()
        .store
        .capture(&text("before"), 20)
        .unwrap();
    service
        .lock()
        .unwrap()
        .store
        .capture(&text("other"), 21)
        .unwrap();
    let id = service.search("before", None, 1).unwrap()[0].id;
    service.pin(id, true).unwrap();
    drop(service);
    // Restore the exact pre-name schema and reopen with saved entries.
    rusqlite::Connection::open(dir.path().join("clipboard/history.sqlite3"))
        .unwrap()
        .execute_batch("DROP TABLE names; PRAGMA user_version=1;")
        .unwrap();
    let service = open();
    assert!(service.edit(id, "other").is_err());
    assert!(service.edit(id, "").is_err());
    assert_eq!(service.text(id).unwrap(), "before");
    service.rename(id, "  Ёжик  ").unwrap();
    assert_eq!(service.search("ёж", None, 1).unwrap()[0].name, "Ёжик");
    let link = "https://example.org/path";
    service.edit(id, link).unwrap();
    assert!(service.search("before", None, 1).unwrap().is_empty());
    assert!(service.search("ЁЖИК", Some("text"), 1).unwrap().is_empty());
    assert_eq!(service.lock().unwrap().store.target(id).unwrap(), link);
    service
        .lock()
        .unwrap()
        .store
        .capture(&text(link), 22)
        .unwrap();
    drop(service);
    let service = open();
    let rows = service.search("example", Some("link"), 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].pinned);
    assert_eq!(
        (rows[0].id, rows[0].copied_at, rows[0].name.as_str()),
        (id, 20, "Ёжик")
    );
    service.rename(id, " ").unwrap();
    assert!(service.search("ёжик", None, 1).unwrap().is_empty());
    service
        .set_filters(Filters {
            max_item: 3,
            ..Filters::default()
        })
        .unwrap();
    assert!(service.edit(id, "🦊").is_err());
    assert_eq!(service.text(id).unwrap(), link);
    service.edit(id, "abc").unwrap();
    service.restore(id, false).unwrap();
    assert_eq!(board.0.lock().unwrap().written, text("abc"));
}

#[test]
fn plain_paste_uses_full_text_and_only_an_edit_drops_other_formats() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    let long = "é".repeat(3000);
    let mut rich = text(&long);
    rich[0].push(("public.rtf".into(), vec![1]));
    rich.extend(text("tail"));
    service.lock().unwrap().store.capture(&rich, 1).unwrap();
    let row = service.search("tail", None, 1).unwrap().remove(0);
    assert_eq!(row.preview.chars().count(), 2048);
    let full = format!("{long}\ntail");
    assert_eq!(service.text(row.id).unwrap(), full);
    board.0.lock().unwrap().paste_error = Some("Copied only".into());
    assert_eq!(service.paste_plain(row.id).unwrap(), "Copied only");
    assert_eq!(board.0.lock().unwrap().written, text(&full));
    service.edit(row.id, &full).unwrap();
    service.restore(row.id, false).unwrap();
    assert_eq!(board.0.lock().unwrap().written, rich);
    service.edit(row.id, "new\ncontents").unwrap();
    service.restore(row.id, false).unwrap();
    assert_eq!(board.0.lock().unwrap().written, text("new\ncontents"));
    let mut partial = text("only one item");
    partial.push(vec![("custom.binary".into(), vec![255])]);
    service.lock().unwrap().store.capture(&partial, 2).unwrap();
    let id = service.search("only one", None, 1).unwrap()[0].id;
    assert!(service.paste_plain(id).is_err());
    assert!(service.edit(id, "replacement").is_err());
    assert_eq!(board.0.lock().unwrap().paste_attempts, 1);
    assert_eq!(board.0.lock().unwrap().reads, 0);
}

#[test]
fn png_paste_preserves_each_item_and_never_substitutes_an_unrelated_format() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    let mut items = vec![
        vec![
            ("public.tiff".into(), vec![1]),
            ("image/png".into(), vec![2]),
        ],
        vec![("public.png".into(), vec![3])],
    ];
    service.lock().unwrap().store.capture(&items, 1).unwrap();
    let row = service.search("", None, 1).unwrap().remove(0);
    assert!(row.has_png);
    assert!(service.text(row.id).is_err());
    assert!(service.edit(row.id, "x").is_err());
    assert!(service.paste_png(row.id).unwrap().is_empty());
    assert_eq!(
        board.0.lock().unwrap().written,
        vec![
            vec![("public.png".into(), vec![2])],
            vec![("public.png".into(), vec![3])]
        ]
    );
    items[0].pop();
    service.lock().unwrap().store.capture(&items, 2).unwrap();
    let row = service.search("", None, 1).unwrap().remove(0);
    assert!(!row.has_png);
    assert!(service.paste_png(row.id).is_err());
    assert_eq!(board.0.lock().unwrap().paste_attempts, 1);
}

#[test]
fn fts5_special_characters_and_empty_queries_are_safe() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let samples = [
        "quote \"hello\" world",
        "glob *match* pattern",
        "flag --dry-run -x",
        "parens (alpha) && (beta)",
        "colon body:value key:val",
        "boolean NOT OR AND NEAR",
    ];
    for (i, sample) in samples.iter().enumerate() {
        store.capture(&text(sample), i as i64 + 1).unwrap();
    }
    assert_eq!(store.search("", None, 20).unwrap().len(), samples.len());
    assert_eq!(store.search("   ", None, 20).unwrap().len(), samples.len());
    for (query, expected) in [
        ("\"hello\"", "quote \"hello\" world"),
        ("*match*", "glob *match* pattern"),
        ("--dry-run", "flag --dry-run -x"),
        ("(alpha)", "parens (alpha) && (beta)"),
        ("body:value", "colon body:value key:val"),
        ("NOT OR", "boolean NOT OR AND NEAR"),
    ] {
        let rows = store.search(query, None, 10).unwrap();
        assert_eq!(rows.len(), 1, "query={query}");
        assert_eq!(rows[0].preview, expected, "query={query}");
    }
    for hostile in ["\"\"\"", "***", "---", "(((", ")))", ":::", "body:*", "a\"b*c(d):e"] {
        assert!(store.search(hostile, None, 10).is_ok(), "hostile={hostile}");
    }
}

#[test]
fn source_app_is_captured_migrated_and_updated_on_unpinned_recopy() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    board.0.lock().unwrap().allowed = true;
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    service.start().unwrap();

    board.copy(&service, "com.frixaco.rex", text("from rex"));
    let mut sourced = text("from custom source");
    sourced[0].push(("org.nspasteboard.source".into(), b"com.figma.Desktop".to_vec()));
    board.copy(&service, "com.apple.Safari", sourced);

    let rows = service.search("", None, 10).unwrap();
    assert_eq!(rows[0].source.as_deref(), Some("com.figma.Desktop"));
    assert_eq!(rows[1].source.as_deref(), Some("com.frixaco.rex"));

    // Recopying unpinned entry from another app updates its source; pinned keeps original.
    service.pin(rows[0].id, true).unwrap();
    board.copy(&service, "com.apple.Terminal", text("from rex"));
    let rows = service.search("", None, 10).unwrap();
    assert_eq!(rows[0].source.as_deref(), Some("com.figma.Desktop"));
    assert_eq!(rows[1].source.as_deref(), Some("com.apple.Terminal"));

    // Simulate pre-v4 DB (user_version = 3) reopening cleanly.
    drop(service);
    rusqlite::Connection::open(dir.path().join("clipboard/history.sqlite3"))
        .unwrap()
        .execute_batch("PRAGMA user_version=3;")
        .unwrap();
    let reopened = Clipboard::open(board, dir.path(), Filters::default()).unwrap();
    let rows = reopened.search("", None, 10).unwrap();
    assert_eq!(rows[0].source.as_deref(), Some("com.figma.Desktop"));
    assert_eq!(rows[1].source.as_deref(), Some("com.apple.Terminal"));
}

#[test]
fn empty_items_and_missing_or_multi_file_targets_fail_cleanly() {
    assert!(format::describe(&[]).is_err());
    assert!(format::describe(&[vec![]]).is_err());

    let dir = tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.restore(999).unwrap_err().to_string(),
        "Clipboard entry no longer available"
    );
    assert_eq!(
        store.target(999).unwrap_err().to_string(),
        "Clipboard entry no longer available"
    );

    let paths = [dir.path().join("a.txt"), dir.path().join("b.txt")];
    let items: Vec<_> = paths
        .iter()
        .map(|p| {
            fs::write(p, "x").unwrap();
            vec![(
                "public.file-url".into(),
                Url::from_file_path(p).unwrap().as_str().as_bytes().to_vec(),
            )]
        })
        .collect();
    store.capture(&items, 1).unwrap();
    let id = store.search("", Some("files"), 1).unwrap()[0].id;
    assert_eq!(
        store.target(id).unwrap_err().to_string(),
        "Expected a link, image or single file"
    );
}

#[test]
fn password_copies_stay_untouched_for_repeated_pastes_until_overwritten() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    board.0.lock().unwrap().allowed = true;
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    service.start().unwrap();

    // Simulate copying a password from 1Password (both desktop app and browser extension).
    let mut secret = text("hunter2-secret");
    secret[0].push(("org.nspasteboard.ConcealedType".into(), vec![]));
    secret[0].push(("com.agilebits.onepassword".into(), vec![]));
    board.copy(&service, "net.imput.helium", secret.clone());

    // Repeated watcher ticks never record, clear, or overwrite the system pasteboard.
    for step in 1..=5 {
        service.lock().unwrap().tick(now() + step).unwrap();
        let fake = board.0.lock().unwrap();
        assert!(fake.written.is_empty(), "watcher must never write over a password");
        assert_eq!(fake.items, secret, "password must remain readable for repeated pastes");
    }
    assert!(service.search("", None, 10).unwrap().is_empty());

    // Copying directly from 1Password desktop never even calls board.read().
    let reads_before = board.0.lock().unwrap().reads;
    board.copy(&service, "com.1password.1password", text("desktop-secret"));
    assert_eq!(board.0.lock().unwrap().reads, reads_before);
    assert!(board.0.lock().unwrap().written.is_empty());
    assert!(service.search("", None, 10).unwrap().is_empty());

    // Subsequent ordinary copy overrides the password and records normally.
    board.copy(&service, "net.imput.helium", text("ordinary copy"));
    let rows = service.search("", None, 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].preview, "ordinary copy");
}
