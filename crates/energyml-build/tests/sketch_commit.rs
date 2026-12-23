//! `sketch-commit` - an interpretation sketch written as RESQML 2.2 objects.
//!
//! Every input is fabricated here. The expected values are typed below from the
//! formulas, never read back from what the operation computed.
//!
//! # The fabricated survey
//!
//! Inlines 2000 to 2078 by 2 (40), crosslines 500 to 595 by 5 (20), 25 m bins
//! turned (a 3-4-5 triangle, so every coordinate is whole):
//!
//! ```text
//! x = 10000 + 20 i - 15 q      i = (inline - 2000) / 2
//! y = 50000 + 15 i + 20 q      q = (crossline - 500) / 5
//! ```
//!
//! The horizon is `t(i, q) = 400 + 2 i + 0.25 q` ms. The forms of the
//! assertions are the specification's: RESQML TRG 2.2 §3.20 p. 44 (a grid of z
//! values over a lattice), §6.32 p. 200 (the conformity of a horizon), §11.8
//! p. 277 and §11.20 p. 289 (the roles of a line and of a surface), common TRG
//! 2.3 §3.10 p. 49 (a parameter and its template).

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Value, json};

use energyml_build::apply::{Made, apply_with};
use energyml_build::operation::{Choices, Identity, NewObject, Numbers, Plan, Refusal, Registry, When};
use energyml_build::ops::sketch_commit::{
    ASSUMED_FIELD, NUMBERING, SAMPLED_FIELD, TWO_VALUES, UNDECLARED_FRAME,
};
use energyml_build::pieces::{Pieces, Source};
use energyml_build::sketch;
use energyml_core::registry::DynObject;
use energyml_core::value::Reflect;
use energyml_domain::{ArraySource, ObjectSource};
use energyml_geometry::geometry::Topology;
use energyml_storage::{ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ArrayValues, EpcStore};

const SKETCH: &str = "0d5b2c1e-7a43-4f0e-9b1d-3c8a6f2e5d10";
const FAR: f64 = 1e-6;

fn when() -> When {
    When {
        creation: "2026-12-23T00:00:00Z".to_string(),
        originator: "tests/sketch_commit.rs".to_string(),
    }
}

/// The horizon, by the ranks of a trace.
fn t(i: i64, q: i64) -> f64 {
    400.0 + 2.0 * i as f64 + 0.25 * q as f64
}

/// Where a trace is.
fn xy(i: f64, q: f64) -> [f64; 2] {
    [10000.0 + 20.0 * i - 15.0 * q, 50000.0 + 15.0 * i + 20.0 * q]
}

/// The horizon picked on the crossline of rank `q`, on the inlines of these ranks.
fn on_crossline(q: i64, ranks: &[i64], how: char, by: &str) -> Value {
    json!({
        "section": { "crossline": 500 + 5 * q },
        "along": ranks.iter().map(|i| 2000 + 2 * i).collect::<Vec<_>>(),
        "z": ranks.iter().map(|i| t(*i, q)).collect::<Vec<_>>(),
        "how": how.to_string().repeat(ranks.len()),
        "by": by,
    })
}

/// The horizon picked on the inline of rank `i`, on the crosslines of these ranks.
fn on_inline(i: i64, ranks: &[i64], shift: f64, how: char) -> Value {
    json!({
        "section": { "inline": 2000 + 2 * i },
        "along": ranks.iter().map(|q| 500 + 5 * q).collect::<Vec<_>>(),
        "z": ranks.iter().map(|q| t(i, *q) + shift).collect::<Vec<_>>(),
        "how": how.to_string().repeat(ranks.len()),
    })
}

/// A sketch of the survey: horizons and faults as given.
fn sketch_of(horizons: Value, faults: Value) -> Value {
    json!({
        "format": "interpretation-sketch", "version": 1,
        "uuid": SKETCH,
        "dataset": { "name": "survey-a.sgy", "bytes": 1234 },
        "vertical": { "domain": "time", "uom": "ms", "source": "read" },
        "lattice": {
            "inline": { "first": 2000, "step": 2, "count": 40 },
            "crossline": { "first": 500, "step": 5, "count": 20 },
            "origin": [10000.0, 50000.0], "inlineStep": [20.0, 15.0], "crosslineStep": [-15.0, 20.0],
            "source": "declared"
        },
        "epsg": { "code": 23031, "source": "declared" },
        "horizons": horizons,
        "faults": faults,
    })
}

/// One horizon with these roles and these runs.
fn horizon(roles: Value, runs: Value) -> Value {
    json!([{ "key": "1", "title": "H1", "roles": roles, "runs": runs }])
}

/// The crosslines of rank 0, 4 and 8, each with a gap: the traces picked are
/// told by [`picked`].
fn three_sections() -> Value {
    let runs: Vec<Value> = [0i64, 4, 8]
        .into_iter()
        .map(|q| {
            let ranks: Vec<i64> = (0..40).filter(|i| picked(*i, q)).collect();
            on_crossline(q, &ranks, 's', "person")
        })
        .collect();
    json!(runs)
}

/// Whether a trace of [`three_sections`] is picked: not those of rank 10 to 14
/// on the crossline of rank 4, nor the first six of the crossline of rank 8.
fn picked(i: i64, q: i64) -> bool {
    match q {
        0 => true,
        4 => !(10..15).contains(&i),
        8 => i >= 6,
        _ => false,
    }
}

fn bag(sketch: &Value) -> Pieces {
    Pieces::empty().with(
        "sketch",
        Source::Document {
            name: "picks.json".to_string(),
            content_type: None,
            bytes: sketch.to_string().into_bytes(),
        },
    )
}

/// The bag, with what the package holds of the types the operation reads whole.
fn bag_in(sketch: &Value, store: &EpcStore) -> Pieces {
    let registry = Registry::new();
    let takes = registry.get("sketch-commit").expect("registered").takes();
    energyml_build::read::every(store, &takes, bag(sketch), energyml_geometry::Placement::Local)
        .expect("the package reads")
}

fn plan_of(pieces: &Pieces, choices: &Choices) -> Result<Plan, Refusal> {
    Registry::new()
        .plan("sketch-commit", pieces, choices, &Identity::derived(), &when())
        .map_err(|error| error.refusals()[0].clone())
}

fn planned(sketch: &Value) -> Plan {
    plan_of(&bag(sketch), &Choices::new()).unwrap_or_else(|why| panic!("{why}"))
}

fn open() -> EpcStore {
    energyml_build::epc::open(None, "sketch.epc", Arc::new(energyml_schemas::all()))
        .expect("an empty package")
}

/// The objects of a plan put in a package: all of them, each valid.
fn applied(plan: &Plan, store: &mut EpcStore) -> Made {
    let made = apply_with(plan, store, &when(), false);
    assert!(made.refused.is_empty(), "{:?}", made.refused);
    assert!(made.invalid.is_empty(), "{:#?}", made.invalid);
    made
}

fn titled<'a>(plan: &'a Plan, role: &str, title: &str) -> &'a NewObject {
    let found: Vec<_> = plan
        .objects
        .iter()
        .filter(|one| one.role == role && one.title == title)
        .collect();
    assert_eq!(found.len(), 1, "`{title}` ({role}): {} object(s)", found.len());
    found[0]
}

fn says(plan: &Plan) -> BTreeSet<&'static str> {
    plan.says.iter().map(|note| note.key).collect()
}

/// The arrays of a plan served as a store would, and the objects of the package.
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
        let dataset = self
            .plan
            .datasets
            .iter()
            .find(|one| one.path == location.path_in_file)
            .unwrap_or_else(|| panic!("no dataset at `{}`", location.path_in_file));
        let (kind, values) = match &dataset.values {
            Numbers::F64(values) => ("float64", ArrayValues::F64(values.clone())),
            Numbers::I64(values) => ("int64", ArrayValues::I64(values.clone())),
        };
        Ok(ArrayData {
            metadata: ArrayMetadata::new(dataset.dimensions.clone(), kind),
            values,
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

/// The nodes of a representation of the package, read by the library's reader.
fn nodes_of(store: &EpcStore, plan: &Plan, object: &NewObject) -> (Topology, Vec<[f64; 3]>) {
    let held = store
        .get_object(&object.uuid)
        .expect("the object is in the package");
    let source = Served { store, plan };
    let geometry = energyml_geometry::geometry::of(held.as_reflect(), &source).expect("it reads");
    assert_eq!(geometry.patches.len(), 1);
    (
        geometry.patches[0].topology.clone(),
        geometry.patches[0].points.clone(),
    )
}

/// The codes of the provenance of a representation, one per node.
fn provenance_of<'a>(plan: &'a Plan, title: &str) -> &'a [i64] {
    let property = titled(plan, "provenance", &format!("{title} - provenance"));
    let path = property.json["ValuesForPatch"][0]["Values"].to_string();
    let dataset = plan
        .datasets
        .iter()
        .find(|one| path.contains(&one.path))
        .expect("its array");
    match &dataset.values {
        Numbers::I64(codes) => codes,
        Numbers::F64(_) => panic!("codes are whole"),
    }
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < FAR)
}

// -- horizons -----------------------------------------------------------------

/// Three crosslines of rank 0, 4 and 8 are a grid of every fourth crossline;
/// each trace picked has its value back, and one nobody picked has none.
///
/// Break it: fill `z` with `0.0` instead of `f64::NAN` in `Writing::lattice`.
#[test]
fn a_horizon_reads_back_trace_by_trace_with_its_holes() {
    let sketch = sketch_of(horizon(json!([]), three_sections()), json!([]));
    let plan = planned(&sketch);
    let mut store = open();
    applied(&plan, &mut store);
    let grid = titled(&plan, "representation", "H1");
    assert_eq!(grid.json["SurfaceRole"], "pick");
    // The document says the width the array is written with.
    // Break it: leave `ArrayFloatingPointType` out in `seismic_writer`, whose default is 32 bits.
    assert_eq!(
        grid.json["Geometry"]["Points"]["ZValues"]["ArrayFloatingPointType"],
        "arrayOfDouble64LE"
    );
    let (topology, points) = nodes_of(&store, &plan, grid);
    assert_eq!(
        topology,
        Topology::Grid {
            fastest: 3,
            slowest: 40
        }
    );
    let mut holes = 0;
    for i in 0..40i64 {
        for (column, q) in [0i64, 4, 8].into_iter().enumerate() {
            let [x, y, z] = points[i as usize * 3 + column];
            let [wx, wy] = xy(i as f64, q as f64);
            assert!((x - wx).abs() < FAR && (y - wy).abs() < FAR, "trace {i}, {q}");
            if picked(i, q) {
                assert!((z - t(i, q)).abs() < FAR, "trace {i}, {q}: {z}");
            } else {
                assert!(z.is_nan(), "trace {i}, {q} was not picked and has {z}");
                holes += 1;
            }
        }
    }
    assert_eq!(holes, 11, "5 traces of one section and 6 of another");
}

/// The numbers of the lines are kept without a survey: extensions of the grid.
///
/// Break it: write `lattice.inline.count as i64` in the place of `increment` in
/// `numbering`.
#[test]
fn the_numbers_of_the_lines_are_kept_and_no_survey_is_written() {
    let plan = planned(&sketch_of(horizon(json!([]), three_sections()), json!([])));
    let grid = titled(&plan, "representation", "H1");
    let kept: Vec<(String, String)> = grid.json["ExtensionNameValue"]
        .as_array()
        .expect("extensions")
        .iter()
        .map(|one| {
            // The text of a measure is the key `_` of the encoding.
            let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
            (word(&one["Name"]), word(&one["Value"]["_"]))
        })
        .collect();
    let wanted: Vec<(String, String)> = NUMBERING
        .iter()
        .zip(["2000", "2", "500", "20"])
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    assert_eq!(
        kept, wanted,
        "every fourth crossline: 20 numbers from one to the next"
    );
    assert!(
        !plan
            .objects
            .iter()
            .any(|one| one.qualified_type.contains("SeismicLattice")),
        "nobody asked for a survey"
    );
}

/// One limit picked for two units is two horizons, two objects each, of one
/// geometry.
///
/// Break it: `take(1)` on the roles in `Horizon::written`.
#[test]
fn a_joined_limit_is_two_horizons_of_one_geometry() {
    let roles = json!([{ "unit": "U2", "side": "top" }, { "unit": "U3", "side": "bottom" }]);
    let plan = planned(&sketch_of(horizon(roles, three_sections()), json!([])));
    let (top, base) = (
        titled(&plan, "representation", "U2 TOP"),
        titled(&plan, "representation", "U3 BOTTOM"),
    );
    assert_ne!(top.uuid, base.uuid);
    assert_ne!(
        titled(&plan, "interpretation", "U2 TOP").uuid,
        titled(&plan, "interpretation", "U3 BOTTOM").uuid
    );
    let mut store = open();
    applied(&plan, &mut store);
    let (_, a) = nodes_of(&store, &plan, top);
    let (_, b) = nodes_of(&store, &plan, base);
    assert_eq!(a.len(), 120);
    let same =
        |(a, b): (&[f64; 3], &[f64; 3])| a.iter().zip(b).all(|(a, b)| a == b || (a.is_nan() && b.is_nan()));
    assert!(a.iter().zip(&b).all(same));
    assert!(says(&plan).contains("limit-written-twice"));
}

/// A horizon picked on one section is a grid of two lines, the second without a
/// value: nothing is copied beside it.
///
/// Break it: return `(first, 1, 1)` for one rank in `least_axis`.
#[test]
fn one_section_gets_an_empty_line_beside_it() {
    // The last crossline: the line beside it is the one before.
    let ranks: Vec<i64> = (0..40).collect();
    let runs = json!([on_crossline(19, &ranks, 'c', "person")]);
    let plan = planned(&sketch_of(horizon(json!([]), runs), json!([])));
    let mut store = open();
    applied(&plan, &mut store);
    let (topology, points) = nodes_of(&store, &plan, titled(&plan, "representation", "H1"));
    assert_eq!(
        topology,
        Topology::Grid {
            fastest: 2,
            slowest: 40
        }
    );
    for (i, line) in points.chunks(2).enumerate() {
        assert!(line[0][2].is_nan(), "the crossline of rank 18 was not picked");
        assert!((line[1][2] - t(i as i64, 19)).abs() < FAR);
    }
}

/// Two sections that cross say two values of one trace: refused when they are
/// further apart than the tolerance, and the value a hand placed is kept when
/// they are not.
///
/// Break it: drop `gap > tolerance` from the test of `Writing::nodes`.
#[test]
fn two_values_on_a_trace_are_refused_beyond_the_tolerance() {
    let ranks: Vec<i64> = (0..40).collect();
    // The inline of rank 5, interpolated, 3 ms under the crosslines.
    let runs = json!([
        on_crossline(0, &ranks, 's', "person"),
        on_crossline(4, &ranks, 's', "person"),
        on_inline(5, &[0, 1, 2, 3, 4], 3.0, 'i'),
    ]);
    let sketch = sketch_of(horizon(json!([]), runs), json!([]));
    let why = plan_of(&bag(&sketch), &Choices::new()).expect_err("two values on a trace");
    assert_eq!(why.key, TWO_VALUES);
    assert!(why.message.contains("inline 2010 at 500"), "{why}");

    let plan = plan_of(&bag(&sketch), &Choices::new().set("crossingTolerance", 4.0)).expect("told");
    assert!(says(&plan).contains("crossings-reconciled"));
    let mut store = open();
    applied(&plan, &mut store);
    let (_, points) = nodes_of(&store, &plan, titled(&plan, "representation", "H1"));
    let z = |i: usize, q: usize| points[i * 5 + q][2];
    assert!((z(5, 0) - t(5, 0)).abs() < FAR, "the snapped pick");
    assert!((z(5, 2) - t(5, 2) - 3.0).abs() < FAR, "the only pick there");
}

/// An erosion surface is not conformable below; any other says nothing of it.
///
/// Break it: `json!(true)` for `IsConformableBelow`.
#[test]
fn an_erosion_surface_is_not_conformable_below() {
    let mut horizons = horizon(json!([]), three_sections());
    let plan = planned(&sketch_of(horizons.clone(), json!([])));
    assert!(titled(&plan, "interpretation", "H1").json["IsConformableBelow"].is_null());
    horizons[0]["erosion"] = json!(true);
    let plan = planned(&sketch_of(horizons, json!([])));
    assert_eq!(
        titled(&plan, "interpretation", "H1").json["IsConformableBelow"],
        false
    );
}

// -- facts --------------------------------------------------------------------

/// Nothing is written on a domain or on positions that were assumed, sampled or
/// unknown.
///
/// Break it: `matches!(self, Told::Read | Told::Declared | Told::Assumed)` in
/// `Told::is_settled`.
#[test]
fn a_fact_nobody_stated_is_refused_by_name() {
    let good = sketch_of(horizon(json!([]), three_sections()), json!([]));
    planned(&good);
    for of in ["vertical", "lattice"] {
        for (told, key) in [
            ("assumed", ASSUMED_FIELD),
            ("unknown", ASSUMED_FIELD),
            ("sampled", SAMPLED_FIELD),
        ] {
            let mut sketch = good.clone();
            sketch[of]["source"] = json!(told);
            let why = plan_of(&bag(&sketch), &Choices::new()).expect_err("a fact nobody stated");
            assert_eq!(why.key, key, "{of} {told}: {why}");
        }
    }
}

/// The system comes from what was stated or from the caller, never from a code
/// that was assumed; and two codes that differ are refused.
///
/// Break it: drop `.filter(|epsg| epsg.source.is_settled())` from
/// `SketchCommit::suggest`.
#[test]
fn the_system_is_stated_or_asked() {
    let good = sketch_of(horizon(json!([]), three_sections()), json!([]));
    let mut assumed = good.clone();
    assumed["epsg"]["source"] = json!("assumed");
    let why = plan_of(&bag(&assumed), &Choices::new()).expect_err("no system");
    assert_eq!(why.key, UNDECLARED_FRAME, "{why}");
    plan_of(&bag(&assumed), &Choices::new().set("sourceEpsg", 23031)).expect("the caller says it");

    let why = plan_of(&bag(&good), &Choices::new().set("sourceEpsg", 23032)).expect_err("two systems");
    assert_eq!(why.slot.as_deref(), Some("sourceEpsg"), "{why}");
}

/// A field nobody reads is refused, as another version is.
///
/// Break it: drop `deny_unknown_fields` from `sketch::Run`.
#[test]
fn a_description_that_is_not_understood_whole_is_refused() {
    let good = sketch_of(horizon(json!([]), three_sections()), json!([]));
    let read = |value: &Value| sketch::read(value.to_string().as_bytes());
    read(&good).expect("it reads");
    let mut other = good.clone();
    other["version"] = json!(2);
    assert!(read(&other).expect_err("version 2").contains("version 2"));
    let mut other = good.clone();
    other["horizons"][0]["runs"][0]["quality"] = json!([1]);
    assert!(read(&other).expect_err("unknown field").contains("quality"));
    let mut other = good;
    other["horizons"][0]["runs"][0]["how"] = json!("s");
    assert!(read(&other).expect_err("one letter for 40 picks").contains("how"));
}

// -- faults -------------------------------------------------------------------

/// The sticks of a fault are the polylines of one set, at their places between
/// traces, top to bottom, ordered along the fault.
///
/// Break it: drop `top_down(line)` from `Writing::drawn`.
#[test]
fn the_sticks_of_a_fault_are_placed_turned_and_ordered() {
    // On the crosslines of rank 8, 0 and 4: the middle one drawn upwards, and
    // one more of a single point, which is no line.
    let fault = json!([{
        "key": "7", "title": "F1",
        "sticks": [
            { "section": { "crossline": 540 }, "along": [2020.5, 2030.0], "z": [300.0, 700.0] },
            { "section": { "crossline": 500 }, "along": [2030.0, 2020.5], "z": [710.0, 310.0] },
            { "section": { "crossline": 520 }, "along": [2020.5, 2030.0], "z": [320.0, 720.0], "by": "assistant" },
            { "section": { "crossline": 530 }, "along": [2020.0], "z": [300.0] },
        ],
    }]);
    let plan = planned(&sketch_of(json!([]), fault));
    let mut store = open();
    applied(&plan, &mut store);
    let sticks = titled(&plan, "sticks", "F1 - sticks");
    assert_eq!(sticks.json["LineRole"], "interpretation line");
    let (topology, points) = nodes_of(&store, &plan, sticks);
    assert_eq!(topology, Topology::Polylines(vec![2, 2, 2]));
    // The centres run along the crossline axis, (-15, 20) a step: x decreases, so
    // the axis that points east takes them from rank 8 to rank 0.
    let place = |i: f64, q: f64, z: f64| {
        let [x, y] = xy(i, q);
        [x, y, z]
    };
    let wanted = [
        place(10.25, 8.0, 300.0),
        place(15.0, 8.0, 700.0),
        place(10.25, 4.0, 320.0),
        place(15.0, 4.0, 720.0),
        place(10.25, 0.0, 310.0),
        place(15.0, 0.0, 710.0),
    ];
    for (got, want) in points.iter().zip(wanted) {
        assert!(near(*got, want), "{got:?} is not {want:?}");
    }
    assert_eq!(plan.dropped.iter().map(|one| one.count).sum::<usize>(), 1);
    // Clicked by a person is 1, by an assistant 11: the hand follows its stick.
    assert_eq!(provenance_of(&plan, "F1 - sticks"), [1, 1, 11, 11, 1, 1]);
    assert_eq!(
        titled(&plan, "interpretation", "F1").qualified_type,
        "resqml22.FaultInterpretation"
    );
}

// -- provenance ---------------------------------------------------------------

/// Each node says how its pick was made and by whom, through a table whose keys
/// are the codes; a node nobody picked holds the null value.
///
/// Break it: `By::Assistant => way` in `code_of`.
#[test]
fn each_pick_says_how_and_by_whom() {
    let runs = json!([
        on_crossline(0, &[0, 1, 2], 's', "person"),
        on_crossline(1, &[0, 1], 'i', "assistant"),
    ]);
    let plan = planned(&sketch_of(horizon(json!([]), runs), json!([])));
    // Snapped is the second way, interpolated the third.
    assert_eq!(provenance_of(&plan, "H1"), [2, 13, 2, 13, 2, 0]);
    let property = titled(&plan, "provenance", "H1 - provenance");
    assert_eq!(property.json["ValuesForPatch"][0]["NullValue"], 0);
    assert_eq!(property.json["IndexableElement"], "nodes");
    let table = titled(&plan, "category-lookup", "Pick provenance");
    assert_eq!(property.json["CategoryLookup"]["Uuid"], json!(table.uuid));
    let word = |code: i64| {
        let keys = table.json["KeyColumn"][0]["Values"]["Values"]
            .as_array()
            .expect("keys");
        let at = keys
            .iter()
            .position(|key| key.as_i64() == Some(code))
            .expect("a row");
        table.json["Column"][0]["Values"]["Values"][at]
            .as_str()
            .expect("a word")
            .to_string()
    };
    assert_eq!(word(2), "snapped (person)");
    assert_eq!(word(13), "interpolated (assistant, accepted by a person)");
}

/// The activity says what was counted, and its template accepts it.
///
/// Spec: common TRG 2.3 §3.1 p. 40, a parameter has an equivalent in the
/// descriptor. Both are read back from the package.
///
/// Break it: rename a count in `Tally::parameters`.
#[test]
fn the_activity_agrees_with_its_template() {
    let runs = json!([
        on_crossline(0, &[0, 1, 2], 's', "person"),
        on_crossline(1, &[0, 1], 'i', "assistant"),
    ]);
    let plan = planned(&sketch_of(horizon(json!([]), runs), json!([])));
    let mut store = open();
    let made = applied(&plan, &mut store);
    let read = |uri: &str| store.get_object(uri).expect("it reads");
    let activity = energyml_domain::activity::read_activity(
        read(made.activity.as_deref().expect("an activity")).as_reflect(),
    )
    .expect("an activity");
    let uuid = energyml_domain::provenance::template_uuid("sketch-commit").expect("a template");
    let uri = store
        .find_by_uuid(uuid)
        .expect("the template is there")
        .uri
        .clone();
    let template = energyml_domain::activity::read_template(read(&uri).as_reflect()).expect("a template");
    let issues = energyml_domain::activity::conformance(&activity, Some(&template));
    assert!(issues.is_empty(), "{issues:?}");
    let whole = |name: &str| {
        plan.activity.parameters.iter().find_map(|one| match one {
            energyml_domain::provenance::Parameter::Integer { title, value } if title == name => Some(*value),
            _ => None,
        })
    };
    assert_eq!(whole("snappedCount"), Some(3));
    assert_eq!(whole("interpolatedCount"), Some(2));
    assert_eq!(whole("assistantCount"), Some(2));
    assert_eq!(whole("inlineFirst"), Some(2000));
    assert_eq!(whole("holes"), Some(1));
}

// -- identity -----------------------------------------------------------------

/// The same sketch committed twice is the same objects, even when a pick moved;
/// and an array that changed goes to another path.
///
/// Break it: seed `Writing::base` with the title of the horizon.
#[test]
fn a_second_commit_replaces_the_first() {
    let first = sketch_of(horizon(json!([]), three_sections()), json!([]));
    let plan = planned(&first);
    let mut store = open();
    applied(&plan, &mut store);
    let count = store.resources().len();

    // The horizon is given a unit, and one value moved by a millisecond.
    let mut second = first.clone();
    second["horizons"][0]["roles"] = json!([{ "unit": "U3", "side": "top" }]);
    second["horizons"][0]["runs"][0]["z"][0] = json!(t(0, 0) + 1.0);
    let again = plan_of(&bag_in(&second, &store), &Choices::new()).unwrap_or_else(|why| panic!("{why}"));
    let made = applied(&again, &mut store);
    let (before, after) = (
        titled(&plan, "representation", "H1"),
        titled(&again, "representation", "U3 TOP"),
    );
    assert_eq!(before.uuid, after.uuid);
    assert_eq!(made.versioned, Vec::<String>::new());
    assert_eq!(store.resources().len(), count, "nothing is written beside");
    let path = |plan: &Plan| {
        plan.datasets
            .iter()
            .find(|one| matches!(one.values, Numbers::F64(_)))
            .map(|one| one.path.clone())
            .expect("an array")
    };
    assert_ne!(
        path(&plan),
        path(&again),
        "an array is never written over another"
    );
    assert_eq!(
        path(&plan),
        path(&planned(&first)),
        "the same array, the same path"
    );
}

/// An interpretation written before keeps what was added to it since, and one
/// that says all of it already is not written again.
///
/// Break it: write `fresh` whatever `held` is in `Writing::put`.
#[test]
fn what_was_added_to_an_interpretation_is_kept() {
    let sketch = sketch_of(horizon(json!([]), three_sections()), json!([]));
    let plan = planned(&sketch);
    let mut store = open();
    applied(&plan, &mut store);
    let again = plan_of(&bag_in(&sketch, &store), &Choices::new()).expect("planned");
    assert_eq!(again.of_role("interpretation").count(), 0);
    assert_eq!(again.of_role("feature").count(), 0);

    let mut json = titled(&plan, "interpretation", "H1").json.clone();
    json["IsConformableAbove"] = json!(true);
    let document =
        energyml_core::json::read_string(&json.to_string(), &store.registry_arc()).expect("it reads");
    store.put(document.root).expect("it is put");
    let mut named = sketch.clone();
    named["horizons"][0]["title"] = json!("H1 bis");
    let again = plan_of(&bag_in(&named, &store), &Choices::new()).expect("planned");
    let interpretation = titled(&again, "interpretation", "H1 bis");
    assert_eq!(interpretation.json["IsConformableAbove"], true);
}

/// A word makes other representations of the same interpretations.
///
/// Break it: leave `self.suffix()` out of the seed of a representation.
#[test]
fn another_writing_leaves_the_first_one_there() {
    let sketch = sketch_of(horizon(json!([]), three_sections()), json!([]));
    let plan = planned(&sketch);
    let mut store = open();
    applied(&plan, &mut store);
    let other = plan_of(&bag_in(&sketch, &store), &Choices::new().set("asNew", "draft 2")).expect("planned");
    let made = applied(&other, &mut store);
    let grid = titled(&other, "representation", "H1 (draft 2)");
    assert_ne!(grid.uuid, titled(&plan, "representation", "H1").uuid);
    assert!(!made.replaced.iter().any(|uri| uri.contains(&grid.uuid)));
    assert_eq!(
        grid.json["RepresentedObject"]["Uuid"],
        json!(titled(&plan, "interpretation", "H1").uuid)
    );
}

/// The top of a unit the package holds already is taken, whatever its case.
///
/// Break it: compare the titles as they are in `Writing::of_title`.
#[test]
fn the_top_of_a_unit_of_the_package_is_taken() {
    let held = json!({
        "$type": "resqml22.HorizonInterpretation",
        "uuid": "6f1f7e0a-4f8e-4a55-9a3c-0c5d2e7b1a90",
        "schemaVersion": "2.2",
        "Citation": { "$type": "eml23.Citation", "Title": "Unit-A top", "Originator": "x",
                      "Creation": "2026-01-01T00:00:00Z", "Format": "x" },
        "InterpretedFeature": { "$type": "eml23.DataObjectReference",
            "Uuid": "6f1f7e0a-4f8e-4a55-9a3c-0c5d2e7b1a91",
            "QualifiedType": "resqml22.BoundaryFeature", "Title": "Unit-A top" },
    });
    let mut store = open();
    let document =
        energyml_core::json::read_string(&held.to_string(), &store.registry_arc()).expect("it reads");
    store.put(document.root).expect("it is put");
    let roles = json!([{ "unit": "UNIT-A", "side": "top" }]);
    let sketch = sketch_of(horizon(roles, three_sections()), json!([]));
    let plan = plan_of(&bag_in(&sketch, &store), &Choices::new()).expect("planned");
    assert_eq!(plan.of_role("interpretation").count(), 0);
    assert_eq!(
        titled(&plan, "representation", "UNIT-A TOP").json["RepresentedObject"]["Uuid"],
        held["uuid"]
    );
    assert!(says(&plan).contains("interpretation-taken"));
}
