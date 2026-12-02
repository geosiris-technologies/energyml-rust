//! The operations door of the bridge, exercised **without Python**.
//!
//! `session::operations` carries what a caller holds into the engine of
//! `energyml-build` and back; it decides nothing about any operation. These
//! checks are about that being true: the listing is the library's own, a run
//! writes what the command line writes, and what a caller states about an
//! input reaches the activity.
//!
//! Every input is fabricated here, in memory, and every file goes under a
//! temporary directory.

use energyml_build::operation::Registry;
use energyml_rust::session::Package;
use energyml_rust::session::operations::{self, Content, Input};
use serde_json::{Map, Value, json};

const NOW: &str = "2026-11-30T00:00:00Z";

fn choices(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("choices are an object: {other}"),
    }
}

/// An OpenWorks horizon export of a 4 x 5 survey (inlines 100 to 103,
/// crosslines 20 to 24, 12.5 m bins), the shape `energyml-build/tests/
/// seismic_horizon.rs` documents: a comment block declaring the items, three
/// single values, then `inline,crossline,x,y,z` rows.
fn export() -> String {
    let mut rows = String::new();
    for j in 0..4 {
        for i in 0..5 {
            let (j, i) = (j as f64, i as f64);
            rows.push_str(&format!(
                "{:.7},{:.7},{:.7},{:.7},{:.7}\n",
                100.0 + j,
                20.0 + i,
                431_964.0 + 12.0 * j + 3.5 * i,
                6_348_566.0 - 3.5 * j + 12.0 * i,
                2380.5 + 10.0 * j + 0.5 * i
            ));
        }
    }
    format!(
        "#\n\
         # Export measurment system name: Metric Standard\n\
         #\n\
         # Source cartographic system name: ED50_UTM31N_P23031\n\
         # Target export data file cartographic system name: ED50_UTM31N_P23031\n\
         #\n\
         #   Comments list:\n\
         #     comment:\"#\"\n\
         #   Default delimiter:\",\"\n\
         #   Whitespace not set\n\
         #   > Section name:3DHorizon\n\
         #     Delimited:\n\
         #       repeating:false\n\
         #       delimiter:,\n\
         #       whitespace:false\n\
         #     local delimiter:\",\"\n\
         #     Item:surveyName                line number: 3 delimiter field number: 1       \n\
         #     Item:horizonName               line number: 4 delimiter field number: 1       \n\
         #     Item:dataDomain                line number: 5 delimiter field number: 1       \n\
         #     Item:line                      line number: 6 delimiter field number: 1       \n\
         #     Item:trace                     line number: 6 delimiter field number: 2       \n\
         #     Item:x                         line number: 6 delimiter field number: 3       \n\
         #     Item:y                         line number: 6 delimiter field number: 4       \n\
         #     Item:z                         line number: 6 delimiter field number: 5       \n\
         #     Item:surveyType                 constant:3D Survey\n\
         # \n\
         SURVEY_A\n\
         TOP+RESERVOIR+T\n\
         TIME\n\
         {rows}"
    )
}

fn horizon_input(source: Option<&str>) -> Input {
    Input {
        slot: Some("file".to_string()),
        source: source.map(str::to_string),
        // A catalogue record id has no extension: the name is stated.
        name: Some("horizon.dat".to_string()),
        content_type: None,
        content: Content::Bytes(export().into_bytes()),
    }
}

/// The qualified types of the objects a package holds.
fn types_of(package: &Package) -> Vec<String> {
    package
        .objects()
        .into_iter()
        .map(|one| one.qualified_type)
        .collect()
}

/// The `inputFile` values the saved package's activity records.
fn input_files(package: &Package) -> Vec<String> {
    let activity = package
        .objects()
        .into_iter()
        .find(|one| one.qualified_type == "eml23.Activity")
        .expect("the package holds the activity");
    let json: Value = serde_json::from_str(&package.get(&activity.uri).expect("readable")).expect("JSON");
    json["Parameter"]
        .as_array()
        .expect("an activity lists its parameters")
        .iter()
        .filter(|one| one["Title"] == "inputFile")
        .filter_map(|one| one["Value"].as_str().map(str::to_string))
        .collect()
}

/// To break it: have `operations()` assemble its own JSON instead of calling
/// `describe::declarations`, and leave a key out.
#[test]
fn the_listing_is_what_the_command_line_json_prints() {
    let listed = operations::operations();
    assert_eq!(listed, energyml_build::describe::declarations(&Registry::new()));
    let names: Vec<&str> = listed
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|one| one["name"].as_str())
        .collect();
    assert!(names.contains(&"crs"), "{names:?}");
    assert!(names.contains(&"seismic-horizon"), "{names:?}");
    // One operation is the same document as its entry of the list.
    assert_eq!(
        operations::describe("crs").expect("known"),
        *listed
            .as_array()
            .unwrap()
            .iter()
            .find(|one| one["name"] == "crs")
            .unwrap()
    );
}

/// To break it: stop pushing the activity of the plan into the store in
/// `create` (or save before `apply`): the package has no activity.
#[test]
fn a_crs_is_written_with_its_activity_and_template() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let out = dir.path().join("frame.epc");
    let made = operations::create(
        "crs",
        &[],
        &choices(json!({ "epsg": 2154 })),
        None,
        None,
        Some(&out),
        Some(NOW),
        Some("tests/operations.rs"),
    )
    .expect("a CRS is made from an EPSG code alone");
    assert!(out.is_file(), "the package was saved");
    assert_eq!(made["manifest"]["steps"][0]["operation"], "crs");
    assert!(made["written"].as_u64().unwrap_or(0) >= 3, "{made}");

    let package = Package::open(&out).expect("the saved package opens");
    let types = types_of(&package);
    assert!(types.iter().any(|one| one.ends_with("ProjectedCrs")), "{types:?}");
    assert!(types.iter().any(|one| one == "eml23.Activity"), "{types:?}");
    assert!(
        types.iter().any(|one| one == "eml23.ActivityTemplate"),
        "{types:?}"
    );

    // Derived identities: the same call names the same objects.
    let again = operations::create(
        "crs",
        &[],
        &choices(json!({ "epsg": 2154 })),
        None,
        None,
        Some(&dir.path().join("again.epc")),
        Some(NOW),
        Some("tests/operations.rs"),
    )
    .expect("the second run");
    assert_eq!(
        made["manifest"]["steps"][0]["outputs"],
        again["manifest"]["steps"][0]["outputs"]
    );
}

/// To break it: write the path instead of the caller's `source` (or build the
/// value without `recipe::input_file_parameter`): the value becomes the made-up
/// key or loses its `file: ` prefix.
#[test]
fn a_document_given_as_bytes_is_recorded_under_the_callers_source() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let out = dir.path().join("horizon.epc");
    let source = "opendes:dataset--File.Generic:abc";
    let asked = choices(json!({ "sourceEpsg": 23031, "zUom": "ms" }));

    let quoted = operations::plan(
        "seismic-horizon",
        &[horizon_input(Some(source))],
        &asked,
        None,
        None,
        Some(NOW),
        None,
    )
    .expect("the quote");
    assert_eq!(quoted["ok"], true, "{quoted}");
    assert!(!quoted["objects"].as_array().unwrap().is_empty(), "{quoted}");

    // **The arrays may be refused in a build without HDF5**, and the run still
    // writes its objects and its activity: only the activity is asserted.
    operations::create(
        "seismic-horizon",
        &[horizon_input(Some(source))],
        &asked,
        None,
        None,
        Some(&out),
        Some(NOW),
        None,
    )
    .expect("the horizon is written");
    let package = Package::open(&out).expect("the saved package opens");
    assert_eq!(input_files(&package), vec![format!("file: {source}")]);
}

/// To break it: skip the `unknown` check in `settle`, or let a refused plan
/// through to `apply`.
#[test]
fn an_unknown_operation_and_a_missing_choice_are_refused_by_name() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let out = dir.path().join("never.epc");

    for why in [
        operations::describe("no-such-operation").expect_err("unknown"),
        operations::plan("no-such-operation", &[], &Map::new(), None, None, None, None).expect_err("unknown"),
        operations::create(
            "no-such-operation",
            &[],
            &Map::new(),
            None,
            None,
            Some(&out),
            None,
            None,
        )
        .expect_err("unknown"),
    ] {
        assert!(why.contains("no-such-operation"), "{why}");
        // The known ones are named, so the caller can choose.
        assert!(why.contains("crs"), "{why}");
    }

    // `crs` needs an EPSG code: the plan says so, in `refusals`, under its slot;
    // `create` raises with the same words and writes nothing.
    let quoted = operations::plan("crs", &[], &Map::new(), None, None, Some(NOW), None).expect("a quote");
    assert_eq!(quoted["ok"], false, "{quoted}");
    let refusals = quoted["refusals"].as_array().expect("a list");
    assert!(refusals.iter().any(|one| one["slot"] == "epsg"), "{quoted}");
    let why = operations::create("crs", &[], &Map::new(), None, None, Some(&out), Some(NOW), None)
        .expect_err("refused");
    assert!(why.contains("epsg"), "{why}");
    assert!(!out.exists(), "a refused run writes nothing");

    // Neither `out` nor `into`: nowhere to write.
    let why = operations::create(
        "crs",
        &[],
        &choices(json!({ "epsg": 2154 })),
        None,
        None,
        None,
        None,
        None,
    )
    .expect_err("nowhere to write");
    assert!(why.contains("out"), "{why}");

    // An input is a path or bytes, never both and never neither.
    let both = Input::from_parts(None, None, None, None, Some("a".into()), Some(vec![1]));
    assert!(both.is_err());
    assert!(Input::from_parts(None, None, None, None, None, None).is_err());
}
