//! A file name written in a package and that points to another machine reaches
//! nothing: not the disk, not a backend (ADR-0057).
//!
//! The rule itself and the paths the lookup asks of the disk are tested beside
//! the code (`external_name`, `backend`). Here it is the store: what it reads
//! instead, what it says, and that a backend is never handed such a name, since a
//! backend opens what it is handed. The names use the reserved `.invalid` domain
//! (RFC 6761 section 6.4), which resolves to no machine.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use energyml_core::registry::Registry;
use energyml_storage::array::{ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ArrayValues};
use energyml_storage::extract::empty_package;
use energyml_storage::{ArrayBackend, EpcStore, Error, ExternalDataReason, NameRefusal, Result};

const ELSEWHERE: &str = "//server.invalid/share/x.h5";

/// Every path a backend was handed, whatever for.
type Handed = Arc<Mutex<Vec<PathBuf>>>;

/// A backend that reads and writes anything, and notes each path it is given.
struct Watching(Handed);

impl Watching {
    fn note(&self, file: &Path) {
        self.0.lock().unwrap().push(file.to_path_buf());
    }
}

fn two() -> ArrayData {
    ArrayData {
        metadata: ArrayMetadata::new(vec![2], "double".to_string()),
        values: ArrayValues::F64(vec![1.0, 2.0]),
    }
}

impl ArrayBackend for Watching {
    fn name(&self) -> &'static str {
        "watching"
    }
    fn handles(&self, _mime: Option<&str>, file: &Path) -> bool {
        self.note(file);
        true
    }
    fn metadata(&self, file: &Path, _path: &str) -> Result<ArrayMetadata> {
        self.note(file);
        Ok(two().metadata)
    }
    fn read(&self, file: &Path, _path: &str, _start: &[i64], _count: &[i64]) -> Result<ArrayData> {
        self.note(file);
        Ok(two())
    }
    fn read_into(
        &self,
        file: &Path,
        _path: &str,
        _start: &[i64],
        _count: &[i64],
        _out: &mut ArrayBuffer<'_>,
    ) -> Result<ArrayMetadata> {
        self.note(file);
        Ok(two().metadata)
    }
    fn writes(&self) -> bool {
        true
    }
    fn write(&self, file: &Path, _path: &str, _data: &ArrayData) -> Result<()> {
        self.note(file);
        Ok(())
    }
    fn set_file_uuid(&self, file: &Path, _uuid: &str) -> Result<()> {
        self.note(file);
        Ok(())
    }
}

/// An empty store over a folder of its own, and what its backend is handed.
fn store(case: &str) -> (EpcStore, PathBuf, Handed) {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "energyml-refused-names-{case}-{}-{call}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    let bytes = empty_package(None).expect("an empty package");
    let mut store = EpcStore::from_reader(
        Box::new(std::io::Cursor::new(bytes)),
        "new.epc",
        Arc::new(Registry::new()),
    )
    .expect("it opens");
    store.external_files_mut().set_root(&dir);
    let handed = Handed::default();
    store.add_array_backend(Box::new(Watching(handed.clone())));
    (store, dir, handed)
}

fn pointer(file: &str) -> ArrayLocation {
    ArrayLocation {
        file: file.to_string(),
        path_in_file: "/values".to_string(),
        field_path: "Points".to_string(),
        ..Default::default()
    }
}

fn is_refused(why: &Error) -> bool {
    matches!(
        why,
        Error::ExternalData {
            reason: ExternalDataReason::RefusedName {
                name,
                why: NameRefusal::OtherMachine,
            },
            ..
        } if name == ELSEWHERE
    )
}

#[test]
fn the_file_beside_the_package_is_read_and_the_name_is_reported_once() {
    let (store, dir, handed) = store("beside");
    std::fs::write(dir.join("x.h5"), b"x").unwrap();

    store
        .read_array(&pointer(ELSEWHERE))
        .expect("x.h5 is beside the package");
    store.read_array(&pointer(ELSEWHERE)).expect("and again");

    let handed = handed.lock().unwrap();
    assert!(!handed.is_empty());
    assert!(
        handed.iter().all(|path| *path == dir.join("x.h5")),
        "a backend was handed something else: {handed:?}"
    );
    let said: Vec<String> = store
        .diagnostics()
        .iter()
        .map(|one| one.message.clone())
        .filter(|message| message.contains(ELSEWHERE))
        .collect();
    assert_eq!(said.len(), 1, "one name, one remark: {said:?}");
    assert!(
        said[0].contains("another machine") && said[0].contains("--h5"),
        "{said:?}"
    );
    // Break it: drop `note_refused_name` from `array_backend`.
}

#[test]
fn with_nothing_beside_the_package_the_error_names_the_refusal() {
    let (store, _, handed) = store("absent");
    let why = store
        .read_array(&pointer(ELSEWHERE))
        .expect_err("nothing holds it");
    assert!(is_refused(&why), "{why}");
    assert!(
        handed.lock().unwrap().is_empty(),
        "no file, so nothing to hand over"
    );
    // An ordinary name that is not there stays a missing file.
    let why = store
        .read_array(&pointer("absent.h5"))
        .expect_err("nothing holds it");
    assert!(
        matches!(
            why,
            Error::ExternalData {
                reason: ExternalDataReason::FileMissing,
                ..
            }
        ),
        "{why}"
    );
    // Break it: answer `FileMissing` at the end of `missing_or_unsupported`.
}

#[test]
fn nothing_is_written_under_a_refused_name_and_no_backend_is_asked_about_it() {
    let (store, _, handed) = store("write");
    let why = store
        .write_array_to(ELSEWHERE, "/values", &two())
        .expect_err("refused");
    assert!(is_refused(&why), "{why}");
    let why = store
        .stamp_external_file(ELSEWHERE, "7d000000-0000-4000-8000-00000000000a")
        .expect_err("refused");
    assert!(is_refused(&why), "{why}");
    let data = two();
    for one in store.write_arrays_to(ELSEWHERE, &[("/a", &data), ("/b", &data)]) {
        let why = one.expect_err("refused").to_string();
        assert!(why.contains(ELSEWHERE) && why.contains("--h5"), "{why}");
    }
    assert!(handed.lock().unwrap().is_empty(), "{:?}", handed.lock().unwrap());
    // Break it: choose the backend on `Path::new(file_name)` again.
}

#[test]
fn a_file_the_caller_designates_is_used_without_a_remark() {
    let (mut store, dir, handed) = store("designated");
    let mine = dir.join("mine.h5");
    std::fs::write(&mine, b"x").unwrap();
    store.external_files_mut().set("x.h5", &mine);

    store.read_array(&pointer(ELSEWHERE)).expect("the pinned file");
    store
        .write_array_to(ELSEWHERE, "/values", &two())
        .expect("the pinned file");
    assert!(handed.lock().unwrap().iter().all(|path| *path == mine));
    assert!(
        !store
            .diagnostics()
            .iter()
            .any(|one| one.message.contains("another machine")),
        "the person has already done what the remark asks for"
    );
    // Break it: refuse before looking at the pins in `destination_for`, or drop the
    // test on the origin in `note_refused_name`.
}
