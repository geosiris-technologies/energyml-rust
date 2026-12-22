//! A data file that refers to another file is not followed there (ADR-0058).
//!
//! Every file is made by the test, in a folder of its own, and everything is local.
//! In each case the other file **exists and holds the values**, and the test first
//! reads them through the HDF5 library alone: what is refused afterwards is a read
//! that would have worked, not a broken file.
//!
//! The last tests are the other half of the bargain: an ordinary file is read as
//! before, and a package finds its data files whatever they are called.

#![cfg(feature = "hdf5")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use energyml_core::registry::Registry;
use energyml_storage::array::{ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ArrayValues};
use energyml_storage::extract::empty_package;
use energyml_storage::hdf5::Hdf5Backend;
use energyml_storage::{ArrayBackend, EpcStore, Error, ExternalDataReason, FileReference, Origin};

fn folder(case: &str) -> PathBuf {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "energyml-h5-references-{case}-{}-{call}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    dir
}

fn numbers(values: &[f64]) -> ArrayData {
    ArrayData {
        metadata: ArrayMetadata::new(vec![values.len() as i64], "f64".to_string()),
        values: ArrayValues::F64(values.to_vec()),
    }
}

/// `values` at `path_in_file` of `file`, made if it is not there.
fn put(file: &Path, path_in_file: &str, values: &[f64]) {
    Hdf5Backend
        .write(file, path_in_file, &numbers(values))
        .expect("an ordinary write");
}

/// Two files in one folder: `other.h5` holds [7, 8] at `/other/values`, `main.h5`
/// holds [1, 2] at `/own/values` and whatever `refer` adds to it.
fn pair(case: &str, refer: impl FnOnce(&hdf5::File, &Path)) -> (PathBuf, PathBuf) {
    let dir = folder(case);
    let (main, other) = (dir.join("main.h5"), dir.join("other.h5"));
    put(&other, "/other/values", &[7.0, 8.0]);
    put(&main, "/own/values", &[1.0, 2.0]);
    let file = hdf5::File::open_rw(&main).expect("the file opens");
    refer(&file, &other);
    file.close().expect("the file closes");
    (main, other)
}

/// What the HDF5 library reads there, left to itself.
fn followed(file: &Path, path_in_file: &str) -> Vec<f64> {
    let file = hdf5::File::open(file).expect("the file opens");
    let dataset = file.dataset(path_in_file).expect("the library follows");
    dataset.read_raw::<f64>().expect("and reads")
}

fn reference_of(why: &Error) -> Option<(FileReference, Option<&str>)> {
    match why {
        Error::ExternalData {
            reason: ExternalDataReason::RefusedReference { reference, target },
            ..
        } => Some((*reference, target.as_deref())),
        _ => None,
    }
}

/// Every way of asking for these values is refused, for this reason, by a message
/// that says where and what to do; and the file's own values are still read.
fn assert_refused(file: &Path, path: &str, reference: FileReference, target: Option<&str>) {
    let backend = Hdf5Backend;
    let mut room = [0.0f64; 2];
    let refusals = [
        ("metadata", backend.metadata(file, path).err()),
        ("byte order", backend.byte_order(file, path).err()),
        ("read", backend.read(file, path, &[], &[]).err()),
        ("partial read", backend.read(file, path, &[1], &[1]).err()),
        (
            "read into",
            backend
                .read_into(file, path, &[], &[], &mut ArrayBuffer::F64(&mut room))
                .err(),
        ),
    ];
    for (how, why) in refusals {
        let why = why.unwrap_or_else(|| panic!("{how} of `{path}` was not refused"));
        assert_eq!(reference_of(&why), Some((reference, target)), "{how}: {why}");
        let said = why.to_string();
        assert!(
            said.contains("main.h5") && said.contains(path) && said.contains("--h5"),
            "{how}: {said}"
        );
    }
    assert_eq!(room, [0.0; 2], "nothing was read");
    let own = backend
        .read(file, "/own/values", &[], &[])
        .expect("its own values");
    assert_eq!(own.to_f64(), [1.0, 2.0]);
}

#[test]
fn a_link_to_a_dataset_of_another_file_is_not_followed() {
    let (main, _) = pair("link", |file, _| {
        file.link_external("other.h5", "/other/values", "/own/linked")
            .unwrap();
    });
    assert_eq!(followed(&main, "/own/linked"), [7.0, 8.0]);
    assert_refused(&main, "/own/linked", FileReference::ExternalLink, None);
    // Break it: accept `LinkType::External` in `judge_links`.
}

#[test]
fn a_group_that_is_a_link_to_another_file_is_not_entered() {
    let (main, _) = pair("group", |file, _| {
        file.link_external("other.h5", "/other", "/elsewhere").unwrap();
    });
    assert_eq!(followed(&main, "/elsewhere/values"), [7.0, 8.0]);
    // However the path is spelled.
    for path in ["/elsewhere/values", "elsewhere/values", "//elsewhere/./values"] {
        assert_refused(&main, path, FileReference::ExternalLink, None);
    }
    // Break it: judge the last name of the path only.
}

#[test]
fn a_symbolic_link_does_not_hide_a_link_to_another_file() {
    let (main, _) = pair("symbolic", |file, _| {
        file.create_group("deep").unwrap();
        file.link_external("other.h5", "/other", "/deep/elsewhere")
            .unwrap();
        file.link_soft("/deep/elsewhere", "/shortcut").unwrap();
    });
    assert_eq!(followed(&main, "/shortcut/values"), [7.0, 8.0]);
    assert_refused(&main, "/shortcut/values", FileReference::SymbolicLink, None);
    // Break it: answer `true` in `stays_inside`.
}

#[test]
fn a_symbolic_link_in_a_file_that_stays_in_itself_is_followed() {
    let (main, _) = pair("symbolic-inside", |file, _| {
        file.link_soft("/own", "/shortcut").unwrap();
        // A group that holds itself: the walk of the file ends all the same.
        file.link_hard("/own", "/own/again").unwrap();
    });
    let read = Hdf5Backend
        .read(&main, "/shortcut/values", &[], &[])
        .expect("it stays inside");
    assert_eq!(read.to_f64(), [1.0, 2.0]);
    // Break it: refuse every symbolic link in `judge_links`.
}

#[test]
fn values_kept_in_an_external_raw_file_are_not_read() {
    let mut raw = PathBuf::new();
    let (main, _) = pair("raw", |file, other| {
        raw = other.with_file_name("values.bin");
        file.new_dataset::<f64>()
            .shape(2)
            .external(raw.to_str().expect("a printable path"), 0, 16)
            .create("raw")
            .unwrap();
        let bytes: Vec<u8> = [7.0f64, 8.0]
            .iter()
            .flat_map(|value| value.to_ne_bytes())
            .collect();
        std::fs::write(&raw, bytes).unwrap();
    });
    assert_eq!(followed(&main, "/raw"), [7.0, 8.0]);
    assert_refused(&main, "/raw", FileReference::ExternalStorage, raw.to_str());
    // Break it: drop the question on `get_external` in `sources`.
}

#[test]
fn a_virtual_dataset_made_of_another_file_is_not_read() {
    let mut name = String::new();
    let (main, _) = pair("virtual", |file, other| {
        name = other.to_str().expect("a printable path").to_string();
        file.new_dataset::<f64>()
            .shape(2)
            .virtual_map(&name, "/other/values", 2, .., 2, ..)
            .create("assembled")
            .unwrap();
        // One of this file, whose source is the one above.
        file.new_dataset::<f64>()
            .shape(2)
            .virtual_map(".", "/assembled", 2, .., 2, ..)
            .create("behind")
            .unwrap();
    });
    for path in ["/assembled", "/behind"] {
        assert_eq!(followed(&main, path), [7.0, 8.0]);
        assert_refused(&main, path, FileReference::VirtualDataset, Some(&name));
    }
    // Break it: return no source for a virtual dataset (first path), or do not
    // judge the sources that are in the file (second path).
}

#[test]
fn a_virtual_dataset_made_of_its_own_file_is_read() {
    let (main, _) = pair("virtual-inside", |file, _| {
        file.new_dataset::<f64>()
            .shape(2)
            .virtual_map(".", "/own/values", 2, .., 2, ..)
            .create("assembled")
            .unwrap();
    });
    let read = Hdf5Backend
        .read(&main, "/assembled", &[], &[])
        .expect("all in one file");
    assert_eq!(read.to_f64(), [1.0, 2.0]);
    // Break it: refuse every virtual dataset in `sources`.
}

#[test]
fn nothing_is_written_through_a_link_to_another_file() {
    let (main, other) = pair("write", |file, _| {
        file.link_external("other.h5", "/other", "/elsewhere").unwrap();
    });
    let before = std::fs::read(&other).unwrap();
    // A new array in that group, one that would be replaced, and one of its own.
    let data = numbers(&[3.0, 4.0]);
    let written = Hdf5Backend.write_many(
        &main,
        &[
            ("/elsewhere/new", &data),
            ("/elsewhere/values", &data),
            ("/own/new", &data),
        ],
    );
    for refusal in &written[..2] {
        let why = refusal
            .as_ref()
            .expect_err("it would be written in the other file");
        assert_eq!(
            reference_of(why),
            Some((FileReference::ExternalLink, None)),
            "{why}"
        );
    }
    assert!(written[2].is_ok(), "the refusal of one is not that of the others");
    assert!(Hdf5Backend.write(&main, "/elsewhere/new", &data).is_err());

    assert_eq!(
        std::fs::read(&other).unwrap(),
        before,
        "the other file is as it was"
    );
    let read = Hdf5Backend
        .read(&main, "/own/new", &[], &[])
        .expect("written in place");
    assert_eq!(read.to_f64(), [3.0, 4.0]);
    // Break it: drop `check_path` from `write_into`.
}

/// An empty package on the disk, opened from there.
fn package(dir: &Path, name: &str) -> EpcStore {
    let path = dir.join(name);
    std::fs::write(&path, empty_package(None).expect("an empty package")).unwrap();
    EpcStore::open(&path, Arc::new(Registry::new())).expect("it opens")
}

fn pointer(file: &str, path_in_file: &str) -> ArrayLocation {
    ArrayLocation {
        file: file.to_string(),
        path_in_file: path_in_file.to_string(),
        mime: Some("application/x-hdf5".to_string()),
        field_path: "Points".to_string(),
        ..Default::default()
    }
}

#[test]
fn the_store_says_why_one_array_is_refused_and_reads_the_others() {
    let away = folder("store-away").join("other.h5");
    put(&away, "/other/values", &[7.0, 8.0]);
    let (main, beside) = pair("store", |file, _| {
        file.link_external(away.to_str().unwrap(), "/other/values", "/own/linked")
            .unwrap();
    });
    std::fs::remove_file(beside).unwrap();
    let store = package(main.parent().unwrap(), "model.epc");

    let why = store
        .read_array(&pointer("main.h5", "/own/linked"))
        .expect_err("the values are in another folder");
    assert_eq!(
        reference_of(&why),
        Some((FileReference::ExternalLink, None)),
        "{why}"
    );
    let own = store
        .read_array(&pointer("main.h5", "/own/values"))
        .expect("its own values");
    assert_eq!(own.to_f64(), [1.0, 2.0]);

    // What the message asks for: a file that holds them at that path, designated.
    let mine = folder("store-mine").join("mine.h5");
    put(&mine, "/own/linked", &[7.0, 8.0]);
    let mut store = store;
    store.external_files_mut().offer(&mine);
    let read = store
        .read_array(&pointer("main.h5", "/own/linked"))
        .expect("the offered file");
    assert_eq!(read.to_f64(), [7.0, 8.0]);
    // Break it: drop `elsewhere` from `search_array`, and the first error is a
    // missing file.
}

#[test]
fn a_package_with_two_data_files_under_foreign_names_reads_both() {
    // A person renames the package and its two data files, or gets them renamed:
    // none of the names agree any more, and everything is in one folder.
    let dir = folder("two-files");
    put(&dir.join("site north (2).h5"), "/a/values", &[1.0, 2.0]);
    put(&dir.join("export_final.h5"), "/b/values", &[3.0, 4.0]);
    let store = package(&dir, "renamed by hand.epc");

    // Two files declared, then one name declared for both.
    for names in [["points.h5", "properties.h5"], ["model.h5", "model.h5"]] {
        for (name, path, expected) in [
            (names[0], "/a/values", [1.0, 2.0]),
            (names[1], "/b/values", [3.0, 4.0]),
        ] {
            let read = store
                .read_array(&pointer(name, path))
                .expect("found by its content");
            assert_eq!(read.to_f64(), expected, "`{name}`, `{path}`");
        }
    }
    let departures = store.array_departures();
    assert_eq!(departures.len(), 4, "each one is said: {departures:?}");
    assert!(departures.iter().all(|one| one.origin == Origin::Neighbour));
    // Break it: stop the search at the companion, or remember one file per declared
    // name rather than one per dataset.
}
