//! Optional file adapter. The document codec has no dependency on this crate.
//! Hosts own paths, file dialogs, permissions and product import/export policy.
use preset_documents::{Error, MAXIMUM_BYTES};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

#[cfg(target_os = "macos")]
mod finder_tags;
mod no_replace;
mod replacement;

pub use replacement::{
    DisplacedIdentity, ReplacementOutcome, ReplacementRevision, capture_replacement,
    replace_approved,
};

fn io(error: std::io::Error) -> Error {
    Error::FileAccess {
        kind: format!("{:?}", error.kind()),
    }
}
fn limit(maximum: usize) -> Result<(), Error> {
    if maximum == 0 || maximum > MAXIMUM_BYTES {
        Err(Error::InvalidConfiguration)
    } else {
        Ok(())
    }
}
fn read_bounded(reader: impl Read, maximum: usize, observed: usize) -> Result<Vec<u8>, Error> {
    // Read the known prefix directly into the result. A short file ends here;
    // a growing file needs at most the remaining budget plus one sentinel byte.
    let mut bytes = Vec::with_capacity(observed);
    let mut prefix = reader.take(observed as u64);
    prefix.read_to_end(&mut bytes).map_err(io)?;
    if prefix.limit() != 0 {
        return Ok(bytes);
    }
    let mut remainder = prefix.into_inner().take((maximum - observed + 1) as u64);
    let mut block = [0; 8192];
    loop {
        let count = match remainder.read(&mut block) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            value => value.map_err(io)?,
        };
        if count == 0 {
            return Ok(bytes);
        }
        if count > maximum - bytes.len() {
            return Err(Error::InputTooLarge {
                byte_count: maximum + 1,
                maximum_byte_count: maximum,
            });
        }
        let required = bytes.len() + count;
        if required > bytes.capacity() {
            // Grow geometrically even when the source returns short reads.
            let capacity = required.max(bytes.capacity() * 2).min(maximum);
            bytes.reserve_exact(capacity - bytes.len());
        }
        bytes.extend_from_slice(&block[..count]);
    }
}
pub fn read(path: &Path, maximum: usize) -> Result<Vec<u8>, Error> {
    limit(maximum)?;
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Inspect the opened object without waiting for a FIFO peer or acquiring a terminal.
        // A path-only metadata check would still permit a replacement before open.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path).map_err(io)?;
    let metadata = file.metadata().map_err(io)?;
    if !metadata.is_file() {
        return Err(Error::FileAccess {
            kind: "NotRegularFile".into(),
        });
    }
    if metadata.len() > maximum as u64 {
        return Err(Error::InputTooLarge {
            byte_count: maximum + 1,
            maximum_byte_count: maximum,
        });
    }
    read_bounded(file, maximum, metadata.len() as usize)
}
/// Checks an output budget before borrowing or copying a write's bytes.
pub fn validate_write_size(byte_count: usize, maximum: usize) -> Result<(), Error> {
    limit(maximum)?;
    if byte_count > maximum {
        return Err(Error::OutputTooLarge {
            byte_count,
            maximum_byte_count: maximum,
        });
    }
    Ok(())
}

fn stage_contents(
    file: &mut File,
    bytes: &[u8],
    preserve_metadata: impl FnOnce(&File) -> Result<(), Error>,
) -> Result<(), Error> {
    file.write_all(bytes).map_err(io)?;
    preserve_metadata(file)?;
    file.sync_all().map_err(io)
}

fn stage(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile, Error> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
    stage_contents(temporary.as_file_mut(), bytes, |_| Ok(()))?;
    Ok(temporary)
}

/// Publishes a complete new file without replacing any occupied destination.
/// A final symbolic link counts as occupied, even if it points to a missing file.
/// Unsupported exclusive publication never falls back to an overwrite or direct write.
pub fn write_new(path: &Path, bytes: &[u8], maximum: usize) -> Result<(), Error> {
    validate_write_size(bytes.len(), maximum)?;
    match std::fs::symlink_metadata(path) {
        Ok(_) => return Err(Error::DestinationAlreadyExists),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io(error)),
    }
    publish_new(stage(path, bytes)?, path)
}

fn publish_new(temporary: tempfile::NamedTempFile, path: &Path) -> Result<(), Error> {
    no_replace::publish(temporary, path).map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => Error::DestinationAlreadyExists,
        std::io::ErrorKind::Unsupported => Error::AtomicNewUnsupported,
        _ => io(error),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    #[test]
    fn new_file_preserves_a_competing_file_at_publication() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("preset.preset");
        let staged = stage(&path, b"staged preset").unwrap();
        let staged_path = staged.path().to_owned();
        std::fs::write(&path, b"competing preset").unwrap();

        assert_eq!(
            publish_new(staged, &path),
            Err(Error::DestinationAlreadyExists)
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"competing preset");
        assert!(!staged_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn new_file_rejects_an_occupied_dangling_symbolic_link() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("preset.preset");
        let missing = root.path().join("missing");
        std::os::unix::fs::symlink(&missing, &path).unwrap();

        assert_eq!(
            write_new(&path, b"data", 4),
            Err(Error::DestinationAlreadyExists)
        );
        assert_eq!(std::fs::read_link(&path).unwrap(), missing);
        assert!(!missing.exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn new_file_preserves_a_dangling_junction() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("preset.preset");
        let missing = root.path().join("removed");
        let staged = stage(&path, b"staged").unwrap();
        std::fs::create_dir(&missing).unwrap();
        // Keep shell arguments literal; the owned temporary path is only the cwd.
        let result = std::process::Command::new("cmd.exe")
            .current_dir(root.path())
            .args(["/d", "/c", "mklink", "/J", "preset.preset", "removed"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "cannot prepare owned junction fixture: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let target = std::fs::read_link(&path).unwrap();
        std::fs::remove_dir(&missing).unwrap();
        assert!(!path.exists());
        assert!(std::fs::symlink_metadata(&path).unwrap().is_symlink());

        assert_eq!(
            write_new(&path, b"data", 4),
            Err(Error::DestinationAlreadyExists)
        );
        assert_eq!(
            publish_new(staged, &path),
            Err(Error::DestinationAlreadyExists)
        );
        assert_eq!(std::fs::read_link(&path).unwrap(), target);
        assert!(!missing.exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn new_file_preserves_a_competing_dangling_link_at_publication() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("preset.preset");
        let missing = root.path().join("missing");
        let staged = stage(&path, b"staged").unwrap();
        std::os::unix::fs::symlink(&missing, &path).unwrap();

        assert_eq!(
            publish_new(staged, &path),
            Err(Error::DestinationAlreadyExists)
        );
        assert_eq!(std::fs::read_link(&path).unwrap(), missing);
        assert!(!missing.exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn named_pipe_reads_do_not_wait_for_a_writer() {
        const FIXTURE: &str = "PRESET_DOCUMENTS_NAMED_PIPE_FIXTURE";
        if let Some(path) = std::env::var_os(FIXTURE) {
            assert!(matches!(
                read(Path::new(&path), 4),
                Err(Error::FileAccess { kind }) if kind == "NotRegularFile"
            ));
            return;
        }

        let root = tempfile::tempdir().unwrap();
        let pipe = root.path().join("input.preset");
        let path = std::ffi::CString::new(pipe.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: the owned path is NUL-terminated and remains valid for the call.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let link = root.path().join("linked.preset");
        std::os::unix::fs::symlink(&pipe, &link).unwrap();
        for path in [&pipe, &link] {
            // A regression must fail within a bounded child, not strand the test runner.
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::named_pipe_reads_do_not_wait_for_a_writer",
                ])
                .env(FIXTURE, path)
                .spawn()
                .unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break status;
                }
                if std::time::Instant::now() >= deadline {
                    child.kill().unwrap();
                    child.wait().unwrap();
                    panic!("A named-pipe read waited for a writer");
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            };
            assert!(status.success());
        }

        let file = root.path().join("regular.preset");
        std::fs::write(&file, b"data").unwrap();
        let link = root.path().join("regular-link.preset");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(read(&link, 4).unwrap(), b"data");
    }

    #[cfg(unix)]
    #[test]
    fn export_refuses_a_link_without_replacing_it_or_its_target() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("original.preset");
        std::fs::write(&target, b"old").unwrap();
        let link = root.path().join("export.preset");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(matches!(
            write_new(&link, b"new", 4),
            Err(Error::DestinationAlreadyExists)
        ));
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2);
    }

    #[test]
    fn growing_stream_and_exact_limit_are_bounded() {
        for observed in 0..=4 {
            assert_eq!(read_bounded(&b"12"[..], 4, observed).unwrap(), b"12");
            assert_eq!(read_bounded(&b"1234"[..], 4, observed).unwrap(), b"1234");
            assert!(matches!(
                read_bounded(&b"12345"[..], 4, observed),
                Err(Error::InputTooLarge { byte_count: 5, .. })
            ));
        }
    }
}
