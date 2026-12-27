use super::*;

impl ImageText for Board {
    fn recognize_text(&self, image: &Path) -> Result<String, String> {
        self.0.lock().unwrap().image_reads.push(image.to_owned());
        Ok("First line\nЁжик".into())
    }
}

#[test]
fn only_an_explicit_request_reads_the_selected_preview_and_never_indexes_it() {
    let dir = tempdir().unwrap();
    let board = Board::default();
    board.0.lock().unwrap().allowed = true;
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    service.start().unwrap();
    for i in 0..20 {
        let item = vec![
            ("public.tiff".into(), vec![i]),
            ("public.png".into(), vec![99]),
        ];
        board.copy(&service, "app", vec![item]);
    }
    let entries = service.search("", Some("image"), 20).unwrap();
    assert_eq!(entries.len(), 20);
    for (i, row) in entries.iter().rev().enumerate() {
        assert_eq!(row.preview, "Image");
        assert_eq!(fs::read(row.image.as_ref().unwrap()).unwrap(), [i as u8]);
    }
    assert!(board.0.lock().unwrap().image_reads.is_empty());
    let row = &entries[7];
    for count in 1..=2 {
        assert_eq!(service.copy_image_text(row.id, &board).unwrap(), "Copied");
        let fake = board.0.lock().unwrap();
        assert_eq!(fake.image_reads, vec![row.image.clone().unwrap(); count]);
        assert_eq!(fake.written, text("First line\nЁжик"));
        assert_eq!((fake.reads, fake.paste_attempts), (20, 0));
    }
    assert!(service.search("Ёж", None, 1).unwrap().is_empty());
    assert!(service.search("first line", None, 1).unwrap().is_empty());
    assert_eq!(service.search("", None, 21).unwrap().len(), 20);

    // A copied file can include an image thumbnail. It is not an image entry.
    let url = Url::from_file_path(row.image.as_ref().unwrap()).unwrap();
    let file = vec![
        ("public.file-url".into(), url.as_str().as_bytes().to_vec()),
        ("public.png".into(), vec![99]),
    ];
    board.copy(&service, "app", vec![file]);
    let id = service.search("", Some("files"), 1).unwrap()[0].id;
    assert!(service.copy_image_text(id, &board).is_err());
    fs::remove_file(row.image.as_ref().unwrap()).unwrap();
    assert!(service.copy_image_text(row.id, &board).is_err());
    assert_eq!(board.0.lock().unwrap().image_reads.len(), 2);
}

#[cfg(target_os = "macos")]
#[test]
fn vision_copies_text_but_leaves_the_board_alone_for_blank_and_invalid_images() {
    // A 24-bit BMP with a white background. Draw HELLO in a 5 × 7 font without
    // a window, system fonts, image codecs or any access to the Mac's pasteboard.
    const WIDTH: usize = 480;
    const HEIGHT: usize = 160;
    let mut bmp = vec![0; 54];
    bmp[..2].copy_from_slice(b"BM");
    let size = 54 + WIDTH * HEIGHT * 3;
    bmp[2..6].copy_from_slice(&(size as u32).to_le_bytes());
    bmp[10] = 54;
    bmp[14] = 40;
    bmp[18..22].copy_from_slice(&(WIDTH as u32).to_le_bytes());
    bmp[22..26].copy_from_slice(&(HEIGHT as u32).to_le_bytes());
    bmp[26] = 1;
    bmp[28] = 24;
    bmp.resize(size, 255);
    let blank = bmp.clone();
    let h = [17, 17, 17, 31, 17, 17, 17];
    let e = [31, 16, 16, 30, 16, 16, 31];
    let l = [16, 16, 16, 16, 16, 16, 31];
    let o = [14, 17, 17, 17, 17, 17, 14];
    for (i, glyph) in [h, e, l, l, o].iter().enumerate() {
        for (row, bits) in glyph.iter().rev().enumerate() {
            for col in 0..5 {
                if bits & (16 >> col) != 0 {
                    let x = 60 + (6 * i + col) * 12;
                    for y in 36 + row * 12..48 + row * 12 {
                        let start = 54 + (y * WIDTH + x) * 3;
                        bmp[start..start + 12 * 3].fill(0);
                    }
                }
            }
        }
    }

    let dir = tempdir().unwrap();
    let board = Board::default();
    let service = Clipboard::open(board.clone(), dir.path(), Filters::default()).unwrap();
    for (bytes, expected) in [
        (bmp, Ok("Copied".into())),
        (blank, Err("No text found in this image".into())),
        (
            vec![0, 1, 2],
            Err("Could not read text from this image".into()),
        ),
    ] {
        let items = [vec![("com.microsoft.bmp".into(), bytes)]];
        service.lock().unwrap().store.capture(&items, 1).unwrap();
        let id = service.search("", Some("image"), 1).unwrap()[0].id;
        assert_eq!(service.copy_image_text(id, &bip_platform::Mac), expected);
        assert_eq!(board.0.lock().unwrap().written, text("HELLO"));
        assert!(service.search("hello", None, 1).unwrap().is_empty());
    }
    let fake = board.0.lock().unwrap();
    assert_eq!((fake.reads, fake.paste_attempts), (0, 0));
}
