//! The objects a seismic horizon export becomes: the survey (a
//! `SeismicLatticeFeature`, the `GenericFeatureInterpretation` that interprets
//! it and the survey's `Grid2dRepresentation`) and a horizon (a
//! `Grid2dRepresentation` over the survey's nodes, with the
//! `BoundaryFeature` and `HorizonInterpretation` it represents).
//!
//! # Why the horizon borrows its x, y
//!
//! A horizon picked on a survey is a *map over the survey's nodes*: its
//! x, y are the survey's, only the z is its own. RESQML states exactly that
//! with `Point3dZValueArray`, whose `SupportingGeometry` is a
//! `Point3dFromRepresentationLatticeArray` naming the survey grid and
//! selecting its nodes, and whose `ZValues` is the only array stored. Twenty
//! horizons then share one survey instead of storing its coordinates twenty
//! times (the reader side is `energyml_geometry::derived`).
//!
//! # Rules this file follows
//!
//! - **Slow axis first.** The inline axis is the slow one, so the lattice
//!   dimensions, the selection offsets and the dataset shape all list inline
//!   first; `z[j * crossline.count + i]` is already in that order.
//! - **The selection counts per axis.** `NodeIndicesOnSupportingRepresentation`
//!   is an `IntegerLatticeArray` with one `Offset` per axis of the support,
//!   each selecting `Count + 1` nodes; `StartValue` is the flattened start
//!   (here 0). The reader's reading (`derived::indices_on`) is what settles
//!   it: RESQML TRG 2.2 states the business rule on
//!   `ParametricLineFromRepresentationLatticeArray` and the reader applies it to
//!   nodes as well. TODO(verify): the page of the RESQML TRG 2.2 entry.
//! - **Orthogonality is stated or left out.** `AllDimensionsAreOrthogonal`
//!   carries the business rule "If you don't know it or if only one lattice
//!   dimension is given, do not provide this element" (RESQML TRG 2.2,
//!   `Point3dLatticeArray`). A survey whose axes are measured not orthogonal
//!   gets no such element, and a note with the measured cosine.
//! - **Direction is a unit vector, Spacing the step length.** The lattice
//!   fit gives a displacement per node; splitting it keeps the two
//!   readings (a direction scaled by the spacing, or not) from disagreeing.
//!   The constant spacing array has `Count` = nodes - 1, as `grid` writes it.
//! - **Inline and crossline numbers are `IntegerLatticeArray` labels** on the
//!   `SeismicLatticeFeature` (`InlineLabels`, `CrosslineLabels`): a start
//!   value and one constant offset of `count - 1` increments.
//!
//! The horizon's feature and interpretation are written here rather than
//! through `support::represented_in`: that door is driven by the typed
//! `Written` block of a user-facing operation and does not write the
//! interpretation's `Domain`, which a horizon must state.

use serde_json::{Value, json};

use energyml_analysis::seismic_lattice::Lattice;

use crate::operation::{Context, Dataset, Made, NewObject, Note, Numbers, Refusal};

use super::support;

/// The survey's objects.
pub(crate) struct SurveyWritten {
    /// Roles: `survey` (feature), `survey-interpretation`, `survey-grid`.
    pub objects: Vec<NewObject>,
    /// `eml23.DataObjectReference` to the survey `Grid2dRepresentation`.
    pub grid: Value,
    /// What the writing said of the lattice.
    pub says: Vec<Note>,
}

/// The horizon's objects.
pub(crate) struct HorizonWritten {
    /// Roles: `feature`, `interpretation` (when created), `representation`.
    pub objects: Vec<NewObject>,
    /// The z values.
    pub datasets: Vec<Dataset>,
    /// The computed shape: the nodes, with z, as a grid.
    pub shape: Made,
    /// Holes, a non-orthogonal lattice.
    pub says: Vec<Note>,
}

/// The domain a horizon was picked in: `HorizonInterpretation/Domain`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Domain {
    /// Two-way time (`time` in `resqml22.Domain`).
    Time,
    /// Depth (`depth` in `resqml22.Domain`).
    Depth,
}

impl Domain {
    /// The enumeration's spelling in `resqml22.Domain`.
    fn word(self) -> &'static str {
        match self {
            Domain::Time => "time",
            Domain::Depth => "depth",
        }
    }
}

/// A `DataObjectReference`.
fn reference(uuid: &str, qualified_type: &str, title: &str) -> Value {
    json!({
        "$type": "eml23.DataObjectReference",
        "Uuid": uuid,
        "QualifiedType": qualified_type,
        "Title": title,
    })
}

/// A lattice of fewer than two nodes along an axis is no grid, and a z that
/// does not fill the lattice is not its heights: both refused by name before
/// anything is written.
fn check(lattice: &Lattice) -> Result<(), Refusal> {
    let (nj, ni) = (lattice.inline.count, lattice.crossline.count);
    if ni < 2 || nj < 2 {
        return Err(Refusal::on(
            "lattice",
            format!("a grid needs at least 2 nodes along each axis - {nj} inline x {ni} crossline given"),
        ));
    }
    if lattice.z.len() != nj * ni {
        return Err(Refusal::on(
            "lattice",
            format!(
                "{nj} x {ni} nodes take {} height(s) and {} were given",
                nj * ni,
                lattice.z.len()
            ),
        ));
    }
    Ok(())
}

/// The note a non-orthogonal lattice gets: `AllDimensionsAreOrthogonal` is
/// left out, and the reader is told why.
fn orthogonality_notes(lattice: &Lattice) -> Vec<Note> {
    if lattice.is_orthogonal() {
        return Vec::new();
    }
    vec![Note {
        key: "lattice-not-orthogonal",
        detail: format!(
            "the inline and crossline axes are not orthogonal (cosine {:.6}): `AllDimensionsAreOrthogonal` is not written",
            lattice.cosine
        ),
    }]
}

/// An `IntegerLatticeArray` of one axis: `count` values from `first`, `step`
/// apart - the labels of a numbering.
fn labels(first: i64, step: i64, count: usize) -> Value {
    json!({
        "$type": "eml23.IntegerLatticeArray",
        "StartValue": first,
        "Offset": [{
            "$type": "eml23.IntegerConstantArray",
            "Value": step,
            "Count": count.saturating_sub(1),
        }],
    })
}

/// One `Point3dLatticeDimension` from a step: a unit direction, a constant
/// spacing of the step's length over `count - 1` intervals.
fn dimension(axis: &str, step: [f64; 2], count: usize) -> Result<Value, Refusal> {
    let length = step[0].hypot(step[1]);
    if !(length.is_finite() && length > 0.0) {
        return Err(Refusal::on(
            "lattice",
            format!("the {axis} step must be a positive distance - {step:?} given"),
        ));
    }
    Ok(json!({
        "$type": "resqml22.Point3dLatticeDimension",
        "Direction": {
            "$type": "resqml22.Point3d",
            "Coordinate1": step[0] / length,
            "Coordinate2": step[1] / length,
            "Coordinate3": 0.0,
        },
        "Spacing": {
            "$type": "eml23.FloatingPointConstantArray",
            "Value": length,
            "Count": count - 1,
        },
    }))
}

/// **The survey**: its feature, the interpretation of the feature and the
/// grid over the lattice.
///
/// `crs` is the `LocalEngineeringCompoundCrs` the geometry names; `seed` and
/// `rank` derive every uuid, so two runs of one input write the same ones.
pub(crate) fn survey(
    title: &str,
    lattice: &Lattice,
    crs: &Value,
    seed: &str,
    cx: &Context<'_>,
    rank: &mut usize,
) -> Result<SurveyWritten, Refusal> {
    check(lattice)?;
    let (nj, ni) = (lattice.inline.count, lattice.crossline.count);
    // Slow axis (inline) first, as `grid` orders its dimensions.
    let slow = dimension("inline", lattice.inline_step, nj)?;
    let fast = dimension("crossline", lattice.crossline_step, ni)?;

    let feature_uuid = support::next_uuid(cx.identity, &format!("survey-feature:{seed}"), rank)?;
    let interpretation_uuid =
        support::next_uuid(cx.identity, &format!("survey-interpretation:{seed}"), rank)?;
    let grid_uuid = support::next_uuid(cx.identity, &format!("survey-grid:{seed}"), rank)?;
    let feature_title = format!("{title} - survey");
    let interpretation_title = format!("{title} - survey interpretation");
    let grid_title = format!("{title} - survey grid");
    let feature_type = "resqml22.SeismicLatticeFeature";
    let interpretation_type = "resqml22.GenericFeatureInterpretation";
    let grid_type = "resqml22.Grid2dRepresentation";

    let feature = json!({
        "$type": feature_type,
        "uuid": feature_uuid,
        "schemaVersion": "2.2",
        "Citation": support::citation(cx.when, &feature_title),
        // Made here from an export: no catalogue names this survey.
        "IsWellKnown": false,
        "CrosslineLabels": labels(
            lattice.crossline.first,
            lattice.crossline.increment,
            lattice.crossline.count,
        ),
        "InlineLabels": labels(
            lattice.inline.first,
            lattice.inline.increment,
            lattice.inline.count,
        ),
    });

    let interpretation = json!({
        "$type": interpretation_type,
        "uuid": interpretation_uuid,
        "schemaVersion": "2.2",
        "Citation": support::citation(cx.when, &interpretation_title),
        "InterpretedFeature": reference(&feature_uuid, feature_type, &feature_title),
    });

    let mut points = json!({
        "$type": "resqml22.Point3dLatticeArray",
        "Origin": {
            "$type": "resqml22.Point3d",
            "Coordinate1": lattice.origin[0],
            "Coordinate2": lattice.origin[1],
            "Coordinate3": 0.0,
        },
        "Dimension": [slow, fast],
    });
    // Stated only when measured: RESQML TRG 2.2 (Point3dLatticeArray) says to
    // leave the element out when it is not known.
    if lattice.is_orthogonal() {
        points["AllDimensionsAreOrthogonal"] = json!(true);
    }

    let grid = json!({
        "$type": grid_type,
        "uuid": grid_uuid,
        "schemaVersion": "2.2",
        "Citation": support::citation(cx.when, &grid_title),
        "RepresentedObject": reference(&interpretation_uuid, interpretation_type, &interpretation_title),
        "SurfaceRole": "map",
        "FastestAxisCount": ni,
        "SlowestAxisCount": nj,
        "Geometry": {
            "$type": "resqml22.PointGeometry",
            "LocalCrs": crs,
            "Points": points,
        },
    });

    let objects = vec![
        NewObject {
            uuid: feature_uuid,
            qualified_type: feature_type.to_string(),
            role: "survey".to_string(),
            title: feature_title,
            json: feature,
        },
        NewObject {
            uuid: interpretation_uuid,
            qualified_type: interpretation_type.to_string(),
            role: "survey-interpretation".to_string(),
            title: interpretation_title,
            json: interpretation,
        },
        NewObject {
            uuid: grid_uuid.clone(),
            qualified_type: grid_type.to_string(),
            role: "survey-grid".to_string(),
            title: grid_title.clone(),
            json: grid,
        },
    ];
    Ok(SurveyWritten {
        objects,
        grid: reference(&grid_uuid, grid_type, &grid_title),
        says: orthogonality_notes(lattice),
    })
}

/// **A horizon**: a grid whose points are the survey's nodes with the
/// lattice's z, and the feature and interpretation it represents unless an
/// `interpretation` is named.
///
/// `survey_grid` is the reference [`survey`] returned (or one of the package),
/// `file` the external HDF5 file the z values go to.
#[allow(clippy::too_many_arguments)]
pub(crate) fn horizon(
    title: &str,
    lattice: &Lattice,
    survey_grid: &Value,
    crs: &Value,
    interpretation: Option<&Value>,
    domain: Domain,
    file: &str,
    seed: &str,
    cx: &Context<'_>,
    rank: &mut usize,
) -> Result<HorizonWritten, Refusal> {
    check(lattice)?;
    let (nj, ni) = (lattice.inline.count, lattice.crossline.count);

    let mut objects = Vec::new();
    // What the grid represents: the interpretation named, or the one made.
    let represented = match interpretation {
        Some(named) => named.clone(),
        None => {
            let feature_uuid = support::next_uuid(cx.identity, &format!("horizon-feature:{seed}"), rank)?;
            let interpretation_uuid =
                support::next_uuid(cx.identity, &format!("horizon-interpretation:{seed}"), rank)?;
            let feature_title = format!("{title} - horizon");
            let interpretation_title = format!("{title} - horizon interpretation");
            let feature_type = "resqml22.BoundaryFeature";
            let interpretation_type = "resqml22.HorizonInterpretation";
            objects.push(NewObject {
                uuid: feature_uuid.clone(),
                qualified_type: feature_type.to_string(),
                role: "feature".to_string(),
                title: feature_title.clone(),
                json: json!({
                    "$type": feature_type,
                    "uuid": feature_uuid,
                    "schemaVersion": "2.2",
                    "Citation": support::citation(cx.when, &feature_title),
                    "IsWellKnown": false,
                }),
            });
            objects.push(NewObject {
                uuid: interpretation_uuid.clone(),
                qualified_type: interpretation_type.to_string(),
                role: "interpretation".to_string(),
                title: interpretation_title.clone(),
                json: json!({
                    "$type": interpretation_type,
                    "uuid": interpretation_uuid,
                    "schemaVersion": "2.2",
                    "Citation": support::citation(cx.when, &interpretation_title),
                    "Domain": domain.word(),
                    "InterpretedFeature": reference(&feature_uuid, feature_type, &feature_title),
                }),
            });
            reference(&interpretation_uuid, interpretation_type, &interpretation_title)
        }
    };

    let uuid = support::next_uuid(cx.identity, &format!("horizon:{seed}"), rank)?;
    let path = format!("/resqml22/{uuid}/z");
    let (nj_i, ni_i) = (nj as i64, ni as i64);

    // Every node of the survey, slow axis first: start 0, a step of 1 along
    // each axis, `count - 1` increments (an axis selects `Count + 1` nodes).
    let axis = |count: usize| {
        json!({
            "$type": "eml23.IntegerConstantArray",
            "Value": 1,
            "Count": count - 1,
        })
    };
    let object = json!({
        "$type": "resqml22.Grid2dRepresentation",
        "uuid": uuid,
        "schemaVersion": "2.2",
        "Citation": support::citation(cx.when, title),
        "RepresentedObject": represented,
        "SurfaceRole": "pick",
        "FastestAxisCount": ni,
        "SlowestAxisCount": nj,
        "Geometry": {
            "$type": "resqml22.PointGeometry",
            "LocalCrs": crs,
            "Points": {
                "$type": "resqml22.Point3dZValueArray",
                "SupportingGeometry": {
                    "$type": "resqml22.Point3dFromRepresentationLatticeArray",
                    "NodeIndicesOnSupportingRepresentation": {
                        "$type": "eml23.IntegerLatticeArray",
                        "StartValue": 0,
                        "Offset": [axis(nj), axis(ni)],
                    },
                    "SupportingRepresentation": survey_grid,
                },
                "ZValues": {
                    "$type": "eml23.FloatingPointExternalArray",
                    "Values": support::external(file, &path, &[nj_i, ni_i]),
                },
            },
        },
    });
    objects.push(NewObject {
        uuid: uuid.clone(),
        qualified_type: "resqml22.Grid2dRepresentation".to_string(),
        role: "representation".to_string(),
        title: title.to_string(),
        json: object,
    });

    // The computed shape: the survey's fitted node positions with this z.
    let points: Vec<[f64; 3]> = (0..nj)
        .flat_map(|j| (0..ni).map(move |i| (j, i)))
        .map(|(j, i)| {
            let [x, y] = lattice.position(j, i);
            [x, y, lattice.z[j * ni + i]]
        })
        .collect();
    let shape = support::made_root(
        title,
        &uuid,
        energyml_geometry::geometry::Geometry {
            kind: "grid",
            patches: vec![energyml_geometry::geometry::Patch {
                index: 0,
                node_offset: 0,
                points,
                topology: energyml_geometry::geometry::Topology::Grid {
                    fastest: ni,
                    slowest: nj,
                },
                closed: Vec::new(),
            }],
        },
    );

    let mut says = Vec::new();
    let holes = lattice.z.iter().filter(|z| !z.is_finite()).count();
    if holes > 0 {
        says.push(Note {
            key: "holes",
            detail: format!(
                "{holes} of {} node(s) have no height and are written as NaN",
                nj * ni
            ),
        });
    }
    says.extend(orthogonality_notes(lattice));

    Ok(HorizonWritten {
        objects,
        datasets: vec![Dataset {
            file: file.to_string(),
            path,
            dimensions: vec![nj_i, ni_i],
            values: Numbers::F64(lattice.z.clone()),
        }],
        shape,
        says,
    })
}
