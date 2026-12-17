//! Growing data objects: the catalogue read from the type metadata, the index
//! of a part, split and compose, and the selection by index range.
//!
//! Sources:
//!
//! - the WITSML 2.1 XSD (`Trajectory.xsd`, `MudLogReport.xsd`,
//!   `WellboreGeology.xsd`, `WellboreGeometry.xsd`): each of the six growing
//!   types extends `eml:AbstractMdGrowingObject`, its part type extends
//!   `eml:AbstractMdGrowingPart` (`TrajectoryStation`) or
//!   `eml:AbstractMdIntervalGrowingPart` (the five others);
//! - the EML 2.3 XSD (`Abstract.xsd`, `BaseTypes.xsd`): where the index, its
//!   unit and its datum are;
//! - the ETP 1.2 specification (Doc v1.1): section 11.2.2, row 13 (p. 241), a
//!   part must have the header's unit and datum; section 11.3.5 (p. 256), a uid
//!   is unique within its object; section 11.2.2.1.1 (p. 242), the example of
//!   `includeOverlappingIntervals`; section 11.2.2.1.2 (pp. 242-243), its logic,
//!   bounds included.
//!
//! Every object is built here by hand: no file is read.

use std::collections::BTreeSet;
use std::fmt::Debug;

use energyml_core::growing::IndexKind;
use energyml_core::reflect::{EnergymlType, TypeInfoFn};
use energyml_core::registry::DynObject;
use energyml_core::xml::XmlText;
use energyml_domain::growing::{self, GrowingError, MdRange, PartIndex};
use energyml_eml_2_3 as eml23;
use energyml_witsml_2_1 as witsml;

// ---------------------------------------------------------------------------
// The catalogue
// ---------------------------------------------------------------------------

/// Every non-EML version the workspace registers, and the generated enum of the
/// concrete subtypes of `AbstractGrowingObject` in it, when its schema has one.
///
/// A version registered and missing here fails
/// `the_catalogue_is_the_generated_abstract_growing_object_of_each_version`: a
/// new release (WITSML 2.2) must say here whether it has growing objects.
const ROOTS: &[(&str, &str, Option<TypeInfoFn>)] = &[
    ("prodml", "2.0", None),
    ("prodml", "2.2", None),
    ("prodml", "2.3", None),
    ("resqml", "2.0.1", None),
    ("resqml", "2.2", None),
    ("resqml", "2.2_dev3", None),
    // The WITSML 2.0 schema has no `AbstractGrowingObject`: its growing
    // objects are not read from inheritance, and are not growing here.
    ("witsml", "2.0", None),
    (
        "witsml",
        "2.1",
        Some(<witsml::AbstractGrowingObject as EnergymlType>::type_info),
    ),
];

/// The six growing types of WITSML 2.1, as the XSD writes them: the qualified
/// type, its part type, the element holding the parts, and the index of a part.
const WITSML_21_XSD: &[(&str, &str, &str, IndexKind)] = &[
    (
        "witsml21.Trajectory",
        "TrajectoryStation",
        "TrajectoryStation",
        IndexKind::Md,
    ),
    (
        "witsml21.MudLogReport",
        "MudlogReportInterval",
        "MudlogReportInterval",
        IndexKind::MdInterval,
    ),
    (
        "witsml21.CuttingsGeology",
        "CuttingsGeologyInterval",
        "CuttingsGeologyInterval",
        IndexKind::MdInterval,
    ),
    (
        "witsml21.InterpretedGeology",
        "InterpretedGeologyInterval",
        "InterpretedGeologyInterval",
        IndexKind::MdInterval,
    ),
    (
        "witsml21.ShowEvaluation",
        "ShowEvaluationInterval",
        "ShowEvaluationInterval",
        IndexKind::MdInterval,
    ),
    (
        "witsml21.WellboreGeometry",
        "WellboreGeometrySection",
        "WellboreGeometrySection",
        IndexKind::MdInterval,
    ),
];

/// The growing types derived from the metadata are, version by version, the
/// variants of the generated `AbstractGrowingObject` enum: two outputs of the
/// generator reached by different paths (the `base` links of the concrete types,
/// the variant list of the abstract one).
///
/// Break it: in `energyml-core/src/growing.rs`, drop `"AbstractMdGrowingObject"`
/// from `GROWING_OBJECT_BASES` (the WITSML 2.1 chain stops at that name).
#[test]
fn the_catalogue_is_the_generated_abstract_growing_object_of_each_version() {
    let registry = energyml_schemas::shared();
    let catalogue = registry.growing_catalogue();
    let mut checked = 0;
    for (package, version) in energyml_schemas::registered() {
        if package == "eml" {
            continue;
        }
        let row = ROOTS
            .iter()
            .find(|(p, v, _)| *p == package && *v == version)
            .unwrap_or_else(|| {
                panic!("{package} {version} is registered: say in ROOTS whether its schema has an AbstractGrowingObject")
            });
        let derived: BTreeSet<&str> = catalogue
            .facets()
            .iter()
            .filter(|f| f.package() == package && f.version() == version)
            .map(|f| f.object.name)
            .collect();
        let generated: BTreeSet<&str> = match row.2 {
            Some(root) => root()
                .variants
                .iter()
                .filter_map(|v| v.ty)
                .map(|ty| ty().name)
                .collect(),
            None => BTreeSet::new(),
        };
        assert_eq!(derived, generated, "{package} {version}");
        checked += 1;
    }
    assert!(
        checked >= ROOTS.len(),
        "every row of ROOTS is a registered version"
    );
}

/// Nothing that derives from a growing base is left unresolved.
///
/// Break it: in `energyml-core/src/growing.rs`, change the `element_type` of
/// `AbstractMdGrowingPart` in `PART_BASES` to `MdInterval`.
#[test]
fn every_type_derived_from_a_growing_base_is_resolved() {
    let registry = energyml_schemas::shared();
    let catalogue = registry.growing_catalogue();
    let unresolved: Vec<String> = catalogue
        .unresolved()
        .iter()
        .map(|u| format!("{}: {}", u.object.name, u.reason))
        .collect();
    assert!(unresolved.is_empty(), "{unresolved:#?}");
    assert!(!catalogue.facets().is_empty());
}

/// The catalogue of WITSML 2.1 is the XSD's: the six types, their part types,
/// the element holding the parts and the index of a part.
///
/// Break it: in `energyml-core/src/growing.rs`, swap the `index` of the two
/// measured-depth rows of `PART_BASES`.
#[test]
fn witsml_21_reads_as_its_xsd_says() {
    let registry = energyml_schemas::shared();
    let mut listed = BTreeSet::new();
    for (qualified, part, element, kind) in WITSML_21_XSD {
        let facet = registry
            .growing(qualified)
            .expect("a registered type")
            .unwrap_or_else(|| panic!("{qualified} is a growing data object"));
        assert_eq!(facet.qualified_type(), *qualified);
        assert_eq!((facet.package(), facet.version()), ("witsml", "2.1"));
        assert_eq!(facet.parts_element(), *element, "{qualified}");
        assert_eq!(facet.part.name, *part, "{qualified}");
        let accepted: Vec<&str> = facet.part_types.iter().map(|p| p.info.name).collect();
        assert_eq!(accepted, vec![*part], "{qualified}");
        assert_eq!(facet.index, *kind, "{qualified}");
        assert_eq!(
            facet.part_types[0].index_field.xml_name,
            kind.element(),
            "{qualified}"
        );
        assert_eq!(facet.header_index.xml_name, "Index", "{qualified}");
        listed.insert(*qualified);
    }
    let derived: BTreeSet<&str> = registry
        .growing_catalogue()
        .qualified_types()
        .filter(|q| q.starts_with("witsml21."))
        .collect();
    assert_eq!(derived, listed);
}

/// A known type that does not grow answers `None`; a name that is no type, an
/// error. A WITSML 2.1 `Log` is not a growing data object (ETP 1.2 section
/// 11.1.1, p. 226: *"Beginning with WITSML v2.0, Logs are no longer categorized
/// as growing data objects"*), and neither is a part.
///
/// Break it: make `GrowingCatalogue::of` answer the first facet for an unknown
/// key.
#[test]
fn a_known_type_that_does_not_grow_is_none_and_an_unknown_one_an_error() {
    let registry = energyml_schemas::shared();
    assert!(registry.growing("witsml21.Well").expect("a known type").is_none());
    assert!(registry.growing("witsml21.Log").expect("a known type").is_none());
    assert!(
        registry
            .growing("witsml20.Trajectory")
            .expect("a known type")
            .is_none()
    );
    let station = <witsml::TrajectoryStation as EnergymlType>::type_info();
    assert!(registry.growing_of(station).expect("a known type").is_none());
    let unknown = registry.growing("witsml21.NoSuchObject");
    assert!(
        matches!(unknown, Err(energyml_core::Error::UnknownType(_))),
        "{unknown:?}"
    );
}

// ---------------------------------------------------------------------------
// Objects built by hand
// ---------------------------------------------------------------------------

const UUID: &str = "6a1b0d55-0000-4000-8000-0000000000aa";
const DATUM: &str = "1d1b0d55-0000-4000-8000-000000000001";
const OTHER_DATUM: &str = "1d1b0d55-0000-4000-8000-000000000002";
const CREATED: &str = "2026-12-16T08:00:00Z";

fn unit(code: &str) -> eml23::UnitOfMeasureExt {
    eml23::UnitOfMeasureExt::from_xml_text(code).expect("a unit")
}

fn length(code: &str) -> eml23::LengthUomExt {
    eml23::LengthUomExt::from_xml_text(code).expect("a length unit")
}

fn reference(uuid: &str) -> eml23::DataObjectReference {
    eml23::DataObjectReference {
        uuid: uuid.to_string(),
        qualified_type: "eml23.ReferencePointInAWellbore".to_string(),
        title: "datum".to_string(),
        ..Default::default()
    }
}

fn citation(title: &str) -> eml23::Citation {
    eml23::Citation {
        title: title.to_string(),
        originator: "test".to_string(),
        creation: CREATED.to_string(),
        format: "test".to_string(),
        ..Default::default()
    }
}

fn index_of_header(
    uom: &str,
    datum: Option<&str>,
    direction: eml23::IndexDirection,
) -> eml23::GrowingObjectIndex {
    eml23::GrowingObjectIndex {
        index_kind: eml23::DataIndexKind::MeasuredDepth,
        uom: unit(uom),
        direction,
        datum: datum.map(reference),
        ..Default::default()
    }
}

fn interval(min: f64, max: f64, uom: &str, datum: Option<&str>) -> eml23::MdInterval {
    eml23::MdInterval {
        md_min: min,
        md_max: max,
        uom: length(uom),
        datum: datum.map(reference),
        ..Default::default()
    }
}

fn depth(md: f64, uom: &str, datum: Option<&str>) -> eml23::MeasuredDepth {
    eml23::MeasuredDepth {
        measured_depth: eml23::LengthMeasureExt {
            value: md,
            uom: length(uom),
        },
        datum: datum.map(reference),
    }
}

/// A station at `md` metres, with an inclination so that a nested measure is
/// carried by the copy.
fn station(uid: &str, md: f64) -> witsml::TrajectoryStation {
    witsml::TrajectoryStation {
        uid: uid.to_string(),
        creation: CREATED.to_string(),
        last_update: CREATED.to_string(),
        md: depth(md, "m", None),
        incl: Some(eml23::PlaneAngleMeasure {
            value: md / 100.0,
            uom: eml23::PlaneAngleUom::from_xml_text("dega").expect("an angle unit"),
        }),
        ..Default::default()
    }
}

/// A growing object of WITSML 2.1 in metres on `DATUM`, increasing, holding
/// `$parts` in its field `$field`.
macro_rules! growing_object {
    ($ty:ident, $field:ident, $parts:expr) => {
        witsml::$ty {
            uuid: UUID.to_string(),
            schema_version: "2.1".to_string(),
            citation: citation(stringify!($ty)),
            index: index_of_header("m", Some(DATUM), eml23::IndexDirection::Increasing),
            md_interval: Some(interval(100.0, 400.0, "m", None)),
            $field: $parts,
            ..Default::default()
        }
    };
}

/// An interval part of WITSML 2.1 in metres.
macro_rules! interval_part {
    ($ty:ident, $uid:expr, $min:expr, $max:expr, $datum:expr) => {
        witsml::$ty {
            uid: $uid.to_string(),
            creation: CREATED.to_string(),
            last_update: CREATED.to_string(),
            md_interval: interval($min, $max, "m", $datum),
            ..Default::default()
        }
    };
}

fn trajectory(stations: Vec<witsml::TrajectoryStation>) -> witsml::Trajectory {
    growing_object!(Trajectory, trajectory_station, stations)
}

fn refusal<T>(result: Result<T, GrowingError>) -> GrowingError {
    match result {
        Ok(_) => panic!("a refusal was expected"),
        Err(refused) => refused,
    }
}

fn uids(object: &dyn DynObject) -> Vec<String> {
    object
        .as_reflect()
        .downcast_ref::<witsml::Trajectory>()
        .expect("a trajectory")
        .trajectory_station
        .iter()
        .map(|s| s.uid.clone())
        .collect()
}

// ---------------------------------------------------------------------------
// Split and compose, both ways, on each of the six types
// ---------------------------------------------------------------------------

/// `object` splits into `header` and `parts`, and `header` with `parts` (given
/// in reverse) composes into `object`; the parts `split` gives compose back
/// into `object` too.
///
/// `header` is built by the test, not by `split`: the two sides are
/// independent.
fn both_ways<T, P>(object: T, header: T, parts: Vec<P>)
where
    T: DynObject + Clone + PartialEq + Debug + 'static,
    P: DynObject + Clone + PartialEq + Debug + 'static,
{
    let registry = energyml_schemas::shared();

    let split = growing::split(&registry, &object).expect("the object splits");
    assert_eq!(
        split.header.as_reflect().downcast_ref::<T>(),
        Some(&header),
        "the header is the object without its parts"
    );
    let bodies: Vec<P> = split
        .parts
        .iter()
        .map(|p| {
            p.body
                .as_reflect()
                .downcast_ref::<P>()
                .expect("a part of the part type")
                .clone()
        })
        .collect();
    assert_eq!(bodies, parts, "the parts are the object's, in document order");
    for (part, body) in split.parts.iter().zip(&parts) {
        let index = growing::part_index(&registry, body).expect("an index");
        assert_eq!(part.index, index);
    }

    let reversed: Vec<Box<dyn DynObject>> = parts
        .iter()
        .rev()
        .map(|p| Box::new(p.clone()) as Box<dyn DynObject>)
        .collect();
    let composed = growing::compose(&registry, &header, reversed).expect("the object composes");
    assert_eq!(composed.as_reflect().downcast_ref::<T>(), Some(&object));

    let bodies: Vec<Box<dyn DynObject>> = split.parts.into_iter().map(|p| p.body).collect();
    let again = growing::compose(&registry, split.header.as_ref(), bodies).expect("the split composes");
    assert_eq!(again.as_reflect().downcast_ref::<T>(), Some(&object));
}

/// Break it (for each of the six): in `parts.rs`, `split`, skip the
/// `set_field` that empties the part element.
#[test]
fn a_trajectory_splits_and_composes_both_ways() {
    let stations = vec![station("s1", 100.0), station("s2", 200.0), station("s3", 400.0)];
    both_ways(trajectory(stations.clone()), trajectory(Vec::new()), stations);
}

/// A mud log report interval carries a nested cuttings interval: the copy must
/// carry it too.
#[test]
fn a_mud_log_report_splits_and_composes_both_ways() {
    let mut first = interval_part!(MudlogReportInterval, "m1", 100.0, 200.0, None);
    first.cuttings_geology_interval = Some(interval_part!(CuttingsGeologyInterval, "c0", 100.0, 150.0, None));
    let parts = vec![
        first,
        interval_part!(MudlogReportInterval, "m2", 200.0, 400.0, Some(DATUM)),
    ];
    both_ways(
        growing_object!(MudLogReport, mudlog_report_interval, parts.clone()),
        growing_object!(MudLogReport, mudlog_report_interval, Vec::new()),
        parts,
    );
}

#[test]
fn a_cuttings_geology_splits_and_composes_both_ways() {
    let parts = vec![
        interval_part!(CuttingsGeologyInterval, "c1", 100.0, 200.0, None),
        interval_part!(CuttingsGeologyInterval, "c2", 200.0, 400.0, Some(DATUM)),
    ];
    both_ways(
        growing_object!(CuttingsGeology, cuttings_geology_interval, parts.clone()),
        growing_object!(CuttingsGeology, cuttings_geology_interval, Vec::new()),
        parts,
    );
}

#[test]
fn an_interpreted_geology_splits_and_composes_both_ways() {
    let parts = vec![
        interval_part!(InterpretedGeologyInterval, "i1", 100.0, 200.0, None),
        interval_part!(InterpretedGeologyInterval, "i2", 200.0, 400.0, Some(DATUM)),
    ];
    both_ways(
        growing_object!(InterpretedGeology, interpreted_geology_interval, parts.clone()),
        growing_object!(InterpretedGeology, interpreted_geology_interval, Vec::new()),
        parts,
    );
}

#[test]
fn a_show_evaluation_splits_and_composes_both_ways() {
    let parts = vec![
        interval_part!(ShowEvaluationInterval, "e1", 100.0, 200.0, None),
        interval_part!(ShowEvaluationInterval, "e2", 200.0, 400.0, Some(DATUM)),
    ];
    both_ways(
        growing_object!(ShowEvaluation, show_evaluation_interval, parts.clone()),
        growing_object!(ShowEvaluation, show_evaluation_interval, Vec::new()),
        parts,
    );
}

#[test]
fn a_wellbore_geometry_splits_and_composes_both_ways() {
    let parts = vec![
        interval_part!(WellboreGeometrySection, "w1", 100.0, 200.0, None),
        interval_part!(WellboreGeometrySection, "w2", 200.0, 400.0, Some(DATUM)),
    ];
    both_ways(
        growing_object!(WellboreGeometry, wellbore_geometry_section, parts.clone()),
        growing_object!(WellboreGeometry, wellbore_geometry_section, Vec::new()),
        parts,
    );
}

// ---------------------------------------------------------------------------
// The index of a part, and what is refused
// ---------------------------------------------------------------------------

/// A station is read as a point, an interval part as an interval, each with
/// its unit and datum, from the elements EML 2.3 declares (`Md`, an
/// `eml:MeasuredDepth`; `MdInterval`, an `eml:MdInterval`).
///
/// Break it: in `index.rs`, `read_part_index`, read `MdMax` for `min`.
#[test]
fn a_part_index_is_read_by_the_part_type() {
    let registry = energyml_schemas::shared();
    assert_eq!(
        growing::part_index(&registry, &station("s1", 1234.5)).expect("an index"),
        PartIndex::Point {
            md: 1234.5,
            uom: "m".to_string(),
            datum: None
        }
    );
    let section = interval_part!(WellboreGeometrySection, "w1", 10.0, 20.0, Some(DATUM));
    assert_eq!(
        growing::part_index(&registry, &section).expect("an index"),
        PartIndex::Interval {
            min: 10.0,
            max: 20.0,
            uom: "m".to_string(),
            datum: Some(DATUM.to_string())
        }
    );
    let refused = refusal(growing::part_index(&registry, &witsml::Well::default()));
    assert!(matches!(refused, GrowingError::NotAPart { .. }), "{refused}");
    let upside_down = interval_part!(WellboreGeometrySection, "w2", 20.0, 10.0, None);
    let refused = refusal(growing::part_index(&registry, &upside_down));
    assert!(matches!(refused, GrowingError::InvalidIndex { .. }), "{refused}");
}

/// A part that is not of its object's part type is refused, by `check_part`
/// and by `compose`.
///
/// Break it: in `index.rs`, `check_against`, accept any type the catalogue
/// knows as a part (`registry.growing_catalogue().part(info)`).
#[test]
fn a_part_of_another_type_is_refused() {
    let registry = energyml_schemas::shared();
    let header = trajectory(Vec::new());
    let foreign = interval_part!(MudlogReportInterval, "x", 0.0, 1.0, None);
    let refused = refusal(growing::check_part(&registry, &header, &foreign));
    assert!(matches!(refused, GrowingError::WrongPartType { .. }), "{refused}");
    let refused = refusal(growing::compose(
        &registry,
        &header,
        vec![Box::new(foreign) as Box<dyn DynObject>],
    ));
    assert!(matches!(refused, GrowingError::WrongPartType { .. }), "{refused}");
}

/// A part in another unit than its header index is refused (ETP 1.2 section
/// 11.2.2, row 13, p. 241), by `check_part` and by `split`.
///
/// Break it: in `index.rs`, `check_against`, drop the unit comparison.
#[test]
fn a_part_in_another_unit_is_refused() {
    let registry = energyml_schemas::shared();
    let in_feet = witsml::TrajectoryStation {
        md: depth(330.0, "ft", None),
        ..station("s1", 330.0)
    };
    let refused = refusal(growing::check_part(&registry, &trajectory(Vec::new()), &in_feet));
    assert!(matches!(refused, GrowingError::UnitMismatch { .. }), "{refused}");
    let refused = refusal(growing::split(&registry, &trajectory(vec![in_feet])));
    assert!(matches!(refused, GrowingError::UnitMismatch { .. }), "{refused}");
}

/// A part on another datum than its header index is refused (row 13); a part
/// that names no datum takes its header's; a part that names one under a header
/// that names none is refused.
///
/// Break it: in `index.rs`, `check_against`, make `(None, Some(_))` true.
#[test]
fn a_part_on_another_datum_is_refused() {
    let registry = energyml_schemas::shared();
    let on = |datum: Option<&str>| witsml::TrajectoryStation {
        md: depth(100.0, "m", datum),
        ..station("s1", 100.0)
    };
    let header = trajectory(Vec::new());
    let refused = refusal(growing::check_part(&registry, &header, &on(Some(OTHER_DATUM))));
    assert!(matches!(refused, GrowingError::DatumMismatch { .. }), "{refused}");
    assert!(growing::check_part(&registry, &header, &on(Some(DATUM))).is_ok());
    assert!(growing::check_part(&registry, &header, &on(None)).is_ok());

    let no_datum = witsml::Trajectory {
        index: index_of_header("m", None, eml23::IndexDirection::Increasing),
        ..trajectory(Vec::new())
    };
    let refused = refusal(growing::check_part(&registry, &no_datum, &on(Some(DATUM))));
    assert!(matches!(refused, GrowingError::DatumMismatch { .. }), "{refused}");
    assert!(growing::check_part(&registry, &no_datum, &on(None)).is_ok());
}

/// `compose` orders the parts by index, in the direction the header declares,
/// and keeps two parts with the same index in the order given.
///
/// Break it: in `parts.rs`, `compose`, use `sort_unstable_by` and reverse the
/// given order first, or drop the `decreasing` branch.
#[test]
fn compose_orders_by_index_and_keeps_ties_in_the_order_given() {
    let registry = energyml_schemas::shared();
    let given = || {
        vec![
            Box::new(station("c", 300.0)) as Box<dyn DynObject>,
            Box::new(station("b2", 200.0)),
            Box::new(station("a", 100.0)),
            Box::new(station("b1", 200.0)),
        ]
    };
    let up = growing::compose(&registry, &trajectory(Vec::new()), given()).expect("composes");
    assert_eq!(uids(up.as_ref()), ["a", "b2", "b1", "c"]);

    let downwards = witsml::Trajectory {
        index: index_of_header("m", Some(DATUM), eml23::IndexDirection::Decreasing),
        ..trajectory(Vec::new())
    };
    let down = growing::compose(&registry, &downwards, given()).expect("composes");
    assert_eq!(uids(down.as_ref()), ["c", "b2", "b1", "a"]);

    let unordered = witsml::Trajectory {
        index: index_of_header("m", Some(DATUM), eml23::IndexDirection::Unordered),
        ..trajectory(Vec::new())
    };
    let refused = refusal(growing::compose(&registry, &unordered, given()));
    assert!(matches!(refused, GrowingError::Unordered { .. }), "{refused}");
}

/// `compose` refuses a header that already holds parts, and two parts with one
/// uid (ETP 1.2 section 11.3.5, p. 256); `split` refuses an object that is not
/// a growing data object.
///
/// Break it: in `parts.rs`, make `unique` always return `Ok(())`.
#[test]
fn what_compose_and_split_refuse() {
    let registry = energyml_schemas::shared();
    let full = trajectory(vec![station("s1", 100.0)]);
    let refused = refusal(growing::compose(&registry, &full, Vec::new()));
    assert!(
        matches!(refused, GrowingError::HeaderHasParts { count: 1, .. }),
        "{refused}"
    );

    let twice = vec![
        Box::new(station("s", 100.0)) as Box<dyn DynObject>,
        Box::new(station("s", 200.0)),
    ];
    let refused = refusal(growing::compose(&registry, &trajectory(Vec::new()), twice));
    assert!(matches!(refused, GrowingError::DuplicateUid { .. }), "{refused}");

    let refused = refusal(growing::split(&registry, &witsml::Well::default()));
    assert!(matches!(refused, GrowingError::NotGrowing { .. }), "{refused}");
}

// ---------------------------------------------------------------------------
// The selection by index range
// ---------------------------------------------------------------------------

fn feet(min: f64, max: f64) -> PartIndex {
    PartIndex::Interval {
        min,
        max,
        uom: "ft".to_string(),
        datum: None,
    }
}

/// The three range parts of ETP 1.2 (Doc v1.1), section 11.2.2.1.1 EXAMPLE,
/// p. 242: *"Range Part 1: 1,000 to 2,000 ft / Range Part 2: 2,000 to 3,000 ft /
/// Range Part 3: 3,000 to 4,000 ft"*.
fn the_example_parts() -> Vec<PartIndex> {
    vec![feet(1000.0, 2000.0), feet(2000.0, 3000.0), feet(3000.0, 4000.0)]
}

fn select<'a>(
    parts: &'a [PartIndex],
    range: &MdRange,
    include_overlapping_intervals: bool,
) -> Vec<&'a PartIndex> {
    growing::select_by_range(parts, |p| p, range, include_overlapping_intervals)
}

fn range(start: f64, end: f64) -> MdRange {
    MdRange::new(start, end).expect("a range")
}

/// ETP 1.2 (Doc v1.1), section 11.2.2.1.1 EXAMPLE, p. 242: a request interval of
/// 1,500 to 3,500 ft. *"If the includeOverlappingIntervals flag is true, all 3
/// range parts are included"*; *"If the includeOverlappingIntervals flag is
/// false, only Range Part 2 is included"*.
///
/// Break it: in `range.rs`, `selects`, return `range.contains(top) &&
/// range.contains(base)` whatever the flag.
#[test]
fn the_overlapping_intervals_example_of_the_specification() {
    let parts = the_example_parts();
    let request = range(1500.0, 3500.0);
    assert_eq!(
        select(&parts, &request, true),
        vec![&parts[0], &parts[1], &parts[2]]
    );
    assert_eq!(select(&parts, &request, false), vec![&parts[1]]);
}

/// ETP 1.2 (Doc v1.1), section 11.2.2.1.2, p. 242: *"Operations/checks are
/// inclusive of the startIndex and endIndex parameters ( >=, <=)"*. Both edges
/// of the request, with both values of the flag.
///
/// Break it: in `range.rs`, `MdRange::contains`, write `>` for `>=` (start
/// edge) or `<` for `<=` (end edge).
#[test]
fn both_bounds_of_a_range_are_included() {
    let parts = the_example_parts();

    // 2,000 to 3,000 ft holds Range Part 2 whole, both edges included, and
    // touches Parts 1 and 3 at its edges.
    let exact = range(2000.0, 3000.0);
    assert_eq!(select(&parts, &exact, false), vec![&parts[1]]);
    assert_eq!(
        select(&parts, &exact, true),
        vec![&parts[0], &parts[1], &parts[2]]
    );

    // Start edge: from 2,000.5 ft, Part 2 is no longer whole within the range,
    // and Part 1 (ending at 2,000 ft) no longer touches it.
    let after_start = range(2000.5, 3000.0);
    assert!(select(&parts, &after_start, false).is_empty());
    assert_eq!(select(&parts, &after_start, true), vec![&parts[1], &parts[2]]);

    // End edge: up to 2,999.5 ft, the same on the other side.
    let before_end = range(2000.0, 2999.5);
    assert!(select(&parts, &before_end, false).is_empty());
    assert_eq!(select(&parts, &before_end, true), vec![&parts[0], &parts[1]]);
}

/// Case D of section 11.2.2.1.2 (p. 243): a range part that spans the request
/// interval is affected when the flag is true, and only then.
///
/// Break it: in `range.rs`, `selects`, drop the third clause.
#[test]
fn a_part_spanning_the_range_overlaps_it() {
    let parts = the_example_parts();
    let inside_part_2 = range(2200.0, 2800.0);
    assert_eq!(select(&parts, &inside_part_2, true), vec![&parts[1]]);
    assert!(select(&parts, &inside_part_2, false).is_empty());
}

/// A point part is a range part whose top and base are its depth: selected
/// exactly when its depth is within the range, bounds included.
///
/// Break it: in `index.rs`, `PartIndex::bounds`, return `(md, f64::INFINITY)`
/// for a point.
#[test]
fn a_point_part_is_selected_when_its_depth_is_in_the_range() {
    let point = vec![PartIndex::Point {
        md: 2000.0,
        uom: "ft".to_string(),
        datum: None,
    }];
    for flag in [true, false] {
        assert_eq!(select(&point, &range(2000.0, 3000.0), flag).len(), 1, "{flag}");
        assert_eq!(select(&point, &range(1000.0, 2000.0), flag).len(), 1, "{flag}");
        assert!(select(&point, &range(2000.5, 3000.0), flag).is_empty(), "{flag}");
    }
}

/// A range whose start exceeds its end, or that is not a number, is refused; a
/// range of one depth is a range.
///
/// Break it: in `range.rs`, `MdRange::new`, drop `start <= end`.
#[test]
fn a_range_that_is_not_an_interval_is_refused() {
    assert!(matches!(
        MdRange::new(3500.0, 1500.0),
        Err(GrowingError::InvalidRange { .. })
    ));
    assert!(matches!(
        MdRange::new(f64::NAN, 1500.0),
        Err(GrowingError::InvalidRange { .. })
    ));
    assert!(MdRange::new(1500.0, 1500.0).is_ok());
}
