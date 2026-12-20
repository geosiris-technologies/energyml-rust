//! `seismic-horizons` - several horizons of one survey, in one or several
//! OpenWorks exports, written as RESQML 2.2 grids laid on **one** survey - and
//! `seismic-horizon` / `seismic-horizons` laying a horizon on a survey the
//! package already holds.
//!
//! Every input is fabricated here, in memory. The expected values are typed
//! below from the arithmetic of the module doc, never read back from what the
//! operation computed.
//!
//! # The fabricated survey
//!
//! One numbering, inline `I` and crossline `C`, 12.5 m bins turned about 16
//! degrees (a 7-24-25 triangle, so every coordinate is a short decimal):
//!
//! ```text
//! x = 431964.0 + 12.0 (I - 100) + 3.5 (C - 20)
//! y = 6348566.0 - 3.5 (I - 100) + 12.0 (C - 20)
//! ```
//!
//! Three horizons are picked on it, each on its own box of indices:
//!
//! - `TOP_ALPHA`: inlines 100 to 103, crosslines 20 to 24 (4 x 5 nodes);
//! - `BASE_BETA`: inlines 102 to 105, crosslines 22 to 27 (4 x 6 nodes);
//! - `MID_DELTA`: inlines 101 to 102, crosslines 21 to 23 (2 x 3 nodes).
//!
//! The union of the first two is inlines 100 to 105 (6) by crosslines 20 to 27
//! (8): 48 nodes. In that grid `BASE_BETA` starts at inline rank 2 and
//! crossline rank 2, hence at the flattened node `2 * 8 + 2 = 18`. On the
//! survey of `TOP_ALPHA` alone (4 inlines by 5 crosslines) `MID_DELTA` starts
//! at inline rank 1 and crossline rank 1, hence at `1 * 5 + 1 = 6`.
//!
//! The heights of a horizon are `z0 + dz_inline (I - 100) + dz_crossline (C - 20)`
//! with the numbers of its `Spec`.

use std::ops::Range;
use std::sync::Arc;

use serde_json::{Value, json};

use energyml_build::operation::{Choices, Identity, NewObject, Numbers, Plan, Registry, When};
use energyml_build::pieces::{Known, Pieces, Ref, Source};
use energyml_core::registry::DynObject;
use energyml_core::value::Reflect;
use energyml_domain::provenance::Parameter;
use energyml_domain::{ArraySource, ObjectSource};
use energyml_geometry::geometry::Topology;
use energyml_storage::{ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ArrayValues, EpcStore};

// -- the fabricated survey ----------------------------------------------------

const ORIGIN: [f64; 2] = [431_964.0, 6_348_566.0];
const INLINE_STEP: [f64; 2] = [12.0, -3.5];
const CROSSLINE_STEP: [f64; 2] = [3.5, 12.0];
const FIRST_INLINE: i64 = 100;
const FIRST_CROSSLINE: i64 = 20;
const SYSTEM: &str = "ED50_UTM31N_P23031";
const FILE: &str = "horizons.dat";

fn when() -> When {
    When {
        creation: "2026-12-02T00:00:00Z".to_string(),
        originator: "tests/seismic_horizons.rs".to_string(),
    }
}

/// A horizon of the fabricated survey: its names, its box of indices, how far
/// its positions are moved from the survey's, and its heights.
#[derive(Clone)]
struct Spec {
    name: &'static str,
    survey: &'static str,
    inlines: Range<i64>,
    crosslines: Range<i64>,
    shift_x: f64,
    z0: f64,
    dz_inline: f64,
    dz_crossline: f64,
}

impl Spec {
    fn z(&self, inline: i64, crossline: i64) -> f64 {
        self.z0
            + self.dz_inline * (inline - FIRST_INLINE) as f64
            + self.dz_crossline * (crossline - FIRST_CROSSLINE) as f64
    }

    fn nodes(&self) -> impl Iterator<Item = (i64, i64)> + '_ {
        self.inlines
            .clone()
            .flat_map(move |inline| self.crosslines.clone().map(move |crossline| (inline, crossline)))
    }
}

fn top_alpha() -> Spec {
    Spec {
        name: "TOP_ALPHA",
        survey: "SURVEY_A",
        inlines: 100..104,
        crosslines: 20..25,
        shift_x: 0.0,
        z0: 2000.0,
        dz_inline: 10.0,
        dz_crossline: 0.5,
    }
}

fn base_beta() -> Spec {
    Spec {
        name: "BASE_BETA",
        survey: "SURVEY_A",
        inlines: 102..106,
        crosslines: 22..28,
        shift_x: 0.0,
        z0: 3000.0,
        dz_inline: 5.0,
        dz_crossline: 1.0,
    }
}

fn mid_delta() -> Spec {
    Spec {
        name: "MID_DELTA",
        survey: "SURVEY_A",
        inlines: 101..103,
        crosslines: 21..24,
        shift_x: 0.0,
        z0: 2500.0,
        dz_inline: 2.0,
        dz_crossline: 0.25,
    }
}

/// Where the survey puts a node, moved by the spec's shift.
fn xy(spec: &Spec, inline: i64, crossline: i64) -> [f64; 2] {
    let (j, i) = (
        (inline - FIRST_INLINE) as f64,
        (crossline - FIRST_CROSSLINE) as f64,
    );
    [
        ORIGIN[0] + INLINE_STEP[0] * j + CROSSLINE_STEP[0] * i + spec.shift_x,
        ORIGIN[1] + INLINE_STEP[1] * j + CROSSLINE_STEP[1] * i,
    ]
}

/// One record of an export: the three single values, then its rows.
fn record(spec: &Spec, domain: &str) -> String {
    let rows: String = spec
        .nodes()
        .map(|(inline, crossline)| {
            let [x, y] = xy(spec, inline, crossline);
            format!(
                "{:.7},{:.7},{:.7},{:.7},{:.7}\n",
                inline as f64,
                crossline as f64,
                x,
                y,
                spec.z(inline, crossline)
            )
        })
        .collect();
    format!("{}\n{}\n{domain}\n{rows}", spec.survey, spec.name)
}

/// An export in the shape of the format (see `tests/openworks.rs`): the comment
/// block, then the records one after the other.
fn export(records: &[String]) -> String {
    let records: String = records.concat();
    format!(
        "#\n\
         # Export measurment system name: Metric Standard\n\
         #\n\
         # Source cartographic system name: {SYSTEM}\n\
         # Target export data file cartographic system name: {SYSTEM}\n\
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
         {records}"
    )
}

fn time_export(specs: &[Spec]) -> String {
    export(&specs.iter().map(|spec| record(spec, "TIME")).collect::<Vec<_>>())
}

fn document(name: &str, text: &str) -> Source {
    Source::Document {
        name: name.to_string(),
        content_type: None,
        bytes: text.as_bytes().to_vec(),
    }
}

/// The files of `seismic-horizons`: the first is `files`, the others `files 2`...
fn bag(texts: &[&str]) -> Pieces {
    let mut bag = Pieces::empty();
    for (at, text) in texts.iter().enumerate() {
        let name = if at == 0 {
            "files".to_string()
        } else {
            format!("files {}", at + 1)
        };
        bag = bag.with(name, document(FILE, text));
    }
    bag
}

/// The answers of a run that **writes the surveys** (`survey` = `write`): what
/// every test below that expects a survey asks for, since the default writes none.
fn choices() -> Choices {
    Choices::new()
        .set("sourceEpsg", 23031)
        .set("zUom", "ms")
        .set("survey", "write")
}

/// The answers of a run on the defaults: no survey.
fn by_default() -> Choices {
    Choices::new().set("sourceEpsg", 23031).set("zUom", "ms")
}

fn plan_of(name: &str, pieces: &Pieces, choices: &Choices) -> Result<Plan, String> {
    Registry::new()
        .plan(name, pieces, choices, &Identity::derived(), &when())
        .map_err(|error| error.message())
}

fn planned(name: &str, pieces: &Pieces, choices: &Choices) -> Plan {
    plan_of(name, pieces, choices).unwrap_or_else(|why| panic!("{why}"))
}

fn count_of(plan: &Plan, qualified: &str) -> usize {
    plan.objects
        .iter()
        .filter(|one| one.qualified_type == qualified)
        .count()
}

fn only_role<'a>(plan: &'a Plan, role: &'a str) -> &'a NewObject {
    let found: Vec<_> = plan.of_role(role).collect();
    assert_eq!(found.len(), 1, "role `{role}`: {} object(s)", found.len());
    found[0]
}

fn says(plan: &Plan) -> Vec<&'static str> {
    plan.says.iter().map(|note| note.key).collect()
}

/// The grid titled so (a horizon's, or `<survey> - survey grid`).
fn grid_titled<'a>(plan: &'a Plan, title: &str) -> &'a NewObject {
    let found: Vec<_> = plan
        .objects
        .iter()
        .filter(|one| one.qualified_type == "resqml22.Grid2dRepresentation" && one.title == title)
        .collect();
    assert_eq!(found.len(), 1, "grid `{title}`: {} object(s)", found.len());
    found[0]
}

fn close(value: &Value, want: f64) -> bool {
    value.as_f64().is_some_and(|got| (got - want).abs() < 1e-6)
}

/// The selection a horizon's grid makes of the survey's nodes.
fn selection(grid: &NewObject) -> &Value {
    &grid.json["Geometry"]["Points"]["SupportingGeometry"]["NodeIndicesOnSupportingRepresentation"]
}

// -- reading a written horizon back --------------------------------------------

fn open() -> EpcStore {
    energyml_build::epc::open(None, "horizons.epc", Arc::new(energyml_schemas::all()))
        .expect("an empty package")
}

/// A plan applied to a package, objects only, which must be valid.
fn apply_into(plan: &Plan, store: &mut EpcStore) {
    let made = energyml_build::apply::apply_with(plan, store, &when(), false);
    assert!(
        made.invalid.is_empty(),
        "objects written against their schema: {:#?}",
        made.invalid
    );
    assert!(made.refused.is_empty(), "{:?}", made.refused);
}

/// The plan's arrays served as a store would serve them, and the package's
/// objects beside them - so the reader follows a horizon's reference to its
/// survey grid on its own.
struct Served<'a> {
    store: &'a EpcStore,
    plan: &'a Plan,
}

impl ObjectSource for Served<'_> {
    fn object(&self, uuid: &str) -> Option<Box<dyn DynObject>> {
        self.store.get_object(uuid).ok()
    }
    fn object_at(&self, uri: &str) -> Option<Box<dyn DynObject>> {
        self.store.get_object(uri).ok()
    }
}

impl ArraySource for Served<'_> {
    fn locate(&self, object: &dyn Reflect) -> Vec<ArrayLocation> {
        energyml_storage::array::locate(object)
    }
    fn metadata(&self, location: &ArrayLocation) -> energyml_domain::Result<ArrayMetadata> {
        self.read(location).map(|data| data.metadata)
    }
    fn read(&self, location: &ArrayLocation) -> energyml_domain::Result<ArrayData> {
        // By path alone: it carries the uuid of the object, so it is unique.
        let found = self
            .plan
            .datasets
            .iter()
            .find(|one| one.path == location.path_in_file);
        let Some(dataset) = found else {
            panic!("no dataset at `{}`", location.path_in_file)
        };
        let Numbers::F64(values) = &dataset.values else {
            panic!("heights are doubles")
        };
        Ok(ArrayData {
            metadata: ArrayMetadata::new(dataset.dimensions.clone(), "float64"),
            values: ArrayValues::F64(values.clone()),
        })
    }
    fn read_into(
        &self,
        _location: &ArrayLocation,
        _out: &mut ArrayBuffer<'_>,
    ) -> energyml_domain::Result<ArrayMetadata> {
        Err(energyml_domain::Error::unsupported(
            "reading into a buffer",
            "this test reads whole",
        ))
    }
}

/// The grid of a plan, read back from the package as a reader reads it, and
/// every node of it where the survey puts it, with the horizon's own height.
fn assert_read_back(store: &EpcStore, plan: &Plan, grid: &NewObject, spec: &Spec) {
    let object = store
        .get_object(&grid.uuid)
        .expect("the horizon is in the package");
    let source = Served { store, plan };
    let geometry = energyml_geometry::geometry::of(object.as_reflect(), &source).expect("the horizon reads");
    assert_eq!(geometry.patches.len(), 1);
    let patch = &geometry.patches[0];
    let (nj, ni) = (
        spec.inlines.end - spec.inlines.start,
        spec.crosslines.end - spec.crosslines.start,
    );
    let (nj, ni) = (nj as usize, ni as usize);
    assert_eq!(
        patch.topology,
        Topology::Grid {
            fastest: ni,
            slowest: nj
        },
        "{}: crossline fastest, inline slowest",
        spec.name
    );
    let points = &patch.points;
    assert_eq!(points.len(), nj * ni, "{}", spec.name);
    for (rank, (inline, crossline)) in spec.nodes().enumerate() {
        let [x, y] = xy(spec, inline, crossline);
        let want = [x, y, spec.z(inline, crossline)];
        for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
            assert!(
                (points[rank][axis] - want[axis]).abs() < 1e-6,
                "{} inline {inline} crossline {crossline} {name}: {} != {}",
                spec.name,
                points[rank][axis],
                want[axis]
            );
        }
    }
}

// -- 1 ------------------------------------------------------------------------

#[test]
fn horizons_on_different_index_boxes_share_one_survey_read_back_node_by_node() {
    let text = time_export(&[top_alpha(), base_beta()]);
    let plan = planned("seismic-horizons", &bag(&[&text]), &choices());

    // One survey, two horizons: 1 + 2 grids, and a feature and an
    // interpretation per horizon.
    for (qualified, count) in [
        ("resqml22.SeismicLatticeFeature", 1),
        ("resqml22.GenericFeatureInterpretation", 1),
        ("resqml22.Grid2dRepresentation", 3),
        ("resqml22.BoundaryFeature", 2),
        ("resqml22.HorizonInterpretation", 2),
        ("eml23.LocalEngineeringCompoundCrs", 1),
    ] {
        assert_eq!(count_of(&plan, qualified), count, "{qualified}");
    }

    // The survey grid is the union of the two boxes: 6 inlines by 8 crosslines.
    let survey = only_role(&plan, "survey-grid");
    assert_eq!(survey.json["SlowestAxisCount"], json!(6));
    assert_eq!(survey.json["FastestAxisCount"], json!(8));
    let lattice = &survey.json["Geometry"]["Points"];
    assert!(close(&lattice["Origin"]["Coordinate1"], ORIGIN[0]), "{lattice}");
    assert!(close(&lattice["Origin"]["Coordinate2"], ORIGIN[1]), "{lattice}");
    // 12.5 m bins, 5 and 7 intervals.
    assert!(
        close(&lattice["Dimension"][0]["Spacing"]["Value"], 12.5),
        "{lattice}"
    );
    assert_eq!(lattice["Dimension"][0]["Spacing"]["Count"], json!(5));
    assert!(
        close(&lattice["Dimension"][1]["Spacing"]["Value"], 12.5),
        "{lattice}"
    );
    assert_eq!(lattice["Dimension"][1]["Spacing"]["Count"], json!(7));
    // The numbers of the lines: 100 to 105 and 20 to 27.
    let feature = only_role(&plan, "survey");
    assert_eq!(feature.json["InlineLabels"]["StartValue"], json!(100));
    assert_eq!(feature.json["InlineLabels"]["Offset"][0]["Count"], json!(5));
    assert_eq!(feature.json["CrosslineLabels"]["StartValue"], json!(20));
    assert_eq!(feature.json["CrosslineLabels"]["Offset"][0]["Count"], json!(7));

    // Each horizon names that one grid, and selects its own nodes of it.
    let top = grid_titled(&plan, "TOP_ALPHA");
    let base = grid_titled(&plan, "BASE_BETA");
    for horizon in [top, base] {
        assert_eq!(
            horizon.json["Geometry"]["Points"]["SupportingGeometry"]["SupportingRepresentation"]["Uuid"],
            json!(survey.uuid),
            "{}",
            horizon.title
        );
    }
    assert_eq!(selection(top)["StartValue"], json!(0));
    assert_eq!(selection(top)["Offset"][0]["Count"], json!(3));
    assert_eq!(selection(top)["Offset"][1]["Count"], json!(4));
    // inline rank 2, crossline rank 2 of the 8 crosslines: 2 * 8 + 2.
    assert_eq!(selection(base)["StartValue"], json!(18));
    assert_eq!(selection(base)["Offset"][0]["Count"], json!(3));
    assert_eq!(selection(base)["Offset"][1]["Count"], json!(5));
    assert_eq!(selection(base)["Offset"][0]["Value"], json!(1));
    assert_eq!(selection(base)["Offset"][1]["Value"], json!(1));

    // Two arrays, the heights only: 4 x 5 and 4 x 6.
    let mut dimensions: Vec<Vec<i64>> = plan.datasets.iter().map(|d| d.dimensions.clone()).collect();
    dimensions.sort();
    assert_eq!(dimensions, vec![vec![4, 5], vec![4, 6]]);
    assert_eq!(plan.shapes.len(), 2);
    assert_ne!(plan.shapes[0].id, plan.shapes[1].id);

    // Written, then read back as a reader reads it: node by node.
    let mut store = open();
    apply_into(&plan, &mut store);
    for (spec, grid) in [(top_alpha(), top), (base_beta(), base)] {
        assert_read_back(&store, &plan, grid, &spec);
    }
}

// -- 2 ------------------------------------------------------------------------

#[test]
fn two_horizons_that_map_the_indices_differently_are_refused_naming_both() {
    // BASE_GAMMA is BASE_BETA with every easting moved 5 m: the same numbers
    // of lines on other nodes, which one survey cannot be.
    let gamma = Spec {
        name: "BASE_GAMMA",
        shift_x: 5.0,
        ..base_beta()
    };
    let text = time_export(&[top_alpha(), gamma]);
    let why = plan_of("seismic-horizons", &bag(&[&text]), &choices()).expect_err("accepted");
    assert!(why.contains("TOP_ALPHA") && why.contains("BASE_GAMMA"), "{why}");
    assert!(why.contains("5.000"), "the measured gap is named: {why}");
    assert!(why.contains("SURVEY_A"), "{why}");

    // The same file without the move is accepted: the refusal is about the gap.
    let text = time_export(&[top_alpha(), base_beta()]);
    plan_of("seismic-horizons", &bag(&[&text]), &choices()).unwrap_or_else(|why| panic!("{why}"));
}

// -- 3 ------------------------------------------------------------------------

#[test]
fn two_surveys_are_never_merged_even_when_their_numbers_of_lines_agree() {
    // The same numbers of lines, the same horizon name, on another survey whose
    // nodes are 1000 m to the east: two names, two surveys, no refusal.
    let other = Spec {
        survey: "SURVEY_B",
        shift_x: 1000.0,
        ..top_alpha()
    };
    let text = time_export(&[top_alpha(), other]);
    let plan = planned("seismic-horizons", &bag(&[&text]), &choices());
    assert_eq!(count_of(&plan, "resqml22.SeismicLatticeFeature"), 2);
    // Two survey grids and two horizons.
    assert_eq!(count_of(&plan, "resqml22.Grid2dRepresentation"), 4);
    let titles: Vec<&str> = plan.of_role("survey").map(|one| one.title.as_str()).collect();
    assert_eq!(titles, vec!["SURVEY_A - survey", "SURVEY_B - survey"]);
    let grids: Vec<&NewObject> = plan.of_role("survey-grid").collect();
    assert_eq!(grids.len(), 2);
    let east = |grid: &NewObject| {
        grid.json["Geometry"]["Points"]["Origin"]["Coordinate1"]
            .as_f64()
            .unwrap()
    };
    assert!((east(grids[1]) - east(grids[0]) - 1000.0).abs() < 1e-6);
    assert!(!says(&plan).contains(&"record-repeated"), "{:?}", says(&plan));
}

// -- 4 ------------------------------------------------------------------------

#[test]
fn a_horizon_seen_twice_with_the_same_rows_is_written_once_and_said() {
    // Twice in one file, and once more in a second file.
    let text = time_export(&[top_alpha(), top_alpha()]);
    let again = time_export(&[top_alpha()]);
    let plan = planned("seismic-horizons", &bag(&[&text, &again]), &choices());
    // The survey grid and one horizon.
    assert_eq!(count_of(&plan, "resqml22.Grid2dRepresentation"), 2);
    assert_eq!(count_of(&plan, "resqml22.BoundaryFeature"), 1);
    assert_eq!(plan.datasets.len(), 1);
    let repeated = plan
        .says
        .iter()
        .filter(|note| note.key == "record-repeated")
        .count();
    assert_eq!(repeated, 2, "{:?}", says(&plan));
}

/// A repeated record is compared on its domain and unit before it is dropped: the
/// same rows stated as a depth the second time are not "the same horizon seen
/// again", and dropping them would drop that statement unsaid.
///
/// Break it: drop the repeat before resolving its domain and unit (the file is
/// then accepted and the DEPTH statement is lost).
#[test]
fn a_repeat_that_states_another_domain_is_refused_not_dropped() {
    let text = export(&[record(&top_alpha(), "TIME"), record(&top_alpha(), "DEPTH")]);
    let why = plan_of("seismic-horizons", &bag(&[&text]), &choices()).expect_err("accepted");
    assert!(why.contains("TOP_ALPHA"), "{why}");
    assert!(why.to_lowercase().contains("depth"), "{why}");
}

#[test]
fn a_horizon_seen_twice_with_other_rows_is_refused_naming_both_places() {
    let changed = Spec {
        z0: 2001.0,
        ..top_alpha()
    };
    let text = time_export(&[top_alpha(), changed]);
    let why = plan_of("seismic-horizons", &bag(&[&text]), &choices()).expect_err("accepted");
    assert!(why.contains("TOP_ALPHA"), "{why}");
    assert!(why.contains("different rows"), "{why}");
    // Both places: the file and a line, twice.
    assert!(
        why.matches(FILE).count() >= 2 && why.matches("line ").count() >= 2,
        "{why}"
    );
}

// -- 5 ------------------------------------------------------------------------

#[test]
fn a_depth_record_among_time_records_is_refused_naming_it() {
    // z is in `ms` for the run: a record that states DEPTH cannot be read in it,
    // and the frame counts one quantity in one unit.
    let text = export(&[record(&top_alpha(), "TIME"), record(&base_beta(), "DEPTH")]);
    let why = plan_of("seismic-horizons", &bag(&[&text]), &choices()).expect_err("accepted");
    assert!(
        why.contains("BASE_BETA") && why.to_lowercase().contains("depth"),
        "{why}"
    );
}

// -- 6 ------------------------------------------------------------------------

/// A package that already holds the survey of `TOP_ALPHA`: the objects the
/// `seismic-horizon` operation wrote for it, given back as the objects of a
/// package are (a reference and the object whole).
fn package_with_survey() -> (Plan, Vec<Known>) {
    let text = time_export(&[top_alpha()]);
    let pieces = Pieces::empty().with("file", document(FILE, &text));
    let plan = planned("seismic-horizon", &pieces, &choices());
    let known = ["survey", "survey-interpretation", "survey-grid"]
        .into_iter()
        .flat_map(|role| plan.of_role(role))
        .map(|object| Known {
            reference: Some(Ref::new(
                object.uuid.clone(),
                object.qualified_type.clone(),
                object.title.clone(),
            )),
            json: Some(object.json.clone()),
            ..Default::default()
        })
        .collect();
    (plan, known)
}

/// The bag with the package's objects in the slot `existing` takes them from.
fn with_package(bag: Pieces, known: &[Known]) -> Pieces {
    known.iter().enumerate().fold(bag, |bag, (at, one)| {
        let name = if at == 0 {
            "existing".to_string()
        } else {
            format!("existing {}", at + 1)
        };
        bag.with(name, Source::Object(one.clone()))
    })
}

/// The frame is the survey's, so no `sourceEpsg`; the survey is looked for by
/// title, which is the `write` mode.
fn ms_only() -> Choices {
    Choices::new().set("zUom", "ms").set("survey", "write")
}

#[test]
fn a_survey_of_the_package_is_reused_and_no_survey_object_is_written() {
    let (first, known) = package_with_survey();
    assert_eq!(known.len(), 3);
    let text = time_export(&[mid_delta()]);
    // No `sourceEpsg`, no `crs`: the frame is the survey's.
    let plan = planned(
        "seismic-horizons",
        &with_package(bag(&[&text]), &known),
        &ms_only(),
    );

    assert!(
        plan.blocked.is_none(),
        "{:?}",
        plan.blocked.as_ref().map(|e| e.message())
    );
    assert_eq!(count_of(&plan, "resqml22.SeismicLatticeFeature"), 0);
    assert_eq!(count_of(&plan, "resqml22.GenericFeatureInterpretation"), 0);
    // The horizon only: no survey grid, no frame object.
    assert_eq!(count_of(&plan, "resqml22.Grid2dRepresentation"), 1);
    assert_eq!(count_of(&plan, "eml23.LocalEngineeringCompoundCrs"), 0);
    assert!(says(&plan).contains(&"survey-reused"), "{:?}", says(&plan));

    let horizon = grid_titled(&plan, "MID_DELTA");
    let survey_grid = only_role(&first, "survey-grid");
    assert_eq!(
        horizon.json["Geometry"]["Points"]["SupportingGeometry"]["SupportingRepresentation"]["Uuid"],
        json!(survey_grid.uuid)
    );
    assert_eq!(
        horizon.json["Geometry"]["LocalCrs"]["Uuid"],
        json!(only_role(&first, "crs").uuid)
    );
    // inline rank 1, crossline rank 1 of the survey's 5 crosslines: 1 * 5 + 1.
    assert_eq!(selection(horizon)["StartValue"], json!(6));
    assert_eq!(selection(horizon)["Offset"][0]["Count"], json!(1));
    assert_eq!(selection(horizon)["Offset"][1]["Count"], json!(2));

    // On the package that holds the survey, the horizon reads back node by node.
    let mut store = open();
    apply_into(&first, &mut store);
    apply_into(&plan, &mut store);
    assert_read_back(&store, &plan, horizon, &mid_delta());
}

#[test]
fn seismic_horizon_reuses_a_survey_of_the_package_too() {
    let (_, known) = package_with_survey();
    let text = time_export(&[mid_delta()]);
    let pieces = with_package(Pieces::empty().with("file", document(FILE, &text)), &known);
    let plan = planned("seismic-horizon", &pieces, &ms_only());
    assert_eq!(count_of(&plan, "resqml22.SeismicLatticeFeature"), 0);
    assert_eq!(count_of(&plan, "resqml22.Grid2dRepresentation"), 1);
    assert_eq!(
        selection(only_role(&plan, "representation"))["StartValue"],
        json!(6)
    );
    assert!(says(&plan).contains(&"survey-reused"), "{:?}", says(&plan));
}

#[test]
fn a_horizon_that_overflows_the_survey_of_the_package_is_refused_naming_the_extents() {
    let (_, known) = package_with_survey();
    // BASE_BETA runs to inline 105 and crossline 27; the survey stops at 103 and 24.
    let text = time_export(&[base_beta()]);
    let why = plan_of(
        "seismic-horizons",
        &with_package(bag(&[&text]), &known),
        &ms_only(),
    )
    .expect_err("accepted");
    assert!(why.contains("BASE_BETA") && why.contains("SURVEY_A"), "{why}");
    assert!(why.contains("105") && why.contains("103"), "both extents: {why}");

    // The single operation says the same.
    let pieces = with_package(Pieces::empty().with("file", document(FILE, &text)), &known);
    let why = plan_of("seismic-horizon", &pieces, &ms_only()).expect_err("accepted");
    assert!(why.contains("105") && why.contains("103"), "{why}");
}

#[test]
fn a_survey_of_the_package_that_maps_the_indices_elsewhere_is_not_reused() {
    let (_, known) = package_with_survey();
    let moved = Spec {
        shift_x: 5.0,
        ..mid_delta()
    };
    let text = time_export(&[moved]);
    let why = plan_of(
        "seismic-horizons",
        &with_package(bag(&[&text]), &known),
        &ms_only(),
    )
    .expect_err("accepted");
    assert!(why.contains("5.000") && why.contains("SURVEY_A"), "{why}");
}

// -- 7 ------------------------------------------------------------------------
// The defaults: no survey is written. Each horizon carries its own quadrillage,
// or is laid on a survey grid the caller designates.

const GRID_UUID: &str = "0b4f0000-0000-4000-8000-0000000000d1";
const GRID_CRS: &str = "0b4f0000-0000-4000-8000-0000000000d2";

/// Whether a `Point3d` JSON value is the point `(x, y, 0)`.
fn is_point(value: &Value, x: f64, y: f64) -> bool {
    [(1, x), (2, y), (3, 0.0)]
        .into_iter()
        .all(|(axis, want)| close(&value[format!("Coordinate{axis}").as_str()], want))
}

/// The lattice a horizon's grid states: the `SupportingGeometry` of its
/// `Point3dZValueArray` (RESQML 2.2 `Geometry.xsd`, `Point3dZValueArray`, lines
/// 460-482; `Point3dLatticeArray`, line 379).
fn own_lattice(grid: &NewObject) -> &Value {
    let points = &grid.json["Geometry"]["Points"];
    assert!(
        points["$type"].as_str().unwrap().ends_with("Point3dZValueArray"),
        "{points}"
    );
    let support = &points["SupportingGeometry"];
    assert!(
        support["$type"]
            .as_str()
            .unwrap()
            .ends_with("Point3dLatticeArray"),
        "{support}"
    );
    support
}

/// **The default**: two horizons of one survey write no survey, and each grid
/// states its own origin and its own counts, typed from the geometry.
///
/// `TOP_ALPHA` starts at the node (inline 100, crossline 20), `ORIGIN`, over 4 x
/// 5 nodes (3 and 4 intervals). `BASE_BETA` starts at the node (inline 102,
/// crossline 22): `ORIGIN + 2 * (12.0, -3.5) + 2 * (3.5, 12.0)` is
/// `(431995.0, 6348583.0)`, over 4 x 6 nodes (3 and 5 intervals). Both are read
/// back through the real reader, node by node.
///
/// Break it: write the survey by default (feature, interpretation and survey
/// grid come back), write the union's origin for every horizon, or give a
/// horizon the counts of the other.
#[test]
fn by_default_each_horizon_carries_its_own_quadrillage_and_no_survey_is_written() {
    let text = time_export(&[top_alpha(), base_beta()]);
    let plan = planned("seismic-horizons", &bag(&[&text]), &by_default());

    for (qualified, count) in [
        ("resqml22.SeismicLatticeFeature", 0),
        ("resqml22.GenericFeatureInterpretation", 0),
        ("resqml22.Grid2dRepresentation", 2),
        ("resqml22.BoundaryFeature", 2),
        ("resqml22.HorizonInterpretation", 2),
        ("eml23.LocalEngineeringCompoundCrs", 1),
    ] {
        assert_eq!(count_of(&plan, qualified), count, "{qualified}");
    }
    for role in ["survey", "survey-interpretation", "survey-grid"] {
        assert_eq!(plan.of_role(role).count(), 0, "role `{role}`");
    }
    let top = grid_titled(&plan, "TOP_ALPHA");
    let base = grid_titled(&plan, "BASE_BETA");
    for (grid, origin, counts) in [(top, ORIGIN, [3, 4]), (base, [431_995.0, 6_348_583.0], [3, 5])] {
        let lattice = own_lattice(grid);
        assert!(is_point(&lattice["Origin"], origin[0], origin[1]), "{lattice}");
        for (axis, count) in counts.into_iter().enumerate() {
            let dimension = &lattice["Dimension"][axis];
            assert!(close(&dimension["Spacing"]["Value"], 12.5), "{dimension}");
            assert_eq!(
                dimension["Spacing"]["Count"],
                json!(count),
                "{} {dimension}",
                grid.title
            );
        }
    }
    assert!(
        !plan
            .activity
            .parameters
            .iter()
            .any(|p| matches!(p, Parameter::Object { title, .. } if title == "input")),
        "{:?}",
        plan.activity.parameters
    );

    let mut store = open();
    apply_into(&plan, &mut store);
    for (spec, grid) in [(top_alpha(), top), (base_beta(), base)] {
        assert_read_back(&store, &plan, grid, &spec);
    }
}

/// A survey grid as a package holds it: 6 inlines by 8 crosslines from `ORIGIN`,
/// the union of the boxes of `TOP_ALPHA` and `BASE_BETA`, written by hand here.
fn survey_grid_known(origin: [f64; 2]) -> Known {
    let dimension = |direction: [f64; 2], nodes: usize| {
        json!({
            "$type": "resqml22.Point3dLatticeDimension",
            "Direction": {
                "$type": "resqml22.Point3d",
                "Coordinate1": direction[0],
                "Coordinate2": direction[1],
                "Coordinate3": 0.0,
            },
            "Spacing": {
                "$type": "eml23.FloatingPointConstantArray",
                "Value": 12.5,
                "Count": nodes - 1,
            },
        })
    };
    let object = json!({
        "$type": "resqml22.Grid2dRepresentation",
        "uuid": GRID_UUID,
        "SlowestAxisCount": 6,
        "FastestAxisCount": 8,
        "Geometry": {
            "$type": "resqml22.PointGeometry",
            "LocalCrs": {
                "$type": "eml23.DataObjectReference",
                "Uuid": GRID_CRS,
                "QualifiedType": "eml23.LocalEngineeringCompoundCrs",
                "Title": "survey frame",
            },
            "Points": {
                "$type": "resqml22.Point3dLatticeArray",
                "Origin": {
                    "$type": "resqml22.Point3d",
                    "Coordinate1": origin[0],
                    "Coordinate2": origin[1],
                    "Coordinate3": 0.0,
                },
                "Dimension": [dimension([0.96, -0.28], 6), dimension([0.28, 0.96], 8)],
            },
        },
    });
    Known {
        reference: Some(Ref::new(
            GRID_UUID,
            "resqml22.Grid2dRepresentation",
            "ST0202 grid",
        )),
        json: Some(object),
        ..Default::default()
    }
}

/// Every horizon is laid on the grid designated, each at its own place, in the
/// grid's frame, with nothing created and the grid recorded once as an input.
///
/// The starts are typed from the geometry: `TOP_ALPHA` takes the grid's node
/// (0, 0) so `StartValue` is 0; `BASE_BETA` the node (2, 2) of 6 x 8, so
/// `2 * 8 + 2 = 18` (`NodeIndicesOnSupportingRepresentation`).
///
/// Break it: create the survey objects anyway, give both horizons the same
/// start, drop the `input` parameter, or record it once per horizon.
#[test]
fn a_designated_survey_grid_takes_every_horizon_and_is_recorded_once_as_an_input() {
    let text = time_export(&[top_alpha(), base_beta()]);
    let pieces = bag(&[&text]).with("surveyGrid", Source::Object(survey_grid_known(ORIGIN)));
    let plan = planned("seismic-horizons", &pieces, &ms_only_by_default());

    for (qualified, count) in [
        ("resqml22.SeismicLatticeFeature", 0),
        ("resqml22.GenericFeatureInterpretation", 0),
        ("resqml22.Grid2dRepresentation", 2),
        ("eml23.LocalEngineeringCompoundCrs", 0),
    ] {
        assert_eq!(count_of(&plan, qualified), count, "{qualified}");
    }
    let top = grid_titled(&plan, "TOP_ALPHA");
    let base = grid_titled(&plan, "BASE_BETA");
    for horizon in [top, base] {
        let support = &horizon.json["Geometry"]["Points"]["SupportingGeometry"];
        assert!(
            support["$type"]
                .as_str()
                .unwrap()
                .ends_with("Point3dFromRepresentationLatticeArray"),
            "{support}"
        );
        assert_eq!(support["SupportingRepresentation"]["Uuid"], json!(GRID_UUID));
        assert_eq!(horizon.json["Geometry"]["LocalCrs"]["Uuid"], json!(GRID_CRS));
    }
    assert_eq!(selection(top)["StartValue"], json!(0));
    assert_eq!(selection(base)["StartValue"], json!(18));
    let inputs: Vec<&str> = plan
        .activity
        .parameters
        .iter()
        .filter_map(|p| match p {
            Parameter::Object { title, reference } if title == "input" => reference["Uuid"].as_str(),
            _ => None,
        })
        .collect();
    assert_eq!(inputs, vec![GRID_UUID]);
}

/// The answers of a run with no frame to create (the grid's is taken) and the
/// defaults for the survey.
fn ms_only_by_default() -> Choices {
    Choices::new().set("zUom", "ms")
}

/// A horizon that does not fall on the designated grid is refused naming it, and
/// a designation with `survey` = `write` is refused: a horizon is laid on one
/// survey or the other.
///
/// Break it: skip the match against the grid (the shifted grid is accepted), or
/// let both through.
#[test]
fn a_designated_grid_is_refused_when_a_horizon_does_not_fit_or_when_a_survey_is_written() {
    let text = time_export(&[top_alpha(), base_beta()]);
    let given = |known: Known| bag(&[&text]).with("surveyGrid", Source::Object(known));

    let why = plan_of(
        "seismic-horizons",
        &given(survey_grid_known([ORIGIN[0] + 5.0, ORIGIN[1]])),
        &ms_only_by_default(),
    )
    .expect_err("accepted");
    assert!(
        why.contains("surveyGrid") && why.contains("TOP_ALPHA") && why.contains("5.000"),
        "{why}"
    );

    let why = plan_of(
        "seismic-horizons",
        &given(survey_grid_known(ORIGIN)),
        &ms_only_by_default().set("survey", "write"),
    )
    .expect_err("accepted");
    assert!(why.contains("surveyGrid") && why.contains("write"), "{why}");
}

/// `surveyTitle` names a survey, and none is written by default: it is said to
/// have no effect.
///
/// Break it: drop the note, or let the title write a survey.
#[test]
fn survey_title_has_no_effect_without_the_write_mode_and_is_said() {
    let text = time_export(&[top_alpha()]);
    let plan = planned(
        "seismic-horizons",
        &bag(&[&text]),
        &by_default().set("surveyTitle", "MY SURVEY"),
    );
    assert!(says(&plan).contains(&"survey-title-unused"), "{:?}", says(&plan));
    assert_eq!(plan.of_role("survey").count(), 0);
}
