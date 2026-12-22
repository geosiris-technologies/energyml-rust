//! Where the data files of a package are, and writing it down
//! (`energyml_storage::repair`, ADR-0059).
//!
//! Every package and every data file is made by the test, in a folder of its own.
//! The data files are of a format of this file, [`Shelf`]: the paths they hold, one
//! per line. So nothing here needs the HDF5 library, and the backend counts what it
//! is asked: an economy is a number of questions, never a duration. The last tests
//! play the same on real `.h5` files.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use energyml_core::registry::DynObject;
use energyml_storage::array::{ArrayBuffer, ArrayData, ArrayMetadata, ArrayValues, dataset_key};
use energyml_storage::epc::core_props::CoreProperties;
use energyml_storage::epc::write::{Package, write_package};
use energyml_storage::repair::{self, LeftWhy, PlanOptions, Refusal};
use energyml_storage::{
    ArrayBackend, ArrayPointers, EpcStore, Error, ExternalDataReason, Origin, Result, SaveOptions,
};

const SHELF: &str = "application/x-shelf";
const PROXY: &str = "7d000000-0000-4000-8000-0000000000aa";
const POINTS: &str = "7d000000-0000-4000-8000-0000000000bb";

// ---------------------------------------------------------------------------
// The format: `SHELF`, then an optional `uuid=...`, then one dataset path per line.
// A file that begins with `LOCKED` is one of them that does not open.
// ---------------------------------------------------------------------------

/// What the backend was asked.
#[derive(Clone, Default)]
struct Asked {
    /// The files it was asked to recognise.
    recognised: Arc<Mutex<Vec<PathBuf>>>,
    /// The files it was asked for a dataset.
    metadata: Arc<Mutex<Vec<PathBuf>>>,
}

struct Shelf(Asked);

impl Shelf {
    fn lines(file: &Path) -> Result<Vec<String>> {
        let refused = |why: String| Error::ExternalData {
            location: file.display().to_string(),
            reason: ExternalDataReason::Backend(why),
        };
        let text = std::fs::read_to_string(file).map_err(|why| refused(why.to_string()))?;
        match text.starts_with("SHELF") {
            true => Ok(text.lines().skip(1).map(str::to_string).collect()),
            false => Err(refused("held by another program".to_string())),
        }
    }
}

fn one() -> ArrayData {
    ArrayData {
        metadata: ArrayMetadata::new(vec![1], "double"),
        values: ArrayValues::F64(vec![1.0]),
    }
}

impl ArrayBackend for Shelf {
    fn name(&self) -> &'static str {
        "shelf"
    }
    fn handles(&self, mime: Option<&str>, _file: &Path) -> bool {
        mime == Some(SHELF)
    }
    fn recognises(&self, file: &Path) -> bool {
        self.0.recognised.lock().unwrap().push(file.to_path_buf());
        std::fs::read_to_string(file)
            .is_ok_and(|text| text.starts_with("SHELF") || text.starts_with("LOCKED"))
    }
    fn opens(&self, file: &Path) -> Result<()> {
        Self::lines(file).map(|_| ())
    }
    fn metadata(&self, file: &Path, path: &str) -> Result<ArrayMetadata> {
        self.0.metadata.lock().unwrap().push(file.to_path_buf());
        match Self::lines(file)?.iter().any(|line| line == path) {
            true => Ok(one().metadata),
            false => Err(Error::ExternalData {
                location: file.display().to_string(),
                reason: ExternalDataReason::PathMissing(path.to_string()),
            }),
        }
    }
    fn read(&self, file: &Path, path: &str, _start: &[i64], _count: &[i64]) -> Result<ArrayData> {
        self.metadata(file, path).map(|_| one())
    }
    fn read_into(
        &self,
        file: &Path,
        path: &str,
        _start: &[i64],
        _count: &[i64],
        _out: &mut ArrayBuffer<'_>,
    ) -> Result<ArrayMetadata> {
        self.metadata(file, path)
    }
    fn file_uuid(&self, file: &Path) -> Result<Option<String>> {
        Ok(Self::lines(file)?
            .iter()
            .find_map(|line| line.strip_prefix("uuid=").map(str::to_string)))
    }
}

fn folder(case: &str) -> PathBuf {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "energyml-data-files-{case}-{}-{call}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    dir
}

/// A data file holding these datasets.
fn shelf(file: &Path, datasets: &[&str]) {
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
    std::fs::write(file, format!("SHELF\n{}\n", datasets.join("\n"))).expect("a data file");
}

// ---------------------------------------------------------------------------
// The packages
// ---------------------------------------------------------------------------

/// `(uuid, file name)`: the `externalResource` entries of a package.
type Entries<'a> = &'a [(&'a str, &'a str)];
/// A version, the objects of its package, the entries of its proxies and those of its objects.
type Case<'a> = (&'a str, &'a [Box<dyn DynObject>], Entries<'a>, Entries<'a>);

/// The uuid of the n-th object of a package.
fn uuid(n: usize) -> String {
    format!("7d000000-0000-4000-8000-{n:012x}")
}

/// An eml 2.3 array: its name is in the object, one per array.
fn labels(uuid: &str, file: &str, dataset: &str, mime: &str) -> Box<dyn DynObject> {
    use energyml_eml_2_3::{Citation, ExternalDataArray, ExternalDataArrayPart, StringExternalArray};
    Box::new(energyml_resqml_2_2::CmpLineFeature {
        uuid: uuid.to_string(),
        schema_version: "2.2".to_string(),
        citation: Citation {
            title: "labels".to_string(),
            ..Default::default()
        },
        trace_labels: Some(StringExternalArray {
            count_per_value: 1,
            values: ExternalDataArray {
                external_data_array_part: vec![ExternalDataArrayPart {
                    count: vec![1],
                    path_in_external_file: dataset.to_string(),
                    start_index: vec![0],
                    uri: file.to_string(),
                    mime_type: Some(mime.to_string()),
                }],
            },
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn citation20(title: &str) -> energyml_eml_2_0::Citation {
    energyml_eml_2_0::Citation {
        title: title.to_string(),
        originator: "test".to_string(),
        creation: "2026-01-01T00:00:00Z".to_string(),
        format: "test".to_string(),
        ..Default::default()
    }
}

/// The eml 2.0 form: arrays that go through a proxy, and the proxy itself.
fn points(datasets: &[&str]) -> Vec<Box<dyn DynObject>> {
    use energyml_eml_2_0::{DataObjectReference, EpcExternalPartReference, Hdf5Dataset};
    use energyml_resqml_2_0_1::{
        AbstractPoint3dArray, AnyPointGeometry, NodePatch, Point3dHdf5Array, PointGeometry,
        PointSetRepresentation,
    };
    let node_patch = datasets
        .iter()
        .enumerate()
        .map(|(n, dataset)| NodePatch {
            patch_index: n as u64,
            count: 1,
            geometry: AnyPointGeometry::PointGeometry(PointGeometry {
                points: Some(AbstractPoint3dArray::Point3dHdf5Array(Point3dHdf5Array {
                    coordinates: Hdf5Dataset {
                        path_in_hdf_file: dataset.to_string(),
                        hdf_proxy: DataObjectReference {
                            content_type:
                                "application/x-eml+xml;version=2.0;type=obj_EpcExternalPartReference"
                                    .to_string(),
                            title: "data".to_string(),
                            uuid: PROXY.to_string(),
                            ..Default::default()
                        },
                    },
                })),
                local_crs: DataObjectReference {
                    content_type: "application/x-resqml+xml;version=2.0;type=obj_LocalDepth3dCrs".to_string(),
                    title: "a frame this package does not hold".to_string(),
                    uuid: "7d000000-0000-4000-8000-0000000000cc".to_string(),
                    ..Default::default()
                },
                ..Default::default()
            }),
        })
        .collect();
    vec![
        Box::new(PointSetRepresentation {
            citation: citation20("points"),
            schema_version: "2.0".to_string(),
            uuid: POINTS.to_string(),
            node_patch,
            ..Default::default()
        }),
        Box::new(EpcExternalPartReference {
            citation: citation20("data"),
            schema_version: "2.0".to_string(),
            uuid: PROXY.to_string(),
            mime_type: SHELF.to_string(),
            ..Default::default()
        }),
    ]
}

/// The package `file`: these objects, and the `externalResource` entries of the
/// proxies and of ordinary objects.
fn package(file: &Path, objects: &[Box<dyn DynObject>], proxies: Entries<'_>, own: Entries<'_>) {
    let map = |entries: Entries<'_>| -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|(uuid, name)| (uuid.to_string(), name.to_string()))
            .collect()
    };
    let mut made = Package::new(
        objects.iter().map(|object| object.as_ref()).collect(),
        CoreProperties::new("test", "2026-01-01T00:00:00Z"),
    );
    made.external_files = map(proxies);
    made.object_external_files = map(own);
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
    let out = std::fs::File::create(file).expect("the package");
    write_package(&made, out, &mut Vec::new()).expect("it is written");
}

fn open(file: &Path) -> (EpcStore, Asked) {
    let asked = Asked::default();
    let mut store = EpcStore::open(file, Arc::new(energyml_schemas::all())).expect("the package opens");
    store.add_array_backend(Box::new(Shelf(asked.clone())));
    (store, asked)
}

fn pointers(store: &EpcStore) -> ArrayPointers {
    store
        .array_pointers(&mut |_, _| {}, &|| false)
        .expect("nobody cancels")
}

/// The file each dataset is declared in.
fn declared(store: &EpcStore) -> BTreeMap<String, String> {
    pointers(store)
        .pointers
        .into_iter()
        .map(|one| (one.location.path_in_file, one.location.file))
        .collect()
}

/// Every part of the package as it would be saved now.
fn saved(store: &EpcStore) -> BTreeMap<String, Vec<u8>> {
    let options = SaveOptions {
        created: Some("2026-01-02T00:00:00Z".to_string()),
        ..Default::default()
    };
    let mut bytes = std::io::Cursor::new(Vec::new());
    store.write_to(&mut bytes, &options).expect("it is written");
    let mut zip = zip::ZipArchive::new(bytes).expect("an archive");
    (0..zip.len())
        .map(|at| {
            let mut part = zip.by_index(at).expect("a part");
            let name = part.name().expect("a part name").into_owned();
            let mut content = Vec::new();
            part.read_to_end(&mut content).expect("its bytes");
            (name, content)
        })
        .collect()
}

fn outside() -> PlanOptions {
    PlanOptions { outside: true }
}

// ---------------------------------------------------------------------------
// The pointers
// ---------------------------------------------------------------------------

#[test]
fn a_dataset_has_one_key_however_its_path_is_written() {
    for path in [
        "/RESQML/x",
        "RESQML/x",
        "//RESQML//x",
        "/RESQML/x/",
        "/./RESQML/x",
    ] {
        assert_eq!(dataset_key(path), "/RESQML/x", "`{path}`");
    }
    // HDF5 tells the two apart.
    assert_ne!(dataset_key("/resqml/x"), dataset_key("/RESQML/x"));
    // Break it: lower the case, or keep the empty segments.
}

#[test]
fn every_pointer_is_listed_in_one_pass_those_without_a_file_too() {
    let dir = folder("pointers");
    let mut objects = points(&["/a", "/b"]);
    // Without its proxy, the file of these two cannot be told.
    objects.truncate(1);
    objects.push(labels(&uuid(1), "model.h5", "/c", SHELF));
    package(&dir.join("model.epc"), &objects, &[], &[]);
    let (store, asked) = open(&dir.join("model.epc"));

    let mut steps = Vec::new();
    let listed = store
        .array_pointers(&mut |done, of| steps.push((done, of)), &|| false)
        .expect("nobody cancels");
    assert_eq!(steps, [(0, 2), (1, 2), (2, 2)]);
    assert!(listed.unread.is_empty(), "{:?}", listed.unread);
    let mut said: Vec<(&str, &str, bool, bool)> = listed
        .pointers
        .iter()
        .map(|one| {
            let location = &one.location;
            (
                location.path_in_file.as_str(),
                location.file.as_str(),
                location.is_resolved(),
                location.proxy_uuid.is_some(),
            )
        })
        .collect();
    said.sort();
    assert_eq!(
        said,
        [
            ("/a", "", false, true),
            ("/b", "", false, true),
            ("/c", "model.h5", true, false),
        ]
    );
    let of_two = listed.pointers.iter().filter(|one| one.uuid == POINTS).count();
    assert_eq!(of_two, 2, "each pointer says its object");
    assert!(
        asked.metadata.lock().unwrap().is_empty(),
        "no data file is asked anything"
    );

    assert!(
        store.array_pointers(&mut |_, _| {}, &|| true).is_none(),
        "cancelled"
    );
    // Break it: skip the locations that are not resolved in `array_pointers`.
}

// ---------------------------------------------------------------------------
// The search
// ---------------------------------------------------------------------------

/// `count` objects of one array each, all declared in `model.h5`.
fn many(count: usize) -> (Vec<Box<dyn DynObject>>, Vec<String>) {
    let datasets: Vec<String> = (0..count).map(|n| format!("/d{n}")).collect();
    let objects = datasets
        .iter()
        .enumerate()
        .map(|(n, dataset)| labels(&uuid(n), "model.h5", dataset, SHELF))
        .collect();
    (objects, datasets)
}

#[test]
fn a_renamed_file_is_looked_for_once_not_once_per_array() {
    let dir = folder("renamed");
    let (objects, datasets) = many(50);
    package(&dir.join("model.epc"), &objects, &[], &[]);
    // In the order of the names, the file that holds them comes last.
    shelf(&dir.join("a.h5"), &["/something/else"]);
    shelf(
        &dir.join("z.h5"),
        &datasets.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    for n in 0..20 {
        std::fs::write(dir.join(format!("note-{n}.txt")), b"not a data file").unwrap();
    }
    let (store, asked) = open(&dir.join("model.epc"));

    for one in pointers(&store).pointers {
        let found = store.resolve_array(&one.location).expect("it is in z.h5");
        assert_eq!(found.path, dir.join("z.h5"));
        assert_eq!(found.origin, Origin::Neighbour);
    }

    assert_eq!(store.folder_listings(), 1, "the folder is listed once");
    let count = |list: &Mutex<Vec<PathBuf>>, name: &str| {
        let list = list.lock().unwrap();
        list.iter().filter(|path| **path == dir.join(name)).count()
    };
    assert_eq!(asked.recognised.lock().unwrap().len(), 22, "each file once");
    assert_eq!(
        count(&asked.metadata, "a.h5"),
        1,
        "once a file is found for the name, it is asked first"
    );
    assert_eq!(count(&asked.metadata, "z.h5"), 50);
    assert_eq!(
        count(&asked.metadata, "note-3.txt"),
        0,
        "a text file is not a data file"
    );
    let departures = store.array_departures();
    assert_eq!(departures.len(), 1);
    assert_eq!(departures[0].arrays, 50, "and every array is counted");
    // Break it: do not fill `by_name` in `settle`, or drop the memory of the folder.
}

#[test]
fn a_file_that_is_nowhere_costs_one_listing_for_all_its_arrays() {
    let dir = folder("absent");
    let (objects, _) = many(50);
    package(&dir.join("model.epc"), &objects, &[], &[]);
    for n in 0..20 {
        std::fs::write(dir.join(format!("note-{n}.txt")), b"not a data file").unwrap();
    }
    let (store, asked) = open(&dir.join("model.epc"));
    for one in pointers(&store).pointers {
        assert!(store.array_metadata(&one.location).is_err());
    }
    assert_eq!(store.folder_listings(), 1);
    assert_eq!(asked.recognised.lock().unwrap().len(), 20, "each file once");
    assert!(asked.metadata.lock().unwrap().is_empty());
    // Break it: list the folder in every search.
}

#[test]
fn what_was_found_is_forgotten_when_it_is_no_longer_true() {
    let dir = folder("forgotten");
    let (objects, _) = many(1);
    package(&dir.join("model.epc"), &objects, &[], &[]);
    shelf(&dir.join("b.h5"), &["/d0"]);
    let (mut store, _) = open(&dir.join("model.epc"));
    let location = pointers(&store).pointers[0].location.clone();
    let read_from = |store: &EpcStore| {
        store.array_metadata(&location).expect("it is found");
        store.resolve_array(&location).expect("and said").path
    };
    assert_eq!(read_from(&store), dir.join("b.h5"));

    // The file found is renamed under the feet of the store.
    std::fs::rename(dir.join("b.h5"), dir.join("c.h5")).unwrap();
    assert_eq!(read_from(&store), dir.join("c.h5"));

    // The caller designates another one: it comes first, whatever was remembered.
    let mine = folder("forgotten-mine").join("mine.h5");
    shelf(&mine, &["/d0"]);
    store.external_files_mut().set("model.h5", &mine);
    store.array_metadata(&location).expect("it is read");
    assert_eq!(read_from(&store), mine);
    // Break it: keep the memory in `external_files_mut`, or in `known_files`.
}

/// A backend that says nothing of the files nobody named: the default of the trait.
struct Quiet;

impl ArrayBackend for Quiet {
    fn name(&self) -> &'static str {
        "quiet"
    }
    fn handles(&self, mime: Option<&str>, _file: &Path) -> bool {
        mime == Some("text/csv")
    }
    fn metadata(&self, _file: &Path, _path: &str) -> Result<ArrayMetadata> {
        Ok(one().metadata)
    }
    fn read(&self, _f: &Path, _p: &str, _s: &[i64], _c: &[i64]) -> Result<ArrayData> {
        Ok(one())
    }
    fn read_into(
        &self,
        _f: &Path,
        _p: &str,
        _s: &[i64],
        _c: &[i64],
        _out: &mut ArrayBuffer<'_>,
    ) -> Result<ArrayMetadata> {
        Ok(one().metadata)
    }
}

#[test]
fn a_file_of_another_format_is_still_found_under_another_name() {
    let dir = folder("csv");
    let objects = [labels(&uuid(1), "table.csv", "column", "text/csv")];
    package(&dir.join("model.epc"), &objects, &[], &[]);
    std::fs::write(dir.join("export 2.csv"), b"column\n1\n").unwrap();
    let (mut store, _) = open(&dir.join("model.epc"));
    store.add_array_backend(Box::new(Quiet));
    let location = pointers(&store).pointers[0].location.clone();
    let found = store.resolve_array(&location).expect("the backend reads it");
    assert_eq!(found.path, dir.join("export 2.csv"));
    // Break it: answer `false` by default in `ArrayBackend::recognises`.
}

#[test]
fn a_file_that_does_not_open_is_not_a_file_that_does_not_hold_it() {
    let dir = folder("locked");
    let (objects, _) = many(1);
    package(&dir.join("model.epc"), &objects, &[], &[]);
    std::fs::write(dir.join("other.h5"), b"LOCKED").unwrap();
    let (store, _) = open(&dir.join("model.epc"));

    let rows = repair::survey(&store);
    let row = &rows["model.h5"];
    assert_eq!((row.missing, row.missing_pointers), (1, 1));
    assert_eq!(row.unopened.len(), 1, "{row:?}");
    assert_eq!(row.unopened[0].path, dir.join("other.h5"));
    assert_eq!(row.unopened[0].reason, "held by another program");

    // A read says it too, and it is still a missing file for who matches on it.
    let location = pointers(&store).pointers[0].location.clone();
    let why = store.array_metadata(&location).expect_err("nothing holds it");
    assert!(
        matches!(
            &why,
            Error::ExternalData {
                reason: ExternalDataReason::FileMissing,
                ..
            }
        ),
        "{why}"
    );
    assert!(why.to_string().contains("could not be opened"), "{why}");
    // Break it: drop the reason in `Located::ask`, and in `holds`.
}

// ---------------------------------------------------------------------------
// The survey
// ---------------------------------------------------------------------------

#[test]
fn a_name_whose_arrays_are_in_two_files_lists_both() {
    let dir = folder("survey");
    let mut objects = Vec::new();
    for (n, dataset) in ["/a", "/b", "/c", "/nowhere", "/a"].iter().enumerate() {
        objects.push(labels(&uuid(n), "model.h5", dataset, SHELF));
    }
    package(&dir.join("model.epc"), &objects, &[], &[]);
    shelf(&dir.join("one.h5"), &["/a"]);
    shelf(&dir.join("two.h5"), &["/b", "/c"]);
    let (store, _) = open(&dir.join("model.epc"));

    let rows = repair::survey(&store);
    assert_eq!(rows.len(), 1);
    let row = &rows["model.h5"];
    let files: Vec<(PathBuf, usize, usize)> = row
        .files
        .iter()
        .map(|one| (one.resolution.path.clone(), one.datasets, one.pointers))
        .collect();
    assert_eq!(files, [(dir.join("one.h5"), 1, 2), (dir.join("two.h5"), 2, 2)]);
    assert_eq!((row.pointers, row.datasets), (5, 4));
    assert_eq!((row.missing, row.missing_pointers), (1, 1));
    assert_eq!(row.example, "/nowhere");
    assert_eq!(row.found.as_ref().map(|one| &one.path), Some(&dir.join("one.h5")));
    assert!(row.also_in.is_empty());
    // A question, not a read.
    assert!(store.array_departures().is_empty());
    // Break it: stop at the first file found in `locate_datasets`.
}

#[test]
fn a_package_whose_names_are_right_is_not_searched() {
    let dir = folder("right");
    let (objects, _) = many(2);
    package(&dir.join("model.epc"), &objects, &[], &[]);
    shelf(&dir.join("model.h5"), &["/d0", "/d1"]);
    // The same datasets under another name: the document has said which one.
    shelf(&dir.join("model - copy.h5"), &["/d0", "/d1"]);
    let (store, _) = open(&dir.join("model.epc"));
    let rows = repair::survey(&store);
    assert!(rows["model.h5"].found.as_ref().is_some_and(|one| one.agrees()));
    assert!(rows["model.h5"].also_in.is_empty());
    let plan = repair::plan(&store);
    assert!(plan.is_right(), "{plan:?}");
    assert_eq!(store.folder_listings(), 0);
    // Break it: ask the neighbours before looking at what is left in `locate_datasets`.
}

// ---------------------------------------------------------------------------
// The repair
// ---------------------------------------------------------------------------

#[test]
fn a_repair_is_applied_then_undone_and_the_package_is_what_it_was() {
    // The two forms: a name in every array (eml 2.3), a name in the `.rels` of the
    // proxy (EPC section 3.2.3), and the entry an ordinary object may carry.
    let first = uuid(1);
    let new = [labels(&first, "model.h5", "/a", SHELF)];
    let old = points(&["/a", "/b"]);
    let in_the_object = [(first.as_str(), "model.h5")];
    let in_the_proxy = [(PROXY, "model.h5")];
    let cases: [Case<'_>; 2] = [
        ("eml23", &new, &[], &in_the_object),
        ("eml20", &old, &in_the_proxy, &[]),
    ];
    for (case, objects, proxies, own) in cases {
        let dir = folder(case);
        package(&dir.join("model.epc"), objects, proxies, own);
        shelf(&dir.join("final.h5"), &["/a", "/b"]);
        let data = std::fs::read(dir.join("final.h5")).unwrap();
        let (mut store, _) = open(&dir.join("model.epc"));
        let before = saved(&store);

        let plan = repair::plan(&store);
        assert!(plan.is_allowed() && !plan.is_empty(), "{case}: {plan:?}");
        assert_eq!(plan.names.len(), 1, "{case}");
        assert_eq!(plan.names[0].name, "final.h5", "{case}");
        assert_eq!(saved(&store), before, "{case}: planning changes nothing");

        repair::apply(&mut store, &plan).expect("it is carried out");
        let names = declared(&store);
        assert!(names.values().all(|name| name == "final.h5"), "{case}: {names:?}");
        let after = saved(&store);
        for (part, content) in &after {
            let text = String::from_utf8_lossy(content);
            assert!(!text.contains("model.h5"), "{case}: `{part}` has the old name");
        }

        repair::revert(&mut store, &plan).expect("it is undone");
        assert_eq!(saved(&store), before, "{case}: every part as it was");
        assert_eq!(
            std::fs::read(dir.join("final.h5")).unwrap(),
            data,
            "{case}: the data file is not touched"
        );
    }
    // Break it: leave out the relationships in `play` on the way back.
}

#[test]
fn each_array_names_the_file_it_is_in() {
    let dir = folder("two-files");
    let objects = [
        labels(&uuid(1), "model.h5", "/a", SHELF),
        labels(&uuid(2), "model.h5", "/b", SHELF),
        labels(&uuid(3), "model.h5", "/nowhere", SHELF),
    ];
    package(&dir.join("model.epc"), &objects, &[], &[]);
    shelf(&dir.join("north.h5"), &["/a"]);
    shelf(&dir.join("south.h5"), &["/b"]);
    let (mut store, _) = open(&dir.join("model.epc"));

    let plan = repair::plan(&store);
    assert_eq!(plan.missing.len(), 1);
    assert_eq!(plan.missing[0].datasets, 1);
    let fixed = repair::write(&mut store, &plan, &dir.join("fixed.epc"))
        .expect("it is written")
        .expect("there is something to change");
    assert_eq!(fixed.declarations, 2);

    let (written, _) = open(&dir.join("fixed.epc"));
    let names = declared(&written);
    assert_eq!(names["/a"], "north.h5");
    assert_eq!(names["/b"], "south.h5");
    assert_eq!(
        names["/nowhere"], "model.h5",
        "an array in no file keeps its name"
    );
    assert_eq!(fixed.lost(&written), 0);
    assert!(repair::plan(&written).is_empty(), "nothing is left to correct");
    // Break it: give every array of a name the file of the first one.
}

#[test]
fn a_proxy_whose_arrays_are_in_two_files_is_refused_by_name() {
    let dir = folder("shared-proxy");
    package(
        &dir.join("model.epc"),
        &points(&["/a", "/b"]),
        &[(PROXY, "model.h5")],
        &[],
    );
    shelf(&dir.join("north.h5"), &["/a"]);
    shelf(&dir.join("south.h5"), &["/b"]);
    let (mut store, _) = open(&dir.join("model.epc"));
    let before = saved(&store);

    let plan = repair::plan(&store);
    assert_eq!(
        plan.refusals,
        [Refusal::SharedProxy {
            proxy: PROXY.to_string(),
            files: vec![dir.join("north.h5"), dir.join("south.h5")],
        }]
    );
    let why = repair::apply(&mut store, &plan).expect_err("refused").to_string();
    assert!(why.contains(PROXY) && why.contains("south.h5"), "{why}");
    assert!(repair::write(&mut store, &plan, &dir.join("no.epc")).is_err());
    assert!(!dir.join("no.epc").exists());
    assert_eq!(saved(&store), before);
    // Break it: give the proxy the file of its first array.
}

#[test]
fn the_entry_of_an_ordinary_object_follows_its_arrays() {
    let dir = folder("own-entry");
    let (first, second) = (uuid(1), uuid(2));
    let objects = [
        labels(&first, "model.h5", "/a", SHELF),
        // Its array names the right file already, and its entry does not.
        labels(&second, "final.h5", "/b", SHELF),
    ];
    package(
        &dir.join("model.epc"),
        &objects,
        &[],
        &[(first.as_str(), "model.h5"), (second.as_str(), "older.h5")],
    );
    shelf(&dir.join("final.h5"), &["/a", "/b"]);
    let (mut store, _) = open(&dir.join("model.epc"));
    let plan = repair::plan(&store);
    repair::write(&mut store, &plan, &dir.join("fixed.epc"))
        .expect("it is written")
        .expect("there is something to change");
    let (written, _) = open(&dir.join("fixed.epc"));
    let own = written.object_external_file_map();
    assert_eq!(own.get(&first).map(String::as_str), Some("final.h5"));
    assert_eq!(own.get(&second).map(String::as_str), Some("final.h5"));
    // Break it: look at the proxies only in `write_relationships`.
}

#[test]
fn two_files_that_hold_the_same_arrays_are_refused_until_one_is_designated() {
    let dir = folder("ambiguous");
    let (objects, _) = many(2);
    package(&dir.join("model.epc"), &objects, &[], &[]);
    shelf(&dir.join("final.h5"), &["/d0", "/d1"]);
    shelf(&dir.join("final - copy.h5"), &["/d1"]);
    let (mut store, _) = open(&dir.join("model.epc"));

    let rows = repair::survey(&store);
    let row = &rows["model.h5"];
    assert_eq!(row.also_in.len(), 1, "{row:?}");
    assert_eq!(row.also_in[0].datasets, 1);

    let plan = repair::plan(&store);
    assert_eq!(
        plan.refusals,
        [Refusal::Ambiguous {
            declared: "model.h5".to_string(),
            files: vec![dir.join("final - copy.h5"), dir.join("final.h5")],
            datasets: 1,
        }]
    );
    assert!(repair::apply(&mut store, &plan).is_err());
    assert!(declared(&store).values().all(|name| name == "model.h5"));

    store.external_files_mut().set("model.h5", dir.join("final.h5"));
    let plan = repair::plan(&store);
    assert!(plan.is_allowed(), "the caller has said which one: {plan:?}");
    repair::apply(&mut store, &plan).expect("it is carried out");
    assert!(declared(&store).values().all(|name| name == "final.h5"));
    // Break it: take the first file found in `choose`.
}

#[test]
fn the_uuid_a_file_carries_says_which_of_two_is_meant() {
    // EPC section 3.2.3: the file has, at its root, the uuid of its proxy.
    let dir = folder("uuid");
    package(
        &dir.join("model.epc"),
        &points(&["/a"]),
        &[(PROXY, "model.h5")],
        &[],
    );
    shelf(
        &dir.join("a.h5"),
        &["uuid=7d000000-0000-4000-8000-0000000000ff", "/a"],
    );
    let mark = format!("uuid={PROXY}");
    shelf(&dir.join("b.h5"), &[mark.as_str(), "/a"]);
    let (store, _) = open(&dir.join("model.epc"));
    let plan = repair::plan(&store);
    assert!(plan.is_allowed(), "{plan:?}");
    assert_eq!(plan.names[0].name, "b.h5");
    // Break it: do not ask for the uuid in `choose`.
}

#[test]
fn a_plan_the_package_has_outgrown_changes_nothing() {
    let dir = folder("stale");
    let (objects, _) = many(2);
    package(&dir.join("model.epc"), &objects, &[], &[]);
    shelf(&dir.join("final.h5"), &["/d0", "/d1"]);
    let (mut store, _) = open(&dir.join("model.epc"));
    let plan = repair::plan(&store);
    // The second object is written meanwhile.
    store
        .put(labels(&uuid(1), "chosen.h5", "/d1", SHELF))
        .expect("replaced");
    let before = saved(&store);
    let why = repair::apply(&mut store, &plan).expect_err("stale").to_string();
    assert!(why.contains("chosen.h5"), "{why}");
    assert_eq!(saved(&store), before, "not even the first object is rewritten");
    // Break it: remove the trial on copies in `play`.
}

// ---------------------------------------------------------------------------
// The name written
// ---------------------------------------------------------------------------

/// A name for the case, the objects, the entries of the proxies.
type Form = (
    &'static str,
    Vec<Box<dyn DynObject>>,
    Vec<(&'static str, &'static str)>,
);

/// The two forms, each with one array `/a` declared in `model.h5`.
fn both_forms() -> [Form; 2] {
    [
        ("eml23", vec![labels(&uuid(1), "model.h5", "/a", SHELF)], vec![]),
        ("eml20", points(&["/a"]), vec![(PROXY, "model.h5")]),
    ]
}

#[test]
fn a_name_in_a_folder_under_the_package_is_relative_and_read_again() {
    // `&` is escaped by XML, a space and a `%` would be by a URI: the name is the
    // one of the file, and the reader tries it as written first.
    let name = "data/north & south 100%.h5";
    for (case, objects, proxies) in both_forms() {
        let dir = folder(case);
        package(&dir.join("model.epc"), &objects, &proxies, &[]);
        let file = dir.join("data").join("north & south 100%.h5");
        shelf(&file, &["/a"]);
        let (mut store, _) = open(&dir.join("model.epc"));
        store.external_files_mut().set("model.h5", &file);
        let plan = repair::plan(&store);
        repair::write(&mut store, &plan, &dir.join("fixed.epc"))
            .expect("it is written")
            .expect("there is something to change");

        // Nothing designated here: the package says it alone.
        let (written, _) = open(&dir.join("fixed.epc"));
        assert_eq!(declared(&written)["/a"], name, "{case}");
        let location = pointers(&written).pointers[0].location.clone();
        let found = written.resolve_array(&location).expect("it is read");
        assert_eq!(found.origin, Origin::Declared, "{case}");
        assert_eq!(found.path, file, "{case}");
        assert!(repair::plan(&written).is_right(), "{case}");
    }
    // Break it: write the last segment of the path only, or read the target of a
    // relationship without undoing the entities.
}

#[test]
fn a_file_outside_the_folder_is_named_only_when_the_caller_asks() {
    for (case, objects, proxies) in both_forms() {
        let base = folder(case);
        let dir = base.join("project");
        package(&dir.join("model.epc"), &objects, &proxies, &[]);
        let file = base.join("data").join("x.h5");
        shelf(&file, &["/a"]);
        let (mut store, _) = open(&dir.join("model.epc"));
        store.external_files_mut().set("model.h5", &file);

        let plan = repair::plan(&store);
        assert!(plan.is_allowed() && plan.is_empty(), "{case}: {plan:?}");
        assert!(!plan.is_right(), "{case}: and it is not said to be right");
        assert_eq!(plan.left.len(), 1, "{case}");
        assert_eq!(plan.left[0].why, LeftWhy::Outside, "{case}");
        assert_eq!(plan.left[0].path, file, "{case}");
        assert!(
            repair::write(&mut store, &plan, &dir.join("no.epc"))
                .expect("nothing to do")
                .is_none()
        );
        assert!(!dir.join("no.epc").exists(), "{case}");

        let plan = repair::plan_of(&store, &pointers(&store), &outside());
        assert_eq!(plan.names[0].name, "../data/x.h5", "{case}");
        repair::write(&mut store, &plan, &dir.join("fixed.epc"))
            .expect("it is written")
            .expect("there is something to change");
        let (written, _) = open(&dir.join("fixed.epc"));
        let location = pointers(&written).pointers[0].location.clone();
        let found = written.resolve_array(&location).expect("it is read");
        assert_eq!(found.origin, Origin::Declared, "{case}");
        assert!(repair::plan(&written).is_right(), "{case}");
    }
    // Break it: ignore `PlanOptions::outside`.
}

#[test]
fn an_absolute_name_in_the_folder_becomes_relative() {
    let dir = folder("absolute");
    let file = dir.join("model.h5");
    shelf(&file, &["/a"]);
    let written = file.to_str().expect("a printable path").to_string();
    let objects = [labels(&uuid(1), &written, "/a", SHELF)];
    package(&dir.join("model.epc"), &objects, &[], &[]);
    let (store, _) = open(&dir.join("model.epc"));
    let plan = repair::plan(&store);
    assert_eq!(plan.names[0].name, "model.h5");
    // Break it: take an absolute name for a right one in `name_for`.
}

#[test]
fn a_name_that_is_not_followed_is_replaced_by_the_file_beside_the_package() {
    let dir = folder("refused-name");
    let objects = [labels(&uuid(1), "//server.invalid/share/x.h5", "/a", SHELF)];
    package(&dir.join("model.epc"), &objects, &[], &[]);
    shelf(&dir.join("x.h5"), &["/a"]);
    let (mut store, _) = open(&dir.join("model.epc"));
    let plan = repair::plan(&store);
    repair::apply(&mut store, &plan).expect("it is carried out");
    assert_eq!(declared(&store)["/a"], "x.h5");
    // Break it: take a file found by the last segment for the one that is named.
}

// ---------------------------------------------------------------------------
// Designating a file
// ---------------------------------------------------------------------------

#[test]
fn a_file_is_judged_before_it_is_designated() {
    let dir = folder("probe");
    let (objects, _) = many(3);
    package(&dir.join("model.epc"), &objects, &[], &[]);
    shelf(&dir.join("part.h5"), &["/d0"]);
    let away = folder("probe-away");
    shelf(&away.join("some.h5"), &["/d0", "/d1"]);
    shelf(&away.join("none.h5"), &["/x"]);
    std::fs::write(away.join("locked.h5"), b"LOCKED").unwrap();
    let (mut store, _) = open(&dir.join("model.epc"));
    let known = pointers(&store);
    let probe = |store: &EpcStore, name: &str| repair::probe(store, &known, "model.h5", &away.join(name));

    let some = probe(&store, "some.h5").expect("it opens");
    assert_eq!((some.datasets, some.held), (3, 2));
    assert_eq!((some.missing, some.still_missing), (2, 1));
    let none = probe(&store, "none.h5").expect("it opens");
    assert_eq!((none.held, none.still_missing), (0, 2));
    // Neither of these is "it holds none".
    let why = probe(&store, "absent.h5").expect_err("not there").to_string();
    assert!(why.contains("file not found"), "{why}");
    let why = probe(&store, "locked.h5").expect_err("not open").to_string();
    assert!(why.contains("held by another program"), "{why}");

    // Asking designates nothing.
    assert_eq!(repair::survey(&store)["model.h5"].missing, 2);
    store.external_files_mut().set("model.h5", away.join("some.h5"));
    let rows = repair::survey(&store);
    let row = &rows["model.h5"];
    assert_eq!(row.missing, 1, "as announced");
    assert_eq!(row.files[0].resolution.origin, Origin::Pinned);
    // Break it: answer `Ok` with zero for a file that does not open.
}

// ---------------------------------------------------------------------------
// Real `.h5` files
// ---------------------------------------------------------------------------

#[cfg(feature = "hdf5")]
mod real {
    use super::*;
    use energyml_storage::hdf5::Hdf5Backend;

    const HDF5: &str = "application/x-hdf5";

    fn h5(file: &Path, datasets: &[&str]) {
        for dataset in datasets {
            Hdf5Backend.write(file, dataset, &one()).expect("written");
        }
    }

    #[test]
    fn two_real_files_and_a_damaged_one() {
        let dir = folder("real");
        let objects = [
            labels(&uuid(1), "model.h5", "/a", HDF5),
            labels(&uuid(2), "model.h5", "/b", HDF5),
        ];
        package(&dir.join("model.epc"), &objects, &[], &[]);
        h5(&dir.join("site north (2).h5"), &["/a"]);
        h5(&dir.join("export_final.h5"), &["/b"]);
        std::fs::write(dir.join("damaged.h5"), b"not an HDF5 file").unwrap();
        std::fs::write(dir.join("notes.txt"), b"not a data file").unwrap();
        let (mut store, _) = open(&dir.join("model.epc"));

        let rows = repair::survey(&store);
        let row = &rows["model.h5"];
        assert_eq!(row.files.len(), 2, "{row:?}");
        assert_eq!(row.missing, 0);
        let shut: Vec<&PathBuf> = row.unopened.iter().map(|one| &one.path).collect();
        assert_eq!(shut, [&dir.join("damaged.h5")], "and the text file is not tried");
        assert!(!row.unopened[0].reason.is_empty());

        let plan = repair::plan(&store);
        repair::write(&mut store, &plan, &dir.join("fixed.epc"))
            .expect("it is written")
            .expect("there is something to change");
        let (written, _) = open(&dir.join("fixed.epc"));
        assert_eq!(declared(&written)["/a"], "site north (2).h5");
        for one in pointers(&written).pointers {
            written.read_array(&one.location).expect("read by its name");
        }
        assert!(written.array_departures().is_empty());
        // Break it: accept every file in `Hdf5Backend::recognises`, or drop its `opens`.
    }

    #[test]
    fn a_file_without_a_telling_extension_is_recognised_by_its_signature() {
        let dir = folder("signature");
        let objects = [labels(&uuid(1), "model.h5", "/a", HDF5)];
        package(&dir.join("model.epc"), &objects, &[], &[]);
        h5(&dir.join("made.h5"), &["/a"]);
        energyml_storage::hdf5::close_cached_files();
        std::fs::rename(dir.join("made.h5"), dir.join("dataset_7.dat")).unwrap();
        let (store, _) = open(&dir.join("model.epc"));
        let location = pointers(&store).pointers[0].location.clone();
        let found = store.resolve_array(&location).expect("the content says it");
        assert_eq!(found.path, dir.join("dataset_7.dat"));
        // Break it: recognise by the extension only.
    }
}
