//! `fault-polygons` - the polygons of an OpenWorks `MappingPolygon` export,
//! written as closed polylines that represent a horizon interpretation.
//!
//! Every file is fabricated here, in memory, with the builders of
//! `tests/openworks_polygons.rs` (the export's header, a set record, polygons
//! at the characters the header declares): a triangle of three distinct
//! points and a square of four, each repeating its first point as its last. The
//! expected values are the ones typed there - worked out by hand - never what
//! the operation computed.
//!
//! # What would make them fail
//!
//! A ring written open, or with its repeated point kept; a polygon count that
//! does not add up accepted; the type of a polygon lost; two types mixed in one
//! set; an interpretation made beside the one that was named; a z in time
//! written in a frame of metres; a value the project writes where it does not
//! know (`UNKNOWN`) kept as if it were stated.

use serde_json::{Value, json};

use energyml_build::operation::{Choices, Identity, NewObject, Plan, Registry, When};
use energyml_build::pieces::{Pieces, Ref, Source};

use crate::openworks_polygons::{SQUARE, TRIANGLE, export, header, polygon, set_record};

fn when() -> When {
    When {
        creation: "2026-12-02T00:00:00Z".to_string(),
        originator: "tests/fault_polygons.rs".to_string(),
    }
}

fn bag(text: &str) -> Pieces {
    Pieces::empty().with(
        "file",
        Source::Document {
            name: "polygons.dat".to_string(),
            content_type: None,
            bytes: text.as_bytes().to_vec(),
        },
    )
}

fn plan(pieces: &Pieces, choices: &Choices) -> Result<Plan, String> {
    Registry::new()
        .plan("fault-polygons", pieces, choices, &Identity::derived(), &when())
        .map_err(|error| error.message())
}

fn planned(pieces: &Pieces, choices: &Choices) -> Plan {
    plan(pieces, choices).unwrap_or_else(|why| panic!("{why}"))
}

/// What a user states: the frame, a title.
fn choices() -> Choices {
    Choices::new().set("sourceEpsg", 23031).set("title", "Set A")
}

fn of_type<'a>(plan: &'a Plan, qualified: &str) -> Vec<&'a NewObject> {
    plan.objects
        .iter()
        .filter(|o| o.qualified_type == qualified)
        .collect()
}

fn number(plan: &Plan, title: &str) -> f64 {
    plan.activity
        .parameters
        .iter()
        .find(|p| p.title() == title)
        .and_then(|p| p.number())
        .unwrap_or_else(|| panic!("no number `{title}`"))
}

/// A file of the two fabricated polygons under the given fault names and types.
fn typed(first: (&str, &str), second: (&str, &str)) -> String {
    format!(
        "{}{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon(first.0, "7", 4, "", first.1, "FAULT", 0, &TRIANGLE),
        polygon(second.0, "8", 5, "", second.1, "FAULT", 0, &SQUARE),
    )
}

/// **The polygons are closed polylines in one patch, under a horizon
/// interpretation made here, in a frame whose vertical axis counts time.** The
/// triangle writes three nodes (its repeated point dropped), the square four;
/// the type is kept in the extension, the `UNKNOWN` surface is not written.
///
/// Break it: write the rings open; keep the repeated point (the counts become
/// 4 and 5); or write the project's `UNKNOWN`.
#[test]
fn closed_polygons_are_written_in_one_patch_under_an_interpretation() {
    let plan = planned(&bag(&export(0)), &choices());
    assert_eq!(plan.activity.recipe, "fault-polygons");
    let sets = of_type(&plan, "resqml22.PolylineSetRepresentation");
    assert_eq!(sets.len(), 1);
    let set = &sets[0].json;
    assert_eq!(set["LinePatch"].as_array().map(Vec::len), Some(1), "one patch");
    let patch = &set["LinePatch"][0];
    assert_eq!(patch["NodeCountPerPolyline"]["Values"], json!([3, 4]));
    assert_eq!(
        patch["ClosedPolylines"],
        json!({ "$type": "eml23.BooleanConstantArray", "Value": true, "Count": 2 })
    );
    assert_eq!(set["LineRole"], json!("inner ring"));

    // What the file says that the schema has no field for.
    let extension = set["ExtensionNameValue"].to_string();
    for word in [
        "polygonType",
        "EXCLUSIVE",
        "polygonSetDatatype",
        "FAULT",
        "polygonSetName",
        "Set A",
        "polygonSequence",
    ] {
        assert!(extension.contains(word), "`{word}` is not in {extension}");
    }
    // The sequence numbers of the fabricated file: the triangle 2, the square 1.
    assert!(
        extension.contains("1=2") && extension.contains("2=1"),
        "{extension}"
    );
    assert!(
        !extension.contains("surfaceName"),
        "UNKNOWN is not a value: {extension}"
    );
    assert!(
        !extension.contains("polygonFaults"),
        "no fault is stated: {extension}"
    );
    assert!(plan.says.iter().any(|n| n.key == "not-stated"));
    assert!(plan.says.iter().any(|n| n.key == "line-role"));

    // The interpretation is made here, with the domain the export states.
    let features = of_type(&plan, "resqml22.BoundaryFeature");
    let interpretations = of_type(&plan, "resqml22.HorizonInterpretation");
    assert_eq!((features.len(), interpretations.len()), (1, 1));
    assert_eq!(interpretations[0].json["Domain"], json!("time"));
    assert_eq!(
        set["RepresentedObject"]["Uuid"],
        json!(interpretations[0].uuid),
        "the set represents the interpretation"
    );

    // One frame, the one the set is written in.
    let compounds = of_type(&plan, "eml23.LocalEngineeringCompoundCrs");
    assert_eq!(compounds.len(), 1);
    assert_eq!(patch["Geometry"]["LocalCrs"]["Uuid"], json!(compounds[0].uuid));

    assert_eq!(number(&plan, "polygonCount"), 2.0);
    assert_eq!(number(&plan, "pointCount"), 7.0);
    assert_eq!(number(&plan, "closedCount"), 2.0);
}

/// A polygon that does not repeat its first point is still a ring, and the plan
/// counts it; a ring of fewer than three distinct points is refused with its
/// line.
///
/// Break it: refuse the open ring, or let the two-point ring through.
#[test]
fn a_ring_is_a_ring_whether_or_not_it_repeats_its_first_point() {
    let open = [[0.0, 0.0, 1.0], [5.0, 0.0, 2.0], [5.0, 5.0, 3.0], [0.0, 5.0, 4.0]];
    let text = format!(
        "{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "1", 4, "", "EXCLUSIVE", "FAULT", 0, &open),
    );
    let made = planned(&bag(&text), &choices());
    let sets = of_type(&made, "resqml22.PolylineSetRepresentation");
    assert_eq!(
        sets[0].json["LinePatch"][0]["NodeCountPerPolyline"]["Values"],
        json!([4])
    );
    assert!(made.says.iter().any(|n| n.key == "ring-not-repeated"));

    let flat = [[0.0, 0.0, 1.0], [5.0, 0.0, 2.0], [0.0, 0.0, 1.0]];
    let text = format!(
        "{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "1", 3, "", "EXCLUSIVE", "FAULT", 0, &flat),
    );
    let why = plan(&bag(&text), &choices()).expect_err("two distinct points");
    assert!(why.contains("three at least"), "{why}");
    assert!(why.contains("line"), "{why}");
}

/// **A named interpretation is the one represented, and none is made beside
/// it.**
///
/// Break it: make a feature and an interpretation although one is named.
#[test]
fn a_named_interpretation_is_represented_and_no_other_is_made() {
    let named = Ref::new(
        "5d2c6fa7-8192-43a4-bfe0-5b6c7d8e9fa0",
        "resqml22.HorizonInterpretation",
        "Top",
    );
    let plan = planned(&bag(&export(0)), &choices().set("interpretation", named.dor()));
    assert!(of_type(&plan, "resqml22.BoundaryFeature").is_empty());
    assert!(of_type(&plan, "resqml22.HorizonInterpretation").is_empty());
    let sets = of_type(&plan, "resqml22.PolylineSetRepresentation");
    assert_eq!(sets[0].json["RepresentedObject"]["Uuid"], json!(named.uuid));
}

/// **Polygons of different types are one set each**, under one interpretation:
/// the type is a property of the set.
///
/// Break it: write the two types in one set.
#[test]
fn polygons_of_two_types_are_two_sets_under_one_interpretation() {
    let text = typed(("UNKNOWN", "EXCLUSIVE"), ("UNKNOWN", "INCLUSIVE"));
    let plan = planned(&bag(&text), &choices());
    let sets = of_type(&plan, "resqml22.PolylineSetRepresentation");
    assert_eq!(sets.len(), 2);
    let titles: Vec<&str> = sets.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, vec!["Set A - EXCLUSIVE FAULT", "Set A - INCLUSIVE FAULT"]);
    assert_eq!(of_type(&plan, "resqml22.HorizonInterpretation").len(), 1);
    let represented: Vec<&Value> = sets
        .iter()
        .map(|s| &s.json["RepresentedObject"]["Uuid"])
        .collect();
    assert_eq!(represented[0], represented[1]);
    assert!(
        sets[0].json["ExtensionNameValue"]
            .to_string()
            .contains("EXCLUSIVE")
    );
    assert!(
        sets[1].json["ExtensionNameValue"]
            .to_string()
            .contains("INCLUSIVE")
    );
    assert_eq!(
        of_type(&plan, "eml23.LocalEngineeringCompoundCrs").len(),
        1,
        "one frame for both"
    );
    assert!(plan.says.iter().any(|n| n.key == "sets"));
}

/// A fault the project names, and its sequence numbers, are kept by the rank of
/// the polyline they belong to.
///
/// Break it: drop `polygonFaults`.
#[test]
fn the_faults_a_project_names_are_kept() {
    let text = typed(("FAULT_X", "EXCLUSIVE"), ("UNKNOWN", "EXCLUSIVE"));
    let plan = planned(&bag(&text), &choices());
    let sets = of_type(&plan, "resqml22.PolylineSetRepresentation");
    let extension = sets[0].json["ExtensionNameValue"].to_string();
    assert!(extension.contains("polygonFaults"), "{extension}");
    assert!(extension.contains("1=FAULT_X"), "{extension}");
    assert!(!extension.contains("2=UNKNOWN"), "{extension}");
    assert!(
        extension.contains("1=7") && extension.contains("2=8"),
        "{extension}"
    );
    // The polygon whose fault is `UNKNOWN` is counted though another one is named:
    // that one, plus the set's `UNKNOWN` surface.
    let said = plan
        .says
        .iter()
        .find(|n| n.key == "not-stated")
        .expect("the UNKNOWN fault is said");
    assert!(said.detail.contains("2 value(s)"), "{}", said.detail);
}

/// **What a polygon states of its own and the set does not carry is refused**: a
/// working datum that differs from the set's, and two no-data values; each names
/// the polygon's line. A `UNKNOWN` sequence number is counted, polygon by polygon.
///
/// Break it: stop comparing the polygon's datum with the set's (the datum is then
/// read and lost), or compare the no-data values only when they are equal.
#[test]
fn a_polygon_value_the_set_cannot_carry_is_refused_or_counted() {
    let base = typed(("FAULT_X", "EXCLUSIVE"), ("FAULT_Y", "EXCLUSIVE"));
    // The second polygon's datum, at characters 1-10 of its values line (`0`).
    let marker = base
        .lines()
        .enumerate()
        .filter(|(_, l)| l.starts_with("Mapping Polygon"))
        .nth(1)
        .map(|(r, _)| r + 1)
        .expect("the second polygon");
    let datum_line = marker + 1;
    let changed: String = base
        .lines()
        .enumerate()
        .map(|(rank, l)| {
            if rank + 1 == datum_line {
                format!("MSL{}", &l[3..])
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let why = plan(&bag(&changed), &choices()).expect_err("a datum the set does not state");
    assert!(
        why.contains(&format!("line {marker}")) && why.contains("MSL"),
        "{why}"
    );

    // Two different no-data values.
    let text = format!(
        "{}{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("FAULT_X", "7", 4, "-999.0", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
        polygon("FAULT_Y", "8", 5, "-888.0", "EXCLUSIVE", "FAULT", 0, &SQUARE),
    );
    let why = plan(&bag(&text), &choices()).expect_err("two no-data values");
    assert!(
        why.contains("no-data") && why.contains("-999") && why.contains("-888"),
        "{why}"
    );

    // An `UNKNOWN` sequence number among stated ones is counted (the surface is
    // stated here, so it is the only value counted).
    let text = format!(
        "{}{}{}{}",
        header(0),
        set_record("Top Surface", "Set A", "TIME"),
        polygon("FAULT_X", "7", 4, "", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
        polygon("FAULT_Y", "UNKNOWN", 5, "", "EXCLUSIVE", "FAULT", 0, &SQUARE),
    );
    let made = planned(&bag(&text), &choices());
    let said = made
        .says
        .iter()
        .find(|n| n.key == "not-stated")
        .expect("the UNKNOWN sequence is said");
    assert!(said.detail.contains("1 value(s)"), "{}", said.detail);
}

/// **What the export states is proposed, never applied silently**: the EPSG code
/// of its system for the frame, the name of its set for the title.
///
/// Break it: read the code from the datum block (6230), or stop proposing.
#[test]
fn the_system_and_the_name_are_proposed_from_the_header() {
    let registry = Registry::new();
    let operation = registry.get("fault-polygons").expect("registered");
    let slots = operation.needs(&bag(&export(0)));
    let suggested = |name: &str| {
        slots
            .iter()
            .find(|slot| slot.name == name)
            .and_then(|slot| slot.suggested.clone())
    };
    assert_eq!(suggested("sourceEpsg"), Some(json!(23031)));
    assert_eq!(suggested("title"), Some(json!("Set A")));
    assert_eq!(
        suggested("crs"),
        None,
        "no frame of the package fits: none is proposed"
    );
}

/// What is never assumed: records that state two domains, a unit that does not
/// count what the domain counts, coordinates in another unit than metres, and a
/// file that does not declare itself - each refused naming what is wrong.
///
/// Break it: pick the first domain, accept metres for a time, or skip the unit
/// of the coordinates.
#[test]
fn what_is_not_stated_or_contradicted_is_refused_by_name() {
    let mixed = format!(
        "{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "DEPTH"),
        polygon("UNKNOWN", "1", 4, "", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
    );
    let why = plan(&bag(&mixed), &choices()).expect_err("two domains");
    assert!(why.contains("DEPTH") && why.contains("TIME"), "{why}");

    // Records that disagree are refused even when the caller names a domain: a
    // word cannot be right for both (this used to be accepted, `domain` winning).
    let why = plan(&bag(&mixed), &choices().set("domain", "depth")).expect_err("two domains, one named");
    assert!(why.contains("DEPTH") && why.contains("TIME"), "{why}");

    let why = plan(&bag(&export(0)), &choices().set("zUom", "m")).expect_err("metres for a time");
    assert!(why.contains("zUom") && why.contains("time"), "{why}");

    let feet = export(0).replacen("coordinate units: meters", "coordinate units: feet", 1);
    let why = plan(&bag(&feet), &choices()).expect_err("feet");
    assert!(why.contains("metres"), "{why}");

    let why = plan(&bag("# a table\n1,2,3\n"), &choices()).expect_err("not a polygon export");
    assert!(why.contains("not an OpenWorks polygon export"), "{why}");

    // A count that does not add up is the reader's refusal, passed up with its line.
    let short = format!(
        "{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "1", 6, "", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
    );
    let why = plan(&bag(&short), &choices()).expect_err("a count that does not add up");
    assert!(why.contains("declares 6 point(s) and 4 are read"), "{why}");
}

/// A frame is not invented: an export that states no code for its system, and
/// no `crs` or `sourceEpsg` given, make a plan that is computed and **blocked**,
/// not refused and not written into a frame nobody named.
///
/// Break it: default the EPSG code to something when none is stated.
#[test]
fn without_a_frame_the_plan_is_blocked_not_guessed() {
    let text = export(0)
        .replace("epsg code       : 23031", "epsg code       :")
        .replace("_P23031_", "_");
    let plan = planned(&bag(&text), &Choices::new().set("title", "Set A"));
    assert!(plan.blocked.is_some(), "no frame was named");
    assert!(of_type(&plan, "eml23.LocalEngineeringCompoundCrs").is_empty());
}
