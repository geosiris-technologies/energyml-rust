//! The objects a seismic horizon export becomes: a horizon (a
//! `Grid2dRepresentation` with the `BoundaryFeature` and
//! `HorizonInterpretation` it represents) and, only on request, a survey (a
//! `SeismicLatticeFeature`, the `GenericFeatureInterpretation` that interprets
//! it and the survey's `Grid2dRepresentation`).
//!
//! # Where the horizon's x, y come from
//!
//! - **By default, from the horizon itself** ([`Support::Own`]): the
//!   `SupportingGeometry` of its `Point3dZValueArray` is a
//!   `Point3dLatticeArray` (RESQML 2.2 `Geometry.xsd`: the supporting geometry
//!   of a `Point3dZValueArray` is any `AbstractPoint3dArray`), the form `grid`
//!   writes. No object is created for a survey this export does not hold.
//! - **From a survey grid** ([`Support::Laid`]): a horizon picked on a survey
//!   is a *map over the survey's nodes*: its x, y are the survey's, only the z
//!   is its own. RESQML states that with a
//!   `Point3dFromRepresentationLatticeArray` naming the survey grid and
//!   selecting its nodes, `ZValues` being the only array stored. Twenty
//!   horizons then share one survey instead of storing its coordinates twenty
//!   times (the reader side is `energyml_geometry::derived`). The grid is the
//!   one the caller designated, a survey of the package found by title, or one
//!   written here (`survey = write`).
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

use energyml_analysis::seismic_lattice::{Axis, Lattice};

use crate::declare::ObjectIn;
use crate::operation::{Context, Dataset, Made, NewObject, Note, Numbers, Refusal};
use crate::pieces::Ref;

use super::support::{self, Frame};
use super::written::FrameParams;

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

/// A lattice of fewer than two nodes along an axis is no grid: refused by name
/// before anything is written. A survey needs no more than this - it carries
/// no height of its own.
fn check_axes(lattice: &Lattice) -> Result<(), Refusal> {
    let (nj, ni) = (lattice.inline.count, lattice.crossline.count);
    if ni < 2 || nj < 2 {
        return Err(Refusal::on(
            "lattice",
            format!("a grid needs at least 2 nodes along each axis - {nj} inline x {ni} crossline given"),
        ));
    }
    Ok(())
}

/// [`check_axes`], and a z that must fill the lattice to be its heights: a
/// horizon is refused by name before anything is written.
fn check(lattice: &Lattice) -> Result<(), Refusal> {
    check_axes(lattice)?;
    let (nj, ni) = (lattice.inline.count, lattice.crossline.count);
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

/// **The one construction of a lattice's quadrillage**: a `Point3dLatticeArray`
/// (RESQML 2.2 `Geometry.xsd`, `Point3dLatticeArray`) with the lattice's origin
/// and its two dimensions, slow axis (inline) first, as `grid` orders them.
///
/// Written by the survey grid ([`survey`]) and by a horizon that carries its own
/// quadrillage ([`Support::Own`]): one construction, so the two agree.
fn lattice_array(lattice: &Lattice) -> Result<Value, Refusal> {
    check_axes(lattice)?;
    let (nj, ni) = (lattice.inline.count, lattice.crossline.count);
    let slow = dimension("inline", lattice.inline_step, nj)?;
    let fast = dimension("crossline", lattice.crossline_step, ni)?;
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
    Ok(points)
}

/// **The survey**: its feature, the interpretation of the feature and the
/// grid over the lattice. Written only on request (`survey = write`): by
/// default a horizon carries its own quadrillage and no survey is invented.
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
    let points = lattice_array(lattice)?;
    let (nj, ni) = (lattice.inline.count, lattice.crossline.count);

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

/// Where a horizon sits among the nodes of the survey grid it is laid on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placement {
    /// The ranks, on the survey's inline axis then its crossline axis, of the
    /// horizon's first node.
    pub start: [usize; 2],
    /// How many survey nodes lie between two nodes of the horizon, per axis.
    pub step: [usize; 2],
    /// The survey's extents: its inline count, then its crossline count.
    pub extent: [usize; 2],
}

/// A survey and the place a horizon takes on it.
pub(crate) struct OnSurvey<'a> {
    /// The survey's lattice - its geometry, no heights.
    pub survey: &'a Lattice,
    /// Where the horizon's nodes are on it.
    pub at: Placement,
}

/// Where a horizon's x, y come from.
pub(crate) enum Support<'a> {
    /// **The default**: the horizon carries its own quadrillage, a
    /// `Point3dLatticeArray` in the `SupportingGeometry` of its
    /// `Point3dZValueArray` - the form `grid` writes. No other object is
    /// referenced or created.
    Own,
    /// The horizon is a map over the nodes of a survey grid: a
    /// `Point3dFromRepresentationLatticeArray` naming it.
    Laid {
        /// The reference [`survey`] returned, or the one of a grid of the package.
        grid: &'a Value,
        /// Which of the grid's nodes the horizon takes; `None` covers them all.
        on: Option<&'a OnSurvey<'a>>,
    },
}

/// **A horizon**: a grid whose points are the lattice's nodes with its z, and
/// the feature and interpretation it represents unless an `interpretation` is
/// named. With [`Support::Own`] it states the quadrillage itself; with
/// [`Support::Laid`] it covers every node of the grid named, or, with `on`, the
/// grid's nodes from `on.at.start`, every `on.at.step`.
///
/// `file` is the external HDF5 file the z values go to.
///
/// What the selection states is what the reader applies
/// (`energyml_geometry::derived::indices_on`): `StartValue` is the flattened
/// start, `iStart + ni * jStart` in the survey's own extents, and each axis
/// steps along *its* axis of the survey, whatever the survey's extents.
#[allow(clippy::too_many_arguments)]
pub(crate) fn horizon_on(
    title: &str,
    lattice: &Lattice,
    base: Support<'_>,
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

    let (on, supporting_geometry) = match base {
        Support::Own => (None, lattice_array(lattice)?),
        Support::Laid { grid, on } => {
            // Slow axis first. On the whole survey: start 0 and a step of 1
            // along each axis; on a part of it, the flattened start of the
            // first node and the steps the placement measured. `count - 1`
            // increments (an axis selects `Count + 1` nodes).
            let (start, steps) = match on {
                Some(on) => (
                    (on.at.start[0] * on.at.extent[1] + on.at.start[1]) as i64,
                    [on.at.step[0] as i64, on.at.step[1] as i64],
                ),
                None => (0, [1, 1]),
            };
            let axis = |count: usize, step: i64| {
                json!({
                    "$type": "eml23.IntegerConstantArray",
                    "Value": step,
                    "Count": count - 1,
                })
            };
            (
                on,
                json!({
                    "$type": "resqml22.Point3dFromRepresentationLatticeArray",
                    "NodeIndicesOnSupportingRepresentation": {
                        "$type": "eml23.IntegerLatticeArray",
                        "StartValue": start,
                        "Offset": [axis(nj, steps[0]), axis(ni, steps[1])],
                    },
                    "SupportingRepresentation": grid,
                }),
            )
        }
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
                "SupportingGeometry": supporting_geometry,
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

    // The computed shape: the survey's fitted node positions with this z. On a
    // part of a survey these are the survey's own nodes, the ones a reader of
    // the written grid finds.
    let points: Vec<[f64; 3]> = (0..nj)
        .flat_map(|j| (0..ni).map(move |i| (j, i)))
        .map(|(j, i)| {
            let [x, y] = match on {
                Some(on) => on.survey.position(
                    on.at.start[0] + j * on.at.step[0],
                    on.at.start[1] + i * on.at.step[1],
                ),
                None => lattice.position(j, i),
            };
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

// ------------------------------------------------- horizons sharing a survey

/// Greatest common divisor, zero being the identity.
fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

/// One axis of a lattice: the inline one, or the crossline one.
fn axis_of(lattice: &Lattice, inline: bool) -> &Axis {
    if inline {
        &lattice.inline
    } else {
        &lattice.crossline
    }
}

/// Where a lattice puts the node numbered `inline`, `crossline` - beyond its
/// own nodes too: the affine map the samples were fitted to is extended, which
/// is what two numberings are compared by.
pub(crate) fn position_at(lattice: &Lattice, inline: i64, crossline: i64) -> [f64; 2] {
    let u = (inline - lattice.inline.first) as f64 / lattice.inline.increment as f64;
    let v = (crossline - lattice.crossline.first) as f64 / lattice.crossline.increment as f64;
    [
        lattice.origin[0] + u * lattice.inline_step[0] + v * lattice.crossline_step[0],
        lattice.origin[1] + u * lattice.inline_step[1] + v * lattice.crossline_step[1],
    ]
}

/// How far apart two lattices put the same indices, at worst.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Gap {
    /// The distance, in the unit of the plane of the frame.
    pub distance: f64,
    /// The inline number where it is measured.
    pub inline: i64,
    /// The crossline number where it is measured.
    pub crossline: i64,
}

/// The worst distance, over the four corners of the box both lattices cover,
/// between the positions they give one pair of indices. Zero when the two
/// are one application of the indices to x, y.
pub(crate) fn gap(a: &Lattice, b: &Lattice) -> Gap {
    let inlines = [
        a.inline.first.min(b.inline.first),
        a.inline.last().max(b.inline.last()),
    ];
    let crosslines = [
        a.crossline.first.min(b.crossline.first),
        a.crossline.last().max(b.crossline.last()),
    ];
    let mut worst = Gap {
        distance: 0.0,
        inline: inlines[0],
        crossline: crosslines[0],
    };
    for inline in inlines {
        for crossline in crosslines {
            let (p, q) = (
                position_at(a, inline, crossline),
                position_at(b, inline, crossline),
            );
            let distance = (p[0] - q[0]).hypot(p[1] - q[1]);
            if distance > worst.distance {
                worst = Gap {
                    distance,
                    inline,
                    crossline,
                };
            }
        }
    }
    worst
}

/// The survey lattice that holds every one of these lattices' nodes: the union
/// of their index boxes, on the finest numbering that has all their nodes.
///
/// The positions are the **first** lattice's - the caller has measured, with
/// [`gap`], that the others agree to its tolerance. No height: a survey
/// carries none.
pub(crate) fn union(members: &[&Lattice]) -> Lattice {
    let reference = members[0];
    let mut axes = [reference.inline, reference.crossline];
    for (at, inline) in [true, false].into_iter().enumerate() {
        let base = axis_of(reference, inline);
        let (mut increment, mut first, mut last) = (0i64, base.first, base.last());
        for member in members {
            let axis = axis_of(member, inline);
            // Every node of every member is a node of the union: the step
            // divides each member's step and the distance between firsts.
            increment = gcd(increment, axis.increment);
            increment = gcd(increment, axis.first - base.first);
            first = first.min(axis.first);
            last = last.max(axis.last());
        }
        axes[at] = Axis {
            first,
            increment,
            count: ((last - first) / increment) as usize + 1,
        };
    }
    let per_index = |step: [f64; 2], increment: i64| [step[0] / increment as f64, step[1] / increment as f64];
    let a = per_index(reference.inline_step, reference.inline.increment);
    let b = per_index(reference.crossline_step, reference.crossline.increment);
    let inline_step = [a[0] * axes[0].increment as f64, a[1] * axes[0].increment as f64];
    let crossline_step = [b[0] * axes[1].increment as f64, b[1] * axes[1].increment as f64];
    let norms = inline_step[0].hypot(inline_step[1]) * crossline_step[0].hypot(crossline_step[1]);
    let cosine = (inline_step[0] * crossline_step[0] + inline_step[1] * crossline_step[1]) / norms;
    Lattice {
        inline: axes[0],
        crossline: axes[1],
        origin: position_at(reference, axes[0].first, axes[1].first),
        inline_step,
        crossline_step,
        cosine,
        max_residual: members.iter().map(|one| one.max_residual).fold(0.0, f64::max),
        z: Vec::new(),
        holes: 0,
        valueless: 0,
    }
}

/// Where a horizon's nodes are among a survey's, or why they are not there:
/// the words say which numbers run outside which, for a refusal to carry.
pub(crate) fn place(survey: &Lattice, horizon: &Lattice) -> Result<Placement, String> {
    let mut start = [0usize; 2];
    let mut step = [0usize; 2];
    for (at, (name, inline)) in [("inline", true), ("crossline", false)].into_iter().enumerate() {
        let (s, h) = (axis_of(survey, inline), axis_of(horizon, inline));
        if h.first < s.first || h.last() > s.last() {
            return Err(format!(
                "its {name} numbers run from {} to {} and the survey's grid covers {} to {}",
                h.first,
                h.last(),
                s.first,
                s.last()
            ));
        }
        if (h.first - s.first) % s.increment != 0 || h.increment % s.increment != 0 {
            return Err(format!(
                "its {name} numbers (from {}, every {}) are not nodes of the survey's (from {}, every {})",
                h.first, h.increment, s.first, s.increment
            ));
        }
        start[at] = ((h.first - s.first) / s.increment) as usize;
        step[at] = (h.increment / s.increment) as usize;
    }
    Ok(Placement {
        start,
        step,
        extent: [survey.inline.count, survey.crossline.count],
    })
}

/// A survey the package already holds, read as far as a horizon needs.
pub(crate) struct Existing {
    /// The `SeismicLatticeFeature`.
    pub feature: Ref,
    /// The survey's grid - what the horizon is laid on.
    pub grid: Ref,
    /// The `LocalCrs` the grid names, as a reference.
    pub crs: Value,
    /// The grid's geometry: its axes, origin and steps - no height.
    pub lattice: Lattice,
}

/// The objects of the package of one type: the suffix of the qualified type
/// is the type, whatever the release.
fn of_type<'a>(
    inputs: &'a [ObjectIn],
    suffix: &'a str,
) -> impl Iterator<Item = (&'a Ref, &'a ObjectIn)> + 'a {
    inputs.iter().filter_map(move |one| {
        one.known
            .reference
            .as_ref()
            .filter(|reference| reference.qualified_type.ends_with(suffix))
            .map(|reference| (reference, one))
    })
}

/// A number written as a JSON integer, or as a whole float.
fn int_of(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        value
            .as_f64()
            .filter(|number| number.fract() == 0.0)
            .map(|number| number as i64)
    })
}

/// The axis an `IntegerLatticeArray` of labels numbers: its start, one
/// constant offset, and `Count + 1` values.
fn axis_from_labels(labels: &Value) -> Option<Axis> {
    let first = int_of(&labels["StartValue"])?;
    let offsets = labels["Offset"].as_array()?;
    let [offset] = offsets.as_slice() else {
        return None;
    };
    let increment = int_of(&offset["Value"])?;
    let count = usize::try_from(int_of(&offset["Count"])?).ok()? + 1;
    (increment > 0 && count >= 2).then_some(Axis {
        first,
        increment,
        count,
    })
}

/// The displacement a `Point3dLatticeDimension` makes from a node to the next:
/// its direction scaled by its constant spacing.
fn step_from_dimension(dimension: &Value, count: usize) -> Option<[f64; 2]> {
    let spacing = &dimension["Spacing"];
    if !spacing["$type"]
        .as_str()
        .is_none_or(|kind| kind.ends_with("FloatingPointConstantArray"))
    {
        return None;
    }
    if int_of(&spacing["Count"])? != count as i64 - 1 {
        return None;
    }
    let length = spacing["Value"].as_f64()?;
    let direction = &dimension["Direction"];
    Some([
        direction["Coordinate1"].as_f64()? * length,
        direction["Coordinate2"].as_f64()? * length,
    ])
}

/// **The survey of the package a horizon is laid on**, when the package holds
/// one titled like the survey: its `SeismicLatticeFeature` (titled `title`, or
/// `title - survey` as this crate titles the ones it writes), the generic
/// interpretation of that feature and the grid that represents it.
///
/// `None` when the package holds no such feature. A feature found whose grid
/// is missing, doubled or not a regular lattice is a **refusal**: writing a
/// second survey of the same title beside it would be choosing for the user.
/// The `Known::json` of each object is what is read.
pub(crate) fn existing_survey(title: &str, inputs: &[ObjectIn]) -> Result<Option<Existing>, Refusal> {
    let title = title.trim();
    let own = format!("{title} - survey");
    let features: Vec<(&Ref, &ObjectIn)> = of_type(inputs, "SeismicLatticeFeature")
        .filter(|(reference, _)| reference.title.trim() == title || reference.title.trim() == own)
        .collect();
    let (feature, feature_in) = match features.as_slice() {
        [] => return Ok(None),
        [one] => *one,
        many => {
            return Err(Refusal::on(
                "existing",
                format!(
                    "the package holds {} seismic lattice features titled `{title}` ({}): which one the horizons are laid on is not for this operation to choose",
                    many.len(),
                    many.iter()
                        .map(|(reference, _)| reference.uri())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    };
    let named = |value: &Value, uuid: &str| {
        value["Uuid"]
            .as_str()
            .is_some_and(|found| found.eq_ignore_ascii_case(uuid))
    };
    let interpretations: Vec<&Ref> = of_type(inputs, "GenericFeatureInterpretation")
        .filter(|(_, one)| {
            one.known
                .json
                .as_ref()
                .is_some_and(|json| named(&json["InterpretedFeature"], &feature.uuid))
        })
        .map(|(reference, _)| reference)
        .collect();
    let grids: Vec<(&Ref, &ObjectIn)> = of_type(inputs, "Grid2dRepresentation")
        .filter(|(_, one)| {
            one.known.json.as_ref().is_some_and(|json| {
                interpretations
                    .iter()
                    .any(|interpretation| named(&json["RepresentedObject"], &interpretation.uuid))
            })
        })
        .collect();
    let unreadable = |what: &str| {
        Refusal::on(
            "existing",
            format!(
                "the survey `{}` of the package cannot be used as it is: {what}",
                feature.title
            ),
        )
    };
    let (grid, grid_in) = match grids.as_slice() {
        [one] => *one,
        [] => {
            return Err(unreadable(
                "no grid of the package represents it through a generic interpretation - a survey is its feature, that interpretation and its grid",
            ));
        }
        many => {
            return Err(unreadable(&format!(
                "{} grids represent it ({}), and which one the horizons are laid on is not for this operation to choose",
                many.len(),
                many.iter()
                    .map(|(reference, _)| reference.uri())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
    };

    // TODO(verify): the JSON the package gives back for these objects is read
    // here with the field names this crate writes them under (`InlineLabels`,
    // `Geometry/Points/Dimension`...), on the assumption that the workspace
    // encoding is the same both ways.
    let feature_json = feature_in
        .known
        .json
        .as_ref()
        .ok_or_else(|| unreadable("its object was not read from the package"))?;
    let inline = axis_from_labels(&feature_json["InlineLabels"])
        .ok_or_else(|| unreadable("its inline labels are not one regular numbering"))?;
    let crossline = axis_from_labels(&feature_json["CrosslineLabels"])
        .ok_or_else(|| unreadable("its crossline labels are not one regular numbering"))?;
    let grid_json = grid_in
        .known
        .json
        .as_ref()
        .ok_or_else(|| unreadable("its grid was not read from the package"))?;
    let geometry = &grid_json["Geometry"];
    let points = &geometry["Points"];
    if !points["$type"]
        .as_str()
        .is_none_or(|kind| kind.ends_with("Point3dLatticeArray"))
    {
        return Err(unreadable("its grid is not laid out as a point lattice"));
    }
    let dimensions = points["Dimension"]
        .as_array()
        .filter(|dimensions| dimensions.len() == 2)
        .ok_or_else(|| unreadable("its grid does not have two lattice dimensions"))?;
    // The slow axis (the inline one) comes first, as this crate writes them.
    let inline_step = step_from_dimension(&dimensions[0], inline.count)
        .ok_or_else(|| unreadable("its inline dimension is not a direction with a constant spacing"))?;
    let crossline_step = step_from_dimension(&dimensions[1], crossline.count)
        .ok_or_else(|| unreadable("its crossline dimension is not a direction with a constant spacing"))?;
    let origin = [
        points["Origin"]["Coordinate1"]
            .as_f64()
            .ok_or_else(|| unreadable("its grid has no origin"))?,
        points["Origin"]["Coordinate2"]
            .as_f64()
            .ok_or_else(|| unreadable("its grid has no origin"))?,
    ];
    if int_of(&grid_json["SlowestAxisCount"]) != Some(inline.count as i64)
        || int_of(&grid_json["FastestAxisCount"]) != Some(crossline.count as i64)
    {
        return Err(unreadable(
            "its grid does not have as many nodes as its inline and crossline labels number",
        ));
    }
    let crs = geometry["LocalCrs"].clone();
    if !crs["Uuid"].is_string() {
        return Err(unreadable("its grid names no coordinate system"));
    }
    let norms = inline_step[0].hypot(inline_step[1]) * crossline_step[0].hypot(crossline_step[1]);
    if !(norms.is_finite() && norms > 0.0) {
        return Err(unreadable("its steps are not distances"));
    }
    let cosine = (inline_step[0] * crossline_step[0] + inline_step[1] * crossline_step[1]) / norms;
    Ok(Some(Existing {
        feature: feature.clone(),
        grid: grid.clone(),
        crs,
        lattice: Lattice {
            inline,
            crossline,
            origin,
            inline_step,
            crossline_step,
            cosine,
            max_residual: 0.0,
            z: Vec::new(),
            holes: 0,
            valueless: 0,
        },
    }))
}

/// **Where a horizon sits on a survey of the package**, once the two are known
/// to be one application of the indices to x, y.
///
/// Two refusals, both naming `who`: the horizon puts the indices somewhere
/// else than the survey does (the distance measured, and where), or it does
/// not fit the survey's grid (its numbers against the grid's). Neither
/// changes the survey: modifying an object of the package silently is not
/// done here.
///
/// For later: a horizon that overflows could be written with a **new version
/// of the survey's grid**, wide enough for both - not done, since it rewrites
/// an object other horizons already name.
pub(crate) fn laid_on(
    existing: &Existing,
    horizon: &Lattice,
    who: &str,
    tolerance: f64,
) -> Result<Placement, Refusal> {
    let measured = gap(&existing.lattice, horizon);
    if measured.distance > tolerance {
        return Err(Refusal::on(
            "existing",
            format!(
                "{who} does not put the indices where the survey `{}` of the package does: at inline {}, crossline {} the two are {:.3} apart, and the tolerance is {tolerance} - a survey of the same title with another numbering is not reused, and not overwritten",
                existing.feature.title, measured.inline, measured.crossline, measured.distance
            ),
        ));
    }
    place(&existing.lattice, horizon).map_err(|why| {
        Refusal::on(
            "existing",
            format!(
                "{who} does not fit the grid `{}` of the package: {why} - the survey is not modified",
                existing.grid.title
            ),
        )
    })
}

/// **The frame of a horizon laid on a survey of the package**: the system the
/// survey's grid names, and no object to create. A `crs` that names another
/// system is refused - the horizon would be written in a frame its survey is
/// not in; a `sourceEpsg` is not needed and is said to be unused.
///
/// `survey` is the title the messages call the survey by, `crs` the reference
/// to the system its grid names.
pub(crate) fn reused_frame(
    survey: &str,
    crs: &Value,
    params: &FrameParams,
    says: &mut Vec<Note>,
) -> Result<Frame, Refusal> {
    let uuid = crs["Uuid"].as_str().unwrap_or_default();
    if let Some(given) = params.crs.as_ref().map(|crs| &crs.0) {
        let named = match given {
            Value::Object(_) => given["Uuid"].as_str(),
            Value::String(text) => Some(text.as_str()),
            _ => None,
        };
        if let Some(named) = named
            && !named.eq_ignore_ascii_case(uuid)
        {
            return Err(Refusal::on(
                "crs",
                format!(
                    "`crs` is {named}, and the survey `{survey}` of the package is in {uuid}: a horizon is written in the frame of the survey it is laid on"
                ),
            ));
        }
    }
    if params.source_epsg.is_some() {
        says.push(Note {
            key: "frame-from-survey",
            detail: format!(
                "the horizon is laid on the survey `{survey}` of the package and takes its frame ({uuid}): `sourceEpsg` creates nothing here"
            ),
        });
    }
    Ok(Frame {
        crs: crs.clone(),
        objects: Vec::new(),
        place: None,
        parameters: Vec::new(),
        vertical: None,
        blocked: None,
        // TODO(verify): the kind of a frame of the package is read where the
        // package is, and no horizon writer uses it.
        kind: None,
        says: Vec::new(),
    })
}

// ------------------------------------- a survey grid designated by identity

/// The slot a survey grid is designated in: the name its refusals carry.
pub(crate) const GRID_SLOT: &str = "surveyGrid";

/// A survey grid the caller **designated** as an object of the package - the
/// 2D grid of a survey, read as far as a horizon needs. Nothing of it is
/// written or modified: the horizon names it and no more.
pub(crate) struct Designated {
    /// The grid, as the caller resolved it (by its full identity).
    pub grid: Ref,
    /// The `LocalCrs` the grid names, as a reference.
    pub crs: Value,
    /// The grid's geometry: its two axes numbered by rank (the first node is
    /// rank 0, one rank per node), its origin and its steps - no height.
    pub lattice: Lattice,
}

/// The `Point3dLatticeArray` a grid's `Points` hold: the array itself, or the
/// `SupportingGeometry` of a `Point3dZValueArray` (RESQML 2.2 `Geometry.xsd`,
/// `Point3dZValueArray`: its `SupportingGeometry` is any `AbstractPoint3dArray`,
/// so a lattice is the form `grid` writes). `None` for any other array.
fn lattice_in(points: &Value) -> Option<&Value> {
    let kind = points["$type"].as_str().unwrap_or_default();
    if kind.ends_with("Point3dLatticeArray") || (kind.is_empty() && points["Dimension"].is_array()) {
        return Some(points);
    }
    if kind.ends_with("Point3dZValueArray") {
        let support = &points["SupportingGeometry"];
        let inner = support["$type"].as_str().unwrap_or_default();
        if inner.ends_with("Point3dLatticeArray") || (inner.is_empty() && support["Dimension"].is_array()) {
            return Some(support);
        }
    }
    None
}

/// **The survey grid a caller designated**: the object the `surveyGrid` input
/// resolved (by identity - the one door is the caller's, a bare uuid is already
/// changed into a full reference by then), checked to be a `Grid2dRepresentation`
/// laid out as a regular point lattice and read as far as a horizon needs.
///
/// Refused by name, never guessed at: an input with no reference, an object
/// that is no `Grid2dRepresentation`, an object that was not read from the
/// package (one absent from it has no grid to lay a horizon on), a grid whose
/// points are not a lattice of two dimensions with a constant spacing, a tilted
/// lattice, a grid naming no coordinate system.
///
/// TODO(verify): the JSON read here is the workspace encoding of the object,
/// read with the field names this crate writes (see [`existing_survey`]).
pub(crate) fn designated_grid(input: &ObjectIn) -> Result<Designated, Refusal> {
    let Some(grid) = input.known.reference.as_ref() else {
        return Err(Refusal::on(
            GRID_SLOT,
            format!(
                "`{}` was given without a reference: a survey grid is designated by the identity of an object of the package",
                input.name
            ),
        ));
    };
    let refuse = |what: &str| {
        Refusal::on(
            GRID_SLOT,
            format!(
                "`{}` ({}) cannot be the survey grid the horizon is laid on: {what}",
                grid.title,
                grid.uri()
            ),
        )
    };
    if !grid.qualified_type.ends_with("Grid2dRepresentation") {
        return Err(refuse(&format!(
            "it is a `{}`, and a Grid2dRepresentation is wanted",
            grid.qualified_type
        )));
    }
    let json = input.known.json.as_ref().ok_or_else(|| {
        refuse("its object was not read from the package - an object that is not in the package has no grid to lay a horizon on")
    })?;

    let counts = (
        int_of(&json["SlowestAxisCount"]).and_then(|n| usize::try_from(n).ok()),
        int_of(&json["FastestAxisCount"]).and_then(|n| usize::try_from(n).ok()),
    );
    let (slow, fast) = match counts {
        (Some(slow), Some(fast)) if slow >= 2 && fast >= 2 => (slow, fast),
        _ => {
            return Err(refuse(
                "it does not state `SlowestAxisCount` and `FastestAxisCount`, each of at least 2 nodes",
            ));
        }
    };
    let geometry = &json["Geometry"];
    let lattice_json = lattice_in(&geometry["Points"]).ok_or_else(|| {
        refuse(
            "its points are not a point lattice (a Point3dLatticeArray, alone or under a Point3dZValueArray): the horizon's nodes cannot be matched against them",
        )
    })?;
    let dimensions = lattice_json["Dimension"]
        .as_array()
        .filter(|dimensions| dimensions.len() == 2)
        .ok_or_else(|| refuse("its lattice does not have two dimensions"))?;
    let step_of = |dimension: &Value, count: usize, axis: &str| -> Result<[f64; 2], Refusal> {
        if dimension["Direction"]["Coordinate3"]
            .as_f64()
            .is_some_and(|z| z.abs() > 1e-9)
        {
            return Err(refuse(&format!(
                "its {axis} dimension leaves the plane (a vertical component in its direction): a horizon is laid on a flat lattice"
            )));
        }
        step_from_dimension(dimension, count).ok_or_else(|| {
            refuse(&format!(
                "its {axis} dimension is not a direction with a constant spacing of {} interval(s)",
                count - 1
            ))
        })
    };
    // The slow axis comes first, as RESQML orders the dimensions of a 2D grid
    // and as this crate writes them.
    let inline_step = step_of(&dimensions[0], slow, "slowest-axis")?;
    let crossline_step = step_of(&dimensions[1], fast, "fastest-axis")?;
    let origin = [
        lattice_json["Origin"]["Coordinate1"]
            .as_f64()
            .ok_or_else(|| refuse("its lattice has no origin"))?,
        lattice_json["Origin"]["Coordinate2"]
            .as_f64()
            .ok_or_else(|| refuse("its lattice has no origin"))?,
    ];
    let crs = geometry["LocalCrs"].clone();
    if !crs["Uuid"].is_string() {
        return Err(refuse("it names no coordinate system"));
    }
    let norms = inline_step[0].hypot(inline_step[1]) * crossline_step[0].hypot(crossline_step[1]);
    if !(norms.is_finite() && norms > 0.0) {
        return Err(refuse("its steps are not distances"));
    }
    let cosine = (inline_step[0] * crossline_step[0] + inline_step[1] * crossline_step[1]) / norms;
    Ok(Designated {
        grid: grid.clone(),
        crs,
        lattice: Lattice {
            inline: Axis {
                first: 0,
                increment: 1,
                count: slow,
            },
            crossline: Axis {
                first: 0,
                increment: 1,
                count: fast,
            },
            origin,
            inline_step,
            crossline_step,
            cosine,
            max_residual: 0.0,
            z: Vec::new(),
            holes: 0,
            valueless: 0,
        },
    })
}

/// **Where a horizon sits on a designated grid**, by position: a grid carries
/// no inline and crossline numbers, so the horizon's nodes are matched against
/// the grid's by where they are.
///
/// The horizon's first node must fall on a node of the grid, and its two steps
/// must run along the grid's two axes, a whole number of grid steps at a time
/// (its inline axis along the grid's slowest axis, its crossline axis along the
/// fastest). That is proved on the four corners of the horizon, to `tolerance`
/// (the tolerance the lattice was fitted with: `positionTolerance`, in the unit
/// of the plane of the frame), and the horizon must stay inside the grid. A
/// horizon that does not fit is **refused**, naming the measure: it is never
/// laid on a grid it does not match, and the grid is never modified.
pub(crate) fn laid_on_grid(
    target: &Designated,
    horizon: &Lattice,
    who: &str,
    tolerance: f64,
) -> Result<Placement, Refusal> {
    let survey = &target.lattice;
    let refuse = |why: String| {
        Refusal::on(
            GRID_SLOT,
            format!(
                "{who} does not match the grid `{}` ({}): {why} - the grid is not modified",
                target.grid.title,
                target.grid.uri()
            ),
        )
    };
    let (a, b) = (survey.inline_step, survey.crossline_step);
    let det = a[0] * b[1] - a[1] * b[0];
    if !(det.is_finite() && det != 0.0) {
        return Err(refuse("its two axes are parallel".to_string()));
    }
    // A displacement in the grid's own axes: how many steps along the slowest
    // one, then along the fastest.
    let in_steps = |v: [f64; 2]| {
        [
            (v[0] * b[1] - v[1] * b[0]) / det,
            (a[0] * v[1] - a[1] * v[0]) / det,
        ]
    };
    let first = in_steps([
        horizon.origin[0] - survey.origin[0],
        horizon.origin[1] - survey.origin[1],
    ]);
    let along_inline = in_steps(horizon.inline_step);
    let along_crossline = in_steps(horizon.crossline_step);
    let start = [first[0].round() as i64, first[1].round() as i64];
    let step = [along_inline[0].round() as i64, along_crossline[1].round() as i64];
    if step[0] < 1 || step[1] < 1 {
        return Err(refuse(format!(
            "its inline step is ({:.3}, {:.3}) and its crossline step ({:.3}, {:.3}) grid steps along the grid's slowest and fastest axes: each must run along one axis, forward, by one step or more",
            along_inline[0], along_inline[1], along_crossline[0], along_crossline[1]
        )));
    }
    let (nj, ni) = (horizon.inline.count as i64, horizon.crossline.count as i64);
    let last = [start[0] + (nj - 1) * step[0], start[1] + (ni - 1) * step[1]];
    let (grid_nj, grid_ni) = (survey.inline.count as i64, survey.crossline.count as i64);
    if start[0] < 0 || start[1] < 0 || last[0] >= grid_nj || last[1] >= grid_ni {
        return Err(refuse(format!(
            "its nodes run from node ({}, {}) to node ({}, {}) of the grid (slowest axis, fastest axis), and the grid has {grid_nj} x {grid_ni} nodes",
            start[0], start[1], last[0], last[1]
        )));
    }
    let mut worst = (0.0_f64, 0i64, 0i64);
    for (j, i) in [(0, 0), (nj - 1, 0), (0, ni - 1), (nj - 1, ni - 1)] {
        let want = horizon.position(j as usize, i as usize);
        let at = survey.position(
            (start[0] + j * step[0]) as usize,
            (start[1] + i * step[1]) as usize,
        );
        let distance = (want[0] - at[0]).hypot(want[1] - at[1]);
        if distance > worst.0 {
            worst = (distance, j, i);
        }
    }
    if worst.0 > tolerance {
        return Err(refuse(format!(
            "at its node (inline rank {}, crossline rank {}) the horizon and the grid are {:.3} apart, and the tolerance is {tolerance}",
            worst.1, worst.2, worst.0
        )));
    }
    Ok(Placement {
        start: [start[0] as usize, start[1] as usize],
        step: [step[0] as usize, step[1] as usize],
        extent: [survey.inline.count, survey.crossline.count],
    })
}
