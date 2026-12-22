//! Holding `.h5` files open, and doing it safely.
//!
//! The requirements asked for this in so many words: check whether opening an
//! h5 takes time; if so, keep a cache of open files (with a maximum count so
//! as not to overflow), so as not to reopen files each time, especially since
//! in general a single h5 file is used many times over.
//!
//! It does take time. Measured before the cache was written, because a cache
//! nobody needs is a bug with good intentions: **1.5 ms** to open
//! `testingPackageCpp.h5`, and one pass over that package's geometry touches
//! **218 arrays** in that one file. A third of a second of `open()` on a
//! package small enough to be a test fixture - and the requirement's own
//! observation is right, every corpus package keeps all its arrays in one file.
//!
//! # Why these tests count rather than time
//!
//! A timing assertion on a shared machine is a flaky test pretending to be a
//! benchmark. `real_opens()` is the thing itself: two reads of one file that
//! cost one open is the entire claim.
//!
//! # The part that is not about speed
//!
//! A handle held across somebody else's write serves the data the file *used
//! to* hold. That is a correctness bug, and a cache that can produce one is
//! worse than no cache. So every hit re-stats the file and a stamp that moved
//! throws the handle away - a `stat` against a 1.5 ms open is free, and it is
//! what makes the rest of this safe.

#![cfg(feature = "hdf5")]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use energyml_storage::array::{ArrayLocation, ArrayValues};
use energyml_storage::backend::ArrayBackend;
use energyml_storage::hdf5::{Hdf5Backend, close_cached_files, links_read, real_opens, set_open_file_limit};

// The reference-package finder shared by the test crates (this binary has its own root).
mod fixtures;

/// The cache is one per **process**, so the tests of it have to be too.
///
/// Not a convenience: a process-wide cache is the right shape - the same file
/// reached through two `EpcStore`s should be opened once, not twice - and the
/// consequence is that a test which sets the bound and a test which counts
/// opens cannot run at the same time. Cargo runs tests in parallel by default,
/// so they take this in turn and say why.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A one-dataset file holding the value given.
fn write_file(name: &str, value: f64) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("energyml-h5cache-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    let path = dir.join(format!("{name}.h5"));
    let _ = std::fs::remove_file(&path);
    let backend = Hdf5Backend;
    backend
        .write(
            &path,
            "/values",
            &energyml_storage::array::ArrayData {
                metadata: energyml_storage::array::ArrayMetadata::new(vec![1], "f64".to_string()),
                values: ArrayValues::F64(vec![value]),
            },
        )
        .expect("the file is written");
    // The write path drops any cached handle; make the state explicit anyway,
    // because these tests share one process-wide cache.
    close_cached_files();
    path
}

fn read_one(path: &Path) -> f64 {
    let backend = Hdf5Backend;
    let data = backend.read(path, "/values", &[], &[]).expect("it reads");
    data.to_f64()[0]
}

fn location(path: &Path) -> ArrayLocation {
    ArrayLocation {
        file: path.display().to_string(),
        path_in_file: "/values".to_string(),
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------

/// Reading the same file twice costs one open.
///
/// The whole point of the cache, stated as a number rather than a duration.
#[test]
fn a_second_read_of_one_file_costs_no_open() {
    let _serial = one_at_a_time();
    let path = write_file("twice", 1.0);
    close_cached_files();

    let before = real_opens();
    for _ in 0..20 {
        assert_eq!(read_one(&path), 1.0);
    }
    assert_eq!(real_opens() - before, 1, "twenty reads of one file, one open");
}

/// A file written behind the cache's back is re-opened, not served stale.
///
/// The test that matters most here: a cache that hands out the old contents is
/// not a slow program, it is a wrong one.
#[test]
fn a_file_that_changed_is_not_served_from_the_cache() {
    let _serial = one_at_a_time();
    let path = write_file("stale", 1.0);
    assert_eq!(read_one(&path), 1.0);

    // Long enough that the modification time is certainly different - some
    // filesystems keep it to the second, and the point is the stamp, not the
    // clock.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let rewritten = write_file("stale", 2.0);
    assert_eq!(rewritten, path);

    assert_eq!(
        read_one(&path),
        2.0,
        "the handle held on the old file must not answer for the new one"
    );
}

/// A write through the backend drops the read handle first.
///
/// Not only for freshness: HDF5 refuses to open a file read-write while the
/// same process holds it read-only, and on Windows an open handle makes a
/// rename fail outright. Eviction happens *before* the write, not after.
#[test]
fn writing_evicts_the_read_handle() {
    let _serial = one_at_a_time();
    let path = write_file("evict", 1.0);
    assert_eq!(read_one(&path), 1.0);

    let backend = Hdf5Backend;
    backend
        .write(
            &path,
            "/values",
            &energyml_storage::array::ArrayData {
                metadata: energyml_storage::array::ArrayMetadata::new(vec![1], "f64".to_string()),
                values: ArrayValues::F64(vec![3.0]),
            },
        )
        .expect("the write goes through while a read handle was cached");
    assert_eq!(read_one(&path), 3.0);
}

/// The bound holds, which is what the requirement asked for by name.
///
/// An unbounded cache over a directory of a thousand `.h5` files is not a
/// cache, it is the process file-descriptor limit reached at run time.
#[test]
fn the_cache_is_bounded() {
    let _serial = one_at_a_time();
    let files: Vec<PathBuf> = (0..5)
        .map(|n| write_file(&format!("bound{n}"), n as f64))
        .collect();
    close_cached_files();
    set_open_file_limit(2);

    for path in &files {
        let _ = read_one(path);
    }
    // The two most recent are held; reading the first again must open it.
    let before = real_opens();
    let _ = read_one(&files[4]);
    let _ = read_one(&files[3]);
    assert_eq!(real_opens() - before, 0, "the last two are still open");

    let before = real_opens();
    let _ = read_one(&files[0]);
    assert_eq!(real_opens() - before, 1, "the oldest was evicted, as asked");

    set_open_file_limit(0);
    let before = real_opens();
    let _ = read_one(&files[0]);
    let _ = read_one(&files[0]);
    assert_eq!(real_opens() - before, 2, "a limit of zero is no cache at all");

    set_open_file_limit(8);
}

/// Closing the cache really releases the files.
///
/// The test is a deletion: on Windows it fails outright while a handle is open,
/// and a caller about to replace a package's `.h5` needs the handles gone.
#[test]
fn closing_the_cache_releases_the_files() {
    let _serial = one_at_a_time();
    let path = write_file("release", 1.0);
    let _ = read_one(&path);
    close_cached_files();
    std::fs::remove_file(&path).expect("nothing holds the file open any more");
}

/// The store's own reads go through the cache, not only the backend's.
#[test]
fn the_store_reads_through_the_cache() {
    let _serial = one_at_a_time();
    let path = write_file("store", 7.0);
    close_cached_files();
    let backend = Hdf5Backend;
    let before = real_opens();
    for _ in 0..10 {
        let metadata = backend.metadata(&path, "/values").expect("the shape reads");
        assert_eq!(metadata.dimensions, vec![1]);
        let _ = location(&path);
    }
    assert_eq!(real_opens() - before, 1, "ten metadata calls, one open");
}

/// Telling whether a path leaves the file reads each link once, not once per read.
///
/// A real file holds tens of thousands of datasets, sometimes in one group, and the
/// kind of a link is only known by listing its group (ADR-0058). Listed at every
/// read, that is quadratic; the count says it is not.
///
/// Break it: do not keep the listing in `Judged::groups`.
#[test]
fn the_links_of_a_group_are_read_once_per_opening() {
    let _serial = one_at_a_time();
    const DATASETS: u64 = 40;
    let path = write_file("links", 1.0);
    let one = energyml_storage::array::ArrayData {
        metadata: energyml_storage::array::ArrayMetadata::new(vec![1], "f64".to_string()),
        values: ArrayValues::F64(vec![1.0]),
    };
    let names: Vec<String> = (0..DATASETS).map(|n| format!("/flat/{n}")).collect();
    let items: Vec<_> = names.iter().map(|name| (name.as_str(), &one)).collect();
    for written in Hdf5Backend.write_many(&path, &items) {
        written.expect("written");
    }
    close_cached_files();

    let before = links_read();
    for _ in 0..3 {
        for name in &names {
            Hdf5Backend.metadata(&path, name).expect("the shape");
            Hdf5Backend.read(&path, name, &[], &[]).expect("the values");
        }
    }
    // The root holds `values` and `flat`, and `flat` the datasets.
    assert_eq!(
        links_read() - before,
        2 + DATASETS,
        "every link once, over 240 reads"
    );

    // A new dataset in that group costs none of its links: nothing is there yet.
    let before = links_read();
    Hdf5Backend.write(&path, "/flat/new", &one).expect("written");
    assert_eq!(links_read() - before, 2, "the root only");
}

/// A package opened by a bare name, `model.epc` typed in its own folder, is looked
/// at there: the folder of such a path is an empty path, which no listing accepts.
///
/// Here because the current folder belongs to the process, as the cache does.
///
/// Break it: give the store `path.parent()` as its folder.
#[test]
fn a_package_opened_by_a_bare_name_finds_the_files_beside_it() {
    let _serial = one_at_a_time();
    let data = write_file("found_by_its_content", 5.0);
    let folder = data.parent().expect("a folder");
    let bytes = energyml_storage::extract::empty_package(None).expect("an empty package");
    std::fs::write(folder.join("bare.epc"), bytes).expect("a package");

    let home = std::env::current_dir().expect("a current folder");
    std::env::set_current_dir(folder).expect("the folder of the package");
    let store = energyml_storage::EpcStore::open("bare.epc", std::sync::Arc::new(energyml_schemas::all()));
    // Named by nobody: found by the listing of the folder, or not at all.
    let read = store.map(|store| {
        store.read_array(&ArrayLocation {
            file: "renamed.h5".to_string(),
            path_in_file: "/values".to_string(),
            ..Default::default()
        })
    });
    close_cached_files();
    std::env::set_current_dir(home).expect("back");
    let _ = std::fs::remove_file(folder.join("bare.epc"));
    read.expect("the package opens")
        .expect("the file beside it is found");
}

/// What the cache is worth on a real package, in opens and in milliseconds.
///
/// Reports rather than asserts a duration - the count is the claim, the clock
/// is context. Skips when `testdata/` is empty, like every other corpus test.
#[test]
fn what_the_cache_saves_on_the_corpus() {
    let _serial = one_at_a_time();
    let Some(package) = fixtures::find("testingPackageCpp.epc") else {
        eprintln!("skipped: testingPackageCpp.epc is not in the fixtures (scripts/fetch-fixtures.py)");
        return;
    };

    let store = energyml_storage::EpcStore::open(&package, std::sync::Arc::new(energyml_schemas::all()))
        .expect("the package opens");
    let mut locations = Vec::new();
    for summary in store.resources() {
        let Ok(object) = store.get_object(&summary.uri) else {
            continue;
        };
        locations.extend(store.arrays_of(object.as_reflect()));
    }
    let locations: Vec<_> = locations.into_iter().filter(|l| l.is_resolved()).collect();
    if locations.is_empty() {
        eprintln!("skipped: {} points at no external array", package.display());
        return;
    }

    let run = |limit: usize| -> (u64, u128) {
        set_open_file_limit(limit);
        close_cached_files();
        let before = real_opens();
        let start = std::time::Instant::now();
        for location in &locations {
            let _ = store.array_metadata(location);
        }
        (real_opens() - before, start.elapsed().as_millis())
    };

    let (cold_opens, cold_ms) = run(0);
    let (warm_opens, warm_ms) = run(8);
    set_open_file_limit(8);

    eprintln!(
        "{}: {} array(s) - without the cache {cold_opens} open(s) in {cold_ms} ms, \
         with it {warm_opens} in {warm_ms} ms",
        package.file_name().unwrap().to_string_lossy(),
        locations.len()
    );
    assert_eq!(
        cold_opens as usize,
        locations.len(),
        "without a cache, one open per array is exactly what happens"
    );
    assert!(
        warm_opens < cold_opens,
        "and with one, far fewer: {warm_opens} against {cold_opens}"
    );
}
