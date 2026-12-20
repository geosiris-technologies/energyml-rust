//! `isocontours` - the contour lines of a surface, as polylines.
//!
//! A viewer used to compute them with a button of its own,
//! because the module did not know how; this is the second half of the same
//! gap that `triangulate` has just filled. The need: contours should rather
//! only be in the list of possible operations.
//!
//! # What is contoured
//!
//! **A field laid on the shape if there is one, the elevation otherwise** - the same
//! rule as `interpolate`, and for the same reason: *what is being mapped*
//! is data of the bag, and assuming the elevation would contour the depth
//! of a surface whose porosity was wanted, without anything failing.
//!
//! # What it does not do itself
//!
//! The computation is [`energyml_analysis::isocontour`] - the levels, the segments,
//! the chaining - and the writing is that of [`super::polylines`]: a contour
//! line is a set of polylines, some of them closed, and a second
//! writer of the same object would be a second place for the same mistakes.
//!
//! # A 2D grid, contoured cell by cell
//!
//! A `Grid2dRepresentation` is the textbook case of contour lines, and it used
//! to be refused (*this shape has no triangle*), sending its user to
//! `triangulate`, which would have forgotten the cells and laid triangles over
//! the grid's holes. Its cells are now read by `support::Faces::of`
//! (the one reading of a grid's cells) and contoured **cell by cell**, a cell
//! that touches a node without a value **skipped whole** and counted
//! (`cells-skipped`).
//!
//! **How a cell is contoured: cut in two, not marched as a square.** Each
//! complete cell is cut into two triangles by `energyml_analysis::grid_cells`,
//! on the same diagonal in every cell - the rule `triangulate-grid-by-cells`
//! writes - and the triangles go through the marching triangles pass this
//! operation already had. Marching squares was the other way: it would be a
//! second contouring of the same field, with its own table and its own saddle
//! rule, beside one that is tested. Cutting by the shared rule costs a little
//! bias along the diagonal (a contour is straight across each half-cell rather
//! than bilinear across the cell), and buys two facts: the saddle of a cell is
//! decided once - the diagonal's two corners are joined - and **on the complete
//! cells, a grid's contour lies exactly on the contour of its triangulation by
//! cells**. Not along a hole: a cell of three nodes is one triangle of
//! `triangulate-grid-by-cells`, and is skipped whole here.
//!
//! The same cut is applied to a mesh of **quadrilaterals** listed one by one
//! (`Topology::Quads`), which is no grid: its cells are counted and said as
//! quadrilaterals, not as grid cells.
//!
//! # The levels: a count, or a spacing
//!
//! `count` cuts the range into that many intervals, and every multiple of the
//! resulting step inside the range is a level - rarely a round number, since the
//! step is the range divided. `spacing` gives the step itself (every 10 ms), with
//! an optional `start`, **the origin the levels are counted from**: the levels
//! are `start + k * spacing` for every whole `k` that falls inside the range,
//! negative `k` included, so `start` is not the first level drawn and need not
//! lie in the range. The two are alternatives, and given together they are
//! refused by name. Both are `energyml_analysis::isocontour`'s levels, never
//! computed here. The activity records `spacing`, `start`, each `level`, `low`
//! and `high` in one unit, the unit of the contoured values.
//!
//! # Curves, bands, or both
//!
//! The need: 2 checkboxes, one to know whether to create the polylines in the
//! model, the other whether to create the property; at least one of the two
//! must be ticked. The bands used to be a front end command on a contour artefact,
//! so **a contour written directly into the package never led to one** -
//! putting the colour on the surface required going through *keep as artefact*.
//! `bands` writes in the same plan:
//!
//! - the **property** - the contoured values, one per node of the surface - by
//!   [`super::property::write`];
//! - the **map** - a sharp band per interval, starting at each level
//!   cut - by [`super::colormap::write`];
//! - and the **entry** that links them, written by `energyml_domain::color` as
//!   everywhere. In the package's colour set if it has one (rewritten under its
//!   uuid, `apply` replaces), in a new set if it has none, and **refused
//!   if it has several**: the standard does not say which one decides a colour, and
//!   choosing one here would decide over someone's data - the rule the front end's
//!   command already held.
//!
//! The colours come from the caller (`colours`, a ramp): this workspace
//! ships no palette. It is sampled **by rank** over each
//! band on its own extent, because the levels are only known here.
//!
//! # References
//!
//! - Marching triangles, as implemented in `energyml-geostat` (`isocontour`).
//!   TODO(reference): verify - marching triangles is named without a citation; add a reference once checked.

use energyml_analysis::{grid_cells, isocontour};
use energyml_domain::color::{self, Decorated, Scaling};
use energyml_domain::provenance::Parameter;
use energyml_eml_2_3 as eml;
use energyml_geometry::geometry::{Geometry, Patch, Topology};
use serde_json::json;
use std::sync::Arc;

use crate::declare::{
    Field as FieldIn, Inputs, ObjectIn, Params, PropertyKindRef, Ramp, Shape, Suggestions, Title,
};
use crate::operation::{
    About, Category, Context, Need, NewObject, Note, Operation, Plan, Purpose, Refusal, Slot,
};
use crate::pieces::{Known, Pieces};

use super::polylines::PolylinesInputs;
use super::support::Faces;
use super::written::Written;

/// The operation.
pub struct Isocontours;

/// What `isocontours` is told.
///
/// **Not `closed`**: it belongs to the computation - a contour is closed where
/// it closes, and saying so in its place would write rings the surface does
/// not have.
#[derive(Debug, Params)]
pub struct IsocontoursParams {
    /// write the contour lines into the model, as a polyline set
    #[param(default = true, optional)]
    pub lines: bool,
    /// write the contoured values into the model too - a continuous property on the surface, drawn in flat colour bands that start at each level
    #[param(default = false, optional)]
    pub bands: bool,
    /// The frame, what is represented, the naming - for the polyline writer.
    #[param(flatten, when = "lines: true")]
    pub written: Written,
    /// how many **intervals** to cut the range into, when no `spacing` is given - every multiple of the range divided by this is a level: `count` levels, or one more when both ends of the range fall on one
    ///
    /// The sentence it replaces said *one level fewer than that is drawn*,
    /// which `isocontour::levels` never did: it gives `count` levels, or
    /// `count + 1`.
    #[param(default = 10.0, optional, min = 1.0, max = 1000.0, without = ["spacing"])]
    pub count: f64,
    /// the spacing of the levels, in the unit of the contoured values, instead of `count` - a positive number; every `start + k * spacing` inside the range is a level, round numbers a legend can carry
    ///
    /// The alternative of `count`, and declared so (`without`): given
    /// together, the two are refused by name before the plan.
    ///
    /// **No bound is declared, on purpose.** The rule is *greater than zero*,
    /// and a slot's bounds are inclusive (`Need::Number`): `min = 0.0` made the
    /// template say `in [0, ∞]`, announcing a value the run refuses. Zero, a
    /// negative or a non-finite spacing is refused by name on `spacing`
    /// (`isocontour::levels_spaced_from`).
    #[param(without = ["count"])]
    pub spacing: Option<f64>,
    /// with `spacing`: the origin the levels are counted from, not the first level drawn - the levels are `start + k * spacing` for every whole `k`, negative ones included, that falls inside the range, so levels below `start` are drawn too and `start` need not lie in the range; left out, zero
    #[param(with = ["spacing"])]
    pub start: Option<f64>,
    /// What the bands are written as.
    #[param(flatten, when = "bands: true")]
    pub banded: BandsParams,
}

/// What `bands` writes - asked only when it is ticked.
#[derive(Debug, Clone, Params)]
pub struct BandsParams {
    /// what the contoured values measure - a property kind of the package or of the standard dictionary; left out, `elevation` or `depth` from the way the surface's frame counts z
    #[param(group = "naming")]
    pub property_kind: Option<PropertyKindRef>,
    /// the unit of the contoured values - an Energistics uom code; left out, the field's, or the vertical unit of the surface's frame
    #[param(group = "naming")]
    pub uom: Option<String>,
    /// the property's title; left out, the surface's and what is contoured
    #[param(group = "naming")]
    pub bands_title: Option<Title>,
    /// the external file the property's values go into
    #[param(default = String::from("data.h5"), group = "naming")]
    pub bands_file: String,
}

/// What `isocontours` takes.
#[derive(Debug, Inputs)]
pub struct IsocontoursInputs {
    /// the surface to contour
    #[input(topology = "triangles")]
    pub shape: Shape,
    /// the values to contour, instead of the elevation
    ///
    /// Optional, and its absence is an answer: the surface's z.
    pub field: Option<FieldIn>,
    /// with `bands`: the colours, a ramp sampled once per band over its own range - the palette of whoever asks, since this workspace ships none
    #[input(palette)]
    pub colours: Option<Ramp>,
    /// with `bands`: the graphical information set the colour link goes into; left empty, the package's own - none, a new set is written; several, refused until one is named
    #[input(types = "eml23.GraphicalInformationSet", every)]
    pub colour_set: Vec<ObjectIn>,
}

/// The surface to contour, and the values read on it.
struct Field {
    name: String,
    points: Vec<f64>,
    triangles: Vec<u32>,
    values: Vec<f64>,
    /// The values come from a field, rather than from the third coordinate.
    from_field: bool,
    /// The cells of a grid the faces hold.
    cells: usize,
    /// Of those, the cells skipped whole: a corner of theirs has no value.
    cells_skipped: usize,
    /// What the cells are called in a message: grid cells, or quadrilaterals.
    cell_word: &'static str,
}

/// The surface's faces and the values read on them, or the refusal of a shape
/// that has none.
///
/// **The faces are `Faces::of`'s**, the one reading of a shape's faces: its
/// patches laid end to end, each one's indices moved by the nodes before it (a
/// patch's indices are local to it, and contouring two patches without that
/// offset would trace the second on the first's nodes), triangles as they are,
/// and the cells of a 2D grid as quadrilaterals. A cell is contoured through
/// its two triangles (`grid_cells::complete_cells`, the module's doc says why),
/// and a cell touching a node without a value - no contoured value, or no
/// location - is skipped whole.
fn field_of(inputs: &IsocontoursInputs) -> Result<Field, Refusal> {
    let faces = Faces::of(&inputs.shape.geometry);
    if !faces.any() {
        return Err(Refusal::on(
            "shape",
            "an iso-contour is drawn across faces - triangles, or the cells of a 2D grid - and this shape has neither: `triangulate` makes triangles from a cloud",
        ));
    }
    let field = inputs.field.as_ref().map(|field| field.values.clone());
    let from_field = field.is_some();
    let values: Vec<f64> =
        field.unwrap_or_else(|| faces.points.as_chunks::<3>().0.iter().map(|p| p[2]).collect());
    let nodes = faces.points.len() / 3;
    // **A field of another length is refused for what it is**, before the
    // cells are sorted: read node by node, a missing value would pass for a
    // hole, and a field too short would be refused as a grid whose every cell
    // touches a node without a value - a true message about a false cause.
    if from_field && values.len() != nodes {
        return Err(Refusal::on(
            "field",
            format!(
                "holds {} value(s), and `{}` has {nodes} node(s): a contour reads one value per node",
                values.len(),
                inputs.shape.name
            ),
        ));
    }
    let cells = faces.quads.len() / 4;
    // What the cells are, in the words a note uses: the cells of a 2D grid, or
    // quadrilaterals listed one by one (no grid, though cut the same way).
    let listed = inputs
        .shape
        .geometry
        .patches
        .iter()
        .any(|patch| matches!(patch.topology, Topology::Quads(_)));
    let gridded = inputs
        .shape
        .geometry
        .patches
        .iter()
        .any(|patch| matches!(patch.topology, Topology::Grid { .. }));
    let cell_word = match (gridded, listed) {
        (true, false) => "grid cell(s)",
        (false, true) => "quadrilateral(s)",
        _ => "cell(s) (of a grid, or quadrilaterals)",
    };
    let (cut, cells_skipped) = {
        let points = &faces.points;
        let has_value = |at: u32| {
            let at = at as usize;
            values.get(at).is_some_and(|value| !value.is_nan())
                && points[at * 3..at * 3 + 3].iter().all(|one| one.is_finite())
        };
        grid_cells::complete_cells(&faces.quads, nodes, has_value).map_err(|why| Refusal::on("shape", why))?
    };
    let mut triangles = faces.triangles;
    triangles.extend(cut);
    Ok(Field {
        name: inputs.shape.name.clone(),
        points: faces.points,
        triangles,
        values,
        from_field,
        cells,
        cells_skipped,
        cell_word,
    })
}

impl Operation for Isocontours {
    type Params = IsocontoursParams;
    type Inputs = IsocontoursInputs;

    fn about(&self) -> About {
        About {
            name: "isocontours",
            describe: "the contour lines of a surface, as closed and open polylines",
            category: Category::Geometry,
            makes: &[
                "resqml22.PolylineSetRepresentation",
                "resqml22.ContinuousProperty",
                "resqml22.ContinuousColorMap",
                "eml23.GraphicalInformationSet",
            ],
            recipe: "isocontours",
            represents: None,
        }
    }

    fn suggest(&self, bag: &Pieces, slots: &mut Suggestions<'_>) {
        super::written::suggest_written(bag, None, slots);
        // **The title names the surface contoured**, not the slot it came in
        // by: the shared suggestion is the first piece's name, and a contour
        // written into a package was titled `shape`.
        if let Some(surface) = super::support::shape_title(bag)
            && slots.declared("title")
        {
            slots.set("title", json!(format!("Contour lines - {surface}")));
        }
    }

    fn check(&self, inputs: &IsocontoursInputs) -> Result<(), Refusal> {
        // What the field is (over which piece, on which elements) is judged
        // before its values are counted: a field on the cells is refused for
        // being on the cells, not for holding fewer values than the nodes.
        // A field over another piece is not the values of this surface: said,
        // rather than quietly contouring the elevation instead.
        if let Some(field) = &inputs.field
            && field.over != inputs.shape.name
        {
            return Err(Refusal::on(
                "field",
                format!(
                    "lies over `{}`, and the surface is `{}`",
                    field.over, inputs.shape.name
                ),
            ));
        }
        // The contour is drawn across faces, from values read at
        // their nodes - `field_of` reads `field.values` straight as one
        // number per node. A field over cells has one value per triangle, not
        // per node: read the same way, every value would land on the wrong
        // point, silently, because the two arrays can have the same length by
        // coincidence. There is no transfer from cells to nodes in this
        // workspace yet (the crate's rules name none), so
        // this is refused rather than guessed at.
        if let Some(field) = &inputs.field
            && field.on != "nodes"
        {
            return Err(Refusal::on(
                "field",
                format!(
                    "lies on `{}`, and a contour reads values at nodes - no transfer from `{}` to nodes is offered here",
                    field.on, field.on
                ),
            ));
        }
        field_of(inputs)?;
        Ok(())
    }

    fn plan(
        &self,
        inputs: IsocontoursInputs,
        params: IsocontoursParams,
        cx: &Context<'_>,
    ) -> Result<Plan, Refusal> {
        let found = field_of(&inputs)?;
        if found.triangles.is_empty() {
            // Faces there were - the cells of a grid - and every one touches a
            // node without a value: nothing is left to contour, said as such
            // rather than as a flat surface or a surface no level crosses.
            return Err(Refusal::on(
                "shape",
                format!(
                    "every one of the {} {} of `{}` touches a node without a value: there is no complete cell to contour",
                    found.cells, found.cell_word, found.name
                ),
            ));
        }
        let count = params.count;
        let Some((low, high)) = isocontour::range(&found.values) else {
            return Err(Refusal::on(
                "shape",
                format!(
                    "every node of `{}` is undefined; there is no range to contour",
                    found.name
                ),
            ));
        };
        // A spacing is the alternative of a count (declared `without`, so the
        // two never both arrive here): round levels, counted from `start`.
        let levels = match params.spacing {
            Some(spacing) => isocontour::levels_spaced_from(low, high, spacing, params.start.unwrap_or(0.0))
                .map_err(|e| Refusal::on("spacing", e))?,
            None => isocontour::levels(low, high, count as usize).map_err(|e| Refusal::on("count", e))?,
        };
        if levels.is_empty() {
            // **An answer, not a failure.** A flat surface has a single
            // value: there is no level between `low` and `high` because they
            // are equal. An empty plan would read as a computation that failed.
            return Err(Refusal::on(
                "shape",
                format!(
                    "`{}` is flat at {low}: there is no interval to cut, so no contour to draw",
                    found.name
                ),
            ));
        }

        let mut lines: Vec<Vec<[f64; 3]>> = Vec::new();
        let mut closed: Vec<bool> = Vec::new();
        let mut skipped = 0usize;
        for level in &levels {
            let contour = isocontour::contour(&found.points, &found.triangles, &found.values, *level)
                .map_err(|e| Refusal::new("refused", e.to_string()))?;
            skipped += contour.skipped;
            for line in isocontour::chain(&contour.segments) {
                lines.push(line.points);
                closed.push(line.closed);
            }
        }
        if lines.is_empty() {
            return Err(Refusal::on(
                "shape",
                format!(
                    "no contour crosses `{}` at any of its {} level(s) - every triangle is on one side",
                    found.name,
                    levels.len()
                ),
            ));
        }

        // **Each line's level is not written, and that is a named debt.**
        // RESQML would say it with a discrete property laid on the
        // polylines; without it, a set of curves does not say which is at
        // which elevation. The levels are in the note and the activity, so
        // nothing is lost - but the object, alone, does not carry them.
        let runs: Vec<u32> = lines.iter().map(|line| line.len() as u32).collect();
        let name = format!("isocontours of {}", found.name);
        let shape = Shape {
            name: name.clone(),
            known: None,
            geometry: Arc::new(Geometry {
                kind: "isocontours",
                patches: vec![Patch {
                    index: 0,
                    node_offset: 0,
                    points: lines.into_iter().flatten().collect(),
                    topology: Topology::Polylines(runs),
                    closed: Vec::new(),
                }],
            }),
            // **Closure comes from the chaining, never from a choice.** A contour
            // line that goes round a dome is closed, one that leaves
            // through the edge is not, and both are in the same set.
            closed: Some(closed.clone()),
        };
        if !params.lines && !params.bands {
            return Err(Refusal::on(
                "lines",
                "nothing to write: tick `lines` (the contour lines, as a polyline set), `bands` (the values on the surface, in colour bands), or both",
            ));
        }
        let title = params.written.naming.title();
        let polylines = PolylinesInputs {
            shape: vec![shape],
            features: None,
        };
        let mut plan =
            super::polylines::write(&polylines, &params.written, None, &format!("{name}:{title}"), cx)?;
        if !params.lines {
            // **The lines are computed, not written**: the shape stays - it is
            // what a scene draws and keeps - and nothing of the polyline set's
            // writing does, a missing frame included, which only the writing of
            // the lines needed.
            plan.objects.clear();
            plan.datasets.clear();
            plan.blocked = None;
            plan.says.retain(|note| !note.key.starts_with("frame-"));
            for made in &mut plan.shapes {
                made.object = None;
            }
        }
        if params.bands {
            bands(&inputs, &params, &found, &levels, &mut plan, cx)?;
        }

        plan.activity.recipe = "isocontours";
        plan.activity.title = format!("isocontours → {title}");
        // **The input is the surface contoured**, when it is an object; the
        // frame is recorded as `crs` by `frame_in`.
        if let Some(surface) = inputs
            .shape
            .known
            .as_ref()
            .and_then(|known| known.reference.as_ref())
        {
            plan.activity.parameters.push(Parameter::Object {
                title: "input".to_string(),
                reference: surface.dor(),
            });
        }
        // The unit the levels are in: the field's, or the frame's vertical one
        // for the third coordinate.
        let values_uom = if found.from_field {
            inputs.field.as_ref().and_then(|field| field.uom.clone())
        } else {
            inputs
                .shape
                .known
                .as_ref()
                .and_then(|known| known.vertical_uom.clone())
        };
        match params.spacing {
            Some(spacing) => {
                plan.activity.parameters.push(Parameter::Double {
                    title: "spacing".to_string(),
                    value: spacing,
                    uom: values_uom.clone(),
                });
                if let Some(start) = params.start {
                    plan.activity.parameters.push(Parameter::Double {
                        title: "start".to_string(),
                        value: start,
                        uom: values_uom.clone(),
                    });
                }
            }
            None => plan.activity.parameters.push(Parameter::Double {
                title: "count".to_string(),
                value: count,
                uom: None,
            }),
        }
        plan.activity.parameters.push(Parameter::Double {
            title: "levelCount".to_string(),
            value: levels.len() as f64,
            uom: None,
        });
        // **One unit for every value of the levels**: `spacing` and `start` are
        // in the unit of the contoured values, and so are the levels cut and
        // their two ends - a reader of `level` alone must not have to look for
        // its unit on `spacing`, which a run by `count` does not record.
        plan.activity.parameters.push(Parameter::Double {
            title: "low".to_string(),
            value: levels[0],
            uom: values_uom.clone(),
        });
        plan.activity.parameters.push(Parameter::Double {
            title: "high".to_string(),
            value: levels[levels.len() - 1],
            uom: values_uom.clone(),
        });
        // **What was contoured, in the frame's own domain.** The third
        // coordinate of a time horizon is a time, and the label said *the
        // elevation* whatever the frame: read now from the frame's unit and
        // direction, by the rule `kind_of` names the bands' kind with.
        let known = inputs.shape.known.as_ref();
        plan.activity.parameters.push(Parameter::Text {
            title: "contoured".to_string(),
            value: if found.from_field {
                FIELD
            } else {
                match domain_of(
                    known.and_then(|known| known.vertical_uom.as_deref()),
                    known.and_then(|known| known.vertical_up),
                ) {
                    Some(domain) => domain.contoured(),
                    None => Z_UNKNOWN,
                }
            }
            .to_string(),
        });
        // **The levels actually cut, one parameter each.**
        //
        // They are not `count` regular values: the module aligns them on
        // zero so that a legend carries round numbers, so deriving them again
        // elsewhere would make them drift. They go out **typed**, because a
        // legend and a band map read them as numbers; eml 2.3
        // explicitly allows several values under one name.
        for level in &levels {
            plan.activity.parameters.push(Parameter::Double {
                title: "level".to_string(),
                value: *level,
                uom: values_uom.clone(),
            });
        }
        // And the same list in a sentence, for whoever reads the quote. Rendered from
        // the **same** vector, on the line next to it: two renderings of a value
        // computed once cannot diverge.
        plan.says.push(Note {
            key: "levels",
            detail: levels
                .iter()
                .map(|l| format!("{l}"))
                .collect::<Vec<_>>()
                .join(", "),
        });
        if skipped > 0 {
            // A triangle no level crosses cleanly - an undefined
            // node, a degenerate face. Staying silent would make a
            // holed curve look whole.
            plan.says.push(Note {
                key: "triangles-skipped",
                detail: format!("{skipped} triangle(s) were skipped: a node of theirs is undefined"),
            });
        }
        if found.cells_skipped > 0 {
            // The same silence, for the cells of a grid: a cell touching a node
            // without a value is left out whole - a three-node cell included -
            // and the lines stop at its edge.
            plan.says.push(Note {
                key: "cells-skipped",
                detail: format!(
                    "{} of the {} {} were skipped: a corner of theirs has no value",
                    found.cells_skipped, found.cells, found.cell_word
                ),
            });
        }
        Ok(plan)
    }

    fn reports(&self) -> Vec<Slot> {
        let count = |name: &'static str, about: &'static str| {
            Slot::required(
                name,
                Need::Number {
                    uom: None,
                    least: None,
                    most: None,
                },
                about,
            )
        };
        let mut slots =
            crate::operation::AnyOperation::reports(&crate::operation::Typed(super::polylines::Polylines));
        // **Not `count`**: it is already declared as an input, and `template.rs`
        // compares by title - the same name on both sides reads as a
        // disagreement of direction. What an input is worth is already in
        // the activity under the parameter the projection declares.
        slots.push(count("levelCount", "levels actually cut"));
        slots.push(
            Slot::many(
                "level",
                Need::Number {
                    uom: None,
                    least: None,
                    most: None,
                },
                "each level actually cut",
                1,
            )
            // **The order is data**: a legend prints them from bottom to
            // top, and a band map makes them consecutive intervals.
            .in_order(),
        );
        slots.push(count("low", "the lowest level"));
        slots.push(count("high", "the highest level"));
        slots.push(Slot::required(
            "contoured",
            Need::Choice(CONTOURED),
            "where the values were read: the third coordinate in the frame's domain (time, elevation, depth, or a z whose direction the frame does not say), or a field",
        ));
        slots
    }
}

/// The time units a vertical axis counts in - what makes a contoured elevation
/// a travel time, and its kind `two way time`. The Energistics spellings.
const TIME_UNITS: &[&str] = &["s", "ms", "us", "ns", "min", "h"];

/// The values were a field's, not a coordinate.
const FIELD: &str = "a field of the bag";
/// The third coordinate, under a frame that does not say which way it counts.
const Z_UNKNOWN: &str = "the z coordinate";
/// Every word `contoured` can take - the template's closed list.
const CONTOURED: &[&str] = &["the time", "the elevation", "the depth", Z_UNKNOWN, FIELD];

/// What the third coordinate of a frame measures: a time, an elevation
/// (counting up) or a depth (counting down).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Domain {
    Time,
    Elevation,
    Depth,
}

impl Domain {
    /// Its word in the activity's `contoured`.
    fn contoured(self) -> &'static str {
        match self {
            Domain::Time => "the time",
            Domain::Elevation => "the elevation",
            Domain::Depth => "the depth",
        }
    }
}

/// The domain of the third coordinate, from the vertical unit and direction:
/// a time unit makes it a time whichever way it counts (a time axis counts
/// down, as a depth does), otherwise the direction decides, and a frame that
/// says neither leaves it unknown - `None`, never a guess.
fn domain_of(uom: Option<&str>, up: Option<bool>) -> Option<Domain> {
    if uom.is_some_and(|uom| TIME_UNITS.contains(&uom)) {
        return Some(Domain::Time);
    }
    match up {
        Some(true) => Some(Domain::Elevation),
        Some(false) => Some(Domain::Depth),
        None => None,
    }
}

/// The kind the values are measured under when none is named, looked up by
/// title in the dictionary - `elevation` for a frame counting up, `depth` for
/// one counting down, `two way time` for one counting in time. A field's
/// values say nothing of what they measure, and a frame that does not say which
/// way z counts leaves nothing to decide from: both are refused by name.
fn kind_of(found: &Field, known: Option<&Known>, uom: &str) -> Result<(serde_json::Value, String), Refusal> {
    if found.from_field {
        return Err(Refusal::on(
            "propertyKind",
            "the contoured values are a field's, and nothing says what they measure: name a `propertyKind`",
        ));
    }
    let title = match domain_of(Some(uom), known.and_then(|known| known.vertical_up)) {
        Some(Domain::Time) => "two way time",
        Some(Domain::Elevation) => "elevation",
        Some(Domain::Depth) => "depth",
        None => {
            return Err(Refusal::on(
                "propertyKind",
                "the surface's frame does not say which way z counts, so neither `elevation` nor `depth` can be told: name a `propertyKind`",
            ));
        }
    };
    Ok((
        super::blocks::standard_kind_dor(title, "propertyKind")?,
        title.to_string(),
    ))
}

/// The colour of band `rank` of `count`, read on the ramp **at the same place
/// of its own range**: the first band takes its bottom, the last its top. A
/// ramp is a step function - a colour holds from its level to the next - which
/// is how the caller samples a palette into it, densely.
fn band_colour(ramp: &Ramp, rank: usize, count: usize) -> energyml_domain::color::Hsv {
    let low = ramp.levels[0];
    let high = ramp.levels[ramp.levels.len() - 1];
    let t = if count <= 1 {
        0.0
    } else {
        rank as f64 / (count - 1) as f64
    };
    let at = low + t * (high - low);
    let index = ramp.levels.iter().rposition(|level| *level <= at).unwrap_or(0);
    ramp.colours[index].clone()
}

/// The bands - the property, its colour map and the entry joining them -
/// added to `plan`. See the module's doc.
fn bands(
    inputs: &IsocontoursInputs,
    params: &IsocontoursParams,
    found: &Field,
    levels: &[f64],
    plan: &mut Plan,
    cx: &Context<'_>,
) -> Result<(), Refusal> {
    // A plan asked for its geometry writes nothing: the bands are objects only.
    if matches!(cx.purpose, Purpose::Geometry) {
        return Ok(());
    }
    let known = inputs.shape.known.as_ref();
    let Some(surface) = known.and_then(|known| known.reference.as_ref()) else {
        return Err(Refusal::on(
            "bands",
            format!(
                "the bands are a property laid on the surface, and `{}` is not an object of the package - write it first, or untick `bands`",
                found.name
            ),
        ));
    };
    let colours = inputs.colours.as_ref().ok_or_else(|| {
        Refusal::on(
            "colours",
            "the bands need their colours: a ramp, the caller's palette sampled - none is shipped here",
        )
    })?;
    if colours.levels.is_empty() || colours.colours.len() != colours.levels.len() {
        return Err(Refusal::on(
            "colours",
            format!(
                "{} level(s) and {} colour(s): a ramp has one colour per level",
                colours.levels.len(),
                colours.colours.len()
            ),
        ));
    }

    let banded = &params.banded;
    let uom = banded
        .uom
        .clone()
        .or_else(|| inputs.field.as_ref().and_then(|field| field.uom.clone()))
        .or_else(|| {
            if found.from_field {
                None
            } else {
                known.and_then(|known| known.vertical_uom.clone())
            }
        })
        .ok_or_else(|| {
            Refusal::on(
                "uom",
                "nothing says the unit of the contoured values: name a `uom`",
            )
        })?;
    let (kind, what) = match &banded.property_kind {
        Some(given) => {
            let title = given.0["Title"].as_str().unwrap_or("values").to_string();
            (given.0.clone(), title)
        }
        None => kind_of(found, known, &uom)?,
    };
    let title = match &banded.bands_title {
        Some(given) => given.0.clone(),
        None => format!("{} - contoured {what}", surface.title),
    };
    let seed = cx.seed(&title);

    // The property: the contoured values, one per node of the surface - the
    // numbers the levels were cut from, so the bands fall where the lines do.
    let field = FieldIn {
        name: format!("{} bands", found.name),
        over: found.name.clone(),
        on: "nodes".to_string(),
        values: found.values.clone(),
        uom: Some(uom.clone()),
    };
    let written = super::property::write(
        &field,
        known,
        &super::property::PropertyParams {
            representation: crate::declare::ObjectRef(surface.dor()),
            property_kind: PropertyKindRef(kind),
            uom,
            title: Title(title.clone()),
            data_file: banded.bands_file.clone(),
        },
        &format!("isocontours-bands:{seed}"),
        cx,
    )?;
    let property = written
        .objects
        .first()
        .cloned()
        .ok_or_else(|| Refusal::new("refused", "the property writer wrote nothing"))?;

    // The colour map: **the whole range of the values**, cut at the levels. A
    // band starts at the lowest value when it is below the first level - the
    // values down there are painted too, and deserve their own colour - and
    // the last is closed at the highest, so that no band has no width (the last
    // colour of the band map used to be missing).
    let (low, high) = isocontour::range(&found.values).unwrap_or((levels[0], levels[levels.len() - 1]));
    let mut starts: Vec<f64> = Vec::with_capacity(levels.len() + 1);
    if low < levels[0] {
        starts.push(low);
    }
    // A level **at** the highest value starts a band that holds nothing: cut
    // on a range's own ends (a pyramid's top), it made the last colour a band
    // of no width - the one the legend never showed.
    starts.extend(levels.iter().copied().filter(|level| *level < high));
    let band_colours: Vec<_> = (0..starts.len())
        .map(|rank| band_colour(colours, rank, starts.len()))
        .collect();
    let map = super::colormap::write(
        &starts,
        &band_colours,
        Some(high),
        &format!("{title} - bands"),
        &seed,
        cx,
    )?;

    // The entry joining them, in the package's set - or a new one.
    let targets = [Decorated {
        uuid: property.uuid.clone(),
        qualified_type: property.qualified_type.clone(),
        title: property.title.clone(),
    }];
    let drawn_through = Decorated {
        uuid: map.uuid.clone(),
        qualified_type: map.qualified_type.clone(),
        title: map.title.clone(),
    };
    let sets: Vec<&ObjectIn> = inputs
        .colour_set
        .iter()
        // The one object slot also receives what no slot names - a CRS picked
        // in the form: passed over, not refused.
        .filter(|one| {
            one.known
                .reference
                .as_ref()
                .is_some_and(|r| r.qualified_type.ends_with("GraphicalInformationSet"))
        })
        .collect();
    let set = match sets.as_slice() {
        [] => new_set(&targets, &drawn_through, &seed, cx)?,
        [one] => into_set(one, &targets, &drawn_through)?,
        many => {
            return Err(Refusal::on(
                "colourSet",
                format!(
                    "this package holds {} GraphicalInformationSet ({}), and nothing says which one decides a colour - the standard does not: name the one to write in",
                    many.len(),
                    many.iter()
                        .filter_map(|one| one.known.reference.as_ref().map(|r| format!("`{}`", r.title)))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    };

    plan.says.push(Note {
        key: "bands",
        detail: format!(
            "{} value(s) on `{}` as `{title}`, drawn through {} band(s) - the entry {} `{}`",
            found.values.len(),
            surface.title,
            starts.len(),
            if sets.is_empty() {
                "in a new set"
            } else {
                "added to"
            },
            set.title
        ),
    });
    plan.objects.extend(written.objects);
    plan.datasets.extend(written.datasets);
    plan.says.extend(written.says);
    plan.objects.push(map);
    plan.objects.push(set);
    Ok(())
}

/// A `GraphicalInformationSet` holding the one entry - the package had none.
fn new_set(
    targets: &[Decorated],
    map: &Decorated,
    seed: &str,
    cx: &Context<'_>,
) -> Result<NewObject, Refusal> {
    let mut rank = 0usize;
    let uuid = super::support::next_uuid(cx.identity, &format!("isocontours-colours:{seed}"), &mut rank)?;
    let title = "Graphical Information Set".to_string();
    let set = eml::GraphicalInformationSet {
        uuid: uuid.clone(),
        schema_version: "2.3".to_string(),
        citation: eml::Citation {
            title: title.clone(),
            originator: cx.when.originator.clone(),
            creation: cx.when.creation.clone(),
            format: energyml_core::CITATION_FORMAT.to_string(),
            ..Default::default()
        },
        graphical_information: vec![color::colour_map_entry(targets, map, &Scaling::default(), None)],
        ..Default::default()
    };
    Ok(NewObject {
        uuid,
        qualified_type: "eml23.GraphicalInformationSet".to_string(),
        role: "colours".to_string(),
        title,
        json: energyml_core::json::write_value(&set),
    })
}

/// The package's set, with the entry added - rewritten under its own uuid,
/// which `apply` replaces. Added by `energyml_domain::color::set_colour_map`,
/// the writer the front end's colour gesture calls: what it refuses (an object
/// already drawn through another map in this set) is refused here too.
fn into_set(set: &ObjectIn, targets: &[Decorated], map: &Decorated) -> Result<NewObject, Refusal> {
    let reference = set
        .known
        .reference
        .as_ref()
        .ok_or_else(|| Refusal::on("colourSet", "the set has no reference"))?;
    let json = set.known.json.as_ref().ok_or_else(|| {
        Refusal::on(
            "colourSet",
            format!(
                "`{}` came without its content, so no entry can be added to it",
                reference.title
            ),
        )
    })?;
    let mut types = energyml_core::registry::Registry::new();
    energyml_eml_2_3::register(&mut types);
    let mut read = energyml_core::json::read_value(json, &types)
        .map_err(|why| Refusal::on("colourSet", format!("`{}` does not read: {why}", reference.title)))?;
    color::set_colour_map(
        read.root.as_reflect_mut(),
        targets,
        map,
        &Scaling::default(),
        None,
    )
    .map_err(|why| Refusal::on("colourSet", format!("`{}`: {why}", reference.title)))?;
    Ok(NewObject {
        uuid: reference.uuid.clone(),
        qualified_type: reference.qualified_type.clone(),
        role: "colours".to_string(),
        title: reference.title.clone(),
        json: energyml_core::json::write_value(read.root.as_reflect()),
    })
}
