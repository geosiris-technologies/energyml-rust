//! Looking inside a data file, through the bridge.
//!
//! What a listing says, its bounds and its refusals are `energyml_storage::browse`'s
//! (pinned in `energyml-storage`). What this file checks is that the bridge asks,
//! hands the answers over whole, and names what this build cannot do.

use energyml_rust::session::DataFile;

#[cfg(not(feature = "hdf5"))]
#[test]
fn a_build_without_hdf5_says_so_rather_than_listing_nothing() {
    let why = DataFile::open("no-such-file.h5")
        .err()
        .expect("nothing here reads it");
    assert!(why.contains("hdf5"), "{why}");
    // Break it: open without asking for a backend.
}

#[cfg(feature = "hdf5")]
#[test]
fn a_data_file_is_listed_and_read_by_its_own_paths() {
    use energyml_rust::session::{ArrayRef, Block, Package};
    use energyml_storage::browse::{Inside, NodeKind};

    let dir = std::env::temp_dir().join(format!("energyml-python-data-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    let mut package = Package::create("made.epc").expect("an empty package");
    package.set_data_root(&dir);
    for (file, path, first) in [("main.h5", "/a/values", 0), ("other.h5", "/b/values", 100)] {
        let array = ArrayRef {
            file: file.to_string(),
            path_in_file: path.to_string(),
        };
        let values = Block::I64((first..first + 6).collect());
        package.write_array(&array, &[2, 3], values).expect("written");
    }

    let file = DataFile::open(dir.join("main.h5")).expect("a backend reads it");
    let root = file.children("/", 0, 10).expect("a listing");
    assert_eq!((root.total, root.nodes[0].path.as_str()), (1, "/a"));
    let (met, end) = file.walk("/", None, None).expect("a walk");
    let paths: Vec<&str> = met.iter().map(|(_, node, _)| node.path.as_str()).collect();
    assert_eq!(paths, ["/a", "/a/values"]);
    assert_eq!(met[0].2, Inside::Entered);
    assert!(end.is_complete());
    let (met, end) = file.walk("/", Some(1), None).expect("a walk");
    assert_eq!((met.len(), end.is_complete()), (1, false));

    let NodeKind::Array(array) = file.describe("a/values").expect("it is there").kind else {
        panic!("this is an array");
    };
    assert_eq!(
        (array.shape, array.element.to_string()),
        (vec![2, 3], "int64".to_string())
    );
    let (shape, block) = file.read("/a/values", &[1, 0], &[1, 3], None).expect("a window");
    assert_eq!((shape.dimensions, block), (vec![1, 3], Block::I64(vec![3, 4, 5])));
    assert!(file.read("/a/values", &[], &[], Some(5)).is_err(), "six values");
    assert_eq!(file.attributes("/", 4).expect("the root has none").total, 0);

    // The other file of the folder holds it, and is not asked.
    let why = file
        .read("/b/values", &[], &[], None)
        .expect_err("not in this file");
    assert!(why.contains("/b/values"), "{why}");
    // Break it: read through `Package::read_array` in `DataFile::read`.
}
