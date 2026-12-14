use preset_documents::{Error, MAXIMUM_BYTES};
use preset_documents_file_io::{read, validate_write_size, write_new};
use std::fs;

#[test]
fn rejected_write_sizes_keep_existing_and_absent_destinations_unchanged() {
    for (size, maximum) in [(0, 3), (3, 3), (MAXIMUM_BYTES, MAXIMUM_BYTES)] {
        assert_eq!(validate_write_size(size, maximum), Ok(()));
    }
    let root = tempfile::tempdir().unwrap();
    let existing = root.path().join("existing.preset");
    let missing = root.path().join("missing.preset");
    fs::write(&existing, b"previous preset").unwrap();
    let oversized = vec![0; MAXIMUM_BYTES + 1];

    for path in [&existing, &missing] {
        for maximum in [0, MAXIMUM_BYTES + 1] {
            assert_eq!(
                write_new(path, b"new", maximum),
                Err(Error::InvalidConfiguration)
            );
        }
        for payload in [b"new".as_slice(), oversized.as_slice()] {
            assert_eq!(
                write_new(path, payload, 2),
                Err(Error::OutputTooLarge {
                    byte_count: payload.len(),
                    maximum_byte_count: 2,
                })
            );
        }
        assert_eq!(
            write_new(path, &oversized, MAXIMUM_BYTES),
            Err(Error::OutputTooLarge {
                byte_count: oversized.len(),
                maximum_byte_count: MAXIMUM_BYTES,
            })
        );
    }
    assert_eq!(fs::read(&existing).unwrap(), b"previous preset");
    assert!(!missing.exists());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn bounded_read_reports_the_first_excess_byte() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("preset");
    for size in [0, 1, 3, 8191, 8192, 8193, 128 * 1024] {
        let payload = vec![42; size];
        fs::write(&file, &payload).unwrap();
        for maximum in [size.saturating_sub(1).max(1), size.max(1), size + 1] {
            let expected = if size > maximum {
                Err(Error::InputTooLarge {
                    byte_count: maximum + 1,
                    maximum_byte_count: maximum,
                })
            } else {
                Ok(payload.clone())
            };
            assert_eq!(
                read(&file, maximum),
                expected,
                "size {size}, limit {maximum}"
            );
        }
    }
    assert_eq!(
        read(&file, 3),
        Err(Error::InputTooLarge {
            byte_count: 4,
            maximum_byte_count: 3,
        })
    );
    assert_eq!(read(&file, 0), Err(Error::InvalidConfiguration));
    assert_eq!(
        read(&file, MAXIMUM_BYTES + 1),
        Err(Error::InvalidConfiguration)
    );

    let binary = b"\0\xffold";
    fs::write(&file, binary).unwrap();
    let saved = read(&file, binary.len()).unwrap();
    fs::remove_file(&file).unwrap();
    assert_eq!(saved, binary);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn approved_replacement_capture_is_unsupported_without_touching_the_file() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("preset.preset");
    fs::write(&file, b"old").unwrap();
    assert_eq!(
        preset_documents_file_io::capture_replacement(&file),
        Err(Error::ApprovedReplacementUnsupported)
    );
    assert_eq!(fs::read(&file).unwrap(), b"old");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[test]
fn publication_preserves_occupied_names() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("日本語.preset");
    let directory = root.path().join("occupied");
    fs::create_dir(&directory).unwrap();
    let original = vec![42; 128 * 1024];

    write_new(&file, &original, original.len()).unwrap();
    assert_eq!(fs::read(&file).unwrap(), original);
    for path in [&file, &directory] {
        assert_eq!(
            write_new(path, b"competing", 9),
            Err(Error::DestinationAlreadyExists)
        );
    }
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}
