//! `seismic-horizon` - a seismic horizon export (an OpenWorks ASCII export: a
//! `#` comment block declaring `Item:` lines, a few single values, then rows
//! `inline,crossline,x,y,z`) written as a RESQML 2.2 package.
//!
//! Every input is fabricated here, in memory. The expected values are the
//! ones this file typed - worked out below by hand - and never what the
//! operation computed.
//!
//! # The fabricated survey
//!
//! Four inlines (100 to 103, rank `j`) by five crosslines (20 to 24, rank
//! `i`), 12.5 m bins, turned about 16 degrees east of north: the offsets are
//! a 7-24-25 triangle (7 / 25 = 0.28, 24 / 25 = 0.96), so a 12.5 m bin is
//! exactly 12.0 m along one axis and 3.5 m along the other, and every
//! coordinate below is a short decimal that no rounding touches.
//!
//! - along an inline (the crossline index grows) the position moves by
//!   `(+3.5, +12.0)`, which is 16.26 degrees east of north;
//! - from one inline to the next it moves by `(+12.0, -3.5)`, the
//!   perpendicular (dot product `42 - 42 = 0`);
//! - the node of rank `(0, 0)` is at `(431964.0, 6348566.0)`.
//!
//! Hence, for the node of ranks `(j, i)`:
//!
//! ```text
//! x = 431964.0 + 12.0 j + 3.5 i
//! y = 6348566.0 -  3.5 j + 12.0 i
//! z = 2380.5   + 10.0 j + 0.5 i       (milliseconds)
//! ```
//!
//! Corner `(0, 0)`: `(431964.0, 6348566.0, 2380.5)`. Corner `(3, 4)`:
//! `x = 431964 + 36 + 14 = 432014.0`, `y = 6348566 - 10.5 + 48 = 6348603.5`,
//! `z = 2380.5 + 30 + 2 = 2412.5`. The node left out of the file is
//! `(1, 2)` (inline 101, crossline 22): `(431983.0, 6348586.5, 2391.5)`, so
//! the horizon holds 19 samples of its 20 nodes.
//!
//! The skewed survey keeps the crossline step and replaces the inline step by
//! `(12.0, 0.0)`: the cosine between the two steps is
//! `(12 * 3.5 + 0 * 12) / (12 * 12.5) = 42 / 150 = 0.28`.
//!
//! # What would make them fail
//!
//! A lattice written without being measured, a z array in another order than
//! crossline fastest, a hole written as zero, an orthogonality asserted
//! rather than measured, a unit assumed from the domain, a time written in a
//! length frame, an identity drawn at random.

use std::sync::Arc;

use serde_json::{Value, json};

use energyml_analysis::seismic_lattice::{Sample, Tolerance, fit};
use energyml_build::operation::{Choices, Identity, Numbers, Plan, Registry, When};
use energyml_build::pieces::{Known, Pieces, Ref, Source};
use energyml_core::registry::DynObject;
use energyml_core::value::Reflect;
use energyml_domain::provenance::Parameter;
use energyml_domain::{ArraySource, ObjectSource};
use energyml_geometry::geometry::Topology;
use energyml_storage::{ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ArrayValues, EpcStore};

// -- the fabricated survey ----------------------------------------------------

const NJ: usize = 4;
const NI: usize = 5;
const ORIGIN: [f64; 2] = [431_964.0, 6_348_566.0];
/// The displacement from one inline to the next, and from one crossline to
/// the next - see the module doc.
const INLINE_STEP: [f64; 2] = [12.0, -3.5];
const CROSSLINE_STEP: [f64; 2] = [3.5, 12.0];
/// The inline step of the skewed survey: cosine 0.28 with the crossline step.
const SKEWED_INLINE_STEP: [f64; 2] = [12.0, 0.0];
/// The node the export leaves out: inline 101, crossline 22.
const HOLE: (usize, usize) = (1, 2);

const SYSTEM: &str = "ED50_UTM31N_P23031";
const HORIZON: &str = "TOP+RESERVOIR+T";

fn when() -> When {
    When {
        creation: "2026-11-30T00:00:00Z".to_string(),
        originator: "tests/seismic_horizon.rs".to_string(),
    }
}

/// The node of ranks `(j, i)`, from the formulas of the module doc.
fn node(inline_step: [f64; 2], j: usize, i: usize) -> [f64; 3] {
    let (j, i) = (j as f64, i as f64);
    [
        ORIGIN[0] + inline_step[0] * j + CROSSLINE_STEP[0] * i,
        ORIGIN[1] + inline_step[1] * j + CROSSLINE_STEP[1] * i,
        2380.5 + 10.0 * j + 0.5 * i,
    ]
}

/// The samples of the file: inline, crossline, x, y, z - every node but the hole.
fn samples(inline_step: [f64; 2]) -> Vec<[f64; 5]> {
    let mut out = Vec::new();
    for j in 0..NJ {
        for i in 0..NI {
            if (j, i) == HOLE {
                continue;
            }
            let [x, y, z] = node(inline_step, j, i);
            out.push([100.0 + j as f64, 20.0 + i as f64, x, y, z]);
        }
    }
    out
}

/// An export in the shape of the format (see `tests/openworks.rs`): the comment
/// block, the three single values, then the rows. `system` is the name of the
/// source cartographic system, `domain` the `dataDomain` value.
fn export(system: &str, domain: &str, rows: &[[f64; 5]]) -> String {
    let rows: String = rows
        .iter()
        .map(|r| format!("{:.7},{:.7},{:.7},{:.7},{:.7}\n", r[0], r[1], r[2], r[3], r[4]))
        .collect();
    format!(
        "#\n\
         # Export measurment system name: Metric Standard\n\
         #\n\
         # Source cartographic system name: {system}\n\
         # Target export data file cartographic system name: {system}\n\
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
         {HORIZON}\n\
         {domain}\n\
         {rows}"
    )
}

fn document(name: &str, text: &str) -> Source {
    Source::Document {
        name: name.to_string(),
        content_type: None,
        bytes: text.as_bytes().to_vec(),
    }
}

/// A column-based template of the export's five items, the `z` column of the
/// chosen property kind and unit.
///
/// ASSUMPTION: the template names its columns after the export's `Item:`
/// names (`line`, `trace`, `x`, `y`, `z`) and is given as a bare list of
/// columns, the shape `osdu::from_json` reads; and it travels as a document
/// under the piece name `template`.
fn template(z_kind: &str, z_unit: &str) -> Source {
    let column = |name: &str, kind: &str, unit: &str| {
        json!({
            "ColumnName": name,
            "ValueType": "number",
            "PropertyType": { "PropertyTypeID": format!("namespace:reference-data--PropertyType:{kind}:") },
            "UnitOfMeasureID": format!("namespace:reference-data--UnitOfMeasure:{unit}:"),
        })
    };
    // Ids of the Energistics dictionary: axis index code, x coordinate,
    // y coordinate; `z_kind` is two way time or z coordinate.
    let list = json!([
        column("line", "d82338d5-ed75-46ab-aa4f-129038859d17", "Euc"),
        column("trace", "d82338d5-ed75-46ab-aa4f-129038859d17", "Euc"),
        column("x", "620cec71-5ce3-4ea5-9120-833756b427d7", "m"),
        column("y", "cfcfdb04-02c1-4262-b66b-459b0aab3e8e", "m"),
        column("z", z_kind, z_unit),
    ]);
    document("template.json", &list.to_string())
}

const TWO_WAY_TIME: &str = "4e6ed722-eb26-4175-b743-c15b80e92b46";
/// The only other kind the operation binds z to: a z coordinate, which carries
/// a length - the case of a template written for depths, given a TIME export.
const Z_COORDINATE: &str = "0bb1762f-e8d7-42e7-afb1-d24297bf4171";

/// ASSUMPTION: the export travels as a document under the piece name `file`.
fn bag(text: &str) -> Pieces {
    Pieces::empty().with("file", document("horizon.dat", text))
}

fn lattice_export() -> String {
    export(SYSTEM, "TIME", &samples(INLINE_STEP))
}

/// The frame and the unit, the way a user states them.
fn choices() -> Choices {
    Choices::new().set("sourceEpsg", 23031).set("zUom", "ms")
}

/// The same, asking for the survey to be written (`survey` = `write`).
fn write_choices() -> Choices {
    choices().set("survey", "write")
}

fn plan(pieces: &Pieces, choices: &Choices) -> Result<Plan, String> {
    Registry::new()
        .plan("seismic-horizon", pieces, choices, &Identity::derived(), &when())
        .map_err(|error| error.message())
}

fn planned(pieces: &Pieces, choices: &Choices) -> Plan {
    plan(pieces, choices).unwrap_or_else(|why| panic!("{why}"))
}

fn of_type<'a>(plan: &'a Plan, qualified: &str) -> Vec<&'a Value> {
    plan.objects
        .iter()
        .filter(|o| o.qualified_type == qualified)
        .map(|o| &o.json)
        .collect()
}

fn only_role<'a>(plan: &'a Plan, role: &'a str) -> &'a energyml_build::operation::NewObject {
    let found: Vec<_> = plan.of_role(role).collect();
    assert_eq!(found.len(), 1, "role `{role}`: {} object(s)", found.len());
    found[0]
}

fn says(plan: &Plan) -> Vec<&'static str> {
    plan.says.iter().map(|note| note.key).collect()
}

/// The lattice a survey grid declares: its `Points`, or the `SupportingGeometry`
/// under them when the grid is wrapped.
///
/// ASSUMPTION: the survey grid's `Points` is a `Point3dLatticeArray` (the
/// design, section 3.1, item 4); a wrapper is tolerated.
fn lattice_of(grid: &Value) -> &Value {
    let points = &grid["Geometry"]["Points"];
    if points["$type"]
        .as_str()
        .is_some_and(|t| t.ends_with("Point3dLatticeArray"))
    {
        points
    } else {
        &points["SupportingGeometry"]
    }
}

/// A plan applied to an empty in-memory package, objects only (the arrays are
/// served from the plan by the readers below). A plan that applies is a plan
/// whose objects are valid against their schema.
fn written(plan: &Plan) -> EpcStore {
    let mut store = energyml_build::epc::open(None, "horizon.epc", Arc::new(energyml_schemas::all()))
        .expect("an empty package");
    let made = energyml_build::apply::apply_with(plan, &mut store, &when(), false);
    assert!(
        made.invalid.is_empty(),
        "objects written against their schema: {:#?}",
        made.invalid
    );
    assert!(made.refused.is_empty(), "{:?}", made.refused);
    store
}

// -- the fabrication is itself checked against the calculation crate ----------

fn fitted(
    rows: &[[f64; 5]],
    tolerance: Tolerance,
) -> Result<energyml_analysis::seismic_lattice::Lattice, String> {
    let samples: Vec<Sample> = rows
        .iter()
        .map(|r| Sample {
            inline: r[0],
            crossline: r[1],
            x: r[2],
            y: r[3],
            z: r[4],
        })
        .collect();
    fit(&samples, tolerance).map_err(|why| why.to_string())
}

/// The numbers typed above are what the module doc says they are: a lattice of
/// 4 x 5 nodes with one hole, orthogonal, 12.5 m bins - measured by the
/// calculation crate, so a slip in this file's arithmetic stops here rather
/// than in the operation's tests.
#[test]
fn the_fabricated_survey_is_the_lattice_the_module_doc_describes() {
    let lattice = fitted(&samples(INLINE_STEP), Tolerance::default()).expect("a lattice");
    assert_eq!((lattice.inline.count, lattice.crossline.count), (NJ, NI));
    assert_eq!((lattice.inline.first, lattice.crossline.first), (100, 20));
    assert_eq!(lattice.holes, 1);
    assert!(lattice.is_orthogonal());
    for (got, want) in [
        (lattice.origin[0], ORIGIN[0]),
        (lattice.origin[1], ORIGIN[1]),
        (lattice.inline_step[0], INLINE_STEP[0]),
        (lattice.inline_step[1], INLINE_STEP[1]),
        (lattice.crossline_step[0], CROSSLINE_STEP[0]),
        (lattice.crossline_step[1], CROSSLINE_STEP[1]),
    ] {
        assert!((got - want).abs() < 1e-6, "{got} != {want}");
    }
    // 12.5 m bins, both ways.
    let length = |v: [f64; 2]| (v[0] * v[0] + v[1] * v[1]).sqrt();
    assert!((length(INLINE_STEP) - 12.5).abs() < 1e-12);
    assert!((length(CROSSLINE_STEP) - 12.5).abs() < 1e-12);

    let skewed = fitted(&samples(SKEWED_INLINE_STEP), Tolerance::default()).expect("a skewed lattice");
    assert!(!skewed.is_orthogonal());
    assert!((skewed.cosine.abs() - 0.28).abs() < 1e-9, "{}", skewed.cosine);

    assert!(fitted(&moved(), Tolerance::default()).is_err());
    assert!(
        fitted(
            &samples(INLINE_STEP),
            Tolerance {
                fill: 0.99,
                ..Tolerance::default()
            }
        )
        .is_err()
    );
}

/// The samples with the last one moved 2.0 m east: no longer on a lattice at
/// the default tolerance of a millimetre.
fn moved() -> Vec<[f64; 5]> {
    let mut rows = samples(INLINE_STEP);
    rows.last_mut().expect("rows")[2] += 2.0;
    rows
}

// -- 1 ------------------------------------------------------------------------

/// Whether a `Point3d` JSON value is the point `(x, y, 0)`.
fn is_point(value: &Value, x: f64, y: f64) -> bool {
    [(1, x), (2, y), (3, 0.0)].into_iter().all(|(axis, want)| {
        value[format!("Coordinate{axis}").as_str()]
            .as_f64()
            .is_some_and(|got| (got - want).abs() < 1e-9)
    })
}

/// **The default**: no survey is invented. The horizon's grid states the
/// quadrillage itself.
///
/// The shape asserted is RESQML 2.2 `Geometry.xsd`: `Point3dZValueArray`
/// (lines 460-482) has a `SupportingGeometry` of type `AbstractPoint3dArray`
/// ("Geometry defining the X and Y coordinates") and `ZValues`;
/// `Point3dLatticeArray` (line 379) extends `AbstractPoint3dArray`, so it is a
/// valid `SupportingGeometry`. The expected origin, directions, steps and
/// counts are the ones the module doc types: a unit direction, a spacing of
/// 12.5 m, `Count` = nodes - 1 as `grid` writes it.
///
/// Break it: write the survey objects again by default (the feature, the
/// interpretation, the survey grid come back, and `SupportingGeometry` is a
/// `Point3dFromRepresentationLatticeArray`), or write the lattice with the
/// origin or a step of the other axis.
#[test]
fn by_default_the_horizon_carries_its_own_quadrillage_and_no_survey_is_written() {
    let plan = planned(&bag(&lattice_export()), &choices());

    for (qualified, count) in [
        ("resqml22.SeismicLatticeFeature", 0),
        ("resqml22.GenericFeatureInterpretation", 0),
        ("resqml22.Grid2dRepresentation", 1),
        ("resqml22.BoundaryFeature", 1),
        ("resqml22.HorizonInterpretation", 1),
        ("eml23.LocalEngineeringCompoundCrs", 1),
    ] {
        assert_eq!(of_type(&plan, qualified).len(), count, "{qualified}");
    }
    for role in ["survey", "survey-interpretation", "survey-grid"] {
        assert_eq!(plan.of_role(role).count(), 0, "role `{role}`");
    }

    let horizon = only_role(&plan, "representation");
    let points = &horizon.json["Geometry"]["Points"];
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
    // The origin is the node (inline 100, crossline 20), at z = 0 in the plan.
    assert!(is_point(&support["Origin"], ORIGIN[0], ORIGIN[1]), "{support}");
    // Slow axis (inline) first: 4 nodes, 3 intervals of 12.5 m along
    // (12.0, -3.5) / 12.5 = (0.96, -0.28); then the crossline axis: 5 nodes,
    // 4 intervals along (3.5, 12.0) / 12.5 = (0.28, 0.96).
    let dimensions = support["Dimension"].as_array().expect("two dimensions");
    assert_eq!(dimensions.len(), 2, "{support}");
    for (dimension, (direction, count)) in dimensions.iter().zip([([0.96, -0.28], 3), ([0.28, 0.96], 4)]) {
        assert!(
            is_point(&dimension["Direction"], direction[0], direction[1]),
            "{dimension}"
        );
        assert!(close(&dimension["Spacing"]["Value"], 12.5), "{dimension}");
        assert_eq!(dimension["Spacing"]["Count"], json!(count), "{dimension}");
    }
    // Measured orthogonal, so stated.
    assert_eq!(support["AllDimensionsAreOrthogonal"], json!(true));
    assert_eq!(horizon.json["SlowestAxisCount"], json!(NJ));
    assert_eq!(horizon.json["FastestAxisCount"], json!(NI));
    // The z array is still the one external array, slow axis first.
    assert_eq!(plan.datasets.len(), 1);
    assert_eq!(plan.datasets[0].dimensions, vec![NJ as i64, NI as i64]);

    // Nothing of a survey is recorded as an input, and nothing said about one.
    assert!(
        !plan
            .activity
            .parameters
            .iter()
            .any(|p| matches!(p, Parameter::Object { title, .. } if title == "input")),
        "{:?}",
        plan.activity.parameters
    );
    written(&plan);
}

fn close(value: &Value, want: f64) -> bool {
    value.as_f64().is_some_and(|got| (got - want).abs() < 1e-9)
}

/// `surveyTitle` names a survey, so it acts only when a survey is written: said
/// when it is given without `survey` = `write`, and effective with it.
///
/// Break it: let `surveyTitle` write a survey by itself (a survey object
/// appears without `survey` = `write`), or drop the note, or ignore the title in
/// write mode (the survey grid is then titled after the export's `surveyName`).
#[test]
fn survey_title_acts_only_when_the_survey_is_written() {
    let titled = choices().set("surveyTitle", "MY SURVEY");
    let plan = planned(&bag(&lattice_export()), &titled);
    assert!(says(&plan).contains(&"survey-title-unused"), "{:?}", says(&plan));
    assert_eq!(plan.of_role("survey").count(), 0);

    let plan = planned(&bag(&lattice_export()), &titled.clone().set("survey", "write"));
    assert!(!says(&plan).contains(&"survey-title-unused"));
    assert_eq!(only_role(&plan, "survey").title, "MY SURVEY - survey");
    assert_eq!(only_role(&plan, "survey-grid").title, "MY SURVEY - survey grid");
}

#[test]
fn a_lattice_export_writes_the_survey_the_horizon_and_a_time_frame() {
    // Break it: write no survey under `survey` = `write` (no survey role), or lay the horizon on nothing (the support is no `Point3dFromRepresentationLatticeArray`).
    // `survey` = `write`: the survey the operation used to write by default.
    let plan = planned(&bag(&lattice_export()), &write_choices());

    // The objects, by type and by role.
    for (qualified, count) in [
        ("resqml22.SeismicLatticeFeature", 1),
        ("resqml22.GenericFeatureInterpretation", 1),
        ("resqml22.Grid2dRepresentation", 2),
        ("resqml22.BoundaryFeature", 1),
        ("resqml22.HorizonInterpretation", 1),
        ("eml23.ProjectedCrs", 1),
        ("eml23.LocalEngineering2dCrs", 1),
        ("eml23.LocalEngineeringCompoundCrs", 1),
    ] {
        assert_eq!(of_type(&plan, qualified).len(), count, "{qualified}");
    }
    for role in [
        "survey",
        "survey-interpretation",
        "survey-grid",
        "feature",
        "interpretation",
        "representation",
    ] {
        assert_eq!(plan.of_role(role).count(), 1, "role `{role}`");
    }

    // The horizon is the survey's lattice with z of its own.
    let survey = only_role(&plan, "survey-grid");
    let horizon = only_role(&plan, "representation");
    let points = &horizon.json["Geometry"]["Points"];
    assert!(
        points["$type"].as_str().unwrap().ends_with("Point3dZValueArray"),
        "{points}"
    );
    let support = &points["SupportingGeometry"];
    assert!(
        support["$type"]
            .as_str()
            .unwrap()
            .ends_with("Point3dFromRepresentationLatticeArray"),
        "{support}"
    );
    assert_eq!(support["SupportingRepresentation"]["Uuid"], json!(survey.uuid));

    // It represents a horizon interpretation, in time, of a boundary feature.
    let interpretation = only_role(&plan, "interpretation");
    let feature = only_role(&plan, "feature");
    assert_eq!(
        horizon.json["RepresentedObject"]["Uuid"],
        json!(interpretation.uuid)
    );
    assert_eq!(interpretation.json["Domain"], json!("time"));
    assert_eq!(
        interpretation.json["InterpretedFeature"]["Uuid"],
        json!(feature.uuid)
    );
    assert_eq!(interpretation.qualified_type, "resqml22.HorizonInterpretation");
    assert_eq!(feature.qualified_type, "resqml22.BoundaryFeature");

    // The survey: a lattice feature, its interpretation, and a grid that
    // states its orthogonality because it was measured.
    let survey_interpretation = only_role(&plan, "survey-interpretation");
    assert_eq!(
        survey_interpretation.json["InterpretedFeature"]["Uuid"],
        json!(only_role(&plan, "survey").uuid)
    );
    assert_eq!(
        survey.json["RepresentedObject"]["Uuid"],
        json!(survey_interpretation.uuid)
    );
    assert_eq!(
        lattice_of(&survey.json)["AllDimensionsAreOrthogonal"],
        json!(true)
    );

    // The frame: a time compound, counting down, in milliseconds.
    let axis = &only_role(&plan, "crs").json["VerticalAxis"];
    assert_eq!(axis["IsTime"], json!(true));
    assert_eq!(axis["Direction"], json!("down"));
    assert_eq!(axis["Uom"], json!("ms"));

    // One array: the 4 x 5 heights, slow axis (inline) first, one NaN.
    assert_eq!(plan.datasets.len(), 1);
    let dataset = &plan.datasets[0];
    assert_eq!(dataset.dimensions, vec![NJ as i64, NI as i64]);
    let Numbers::F64(z) = &dataset.values else {
        panic!("heights are doubles")
    };
    assert_eq!(z.len(), NJ * NI);
    assert_eq!(z.iter().filter(|v| v.is_nan()).count(), 1);
    assert!(
        z[HOLE.0 * NI + HOLE.1].is_nan(),
        "the hole is where the file has no sample"
    );

    // What was measured is said.
    assert!(says(&plan).contains(&"holes"), "{:?}", says(&plan));
    assert!(
        !says(&plan).contains(&"lattice-not-orthogonal"),
        "{:?}",
        says(&plan)
    );
    assert!(plan.shapes.iter().all(|shape| shape.geometry.point_count() > 0));

    written(&plan);
}

// -- 2 ------------------------------------------------------------------------

/// The plan's arrays served as a store would serve them once written, and the
/// package's objects beside them - so the reader of the workspace follows the
/// horizon's reference to the survey grid on its own, as it would in a file.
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

/// Break it: write the lattice with the origin, a step or an axis swapped, or the
/// z array in another order than crossline fastest - the points read back move.
#[test]
fn the_written_horizon_reads_back_as_the_exported_points() {
    assert_reads_back(&planned(&bag(&lattice_export()), &choices()));
}

/// The same read-back with the survey written (`survey` = `write`), the form
/// the operation used to write by default.
///
/// Break it: select the survey's nodes from another start or with another step.
#[test]
fn the_horizon_on_a_written_survey_reads_back_as_the_exported_points() {
    assert_reads_back(&planned(&bag(&lattice_export()), &write_choices()));
}

fn assert_reads_back(plan: &Plan) {
    let store = written(plan);
    let uuid = only_role(plan, "representation").uuid.clone();
    let object = store.get_object(&uuid).expect("the horizon is in the package");
    let source = Served { store: &store, plan };
    let geometry = energyml_geometry::geometry::of(object.as_reflect(), &source).expect("the horizon reads");

    assert_eq!(geometry.patches.len(), 1);
    let patch = &geometry.patches[0];
    assert_eq!(
        patch.topology,
        Topology::Grid {
            fastest: NI,
            slowest: NJ
        },
        "crossline fastest, inline slowest"
    );
    assert_eq!(patch.points.len(), NJ * NI);
    for j in 0..NJ {
        for i in 0..NI {
            let got = patch.points[j * NI + i];
            let [x, y, z] = node(INLINE_STEP, j, i);
            if (j, i) == HOLE {
                assert!(got[2].is_nan(), "the hole reads back as NaN, got {}", got[2]);
                continue;
            }
            for (name, read, want) in [("x", got[0], x), ("y", got[1], y), ("z", got[2], z)] {
                assert!(
                    (read - want).abs() < 1e-6,
                    "node (inline rank {j}, crossline rank {i}) {name}: {read} != {want}"
                );
            }
        }
    }
}

// -- 3 ------------------------------------------------------------------------

/// Break it: write `AllDimensionsAreOrthogonal: true` (or `false`) for a
/// lattice measured at cosine 0.28, or drop the note - on the horizon by
/// default, on the survey grid with `survey` = `write`.
#[test]
fn a_skewed_lattice_is_written_without_the_orthogonality_flag_and_with_the_note() {
    let text = export(SYSTEM, "TIME", &samples(SKEWED_INLINE_STEP));
    for (choices, role) in [(choices(), "representation"), (write_choices(), "survey-grid")] {
        let plan = planned(&bag(&text), &choices);
        let grid = only_role(&plan, role);
        // Absent, never `false`: RESQML says to leave it out when it is not known
        // to hold, and a `false` would claim a measurement of the opposite.
        assert!(
            lattice_of(&grid.json).get("AllDimensionsAreOrthogonal").is_none(),
            "{role}: {}",
            lattice_of(&grid.json)
        );
        assert!(
            says(&plan).contains(&"lattice-not-orthogonal"),
            "{:?}",
            says(&plan)
        );
        written(&plan);
    }
}

// -- 4 ------------------------------------------------------------------------

#[test]
fn a_moved_sample_makes_a_point_set_not_a_grid() {
    let text = export(SYSTEM, "TIME", &moved());
    let plan = planned(&bag(&text), &choices());
    assert!(of_type(&plan, "resqml22.Grid2dRepresentation").is_empty());
    assert_eq!(of_type(&plan, "resqml22.PointSetRepresentation").len(), 1);
    assert!(says(&plan).contains(&"not-a-lattice"), "{:?}", says(&plan));
    // Nothing is dropped: the 19 samples of the file are the 19 points.
    assert_eq!(
        plan.shapes
            .iter()
            .map(|s| s.geometry.point_count())
            .sum::<usize>(),
        19
    );
    written(&plan);
}

#[test]
fn a_looser_position_tolerance_accepts_the_moved_sample_as_a_grid() {
    // Break it: ignore `positionTolerance` when fitting (the moved sample is a point set again), or write the survey by default (two grids).
    let text = export(SYSTEM, "TIME", &moved());
    // 2 m of displacement is under 5 m: the user said how much to forgive.
    let plan = planned(&bag(&text), &choices().set("positionTolerance", 5.0));
    assert_eq!(of_type(&plan, "resqml22.Grid2dRepresentation").len(), 1);
    assert!(!says(&plan).contains(&"not-a-lattice"));
}

#[test]
fn a_stricter_minimum_fill_makes_a_point_set_of_a_file_with_a_hole() {
    // 19 of 20 nodes is 95 %: a lattice at the default quarter, a scatter at 99 %.
    let plan = planned(&bag(&lattice_export()), &choices().set("minimumFill", 0.99));
    assert!(of_type(&plan, "resqml22.Grid2dRepresentation").is_empty());
    assert_eq!(of_type(&plan, "resqml22.PointSetRepresentation").len(), 1);
    assert!(says(&plan).contains(&"not-a-lattice"), "{:?}", says(&plan));
}

// -- 5 ------------------------------------------------------------------------

/// A word of the message, not a letter inside another word.
fn names(message: &str, word: &str) -> bool {
    message
        .split(|c: char| !c.is_alphanumeric())
        .any(|part| part == word)
}

#[test]
fn a_template_saying_metres_for_a_time_export_is_refused_naming_both() {
    // The export says TIME; the template says its `z` is a z coordinate in metres.
    let pieces = bag(&lattice_export()).with("template", template(Z_COORDINATE, "m"));
    let why = plan(&pieces, &Choices::new().set("sourceEpsg", 23031)).expect_err("accepted");
    assert!(names(&why, "TIME"), "the export's domain is named: {why}");
    assert!(names(&why, "m"), "the template's unit is named: {why}");

    // The same template, agreeing with the export, is accepted: the refusal is
    // about the disagreement and not about having a template.
    let agreeing = bag(&lattice_export()).with("template", template(TWO_WAY_TIME, "ms"));
    plan(&agreeing, &Choices::new().set("sourceEpsg", 23031)).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn a_time_export_never_takes_its_unit_from_its_domain() {
    // No `zUom`, no template: the unit is neither guessed from TIME nor from
    // anything else. ASSUMPTION: this is a refusal (an `Err`), not a blocked plan.
    let why = plan(&bag(&lattice_export()), &Choices::new().set("sourceEpsg", 23031)).expect_err("accepted");
    assert!(
        why.contains("zUom") || why.to_lowercase().contains("unit"),
        "{why}"
    );
}

// -- 6 ------------------------------------------------------------------------

#[test]
fn without_an_epsg_or_a_crs_the_plan_is_blocked_not_refused() {
    // A system name with no `_P<code>_` in it: nothing to suggest the code from.
    let text = export("LOCAL_SURVEY_GRID", "TIME", &samples(INLINE_STEP));
    let plan = plan(&bag(&text), &Choices::new().set("zUom", "ms")).expect("blocked, not refused");
    let why = plan.blocked.as_ref().expect("blocked without a frame");
    let message = why.message().to_lowercase();
    assert!(
        message.contains("epsg") || message.contains("frame") || message.contains("crs"),
        "{message}"
    );
    // What was computed is still there, to look at.
    assert!(!plan.shapes.is_empty());
    assert!(plan.shapes.iter().all(|shape| shape.geometry.point_count() > 0));
}

// -- 7 ------------------------------------------------------------------------

/// A local frame as a package states it: a compound, identity placement.
fn frame(uuid: &str, down: bool) -> Known {
    use energyml_domain::crs::{AxisReading, Crs, CrsKind, VerticalDirection};
    let placement = Crs {
        uuid: uuid.to_string(),
        kind: "LocalEngineeringCompoundCrs",
        x_offset: 0.0,
        y_offset: 0.0,
        z_offset: 0.0,
        areal_rotation: 0.0,
        vertical_direction: if down {
            VerticalDirection::Down
        } else {
            VerticalDirection::Up
        },
        vertical_quantity: energyml_domain::crs::VerticalQuantity::Length,
        horizontal_uom: Some("m".into()),
        vertical_uom: Some("m".into()),
        time_uom: None,
        projected: CrsKind::Epsg(23031),
        vertical: CrsKind::Epsg(5715),
        axes: AxisReading::NotStated,
    };
    let reference = Ref::new(uuid, "eml23.LocalEngineeringCompoundCrs", format!("frame {uuid}"));
    Known {
        reference: Some(reference.clone()),
        crs: Some(reference),
        crs_epsg: Some(23031),
        vertical_epsg: Some(5715),
        vertical_up: Some(!down),
        placement: Some(placement),
        ..Default::default()
    }
}

/// A compound counting time down, in the given unit - read the way an eml 2.3
/// compound reads: the time unit in `time_uom`, the datum's metres left in
/// `vertical_uom`.
fn time_frame(uuid: &str, unit: &str) -> Known {
    let mut one = frame(uuid, true);
    let crs = one.placement.as_mut().unwrap();
    crs.vertical_quantity = energyml_domain::crs::VerticalQuantity::Time;
    crs.time_uom = Some(unit.into());
    one
}

fn suggestion(pieces: &Pieces, slot: &str) -> Option<Value> {
    let registry = Registry::new();
    let operation = registry
        .get("seismic-horizon")
        .expect("the operation is registered");
    operation
        .needs(pieces)
        .into_iter()
        .find(|one| one.name == slot)
        .unwrap_or_else(|| panic!("no slot `{slot}`"))
        .suggested
}

#[test]
fn a_compatible_time_compound_of_the_bag_is_suggested_for_crs_and_one_in_seconds_is_not() {
    const MS: &str = "0b4f0000-0000-4000-8000-0000000000a1";
    const SECONDS: &str = "0b4f0000-0000-4000-8000-0000000000a2";
    // ASSUMPTION: the unit of the z column is read from the template at
    // suggestion time (`needs` knows the bag, not the answers), and the
    // projected code compared with the compounds' is the one read from the
    // header's system name (`_P23031`).
    let base = bag(&lattice_export()).with("template", template(TWO_WAY_TIME, "ms"));

    let both = base
        .clone()
        .with("crs", Source::Object(time_frame(SECONDS, "s")))
        .with("crs 2", Source::Object(time_frame(MS, "ms")));
    let named = suggestion(&both, "crs")
        .expect("a compound is suggested")
        .to_string();
    assert!(named.contains(MS), "the millisecond compound: {named}");
    assert!(!named.contains(SECONDS), "not the one in seconds: {named}");

    // A length frame is never a time frame, whatever its code.
    let seconds_only = base
        .clone()
        .with("crs", Source::Object(time_frame(SECONDS, "s")))
        .with(
            "crs 2",
            Source::Object(frame("0b4f0000-0000-4000-8000-0000000000a3", true)),
        );
    let named = suggestion(&seconds_only, "crs").map(|v| v.to_string());
    assert!(
        named.is_none_or(
            |text| !text.contains(SECONDS) && !text.contains("0b4f0000-0000-4000-8000-0000000000a3")
        ),
        "nothing in the bag is a compound in milliseconds"
    );
}

// -- 8 ------------------------------------------------------------------------

#[test]
fn the_epsg_code_is_suggested_from_the_systems_name_and_the_title_from_the_horizon() {
    let text = export("ED50_UTM31N_P23031_T1133", "TIME", &samples(INLINE_STEP));
    let pieces = bag(&text);
    assert_eq!(suggestion(&pieces, "sourceEpsg"), Some(json!(23031)));
    assert_eq!(suggestion(&pieces, "title"), Some(json!(HORIZON)));

    // A suggestion settles the slot: the plan is not blocked for a frame it
    // was able to propose. ASSUMPTION: `zUom` is the only answer needed.
    let plan = planned(&pieces, &Choices::new().set("zUom", "ms"));
    assert!(
        plan.blocked.is_none(),
        "{:?}",
        plan.blocked.as_ref().map(|e| e.message())
    );
    assert_eq!(only_role(&plan, "representation").title, HORIZON);
}

// -- 9 ------------------------------------------------------------------------

#[test]
fn the_identities_are_the_same_on_two_runs_of_the_same_input() {
    let identities = |plan: &Plan| -> Vec<(String, String, String)> {
        plan.objects
            .iter()
            .map(|o| (o.role.clone(), o.qualified_type.clone(), o.uuid.clone()))
            .collect()
    };
    let first = identities(&planned(&bag(&lattice_export()), &choices()));
    let second = identities(&planned(&bag(&lattice_export()), &choices()));
    assert!(!first.is_empty());
    assert_eq!(first, second);

    // Derived, not shared: no two objects of a run have one uuid.
    let mut uuids: Vec<&String> = first.iter().map(|(_, _, uuid)| uuid).collect();
    uuids.sort();
    uuids.dedup();
    assert_eq!(uuids.len(), first.len());
}

// -- 10 -----------------------------------------------------------------------
// What the published exports were seen to hold: the domain under another item
// name, a stray line above the header, and several horizons in one file.

#[test]
fn a_horizon_attribute_of_time_states_the_domain() {
    // Break it: read only `dataDomain` (the domain is then refused), or write the survey by default (two grids).
    let text = lattice_export().replace("Item:dataDomain     ", "Item:horizonAttribute");
    let plan = planned(&bag(&text), &choices());
    assert_eq!(of_type(&plan, "resqml22.Grid2dRepresentation").len(), 1);
    let interpretation = &only_role(&plan, "interpretation").json;
    assert_eq!(interpretation["Domain"], json!("time"), "{interpretation}");
}

#[test]
fn an_attribute_that_is_no_domain_is_refused_even_when_a_domain_is_given() {
    let text = export(SYSTEM, "AMPLITUDE", &samples(INLINE_STEP))
        .replace("Item:dataDomain     ", "Item:horizonAttribute");
    let why = plan(&bag(&text), &choices().set("domain", "time")).expect_err("accepted");
    assert!(
        names(&why, "AMPLITUDE") && why.contains("horizonAttribute"),
        "{why}"
    );
}

#[test]
fn a_stray_line_above_the_header_is_set_aside_and_said() {
    let text = format!("=\n{}", lattice_export());
    let plan = planned(&bag(&text), &choices());
    assert!(says(&plan).contains(&"preamble-set-aside"), "{:?}", says(&plan));
    assert_eq!(only_role(&plan, "representation").title, HORIZON);
}

/// The lattice export followed by a second horizon on the same survey: the
/// same nodes, 100 ms deeper.
fn two_horizons() -> String {
    let deeper: String = samples(INLINE_STEP)
        .iter()
        .map(|r| {
            format!(
                "{:.7},{:.7},{:.7},{:.7},{:.7}\n",
                r[0],
                r[1],
                r[2],
                r[3],
                r[4] + 100.0
            )
        })
        .collect();
    format!("{}SURVEY_A\nBASE+RESERVOIR+T\nTIME\n{deeper}", lattice_export())
}

#[test]
fn a_file_of_two_horizons_asks_which_one_and_writes_the_one_named() {
    let pieces = bag(&two_horizons());
    let why = plan(&pieces, &choices()).expect_err("accepted");
    assert!(
        why.contains(HORIZON) && why.contains("BASE+RESERVOIR+T") && why.contains("record"),
        "{why}"
    );

    let chosen = choices()
        .set("record", "BASE+RESERVOIR+T")
        .set("title", "BASE+RESERVOIR+T");
    let plan = planned(&pieces, &chosen);
    assert_eq!(only_role(&plan, "representation").title, "BASE+RESERVOIR+T");
    assert!(says(&plan).contains(&"records-set-aside"), "{:?}", says(&plan));
    // The second record's heights: corner (0, 0) is 2380.5 + 100 ms.
    let store = written(&plan);
    let uuid = only_role(&plan, "representation").uuid.clone();
    let object = store.get_object(&uuid).expect("the horizon is in the package");
    let source = Served {
        store: &store,
        plan: &plan,
    };
    let geometry = energyml_geometry::geometry::of(object.as_reflect(), &source).expect("the horizon reads");
    assert_eq!(geometry.patches[0].points[0][2], 2480.5);
}

#[test]
fn the_title_of_the_first_horizon_is_refused_on_the_second() {
    // The title a form proposes is read from the head of the file: the first
    // horizon. Kept while `record` picks the second, it would name the wrong one.
    let chosen = choices().set("record", "BASE+RESERVOIR+T").set("title", HORIZON);
    let why = plan(&bag(&two_horizons()), &chosen).expect_err("accepted");
    assert!(why.contains("`title`") && why.contains(HORIZON), "{why}");
}

// -- 11 -----------------------------------------------------------------------
// A survey that exists is designated as an object (`surveyGrid`): the horizon is
// laid on its grid, nothing is created, and the grid is an input of the activity.

const GRID_UUID: &str = "0b4f0000-0000-4000-8000-0000000000c1";
const GRID_CRS: &str = "0b4f0000-0000-4000-8000-0000000000c2";
/// The survey grid's first node: 6 inlines by 8 crosslines, of which the horizon
/// takes the 4 x 5 nodes from rank (1, 2) - the horizon's node (0, 0) is
/// `ORIGIN`, and `ORIGIN - 1 * (12.0, -3.5) - 2 * (3.5, 12.0)` is
/// `(431964 - 12 - 7, 6348566 + 3.5 - 24)`.
const GRID_ORIGIN: [f64; 2] = [431_945.0, 6_348_545.5];

/// A survey grid as a package holds it: a `Grid2dRepresentation` whose points
/// are a `Point3dLatticeArray` (RESQML 2.2 `Geometry.xsd`, `Point3dLatticeArray`,
/// line 379) of `nj` x `ni` nodes, 12.5 m bins, written by hand here and not by
/// the operation under test.
fn survey_grid_json(origin: [f64; 2], nj: usize, ni: usize) -> Value {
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
    json!({
        "$type": "resqml22.Grid2dRepresentation",
        "uuid": GRID_UUID,
        "SlowestAxisCount": nj,
        "FastestAxisCount": ni,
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
                "Dimension": [dimension([0.96, -0.28], nj), dimension([0.28, 0.96], ni)],
            },
        },
    })
}

fn grid_known(json: Option<Value>) -> Known {
    Known {
        reference: Some(Ref::new(
            GRID_UUID,
            "resqml22.Grid2dRepresentation",
            "ST0202 grid",
        )),
        json,
        ..Default::default()
    }
}

/// The horizon's bag with `known` designated as the survey grid.
fn with_grid(text: &str, known: Known) -> Pieces {
    bag(text).with("surveyGrid", Source::Object(known))
}

/// The answers of a run that takes its frame from the designated grid: no
/// `sourceEpsg`.
fn on_grid() -> Choices {
    Choices::new().set("zUom", "ms")
}

fn input_uuids(plan: &Plan) -> Vec<String> {
    plan.activity
        .parameters
        .iter()
        .filter_map(|p| match p {
            Parameter::Object { title, reference } if title == "input" => {
                reference["Uuid"].as_str().map(str::to_string)
            }
            _ => None,
        })
        .collect()
}

/// The designated grid is named, not rebuilt: a `Point3dFromRepresentationLatticeArray`
/// selecting the horizon's nodes of it, in its frame, with nothing created and
/// the grid recorded as an input of the activity.
///
/// The selection is typed from the geometry above: the horizon's first node is
/// the grid's node (1, 2) of 6 x 8, so `StartValue` is `1 * 8 + 2 = 10`, and each
/// axis steps by 1 over `4 - 1` and `5 - 1` intervals (`NodeIndicesOnSupportingRepresentation`).
///
/// Break it: create the survey objects anyway, write the horizon's own lattice
/// instead of naming the grid, drop the `input` parameter, or compute the start
/// from the horizon's numbering instead of its position (it would be 0).
#[test]
fn a_designated_survey_grid_is_named_and_recorded_as_an_input_and_nothing_is_created() {
    let known = grid_known(Some(survey_grid_json(GRID_ORIGIN, 6, 8)));
    let plan = planned(&with_grid(&lattice_export(), known), &on_grid());

    assert!(
        plan.blocked.is_none(),
        "{:?}",
        plan.blocked.as_ref().map(|e| e.message())
    );
    for (qualified, count) in [
        ("resqml22.SeismicLatticeFeature", 0),
        ("resqml22.GenericFeatureInterpretation", 0),
        ("resqml22.Grid2dRepresentation", 1),
        ("eml23.LocalEngineeringCompoundCrs", 0),
    ] {
        assert_eq!(of_type(&plan, qualified).len(), count, "{qualified}");
    }
    let horizon = only_role(&plan, "representation");
    let support = &horizon.json["Geometry"]["Points"]["SupportingGeometry"];
    assert!(
        support["$type"]
            .as_str()
            .unwrap()
            .ends_with("Point3dFromRepresentationLatticeArray"),
        "{support}"
    );
    assert_eq!(support["SupportingRepresentation"]["Uuid"], json!(GRID_UUID));
    let selection = &support["NodeIndicesOnSupportingRepresentation"];
    assert_eq!(selection["StartValue"], json!(10));
    assert_eq!(selection["Offset"][0]["Count"], json!(NJ - 1));
    assert_eq!(selection["Offset"][1]["Count"], json!(NI - 1));
    assert_eq!(selection["Offset"][0]["Value"], json!(1));
    assert_eq!(selection["Offset"][1]["Value"], json!(1));
    // The frame is the grid's own.
    assert_eq!(horizon.json["Geometry"]["LocalCrs"]["Uuid"], json!(GRID_CRS));

    // The grid is the one input of the activity.
    assert_eq!(input_uuids(&plan), vec![GRID_UUID.to_string()]);
    assert!(says(&plan).contains(&"survey-designated"), "{:?}", says(&plan));
}

/// The refusals, each by name and each with the run accepted once the cause is
/// removed: the refusal is about the cause and not about the designation.
///
/// Break it: let the first node round to the nearest start without checking the
/// corners (the shifted grid is accepted), or drop the bounds check (the small
/// grid is accepted and the selection runs past its nodes), or skip the
/// `Grid2dRepresentation` check.
#[test]
fn a_designated_grid_that_does_not_fit_is_refused_by_name() {
    let run = |known: Known, choices: &Choices| plan(&with_grid(&lattice_export(), known), choices);
    let fine = || grid_known(Some(survey_grid_json(GRID_ORIGIN, 6, 8)));
    run(fine(), &on_grid()).unwrap_or_else(|why| panic!("{why}"));

    // Not in the package: nothing was read of it.
    let why = run(grid_known(None), &on_grid()).expect_err("accepted");
    assert!(
        why.contains("surveyGrid") && why.contains("not read from the package"),
        "{why}"
    );
    let nothing = Known::default();
    let why = run(nothing, &on_grid()).expect_err("accepted");
    assert!(
        why.contains("surveyGrid") && why.contains("without a reference"),
        "{why}"
    );

    // Not a grid.
    let mut other = fine();
    other.reference = Some(Ref::new(
        GRID_UUID,
        "resqml22.TriangulatedSetRepresentation",
        "a surface",
    ));
    let why = run(other, &on_grid()).expect_err("accepted");
    assert!(
        why.contains("surveyGrid") && why.contains("Grid2dRepresentation") && why.contains("TriangulatedSet"),
        "{why}"
    );

    // A grid whose points are not a lattice.
    let mut scattered = survey_grid_json(GRID_ORIGIN, 6, 8);
    scattered["Geometry"]["Points"] = json!({ "$type": "resqml22.Point3dExternalArray" });
    let why = run(grid_known(Some(scattered)), &on_grid()).expect_err("accepted");
    assert!(
        why.contains("surveyGrid") && why.contains("point lattice"),
        "{why}"
    );

    // A lattice that does not put the horizon's nodes on its own: 5 m east.
    let shifted = survey_grid_json([GRID_ORIGIN[0] + 5.0, GRID_ORIGIN[1]], 6, 8);
    let why = run(grid_known(Some(shifted)), &on_grid()).expect_err("accepted");
    assert!(
        why.contains("surveyGrid") && why.contains("apart") && why.contains("5.000"),
        "{why}"
    );

    // A grid too small for the horizon: it would take nodes (1, 2) to (4, 6).
    let small = survey_grid_json(GRID_ORIGIN, 3, 5);
    let why = run(grid_known(Some(small)), &on_grid()).expect_err("accepted");
    assert!(why.contains("surveyGrid") && why.contains("3 x 5"), "{why}");

    // Both a survey to write and a survey to lay on.
    let why = plan(
        &with_grid(&lattice_export(), fine()),
        &on_grid().set("survey", "write"),
    )
    .expect_err("accepted");
    assert!(why.contains("surveyGrid") && why.contains("write"), "{why}");
}

/// The tolerance is the one the lattice is fitted with: a grid half a metre off
/// is refused at the default millimetre and accepted when `positionTolerance`
/// says a metre.
///
/// Break it: compare against a fixed distance instead of `positionTolerance`.
#[test]
fn the_position_tolerance_decides_whether_a_designated_grid_matches() {
    let off = survey_grid_json([GRID_ORIGIN[0] + 0.5, GRID_ORIGIN[1]], 6, 8);
    let pieces = with_grid(&lattice_export(), grid_known(Some(off)));
    let why = plan(&pieces, &on_grid()).expect_err("accepted");
    assert!(why.contains("apart"), "{why}");
    plan(&pieces, &on_grid().set("positionTolerance", 1.0)).unwrap_or_else(|why| panic!("{why}"));
}

/// Samples that are no lattice are written as a point set, laid on no grid: the
/// designation is not used, and said so, and it is not recorded as an input.
///
/// Break it: record the grid as an input anyway, or drop the note.
#[test]
fn a_designated_grid_is_not_used_by_samples_that_are_no_lattice() {
    let known = grid_known(Some(survey_grid_json(GRID_ORIGIN, 6, 8)));
    let plan = planned(&with_grid(&export(SYSTEM, "TIME", &moved()), known), &choices());
    assert_eq!(of_type(&plan, "resqml22.PointSetRepresentation").len(), 1);
    assert!(says(&plan).contains(&"survey-grid-unused"), "{:?}", says(&plan));
    assert!(input_uuids(&plan).is_empty());
}

// -- 12 -----------------------------------------------------------------------
// On part of a designated grid, at a step of 2, read back through the reader.

/// **A horizon laid on part of a grid of the package, every other node, reads
/// back node by node** - the selection followed through the grid by the
/// reader of the workspace, the grid read by the reader of a package.
///
/// The grid is fabricated here, in the package: 9 x 12 nodes from
/// `ORIGIN - 1 * INLINE_STEP / 2 - 3 * CROSSLINE_STEP / 2`, steps half the
/// horizon's (6.25 m along the same two directions). The horizon's node
/// `(j, i)` is then the grid's node `(1 + 2 j, 3 + 2 i)`, so the selection is
/// `StartValue` = `1 * 12 + 3` = 15 (*"iStart + jStart\*ni"*, `ni` the grid's
/// fastest count) and an `Offset` of 2 per axis over `NJ - 1` and `NI - 1`
/// intervals (common TRG 2.3 §6.42 p. 128: the offsets are per dimension,
/// linearised by the counts of the support). Each node read back is the
/// export's own (`node`), the hole a NaN.
///
/// The grid's `Known` is what `read::pieces_of_object` makes of the stored
/// object, as a run on a real package gets it.
///
/// Break it: read the selection with the selection's own counts instead of
/// the grid's in `energyml_geometry::derived::indices_on` (every row after the
/// first moves), write `StartValue` in the horizon's extents, or write the
/// steps of 1 (the horizon would be matched at half its size and refused).
#[test]
fn a_horizon_on_part_of_a_grid_every_other_node_reads_back_node_by_node() {
    let half = |step: [f64; 2]| [step[0] / 2.0, step[1] / 2.0];
    let (inline_half, crossline_half) = (half(INLINE_STEP), half(CROSSLINE_STEP));
    let origin = [
        ORIGIN[0] - inline_half[0] - 3.0 * crossline_half[0],
        ORIGIN[1] - inline_half[1] - 3.0 * crossline_half[1],
    ];
    let (grid_nj, grid_ni) = (9usize, 12usize);
    let mut grid = survey_grid_json(origin, grid_nj, grid_ni);
    // 6.25 m bins: the same directions, half the spacing.
    for dimension in grid["Geometry"]["Points"]["Dimension"].as_array_mut().unwrap() {
        dimension["Spacing"]["Value"] = json!(6.25);
    }
    grid["schemaVersion"] = json!("2.2");
    grid["Citation"] = json!({
        "$type": "eml23.Citation",
        "Title": "ST0202 grid",
        "Originator": "tests/seismic_horizon.rs",
        "Creation": "2026-12-20T00:00:00Z",
        "Format": "tests/seismic_horizon.rs",
    });
    let schemas = Arc::new(energyml_schemas::all());
    let mut store = energyml_build::epc::open(None, "survey.epc", schemas.clone()).expect("an empty package");
    // The grid's frame is in the package too, as the reader of a package
    // expects: a time compound over EPSG:23031, written by `crs`.
    let frame = Registry::new()
        .plan(
            "crs",
            &Pieces::empty(),
            &Choices::new()
                .set("epsg", 23031)
                .set("axis", "time")
                .set("timeUom", "ms"),
            &Identity::derived(),
            &when(),
        )
        .expect("a time frame");
    let made = energyml_build::apply::apply(&frame, &mut store, &when());
    assert!(made.invalid.is_empty() && made.refused.is_empty(), "{made:?}");
    let compound = frame.of_role("crs").next().expect("the compound");
    grid["Geometry"]["LocalCrs"] = json!({
        "$type": "eml23.DataObjectReference",
        "Uuid": compound.uuid,
        "QualifiedType": compound.qualified_type,
        "Title": compound.title,
    });
    let decoded = energyml_core::json::read_value(&grid, &schemas).expect("the grid decodes");
    store.put(decoded.root).expect("the grid is a part");
    let known = energyml_build::read::pieces_of_object(&store, GRID_UUID)
        .expect("the grid reads back")
        .into_iter()
        .find_map(|(_, source)| match source {
            Source::Object(known) => Some(known),
            _ => None,
        })
        .expect("the grid as an object");

    let plan = planned(&with_grid(&lattice_export(), known), &on_grid());
    let horizon = only_role(&plan, "representation");
    let selection =
        &horizon.json["Geometry"]["Points"]["SupportingGeometry"]["NodeIndicesOnSupportingRepresentation"];
    assert_eq!(selection["StartValue"], json!(15));
    assert_eq!(selection["Offset"][0]["Value"], json!(2));
    assert_eq!(selection["Offset"][1]["Value"], json!(2));
    assert_eq!(selection["Offset"][0]["Count"], json!(NJ - 1));
    assert_eq!(selection["Offset"][1]["Count"], json!(NI - 1));

    // The horizon written beside the grid, then read the way any consumer does.
    let made = energyml_build::apply::apply_with(&plan, &mut store, &when(), false);
    assert!(made.invalid.is_empty(), "{:#?}", made.invalid);
    assert!(made.refused.is_empty(), "{:?}", made.refused);
    let object = store
        .get_object(&horizon.uuid)
        .expect("the horizon is in the package");
    let source = Served {
        store: &store,
        plan: &plan,
    };
    let geometry = energyml_geometry::geometry::of(object.as_reflect(), &source).expect("the horizon reads");
    let patch = &geometry.patches[0];
    assert_eq!(patch.points.len(), NJ * NI);
    for j in 0..NJ {
        for i in 0..NI {
            let got = patch.points[j * NI + i];
            let [x, y, z] = node(INLINE_STEP, j, i);
            for (name, read, want) in [("x", got[0], x), ("y", got[1], y)] {
                assert!(
                    (read - want).abs() < 1e-6,
                    "node (inline rank {j}, crossline rank {i}) {name}: {read} != {want}"
                );
            }
            if (j, i) == HOLE {
                assert!(got[2].is_nan(), "the hole reads back as NaN, got {}", got[2]);
            } else {
                assert!((got[2] - z).abs() < 1e-6, "node ({j}, {i}) z: {} != {z}", got[2]);
            }
        }
    }
}

/// The grid's frame decides before the distance: a `sourceEpsg` that is not
/// the EPSG code of the grid frame's projected system is refused on
/// `sourceEpsg`, naming both codes; the same code is accepted. The grid is in
/// the frame its `Known` states (`crs_epsg`, what the reader of a package
/// fills from the frame's `ProjectedEpsgCrs`).
///
/// Break it: drop the comparison in `seismic_writer::reused_frame` (EPSG:2154
/// is accepted and only noted), or compare with the wrong side.
#[test]
fn a_source_epsg_other_than_the_designated_grid_s_is_refused_naming_both() {
    let in_23031 = || {
        let mut known = grid_known(Some(survey_grid_json(GRID_ORIGIN, 6, 8)));
        known.crs = Some(Ref::new(
            GRID_CRS,
            "eml23.LocalEngineeringCompoundCrs",
            "survey frame",
        ));
        known.crs_epsg = Some(23031);
        known
    };
    let why = plan(
        &with_grid(&lattice_export(), in_23031()),
        &on_grid().set("sourceEpsg", 2154),
    )
    .expect_err("accepted");
    assert!(
        why.contains("sourceEpsg") && why.contains("EPSG:2154") && why.contains("EPSG:23031"),
        "{why}"
    );
    let plan = planned(
        &with_grid(&lattice_export(), in_23031()),
        &on_grid().set("sourceEpsg", 23031),
    );
    assert!(says(&plan).contains(&"frame-from-survey"), "{:?}", says(&plan));
    // The grid's frame is recorded as `crs`, the grid as the `input`.
    let crs: Vec<&Value> = plan
        .activity
        .parameters
        .iter()
        .filter_map(|p| match p {
            Parameter::Object { title, reference } if title == "crs" => Some(reference),
            _ => None,
        })
        .collect();
    assert_eq!(crs.len(), 1, "{crs:?}");
    assert_eq!(crs[0]["Uuid"], json!(GRID_CRS));
}

/// A RESQML 2.0.1 grid is refused by name, never read half: its nodes are on a
/// `Grid2dPatch`, and a 2.2 horizon names a grid of its own release.
///
/// Break it: drop the release check in `seismic_writer::designated_grid` (the
/// refusal becomes a missing count, which does not say what to do).
#[test]
fn a_resqml_2_0_1_grid_is_refused_by_name() {
    let mut known = grid_known(Some(survey_grid_json(GRID_ORIGIN, 6, 8)));
    known.reference = Some(Ref::new(
        GRID_UUID,
        "resqml20.obj_Grid2dRepresentation",
        "ST0202 grid",
    ));
    let why = plan(&with_grid(&lattice_export(), known), &on_grid()).expect_err("accepted");
    assert!(
        why.contains("surveyGrid") && why.contains("RESQML 2.0.1") && why.contains("translate"),
        "{why}"
    );
}
