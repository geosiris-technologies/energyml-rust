//! What an HDF5 file holds, listed by the backend (ADR-0060).
//!
//! Every file is made by the test, through the HDF5 library alone, in a folder of its
//! own. When a file refers to another one, the other **exists and holds values**: a
//! link that is not followed is a choice, not a broken file.

#![cfg(feature = "hdf5")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use energyml_core::registry::Registry;
use energyml_storage::array::{ArrayLocation, ArrayValues, ByteOrder};
use energyml_storage::browse::{
    Attribute, DataFile, ElementType, Inside, Layout, Node, NodeKind, WalkLimits,
};
use energyml_storage::extract::empty_package;
use energyml_storage::hdf5::Hdf5Backend;
use energyml_storage::window::WindowLimits;
use energyml_storage::{ArrayBackend, Backends, EpcStore, Error, ExternalDataReason, FileReference};
use hdf5::types::{
    CompoundField, CompoundType, EnumMember, EnumType, FixedAscii, IntSize, TypeDescriptor, VarLenUnicode,
};

fn folder(case: &str) -> PathBuf {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("energyml-browse-{case}-{}-{call}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    dir
}

/// `main.h5` as `fill` makes it, in a folder where `other.h5` holds [7, 8] at
/// `/other/values`.
fn made(case: &str, fill: impl FnOnce(&hdf5::File)) -> PathBuf {
    let dir = folder(case);
    let other = hdf5::File::create(dir.join("other.h5")).expect("the other file");
    other.create_group("other").unwrap();
    numbers(&other, "other/values", &[7.0, 8.0]);
    other.close().unwrap();
    let path = dir.join("main.h5");
    let file = hdf5::File::create(&path).expect("the file");
    fill(&file);
    file.close().expect("it closes");
    path
}

fn numbers(file: &hdf5::File, path: &str, values: &[f64]) {
    file.new_dataset::<f64>()
        .shape(values.len())
        .create(path)
        .unwrap()
        .write_raw(values)
        .unwrap();
}

/// A type of two fields, that the backend describes and does not read.
fn pair() -> TypeDescriptor {
    TypeDescriptor::Compound(CompoundType {
        fields: vec![
            CompoundField::typed::<f64>("depth", 0, 0),
            CompoundField::typed::<i32>("code", 8, 1),
        ],
        size: 12,
    })
}

fn rock() -> TypeDescriptor {
    let member = |name: &str, value| EnumMember {
        name: name.to_string(),
        value,
    };
    TypeDescriptor::Enum(EnumType {
        size: IntSize::U1,
        signed: false,
        members: vec![member("sand", 1), member("shale", 2)],
    })
}

fn open<'a>(backends: &'a Backends, file: &Path) -> DataFile<'a> {
    backends.data_file(file).expect("a backend takes it")
}

fn child(file: &DataFile<'_>, path: &str) -> Node {
    let (group, name) = path.rsplit_once('/').expect("a path");
    let group = if group.is_empty() { "/" } else { group };
    let page = file.children(group, 0, 100).expect("a listing");
    let found = page.nodes.into_iter().find(|node| node.name == name);
    found.unwrap_or_else(|| panic!("`{path}` is not listed"))
}

fn reference(kind: &NodeKind) -> Option<FileReference> {
    match kind {
        NodeKind::Refused(ExternalDataReason::RefusedReference { reference, .. }) => Some(*reference),
        _ => None,
    }
}

#[test]
fn every_child_of_a_group_is_listed_and_nothing_is_followed() {
    let path = made("all", |file| {
        file.create_group("group/inner").unwrap();
        numbers(file, "values", &[1.0, 2.0]);
        file.new_dataset_builder()
            .empty_as(&pair())
            .shape(3)
            .create("table")
            .unwrap();
        file.link_soft("/values", "shortcut").unwrap();
        file.link_soft("/nowhere", "dangling").unwrap();
        file.link_external("other.h5", "/other", "elsewhere").unwrap();
        file.new_dataset::<f64>()
            .shape(2)
            .virtual_map("other.h5", "/other/values", 2, .., 2, ..)
            .create("assembled")
            .unwrap();
        file.new_dataset::<f64>()
            .shape(2)
            .external("raw.bin", 0, 16)
            .create("raw")
            .unwrap();
    });
    let backends = Backends::compiled_in();
    let file = open(&backends, &path);
    let page = file.children("/", 0, 100).unwrap();
    let said: Vec<_> = page
        .nodes
        .iter()
        .map(|node| (node.name.as_str(), node.kind.name()))
        .collect();
    assert_eq!(
        said,
        [
            ("assembled", "refused"),
            ("dangling", "symbolic link"),
            ("elsewhere", "external link"),
            ("group", "group"),
            ("raw", "refused"),
            ("shortcut", "symbolic link"),
            ("table", "array"),
            ("values", "array"),
        ]
    );
    assert_eq!((page.total, page.by_name), (8, true));
    assert_eq!(child(&file, "/group").kind, NodeKind::Group { children: 1 });
    assert_eq!(
        reference(&child(&file, "/assembled").kind),
        Some(FileReference::VirtualDataset)
    );
    assert_eq!(
        reference(&child(&file, "/raw").kind),
        Some(FileReference::ExternalStorage)
    );
    // A type that is not read is described, with the reason.
    let NodeKind::Array(table) = child(&file, "/table").kind else {
        panic!("an array");
    };
    assert_eq!(table.element.to_string(), "compound (depth: double, code: int32)");
    assert!(table.unreadable.is_some_and(|why| why.contains("depth: double")));
    // Break it: drop from `children` what is not a hard link, or what is refused.
}

#[test]
fn a_link_to_another_file_is_not_listed_through() {
    let path = made("through", |file| {
        file.link_external("other.h5", "/other", "elsewhere").unwrap();
        file.link_soft("/elsewhere", "shortcut").unwrap();
    });
    // What is refused below is there: the library, left to itself, goes and reads it.
    let followed = hdf5::File::open(&path).unwrap();
    assert_eq!(followed.group("elsewhere").unwrap().len(), 1);
    followed.close().unwrap();

    let backends = Backends::compiled_in();
    let file = open(&backends, &path);
    for path in [
        "/elsewhere",
        "elsewhere/",
        "/elsewhere/values",
        "/shortcut",
        "/shortcut/values",
    ] {
        for why in [
            file.children(path, 0, 10).expect_err("another file"),
            file.attributes(path, 1).expect_err("another file"),
        ] {
            assert!(
                matches!(
                    why,
                    Error::ExternalData {
                        reason: ExternalDataReason::RefusedReference { .. },
                        ..
                    }
                ),
                "`{path}`: {why}"
            );
        }
    }
    // The link itself is described, as what it is.
    assert_eq!(file.describe("/elsewhere").unwrap().kind, NodeKind::ExternalLink);
    assert_eq!(file.describe("/shortcut").unwrap().kind, NodeKind::SymbolicLink);
    let mut met = Vec::new();
    let end = file
        .walk("/", &WalkLimits::default(), &mut |_, node, _| {
            met.push(node.path.clone());
            true
        })
        .unwrap();
    assert_eq!(met, ["/elsewhere", "/shortcut"]);
    assert!(end.is_complete());
    // Break it: drop `check_path` from `Opened::object`.
}

#[test]
fn hard_links_in_a_circle_are_walked_once() {
    let path = made("circle", |file| {
        file.create_group("a/b").unwrap();
        file.link_hard("/a", "/a/b/up").unwrap();
        numbers(file, "a/values", &[1.0]);
        file.link_hard("/a/values", "/twin").unwrap();
    });
    let backends = Backends::compiled_in();
    let file = open(&backends, &path);
    let mut met = Vec::new();
    let end = file
        .walk("/", &WalkLimits::default(), &mut |depth, node, inside| {
            met.push((depth, node.path.clone(), inside.clone()));
            true
        })
        .unwrap();
    let expected = [
        (1, "/a", Inside::Entered),
        (2, "/a/b", Inside::Entered),
        (3, "/a/b/up", Inside::Seen),
        (2, "/a/values", Inside::Nothing),
        (1, "/twin", Inside::Nothing),
    ];
    assert_eq!(
        met,
        expected.map(|(depth, path, inside)| (depth, path.to_string(), inside))
    );
    assert!(end.is_complete());
    // One array at two paths is said to be one.
    let marks = ["/a/values", "/twin", "/a"].map(|path| file.describe(path).unwrap().object);
    assert!(marks[0].is_some() && marks[0] == marks[1] && marks[0] != marks[2]);
    // Break it: answer no mark in `object`.
}

#[test]
fn a_group_of_41_310_children_is_read_by_pages() {
    const MANY: usize = 41_310;
    let path = made("many", |file| {
        numbers(file, "one", &[1.0]);
        let group = file.create_group("many").unwrap();
        // Made from the last to the first: the pages come by name all the same.
        for n in (0..MANY).rev() {
            group.link_hard("/one", &format!("c{n:05}")).unwrap();
        }
    });
    let backends = Backends::compiled_in();
    let file = open(&backends, &path);
    assert_eq!(
        file.describe("/many").unwrap().kind,
        NodeKind::Group { children: MANY }
    );
    for (skip, limit, held) in [
        (0, 2_000, 2_000),
        (30_000, 3, 3),
        (41_300, 2_000, 10),
        (MANY, 5, 0),
    ] {
        let page = file.children("/many", skip, limit).unwrap();
        assert_eq!((page.total, page.nodes.len()), (MANY, held), "from {skip}");
        for (rank, node) in page.nodes.iter().enumerate() {
            assert_eq!(node.path, format!("/many/c{:05}", skip + rank));
        }
    }
    // Break it: forget `skip` in `Opened::links`, or give `total` as the page.
}

#[test]
fn an_array_is_described_without_its_values() {
    let path = made("describe", |file| {
        file.new_dataset::<f64>()
            .chunk((4, 3))
            .shuffle()
            .fletcher32()
            .shape((2usize.., 3usize))
            .create("grid")
            .unwrap();
        file.new_dataset::<u16>().shape(()).create("one").unwrap();
        file.new_dataset::<f32>()
            .shape(hdf5::Extents::Null)
            .create("none")
            .unwrap();
    });
    let backends = Backends::compiled_in();
    let file = open(&backends, &path);
    let array = |path: &str| match file.describe(path).unwrap().kind {
        NodeKind::Array(array) => array,
        other => panic!("`{path}` is {other:?}"),
    };
    let grid = array("/grid");
    assert_eq!((grid.shape.as_slice(), grid.count), (&[2, 3][..], 6));
    assert_eq!(grid.max_shape, [None, Some(3)]);
    assert_eq!(
        (grid.element.to_string().as_str(), grid.element_bytes),
        ("double", 8)
    );
    assert_eq!((grid.layout, grid.chunk), (Layout::Chunked, Some(vec![4, 3])));
    assert_eq!(grid.filters, ["shuffle", "fletcher32"]);
    assert_eq!(grid.stored_bytes, Some(0), "nothing was written");
    let native = match cfg!(target_endian = "little") {
        true => ByteOrder::LittleEndian,
        false => ByteOrder::BigEndian,
    };
    assert_eq!((grid.byte_order, grid.unreadable), (Some(native), None));

    let one = array("one");
    assert_eq!((one.shape.len(), one.count, one.unreadable), (0, 1, None));
    let none = array("//none/");
    assert_eq!((none.shape.len(), none.count), (0, 0));
    assert!(none.unreadable.is_some(), "there is no value to read");
    // Break it: count a null array as a single value in `array`.
}

#[test]
fn what_is_said_unreadable_is_what_a_read_refuses() {
    let path = made("agree", |file| {
        let data = |of: &TypeDescriptor, name: &str| {
            file.new_dataset_builder()
                .empty_as(of)
                .shape(2)
                .create(name)
                .unwrap();
        };
        data(&TypeDescriptor::Boolean, "bool");
        data(&TypeDescriptor::Integer(IntSize::U1), "int8");
        data(&TypeDescriptor::Unsigned(IntSize::U8), "uint64");
        data(&TypeDescriptor::VarLenUnicode, "text");
        data(&TypeDescriptor::FixedAscii(1024), "fixed");
        data(&TypeDescriptor::FixedAscii(1025), "long");
        data(&pair(), "compound");
        data(&rock(), "enumeration");
        data(
            &TypeDescriptor::VarLenArray(Box::new(TypeDescriptor::Integer(IntSize::U4))),
            "lists",
        );
    });
    let backends = Backends::compiled_in();
    let file = open(&backends, &path);
    let page = file.children("/", 0, 100).unwrap();
    let mut refused = Vec::new();
    for node in page.nodes {
        let NodeKind::Array(array) = node.kind else {
            panic!("`{}` is an array", node.path);
        };
        let read = file.read(&node.path, &[], &[], &WindowLimits::new(10));
        assert_eq!(
            read.is_err(),
            array.unreadable.is_some(),
            "`{}`: {read:?}",
            node.path
        );
        if let Ok(read) = read {
            assert_eq!(read.metadata.element_type, array.element.to_string());
        } else {
            refused.push(node.name);
        }
    }
    assert_eq!(refused, ["compound", "enumeration", "lists", "long"]);
    // Break it: answer `None` for an enumeration in `undecoded`.
}

#[test]
fn an_array_of_the_file_beside_is_not_read_for_this_one() {
    let path = made("beside", |file| numbers(file, "own", &[1.0, 2.0, 3.0]));
    let dir = path.parent().unwrap();
    let package = dir.join("model.epc");
    std::fs::write(&package, empty_package(None).expect("an empty package")).unwrap();
    let store = EpcStore::open(&package, Arc::new(Registry::new())).expect("it opens");

    // The pointer of an object is looked for in the folder, and found.
    let searched = store
        .read_array(&ArrayLocation {
            file: "main.h5".to_string(),
            path_in_file: "/other/values".to_string(),
            ..Default::default()
        })
        .expect("found in the file beside");
    assert_eq!(searched.to_f64(), [7.0, 8.0]);
    let departures = store.array_departures().len();

    // The same path, asked of this file, is not there.
    let file = store.data_file(&path).unwrap();
    let limits = WindowLimits::new(100);
    let missing = |why: Error| {
        matches!(
            why,
            Error::ExternalData {
                reason: ExternalDataReason::PathMissing(_),
                ..
            }
        )
    };
    assert!(missing(
        file.read("/other/values", &[], &[], &limits)
            .expect_err("not in this file")
    ));
    assert!(missing(
        file.describe("/other/values").expect_err("not in this file")
    ));
    assert!(missing(file.children("/other", 0, 1).expect_err("nor its group")));
    let own = file.read("own", &[1], &[2], &limits).unwrap();
    assert_eq!(own.to_f64(), [2.0, 3.0]);
    assert_eq!(store.array_departures().len(), departures, "nothing is recorded");

    // An array is not a group, and a file that is not there is a missing file.
    let why = file.children("/own", 0, 1).expect_err("an array");
    assert!(why.to_string().contains("not a group"), "{why}");
    let gone = store.data_file(dir.join("gone.h5")).unwrap();
    let why = gone.children("/", 0, 1).expect_err("no such file");
    assert!(why.to_string().contains("file not found"), "{why}");
    // Break it: read through `EpcStore::read_array` in `DataFile::read`.
}

fn attribute<'a>(all: &'a [Attribute], name: &str) -> &'a Attribute {
    all.iter()
        .find(|one| one.name == name)
        .unwrap_or_else(|| panic!("`{name}` is not listed"))
}

#[test]
fn attributes_are_given_with_their_first_values_or_a_reason() {
    let path = made("attributes", |file| {
        file.new_attr::<FixedAscii<36>>()
            .create("uuid")
            .unwrap()
            .write_scalar(&FixedAscii::<36>::from_ascii(b"7e000000-0000-4000-8000-000000000001").unwrap())
            .unwrap();
        numbers(file, "values", &[1.0]);
        let data = file.dataset("values").unwrap();
        let large: Vec<i64> = (0..10).map(|n| (1 << 53) + n).collect();
        data.new_attr::<i64>()
            .shape(10)
            .create("large")
            .unwrap()
            .write_raw(&large)
            .unwrap();
        let names: Vec<VarLenUnicode> = ["gr\u{e8}s", ""].iter().map(|s| s.parse().unwrap()).collect();
        data.new_attr::<VarLenUnicode>()
            .shape(2)
            .create("names")
            .unwrap()
            .write_raw(&names)
            .unwrap();
        data.new_attr::<VarLenUnicode>()
            .shape(300)
            .create("texts")
            .unwrap();
        data.new_attr_builder()
            .empty_as(&pair())
            .shape(1)
            .create("pair")
            .unwrap();
        data.new_attr::<f32>()
            .shape(hdf5::Extents::Null)
            .create("none")
            .unwrap();
    });
    let backends = Backends::compiled_in();
    let file = open(&backends, &path);
    let root = file.attributes("/", 5).unwrap();
    assert_eq!((root.total, file.describe("/").unwrap().attributes), (1, 1));
    assert_eq!(
        root.shown[0].values,
        Ok(ArrayValues::Text(vec![
            "7e000000-0000-4000-8000-000000000001".to_string()
        ]))
    );

    let all = file.attributes("values", 3).unwrap();
    let names: Vec<&str> = all.shown.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["large", "names", "none", "pair", "texts"]);
    let large = attribute(&all.shown, "large");
    // Exact past 2^53, where a double would round.
    let first = vec![1 << 53, (1 << 53) + 1, (1 << 53) + 2];
    assert_eq!((large.count, &large.values), (10, &Ok(ArrayValues::I64(first))));
    assert_eq!(
        attribute(&all.shown, "names").values,
        Ok(ArrayValues::Text(vec!["gr\u{e8}s".to_string(), String::new()]))
    );
    let none = attribute(&all.shown, "none");
    assert_eq!((none.count, &none.values), (0, &Ok(ArrayValues::F32(Vec::new()))));
    let pair = attribute(&all.shown, "pair");
    assert!(matches!(pair.element, ElementType::Compound { .. }));
    assert!(pair.values.as_ref().is_err_and(|why| why.contains("compound")));
    let texts = attribute(&all.shown, "texts");
    assert!(
        texts.values.as_ref().is_err_and(|why| why.contains("300")),
        "{texts:?}"
    );
    // Break it: drop the bound on texts of any length, or `cut`.
}

#[test]
fn a_huge_attribute_is_measured_before_it_is_read() {
    let dir = folder("huge");
    let path = dir.join("huge.h5");
    // An attribute over 64 KiB needs the newer form of the file.
    let file = hdf5::File::with_options()
        .with_fapl(|plist| plist.libver_latest())
        .create(&path)
        .unwrap();
    let group = file.create_group("group").unwrap();
    group.new_attr::<f64>().shape(3_000_000).create("huge").unwrap();
    group.new_attr::<f64>().shape(20_000).create("large").unwrap();
    drop(group);
    file.close().unwrap();

    let backends = Backends::compiled_in();
    let all = open(&backends, &path).attributes("/group", 2).unwrap();
    let huge = attribute(&all.shown, "huge");
    assert_eq!((huge.count, huge.shape.as_slice()), (3_000_000, &[3_000_000][..]));
    assert!(
        huge.values
            .as_ref()
            .is_err_and(|why| why.contains("3000000") && why.contains("16 MiB")),
        "{:?}",
        huge.values
    );
    let large = attribute(&all.shown, "large");
    assert_eq!(large.values.as_ref().map(ArrayValues::len), Ok(2));
    // Break it: raise `ATTRIBUTE_BYTES`.
}

#[test]
fn a_file_changed_since_is_listed_again() {
    let path = made("again", |file| numbers(file, "a", &[1.0]));
    let backends = Backends::compiled_in();
    let file = open(&backends, &path);
    assert_eq!(file.children("/", 0, 10).unwrap().total, 1);
    let data = file.read("a", &[], &[], &WindowLimits::new(1)).unwrap();
    Hdf5Backend.write(&path, "/b/values", &data).unwrap();
    let names: Vec<String> = file
        .children("/", 0, 10)
        .unwrap()
        .nodes
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(names, ["a", "b"]);
    // Break it: keep the listed links in a map of the process, by path.
}
