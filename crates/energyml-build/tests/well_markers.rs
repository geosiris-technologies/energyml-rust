//! `well-markers` - formation picks from a table and its OSDU template, written
//! as WITSML `WellboreMarker`s on their wells.
//!
//! Every input is fabricated here, in memory: invented wells and surfaces,
//! invented depths, a template written column by column, and a package that is
//! only the list of wellbores it holds. No test reads a file.
//!
//! # The fabricated file
//!
//! Two wells, four picks, in a ruled table (the legend is the three lines
//! before the first block; the first block's title is line 5, its rows are
//! lines 8 to 10, the second block's row is line 14):
//!
//! ```text
//!  8  Aster 1      Alpha Sand Top  obs 1  -          1200.50  TVD 1199.00  TVDSS -1175.00  TWT 1010.25  dip 3.5  azi 40
//!  9  Aster 1      Beta Shale Top  obs 1  NR         1300.00  (nothing else)
//! 10  Aster 1      Alpha Sand Top  obs 2  -          1250.00
//! 14  Borealis 2   Alpha Sand Top  obs 1  -          1410.00
//! ```
//!
//! `Alpha Sand Top` is crossed twice by the first well, which is what `obs`
//! counts. The column `Remark` is in the file and not in the template.
//!
//! # What would make them fail
//!
//! A role bound by the column's name, a unit assumed, a qualified pick dropped,
//! a well made when the package holds it (or not made when it does not), a
//! value without a field thrown away, a refusal that does not name its role.

use serde_json::{Value, json};

use energyml_build::operation::{Choices, Identity, Plan, When, typed};
use energyml_build::ops::well_markers::WellMarkers;
use energyml_build::osdu;
use energyml_build::pieces::{Known, Pieces, Ref, Source};

// -- the property kinds of the contract table -------------------------------------

const WELL_NAME: &str = "348c9a4d-e3e4-4beb-8456-f07a46660de1";
const MEASURED_DEPTH: &str = "c48c65d4-9680-4d10-903c-a1b2e30f66b5";
const TVD: &str = "c17d98b8-17f5-4a1b-9a1c-e95e06ea5628";
const TVDSS: &str = "8f4fbd79-87c9-4232-8934-f663e2fbf538";
const TWT: &str = "4e6ed722-eb26-4175-b743-c15b80e92b46";
const X: &str = "620cec71-5ce3-4ea5-9120-833756b427d7";
const Y: &str = "cfcfdb04-02c1-4262-b66b-459b0aab3e8e";
const PICK_QUALITY: &str = "c4b1e46b-b00c-4e7c-83a1-507fcc156704";
const DIP: &str = "df4dff81-6714-4bfc-b2d9-ef9ddb961ab1";
const DIP_AZIMUTH: &str = "ace68d4c-7400-431d-9a33-0541b8bfc4b4";

/// The file's columns, and their widths in the ruled table.
const COLUMNS: [(&str, usize); 14] = [
    ("Well name", 12),
    ("Surface name", 20),
    ("Obs#", 4),
    ("Qlf", 3),
    ("MD", 8),
    ("TVD", 8),
    ("TVDSS", 8),
    ("TWT", 8),
    ("Dip", 5),
    ("Azi", 5),
    ("Easting", 9),
    ("Northing", 9),
    ("Intrp", 5),
    ("Remark", 8),
];

type Cells = [&'static str; 14];

const A1: Cells = [
    "Aster 1",
    "Alpha Sand Top",
    "1",
    "",
    "1200.50",
    "1199.00",
    "-1175.00",
    "1010.25",
    "3.5",
    "40",
    "435410.8",
    "6474001.6",
    "STAT",
    "check",
];
const A2: Cells = [
    "Aster 1",
    "Beta Shale Top",
    "1",
    "NR",
    "1300.00",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "STAT",
    "",
];
const A3: Cells = [
    "Aster 1",
    "Alpha Sand Top",
    "2",
    "",
    "1250.00",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "STAT",
    "",
];
const B1: Cells = [
    "Borealis 2",
    "Alpha Sand Top",
    "1",
    "",
    "1410.00",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "STAT",
    "",
];

fn line_of(cells: &[&str]) -> String {
    let mut line = "  ".to_string();
    for (rank, (_, width)) in COLUMNS.iter().enumerate() {
        let text = cells.get(rank).copied().unwrap_or("");
        line.push_str(&format!("{text:<width$}", width = *width));
        if rank + 1 < COLUMNS.len() {
            line.push(' ');
        }
    }
    line
}

/// The ruled file: the legend, then one block per well.
fn file(blocks: &[(&str, Vec<Cells>)]) -> String {
    let mut lines: Vec<String> = vec![
        "# Qlf column".to_string(),
        "# NR: Not reached".to_string(),
        "# NL: Not logged".to_string(),
        String::new(),
    ];
    for (title, rows) in blocks {
        lines.push(format!("Well {title}"));
        let headers: Vec<&str> = COLUMNS.iter().map(|(name, _)| *name).collect();
        lines.push(line_of(&headers));
        let rule: Vec<String> = COLUMNS.iter().map(|(_, width)| "-".repeat(*width)).collect();
        lines.push(format!("  {}", rule.join(" ")));
        for row in rows {
            lines.push(line_of(row));
        }
        lines.push(String::new());
    }
    lines.join("\n")
}

fn standard_file() -> String {
    file(&[("Aster 1", vec![A1, A2, A3]), ("Borealis 2", vec![B1])])
}

// -- the template -----------------------------------------------------------------

fn column(name: &str, kind: Option<&str>, unit: Option<&str>) -> Value {
    let value_type = if unit.is_some() { "number" } else { "string" };
    let mut entry = json!({
        "ColumnName": name,
        "ValueType": value_type,
    });
    if let Some(kind) = kind {
        entry["PropertyType"] =
            json!({ "PropertyTypeID": format!("namespace:reference-data--PropertyType:{kind}:") });
    }
    if let Some(unit) = unit {
        entry["UnitOfMeasureID"] = json!(format!("namespace:reference-data--UnitOfMeasure:{unit}:"));
    }
    entry
}

/// The template of the file's columns but `Remark`, as a bare list.
fn columns() -> Vec<Value> {
    vec![
        column("Well name", Some(WELL_NAME), None),
        column("Surface name", None, None),
        column("Obs#", None, None),
        column("Qlf", Some(PICK_QUALITY), None),
        column("MD", Some(MEASURED_DEPTH), Some("m")),
        column("TVD", Some(TVD), Some("m")),
        column("TVDSS", Some(TVDSS), Some("m")),
        column("TWT", Some(TWT), Some("ms")),
        column("Dip", Some(DIP), Some("dega")),
        column("Azi", Some(DIP_AZIMUTH), Some("dega")),
        column("Easting", Some(X), Some("m")),
        column("Northing", Some(Y), Some("m")),
        column("Intrp", None, None),
    ]
}

fn without(mut list: Vec<Value>, name: &str) -> Vec<Value> {
    list.retain(|entry| entry["ColumnName"] != json!(name));
    list
}

fn document(name: &str, text: &str) -> Source {
    Source::Document {
        name: name.to_string(),
        content_type: None,
        bytes: text.as_bytes().to_vec(),
    }
}

fn bag(table: &str, template: &[Value]) -> Pieces {
    Pieces::empty().with("table", document("picks.dat", table)).with(
        "template",
        document("template.json", &Value::Array(template.to_vec()).to_string()),
    )
}

/// A WITSML wellbore the package holds.
fn wellbore(uuid: &str, title: &str, aliases: &[&str]) -> Source {
    Source::Object(Known {
        reference: Some(Ref::new(uuid, "witsml21.Wellbore", title)),
        json: Some(json!({
            "Citation": { "Title": title },
            "Aliases": aliases.iter().map(|a| json!({ "Identifier": a })).collect::<Vec<_>>(),
        })),
        ..Default::default()
    })
}

fn when() -> When {
    When {
        creation: "2026-12-02T00:00:00Z".to_string(),
        originator: "tests/well_markers.rs".to_string(),
    }
}

fn plan(pieces: &Pieces, choices: &Choices) -> Result<Plan, String> {
    typed(WellMarkers)
        .plan(pieces, choices, &Identity::derived(), &when())
        .map_err(|error| error.message())
}

fn planned(pieces: &Pieces) -> Plan {
    plan(pieces, &Choices::new()).unwrap_or_else(|why| panic!("{why}"))
}

fn markers(plan: &Plan) -> Vec<&Value> {
    plan.of_role("marker").map(|o| &o.json).collect()
}

fn notes<'a>(plan: &'a Plan, key: &str) -> Vec<&'a str> {
    plan.says
        .iter()
        .filter(|n| n.key == key)
        .map(|n| n.detail.as_str())
        .collect()
}

fn extension<'a>(marker: &'a Value, name: &str) -> Option<&'a Value> {
    marker["ExtensionNameValue"]
        .as_array()?
        .iter()
        .find(|e| e["Name"] == json!(name))
}

const U1: &str = "11111111-1111-4111-8111-111111111111";
const U2: &str = "22222222-2222-4222-8222-222222222222";

// -- 1: a well the package does not hold is made -------------------------------

#[test]
fn a_well_the_package_does_not_hold_is_made_minimal_and_said() {
    let plan = planned(&bag(&standard_file(), &columns()));

    // One marker per row, four of them, in the file's order.
    let found = markers(&plan);
    assert_eq!(found.len(), 4);
    assert_eq!(found[0]["Md"]["MeasuredDepth"]["_"].as_f64(), Some(1200.5));
    assert_eq!(found[0]["Md"]["MeasuredDepth"]["uom"], json!("m"));
    assert_eq!(found[3]["Md"]["MeasuredDepth"]["_"].as_f64(), Some(1410.0));

    // Two wells, two wellbores: a name and nothing else.
    let wells: Vec<_> = plan.of_role("well").collect();
    let wellbores: Vec<_> = plan.of_role("wellbore").collect();
    assert_eq!(wells.len(), 2);
    assert_eq!(wellbores.len(), 2);
    assert_eq!(wells[0].title, "Aster 1");
    assert_eq!(wellbores[1].title, "Borealis 2");
    assert_eq!(wellbores[0].json["Well"]["Uuid"], json!(wells[0].uuid));
    // The markers hang on the wellbore of their well.
    for marker in &found[..3] {
        assert_eq!(marker["Wellbore"]["Uuid"], json!(wellbores[0].uuid));
    }
    assert_eq!(found[3]["Wellbore"]["Uuid"], json!(wellbores[1].uuid));
    // Nothing is invented: no head, no datum.
    assert!(
        wells[0].json["WellSurfaceLocation"].is_null() || wells[0].json["WellSurfaceLocation"] == json!([])
    );
    assert!(wellbores[0].json["DefaultMdDatum"].is_null());

    // And it is said.
    let said = notes(&plan, "well-created");
    assert_eq!(said.len(), 1, "{:?}", plan.says);
    assert!(
        said[0].contains("Aster 1") && said[0].contains("Borealis 2"),
        "{}",
        said[0]
    );
    assert!(notes(&plan, "well-found").is_empty());
    assert_eq!(plan.dropped.len(), 0, "{:?}", plan.dropped);
}

#[test]
fn the_same_file_gives_the_same_uuids_and_a_repeated_row_is_a_second_marker() {
    let twice = file(&[("Aster 1", vec![A1, A1]), ("Borealis 2", vec![B1])]);
    let first = planned(&bag(&twice, &columns()));
    let second = planned(&bag(&twice, &columns()));
    let uuids = |plan: &Plan| plan.objects.iter().map(|o| o.uuid.clone()).collect::<Vec<_>>();
    assert_eq!(uuids(&first), uuids(&second));

    let found: Vec<_> = first.of_role("marker").collect();
    assert_eq!(found.len(), 3, "the identical row is not collapsed");
    assert_ne!(found[0].uuid, found[1].uuid);
}

// -- 2: a well found by its name ------------------------------------------------------

#[test]
fn a_well_is_found_by_its_name_case_and_spaces_ignored_and_not_made() {
    // The file says `Aster 1`; the package says `ASTER1`.
    let pieces = bag(&standard_file(), &columns()).with("knownWells", wellbore(U1, "ASTER1", &[]));
    let plan = planned(&pieces);

    let found = markers(&plan);
    assert_eq!(found.len(), 4);
    for marker in &found[..3] {
        assert_eq!(marker["Wellbore"]["Uuid"], json!(U1));
    }
    // Only the well the package does not hold is made.
    assert_eq!(plan.of_role("wellbore").count(), 1);
    assert_eq!(plan.of_role("wellbore").next().unwrap().title, "Borealis 2");
    let created = notes(&plan, "well-created");
    assert_eq!(created.len(), 1);
    assert!(
        created[0].contains("Borealis 2") && !created[0].contains("Aster"),
        "{}",
        created[0]
    );
    let held = notes(&plan, "well-found");
    assert_eq!(held.len(), 1);
    assert!(held[0].contains(U1), "{}", held[0]);
}

#[test]
fn a_well_is_found_by_an_alias_of_its_wellbore() {
    let pieces = bag(&standard_file(), &columns()).with(
        "knownWells",
        wellbore(U1, "Some Other Title", &["Borealis-2", "BOREALIS 2"]),
    );
    let plan = planned(&pieces);
    let found = markers(&plan);
    assert_eq!(found[3]["Wellbore"]["Uuid"], json!(U1));
    // Aster is not in the package.
    assert_eq!(plan.of_role("wellbore").count(), 1);
}

#[test]
fn two_wellbores_answering_to_one_well_refuse_that_well_and_name_both_and_a_choice_settles_it() {
    let pieces = bag(&standard_file(), &columns())
        .with("knownWells", wellbore(U1, "Aster 1", &[]))
        .with("knownWells 2", wellbore(U2, "Other", &["aster1"]));

    // Refused: its three picks are set aside and said, with both candidates.
    let plan = planned(&pieces);
    assert_eq!(markers(&plan).len(), 1, "only the other well is written");
    let why = plan
        .dropped
        .iter()
        .find(|d| d.why.contains("Aster 1"))
        .unwrap_or_else(|| panic!("{:?}", plan.dropped));
    assert_eq!(why.count, 3);
    assert!(why.why.contains(U1) && why.why.contains(U2), "{}", why.why);

    // The choice line: the exception.
    let choice = Choices::new().set("wells", format!("aster 1={U2}"));
    let settled = plan_with(&pieces, &choice);
    let found = markers(&settled);
    assert_eq!(found.len(), 4);
    assert_eq!(found[0]["Wellbore"]["Uuid"], json!(U2));
}

fn plan_with(pieces: &Pieces, choices: &Choices) -> Plan {
    plan(pieces, choices).unwrap_or_else(|why| panic!("{why}"))
}

#[test]
fn a_choice_that_names_no_wellbore_of_the_package_is_refused() {
    let pieces = bag(&standard_file(), &columns());
    let why = plan(&pieces, &Choices::new().set("wells", format!("Aster 1={U1}"))).unwrap_err();
    assert!(why.contains("wells") && why.contains(U1), "{why}");

    let why = plan(&pieces, &Choices::new().set("wells", "Aster 1")).unwrap_err();
    assert!(why.contains("name=uuid"), "{why}");
}

// -- 3: a well found by the id of its record ------------------------------------------

fn id_template() -> Vec<Value> {
    let mut link = column("Wellbore id", None, None);
    link["RelationshipTargetKind"] = json!("osdu:wks:master-data--Wellbore:1.0.0");
    vec![
        link,
        column("Surface name", None, None),
        column("MD", Some(MEASURED_DEPTH), Some("m")),
    ]
}

fn id_file(ids: &[&str]) -> String {
    // Wide enough for `tst:master-data--Wellbore:<uuid>:` (63 characters).
    let widths = [70usize, 16, 8];
    let line = |cells: &[&str]| {
        let mut out = "  ".to_string();
        for (rank, width) in widths.iter().enumerate() {
            out.push_str(&format!("{:<width$}", cells[rank], width = *width));
            if rank + 1 < widths.len() {
                out.push(' ');
            }
        }
        out
    };
    let rule: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
    let mut lines = vec![
        "Wellbores".to_string(),
        line(&["Wellbore id", "Surface name", "MD"]),
        format!("  {}", rule.join(" ")),
    ];
    for (rank, id) in ids.iter().enumerate() {
        let depth = format!("{}.50", 100 + rank);
        lines.push(line(&[*id, "Alpha Sand Top", depth.as_str()]));
    }
    lines.join("\n")
}

#[test]
fn a_well_is_found_by_the_record_id_its_template_declares_a_link_for() {
    let known = format!("tst:master-data--Wellbore:{U1}:");
    let stranger = "tst:master-data--Wellbore:99999999-9999-4999-8999-999999999999:";
    let pieces = bag(&id_file(&[known.as_str(), stranger]), &id_template())
        // The title says nothing: the id is what matches.
        .with("knownWells", wellbore(U1, "Not The Name In The File", &[]));
    let plan = planned(&pieces);

    let found = markers(&plan);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0]["Wellbore"]["Uuid"], json!(U1));
    // The id the package does not hold is said, and its well is made by that
    // id as a name - nothing else is known of it.
    assert_eq!(notes(&plan, "well-id-not-in-package").len(), 1);
    assert_eq!(plan.of_role("wellbore").count(), 1);
    assert_ne!(found[1]["Wellbore"]["Uuid"], json!(U1));
}

/// A template with a link to the wellbore records and the well name, and a ruled
/// table under it: `rows` are `(id, well name, surface, md)`.
fn id_and_name_template() -> Vec<Value> {
    let mut link = column("Wellbore id", None, None);
    link["RelationshipTargetKind"] = json!("osdu:wks:master-data--Wellbore:1.0.0");
    vec![
        link,
        column("Well name", Some(WELL_NAME), None),
        column("Surface name", None, None),
        column("MD", Some(MEASURED_DEPTH), Some("m")),
    ]
}

fn id_and_name_file(rows: &[(&str, &str, &str, &str)]) -> String {
    let widths = [70usize, 14, 16, 8];
    let line = |cells: [&str; 4]| {
        let mut out = "  ".to_string();
        for (rank, width) in widths.iter().enumerate() {
            out.push_str(&format!("{:<width$}", cells[rank], width = *width));
            if rank + 1 < widths.len() {
                out.push(' ');
            }
        }
        out
    };
    let rule: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
    let mut lines = vec![
        "Wellbores".to_string(),
        line(["Wellbore id", "Well name", "Surface name", "MD"]),
        format!("  {}", rule.join(" ")),
    ];
    for (id, name, surface, md) in rows {
        lines.push(line([id, name, surface, md]));
    }
    lines.join("\n")
}

fn record_id(uuid: &str) -> String {
    format!("tst:master-data--Wellbore:{uuid}:")
}

const U3: &str = "33333333-3333-4333-8333-333333333333";
const U4: &str = "44444444-4444-4444-8444-444444444444";

/// **A well some rows identify by id and some do not is refused, naming the
/// lines**: one well told by two kinds of identification cannot be told to be one
/// well or two.
///
/// Break it: drop the `identified` check in `plan` (the rows then fall into two
/// groups, and the markers of one well hang on two wellbores).
#[test]
fn a_well_identified_by_id_on_some_rows_only_is_refused_naming_the_lines() {
    let id = record_id(U1);
    let text = id_and_name_file(&[
        (id.as_str(), "Aster 1", "Alpha Sand Top", "100.50"),
        ("", "Aster 1", "Beta Shale Top", "200.50"),
    ]);
    let why = plan(&bag(&text, &id_and_name_template()), &Choices::new()).unwrap_err();
    assert!(why.contains("inconsistently"), "{why}");
    assert!(why.contains("line 4") && why.contains("line 5"), "{why}");
}

/// **Two different ids with one name are two wells.** Both ids are wellbores of
/// the package: each group keeps its own wellbore, the name does not merge them.
///
/// Break it: group the rows by name before the id.
#[test]
fn two_ids_with_one_name_stay_two_wells() {
    let (a, b) = (record_id(U1), record_id(U2));
    let text = id_and_name_file(&[
        (a.as_str(), "Aster 1", "Alpha Sand Top", "100.50"),
        (b.as_str(), "Aster 1", "Alpha Sand Top", "300.50"),
    ]);
    let pieces = bag(&text, &id_and_name_template())
        .with("knownWells", wellbore(U1, "Aster 1", &[]))
        .with("knownWells 2", wellbore(U2, "Aster 1 sidetrack", &[]));
    let plan = planned(&pieces);
    let found = markers(&plan);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0]["Wellbore"]["Uuid"], json!(U1));
    assert_eq!(found[1]["Wellbore"]["Uuid"], json!(U2));
    assert_eq!(plan.of_role("wellbore").count(), 0, "nothing is made");
}

/// **An id the package does not hold falls back on the name only when that name
/// is the well's alone.** Two unresolved ids sharing a name are both refused,
/// each naming the other; the third well, whose name is its own, is written.
///
/// Break it: let an unresolved id fall back on a shared name (both ids then land
/// on one wellbore).
#[test]
fn an_unresolved_id_does_not_fall_back_on_a_name_other_wells_share() {
    let (a, b, c) = (record_id(U1), record_id(U2), record_id(U3));
    let text = id_and_name_file(&[
        (a.as_str(), "Aster 1", "Alpha Sand Top", "100.50"),
        (b.as_str(), "Aster 1", "Alpha Sand Top", "300.50"),
        (c.as_str(), "Borealis 2", "Alpha Sand Top", "400.50"),
    ]);
    let pieces = bag(&text, &id_and_name_template()).with("knownWells", wellbore(U4, "Aster 1", &[]));
    let plan = planned(&pieces);
    assert_eq!(markers(&plan).len(), 1, "only Borealis 2 is written");
    let refused: Vec<_> = plan
        .dropped
        .iter()
        .filter(|d| d.why.contains("also borne"))
        .collect();
    assert_eq!(refused.len(), 2, "{:?}", plan.dropped);
    for one in refused {
        assert!(one.why.contains(U1) && one.why.contains(U2), "{}", one.why);
    }
    // The unshared name still falls back, and the made well is Borealis 2's.
    assert_eq!(plan.of_role("wellbore").count(), 1);
    assert_eq!(plan.of_role("wellbore").next().unwrap().title, "Borealis 2");
}

/// The wellbore `witsml-wells` writes for a RESQML wellbore interpretation: its
/// uuid derives from the interpretation's.
fn witsml_wells_uuid(interpretation: &str) -> String {
    Identity::derived()
        .uuid(
            &format!("witsml-wells:wellbore:{}", interpretation.to_ascii_lowercase()),
            0,
        )
        .expect("a derived uuid")
}

fn resqml_wellbore(uuid: &str, title: &str) -> Source {
    Source::Object(Known {
        reference: Some(Ref::new(uuid, "resqml22.WellboreInterpretation", title)),
        json: None,
        ..Default::default()
    })
}

/// **A RESQML wellbore whose WITSML wellbore the package already holds makes
/// nothing**: the markers hang on that wellbore. Without it, a wellbore is made
/// under the same uuid, and the plan says the Well above it is not
/// `witsml-wells`' own.
///
/// Break it: skip the look-up in `plan` (a second Wellbore is made under a uuid
/// the package already holds), or word the note as if the Well were shared.
#[test]
fn a_witsml_wellbore_the_package_holds_for_a_resqml_one_is_used_not_made() {
    let mut gamma = B1;
    gamma[0] = "Gamma 3";
    let text = file(&[("Gamma 3", vec![gamma])]);
    let derived = witsml_wells_uuid(U3);

    // The package holds both: nothing is made, the markers hang on the WITSML one.
    let pieces = bag(&text, &columns())
        .with("knownWells", resqml_wellbore(U3, "Gamma 3"))
        .with("knownWells 2", wellbore(&derived, "Unrelated Title", &[]));
    let plan = planned(&pieces);
    assert_eq!(plan.of_role("wellbore").count(), 0);
    assert_eq!(plan.of_role("well").count(), 0);
    assert_eq!(markers(&plan)[0]["Wellbore"]["Uuid"], json!(derived));
    assert!(notes(&plan, "well-created").is_empty());
    assert_eq!(notes(&plan, "well-found").len(), 1);

    // The package holds the RESQML one alone: a Wellbore is made under that uuid.
    let alone = planned(&bag(&text, &columns()).with("knownWells", resqml_wellbore(U3, "Gamma 3")));
    let made: Vec<_> = alone.of_role("wellbore").collect();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].uuid, derived);
    let said = notes(&alone, "well-created");
    assert_eq!(said.len(), 1);
    assert!(
        said[0].contains("not the one `witsml-wells` writes"),
        "{}",
        said[0]
    );
}

#[test]
fn the_relationship_target_kind_of_a_column_is_read_and_compared_by_its_entity() {
    let text = Value::Array(id_template()).to_string();
    let read = osdu::read(&text).expect("a template");
    assert_eq!(
        read.columns[0].relationship_target_kind.as_deref(),
        Some("osdu:wks:master-data--Wellbore:1.0.0")
    );
    assert_eq!(read.columns[1].relationship_target_kind, None);
    // Another spelling of the same entity names the same column.
    let column = read
        .for_target_kind("osdu:wks:master-data--Wellbore:")
        .expect("one")
        .expect("found");
    assert_eq!(column.name, "Wellbore id");
    assert!(
        read.for_target_kind("osdu:wks:master-data--Well:")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        osdu::kind_entity("osdu:wks:master-data--Wellbore:1.0.0"),
        Some("master-data--Wellbore")
    );
    assert_eq!(osdu::kind_entity("nothing"), None);

    // The reduced form this module writes itself carries it too.
    let reduced = json!({
        "columns": [{ "name": "Wellbore id", "relationshipTargetKind": "osdu:wks:master-data--Wellbore:" }]
    });
    let back = osdu::from_json(&reduced).expect("reduced");
    assert!(
        back.for_target_kind("osdu:wks:master-data--Wellbore:")
            .unwrap()
            .is_some()
    );

    // Two such columns are an error, not a coin toss.
    let mut twice = id_template();
    twice[1]["RelationshipTargetKind"] = json!("osdu:wks:master-data--Wellbore:");
    let both = osdu::read(&Value::Array(twice).to_string()).expect("reads");
    assert!(both.for_target_kind("osdu:wks:master-data--Wellbore:").is_err());
}

// -- 4: roles -------------------------------------------------------------------------

#[test]
fn a_required_role_no_column_fills_is_refused_naming_the_role_and_its_property_kind() {
    let why = plan(&bag(&standard_file(), &without(columns(), "MD")), &Choices::new()).unwrap_err();
    assert!(why.contains(MEASURED_DEPTH), "{why}");
    assert!(why.contains("measured depth"), "{why}");

    // Without any way to find the well: the three accepted are named.
    let why = plan(
        &bag(&standard_file(), &without(columns(), "Well name")),
        &Choices::new(),
    )
    .unwrap_err();
    assert!(why.contains("RelationshipTargetKind"), "{why}");
    assert!(why.contains(WELL_NAME), "{why}");
    assert!(why.contains("a77dfdb9-76be-4c06-b920-f25f07b54413"), "{why}");

    // Without a surface.
    let why = plan(
        &bag(&standard_file(), &without(columns(), "Surface name")),
        &Choices::new(),
    )
    .unwrap_err();
    assert!(why.contains("48a02f88-8cfe-44e5-acb3-45038443d8f7"), "{why}");
}

#[test]
fn a_column_no_role_claims_is_set_aside_and_listed_not_an_error() {
    let plan = planned(&bag(&standard_file(), &columns()));
    let aside = notes(&plan, "columns-set-aside");
    assert_eq!(aside.len(), 1, "{:?}", plan.says);
    assert!(aside[0].contains("Remark"), "{}", aside[0]);
    // The ones a role claims are not in it, and neither are the bookkeeping columns.
    for claimed in ["Obs#", "Qlf", "MD", "Intrp", "(line)", "(block)"] {
        assert!(!aside[0].contains(claimed), "{claimed} in {}", aside[0]);
    }
}

#[test]
fn an_optional_role_the_template_does_not_declare_is_absent_and_said() {
    let thin = without(without(columns(), "TVD"), "Dip");
    let plan = planned(&bag(&standard_file(), &thin));
    let absent = notes(&plan, "optional-role-absent");
    assert_eq!(absent.len(), 1);
    assert!(
        absent[0].contains("true vertical depth") && absent[0].contains("dip angle"),
        "{}",
        absent[0]
    );
    let found = markers(&plan);
    assert!(found[0]["Tvd"].is_null());
    assert!(found[0]["DipAngle"].is_null());
    // Their columns are now nobody's: set aside, said.
    assert!(notes(&plan, "columns-set-aside")[0].contains("TVD"));
}

#[test]
fn an_empty_cell_is_an_absent_value_and_counted() {
    let plan = planned(&bag(&standard_file(), &columns()));
    let found = markers(&plan);
    // The first pick states a TVD; the others do not.
    assert!(!found[0]["Tvd"].is_null());
    assert!(found[1]["Tvd"].is_null());
    let counted: Vec<&str> = notes(&plan, "value-absent");
    assert!(
        counted
            .iter()
            .any(|d| d.contains("3 of 4") && d.contains("true vertical depth")),
        "{counted:?}"
    );
}

/// **The count of absent values is over the markers written**, not over the rows
/// of the table: a row set aside never had a marker to lack a value.
///
/// Break it: count against the table's rows again (`1 of 2` here).
#[test]
fn absent_values_are_counted_against_the_markers_written() {
    let mut no_depth = A3;
    no_depth[4] = "";
    let text = file(&[("Aster 1", vec![A2, no_depth])]);
    let plan = planned(&bag(&text, &columns()));
    assert_eq!(markers(&plan).len(), 1);
    let counted = notes(&plan, "value-absent");
    assert!(
        counted
            .iter()
            .any(|d| d.contains("1 of 1") && d.contains("true vertical depth")),
        "{counted:?}"
    );
    assert!(counted.iter().all(|d| !d.contains(" of 2 ")), "{counted:?}");
}

// -- 5: where a value lands -----------------------------------------------------------

#[test]
fn a_value_a_field_carries_goes_to_the_field_and_one_no_field_carries_goes_to_an_extension() {
    let plan = planned(&bag(&standard_file(), &columns()));
    let first = markers(&plan)[0];

    // Fields of the schema.
    assert!(first["Tvd"].to_string().contains("1199"), "{}", first["Tvd"]);
    assert_eq!(first["DipAngle"]["_"].as_f64(), Some(3.5));
    assert_eq!(first["DipAngle"]["uom"], json!("dega"));
    assert_eq!(first["DipDirection"]["_"].as_f64(), Some(40.0));
    assert_eq!(first["ObservationNumber"].as_i64(), Some(1));

    // No field: an extension, named after the role, the value as the file wrote it.
    for (name, written) in [
        ("subseaVerticalDepth", "-1175.00"),
        ("twoWayTime", "1010.25"),
        ("xCoordinate", "435410.8"),
        ("yCoordinate", "6474001.6"),
        ("interpreter", "STAT"),
    ] {
        let one = extension(first, name).unwrap_or_else(|| panic!("no extension `{name}`: {first}"));
        assert!(one.to_string().contains(written), "{name}: {one}");
    }
    // The unit of the time is the template's.
    assert!(extension(first, "twoWayTime").unwrap().to_string().contains("ms"));
    // The sign of the subsea depth is kept, not interpreted - and said.
    assert!(
        extension(first, "subseaVerticalDepth")
            .unwrap()
            .to_string()
            .contains("-1175.00")
    );
    assert_eq!(notes(&plan, "tvdss-sign-unsaid").len(), 1);
    assert_eq!(notes(&plan, "dip-reference-unsaid").len(), 1);

    // The second observation of the same surface is another marker, numbered.
    let third = markers(&plan)[2];
    assert_eq!(third["ObservationNumber"].as_i64(), Some(2));
    assert!(
        third["Citation"]["Title"]
            .as_str()
            .unwrap()
            .contains("observation 2")
    );
}

// -- 6: qualified picks ----------------------------------------------------------------

#[test]
fn a_qualified_pick_is_still_a_marker_with_its_qualifier_and_the_legends_label() {
    let plan = planned(&bag(&standard_file(), &columns()));
    let found = markers(&plan);
    assert_eq!(found.len(), 4, "the `NR` pick is a marker too");

    let unreached = found[1];
    assert_eq!(unreached["MarkerQualifier"], json!("NR"));
    assert_eq!(unreached["Md"]["MeasuredDepth"]["_"].as_f64(), Some(1300.0));
    let label = extension(unreached, "pickQualifierLabel").unwrap_or_else(|| panic!("{unreached}"));
    assert!(label.to_string().contains("Not reached"), "{label}");
    // An unqualified pick has none.
    assert!(found[0]["MarkerQualifier"].is_null());
    assert!(extension(found[0], "pickQualifierLabel").is_none());

    let said = notes(&plan, "qualified");
    assert_eq!(said.len(), 1);
    assert!(
        said[0].contains("NR") && said[0].contains("Not reached"),
        "{}",
        said[0]
    );
}

#[test]
fn a_pick_with_no_measured_depth_is_set_aside_and_said_with_its_qualifier() {
    let mut no_depth = A2;
    no_depth[4] = "";
    no_depth[3] = "NL";
    let text = file(&[("Aster 1", vec![A1, no_depth])]);
    let plan = planned(&bag(&text, &columns()));
    assert_eq!(markers(&plan).len(), 1);
    assert_eq!(plan.dropped.len(), 1, "{:?}", plan.dropped);
    let dropped = &plan.dropped[0];
    assert_eq!(dropped.count, 1);
    assert!(dropped.why.contains("no measured depth"), "{}", dropped.why);
    // Where it is, and what it was.
    assert!(
        dropped.why.contains("line 9") && dropped.why.contains("NL"),
        "{}",
        dropped.why
    );
}

// -- 7: units --------------------------------------------------------------------------

#[test]
fn a_column_with_no_unit_is_refused_and_never_given_one() {
    let mut list = columns();
    for entry in list.iter_mut() {
        if entry["ColumnName"] == json!("MD") {
            entry.as_object_mut().unwrap().remove("UnitOfMeasureID");
        }
    }
    let why = plan(&bag(&standard_file(), &list), &Choices::new()).unwrap_err();
    assert!(why.contains("MD") && why.contains("unit"), "{why}");

    // The same for an optional column that is declared.
    let mut list = columns();
    for entry in list.iter_mut() {
        if entry["ColumnName"] == json!("TWT") {
            entry.as_object_mut().unwrap().remove("UnitOfMeasureID");
        }
    }
    let why = plan(&bag(&standard_file(), &list), &Choices::new()).unwrap_err();
    assert!(why.contains("TWT") && why.contains("unit"), "{why}");
}

#[test]
fn a_unit_that_is_no_length_is_refused_for_a_depth() {
    let mut list = columns();
    for entry in list.iter_mut() {
        if entry["ColumnName"] == json!("MD") {
            entry["UnitOfMeasureID"] = json!("namespace:reference-data--UnitOfMeasure:s:");
        }
    }
    let why = plan(&bag(&standard_file(), &list), &Choices::new()).unwrap_err();
    assert!(why.contains("MD"), "{why}");
}

// -- 8: refusals by the line ------------------------------------------------------------

#[test]
fn a_cell_that_is_not_a_number_is_refused_with_its_line() {
    let mut bad = A1;
    bad[4] = "12x";
    let text = file(&[("Aster 1", vec![bad])]);
    let why = plan(&bag(&text, &columns()), &Choices::new()).unwrap_err();
    assert!(why.contains("line 8") && why.contains("12x"), "{why}");
}

#[test]
fn text_outside_the_rule_is_refused_before_any_marker() {
    let mut text = standard_file();
    text.push_str("\n  stray text without a block\n");
    let why = plan(&bag(&text, &columns()), &Choices::new()).unwrap_err();
    assert!(why.contains("no ruled header") || why.contains("line"), "{why}");
}

#[test]
fn a_run_with_no_template_is_refused() {
    let pieces = Pieces::empty().with("table", document("picks.dat", &standard_file()));
    let why = plan(&pieces, &Choices::new()).unwrap_err();
    assert!(why.contains("template"), "{why}");
}

// -- 9: a delimited table ----------------------------------------------------------------

#[test]
fn a_delimited_table_is_read_like_a_ruled_one() {
    let text = "Well name,Surface name,Obs#,Qlf,MD,TVD,TVDSS,TWT,Dip,Azi,Easting,Northing,Intrp,Remark\n\
                Aster 1,Alpha Sand Top,1,,1200.50,1199.00,-1175.00,1010.25,3.5,40,435410.8,6474001.6,STAT,check\n\
                Aster 1,Beta Shale Top,1,NR,1300.00,,,,,,,,STAT,\n";
    let plan = planned(&bag(text, &columns()));
    let found = markers(&plan);
    assert_eq!(found.len(), 2);
    assert_eq!(found[1]["MarkerQualifier"], json!("NR"));
    assert_eq!(notes(&plan, "dialect-sniffed").len(), 1);
    // A delimited file has no legend: the qualifier stays, its label is not made up.
    assert!(extension(found[1], "pickQualifierLabel").is_none());
}
