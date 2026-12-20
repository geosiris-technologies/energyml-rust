//! `triangulate-grid-by-cells` - a 2D grid as a triangulated surface, cut cell
//! by cell.
//!
//! The need it answers: a horizon picked on a seismic survey is a
//! `Grid2dRepresentation`, and what reads triangles (a contour, a measure, a
//! mesh export) wanted a `TriangulatedSetRepresentation` of it. `triangulate`
//! is no answer: it **decides** triangles over a cloud (a Delaunay in plan), so
//! it would forget the cells the grid already has and lay triangles across the
//! holes of the grid's border. The cells are there; this operation cuts them.
//!
//! # The rule
//!
//! [`energyml_analysis::grid_cells`] holds it, once - the same rule as the
//! contour of a grid (`isocontours`):
//!
//! - the nodes **with a value** are kept and renumbered compactly, in their
//!   order in the grid; each keeps its `x, y` (the lattice's) and its `z` (the
//!   grid's), unchanged;
//! - a cell with four corners with a value gives two triangles on **one
//!   diagonal, the same in every cell**; a cell with three gives one, in the
//!   ring's order; a cell with fewer gives none;
//! - the orientation of every triangle is **measured in plan**, and a mix (or a
//!   flat triangle) is refused by name: *"BUSINESS RULE: The orientation of all
//!   the triangles of this representation must be consistent."* (RESQML 2.2
//!   `Structural.xsd`, `TriangulatedSetRepresentation`).
//!
//! Only that diagonal is written. The alternating diagonal and the shorter
//! diagonal in z, which the request names as options, are a named TODO of
//! `grid_cells`: a closed choice there, then a slot here.
//!
//! # What it keeps of the grid
//!
//! The written surface is meant to stand where the grid stands, for what it
//! stands for:
//!
//! - **the same `LocalCrs`** - the grid's frame is suggested as `crs`, and a
//!   frame of the package moves no number, so the vertical domain (time or
//!   depth) is the grid's;
//! - **the same `RepresentedObject`** - the grid's interpretation is suggested
//!   as `interpretation`;
//! - **the same `SurfaceRole`** - suggested from the grid's own, and asked
//!   when the grid states none (an artefact): RESQML requires one on every
//!   surface representation (`Structural.xsd`, `AbstractSurfaceRepresentation`,
//!   `minOccurs="1"`), and choosing it for the caller would be a guess.
//!
//! # What it does not do itself
//!
//! The cutting is `energyml_analysis::grid_cells`, the cells are read by
//! [`super::support::Faces::of`] (the one reading of a grid's cells), and the
//! writing is [`super::triangles::write`]: this operation is the seam between
//! the three, and nothing else.
//!
//! # A measured case
//!
//! On the time horizon the request was made with, a grid of 384 x 541 nodes,
//! the rule gives 200 643 nodes kept, 7 101 without a value, 199 719 complete
//! cells and 123 cells of three nodes, so 399 561 triangles. Quoted for
//! reference only: the tests state the rule on grids built in them.

use energyml_analysis::grid_cells::{self, ByCells};
use energyml_domain::provenance::Parameter;
use energyml_geometry::geometry::Topology;
use serde_json::json;
use std::sync::Arc;

use crate::declare::{Choice, Inputs, Params, Shape, Suggestions};
use crate::operation::{About, Category, Context, Need, Note, Operation, Plan, Refusal, Slot};
use crate::pieces::{Pieces, Ref, Source};

use super::support::{self, Faces};
use super::triangles::TrianglesInputs;
use super::written::Written;

/// The operation.
pub struct TriangulateGridByCells;

/// What a surface representation is for - RESQML's closed `SurfaceRole`
/// (`Structural.xsd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choice)]
pub enum SurfaceRole {
    /// representation support for properties
    Map,
    /// representation support for 3D points picked in 2D or 3D
    Pick,
}

/// What `triangulate-grid-by-cells` is told.
#[derive(Debug, Params)]
pub struct TriangulateGridParams {
    /// The frame, what is represented, the naming - for the triangle writer.
    #[param(flatten)]
    pub written: Written,
    /// what the surface is for - RESQML's SurfaceRole; suggested from the grid's own
    ///
    /// **Required to write, and never chosen here**: a grid of the package
    /// states its own, which is suggested; an artefact states none, and
    /// `map` or `pick` is the caller's to say. An `Option` read `least = 1`, as
    /// `title`: a plan asked for its geometry may leave it out.
    #[param(group = "represents", least = 1)]
    pub surface_role: Option<SurfaceRole>,
}

/// What `triangulate-grid-by-cells` takes.
#[derive(Debug, Inputs)]
pub struct TriangulateGridInputs {
    /// the 2D grid to triangulate, cell by cell
    #[input(topology = "grid")]
    pub grid: Shape,
}

/// What a patch that is no grid is, said with where to go for it.
fn not_a_grid(topology: &Topology) -> Option<&'static str> {
    match topology {
        Topology::Grid { .. } => None,
        Topology::Triangles(_) => Some("triangles - `triangles` writes them as they are"),
        Topology::Points => Some("points - `triangulate` makes triangles from a cloud"),
        Topology::Quads(_) => Some("quadrilaterals listed one by one - not the cells of a lattice"),
        Topology::Polygons(_) => Some("polygons"),
        Topology::Polylines(_) | Topology::Segments(_) => Some("lines"),
        _ => Some("volume cells"),
    }
}

/// The `SurfaceRole` the shapes of the bag state, when they state one - the
/// same for all of them, or none is suggested (two grids of two roles leave the
/// choice to the caller).
fn stated_role(bag: &Pieces) -> Option<(String, Ref)> {
    let mut found: Vec<(&str, &Ref)> = Vec::new();
    for piece in crate::declare::paired(bag) {
        if !matches!(piece.source, Source::Shape { .. }) {
            continue;
        }
        let Some(known) = piece.known else {
            continue;
        };
        let Some(reference) = known.reference.as_ref() else {
            continue;
        };
        // Read off the object whole: the role is not yet one of the facts
        // `Known` carries (TODO: a `Known::surface_role`, filled where the
        // other facts are, would make this a field).
        let Some(role) = known.json.as_ref().and_then(|json| json["SurfaceRole"].as_str()) else {
            continue;
        };
        if !SurfaceRole::WORDS.contains(&role) {
            continue;
        }
        if !found.iter().any(|(seen, _)| *seen == role) {
            found.push((role, reference));
        }
    }
    match found.as_slice() {
        [(role, reference)] => Some((role.to_string(), (*reference).clone())),
        _ => None,
    }
}

impl Operation for TriangulateGridByCells {
    type Params = TriangulateGridParams;
    type Inputs = TriangulateGridInputs;

    fn about(&self) -> About {
        About {
            name: "triangulate-grid-by-cells",
            describe: "a 2D grid as a triangulated surface, cut cell by cell - two triangles on one diagonal per complete cell, one per cell of three nodes, the nodes without a value left out",
            category: Category::Geometry,
            makes: &["resqml22.TriangulatedSetRepresentation"],
            recipe: "triangulate-grid-by-cells",
            represents: None,
        }
    }

    fn suggest(&self, bag: &Pieces, slots: &mut Suggestions<'_>) {
        super::written::suggest_written(bag, None, slots);
        // The grid's title, not the slot's name (`grid`) the shared
        // suggestion answers for a shape.
        if let Some(grid) = support::shape_title(bag) {
            slots.set("title", json!(format!("{grid} - triangulated by cells")));
        }
        if let Some((role, from)) = stated_role(bag) {
            slots.inferred("surfaceRole", json!(role), from);
        }
    }

    /// A shape that is no grid is refused **naming what it is** and the
    /// operation that takes it: a cloud is `triangulate`'s, triangles are
    /// `triangles`'.
    fn check(&self, inputs: &TriangulateGridInputs) -> Result<(), Refusal> {
        let patches = &inputs.grid.geometry.patches;
        if patches.is_empty() {
            return Err(Refusal::on(
                "grid",
                "the shape holds no patch: there is no cell to cut",
            ));
        }
        let mut other: Vec<&'static str> = patches.iter().filter_map(|p| not_a_grid(&p.topology)).collect();
        if other.is_empty() {
            return Ok(());
        }
        other.sort_unstable();
        other.dedup();
        Err(Refusal::on(
            "grid",
            format!(
                "cells are read from a 2D grid, and this shape holds {}",
                other.join("; ")
            ),
        ))
    }

    fn plan(
        &self,
        inputs: TriangulateGridInputs,
        params: TriangulateGridParams,
        cx: &Context<'_>,
    ) -> Result<Plan, Refusal> {
        // Placed here, as `triangles` places what it is given: a grid of the
        // package under its own frame moves no number, and one asked to move
        // from a code it is not in is refused by `geometry_placed`.
        let frame = support::frame_in(&cx.known(), &params.written.frame, cx.identity, cx.when, &mut 0)?;
        let grid = &inputs.grid;
        let placed = support::geometry_placed(&grid.name, &grid.geometry, grid.known.as_ref(), &frame)?;
        let faces = Faces::of(&placed);
        let ByCells {
            points,
            triangles,
            complete,
            three,
            fewer,
            without_value,
            sense,
        } = grid_cells::triangulate(&faces.points, &faces.quads)
            .map_err(|why| Refusal::on("grid", format!("`{}`: {why}", grid.title())))?;

        let name = format!("cells of {}", grid.name);
        let surface = Shape {
            name: name.clone(),
            geometry: Arc::new(support::one_patch(
                "triangulate-grid-by-cells",
                points,
                Topology::Triangles(triangles),
            )),
            closed: None,
            known: None,
        };
        let title = params.written.naming.title();
        let written = TrianglesInputs { shape: vec![surface] };
        let mut plan = super::triangles::write(&written, &params.written, &format!("{name}:{title}"), cx)?;

        // The grid's role, on the surface that stands for it.
        if let Some(role) = params.surface_role
            && let Some(object) = plan.objects.iter_mut().find(|one| one.role == "representation")
        {
            object.json["SurfaceRole"] = json!(role.word());
        }

        plan.activity.recipe = "triangulate-grid-by-cells";
        plan.activity.title = format!("triangulate-grid-by-cells → {title}");
        // The writer counts points; a triangle patch calls them nodes
        // (`TrianglePatch.NodeCount`), and so does this template.
        for parameter in &mut plan.activity.parameters {
            if let Parameter::Double { title: named, .. } = parameter
                && named.as_str() == "pointCount"
            {
                *named = "nodeCount".to_string();
            }
        }
        // The grid is what was read: its `input`, and the frame under `crs`.
        support::frame_input_as_crs(&mut plan.activity.parameters);
        if let Some(reference) = grid.known.as_ref().and_then(|known| known.reference.as_ref()) {
            plan.activity.parameters.push(Parameter::Object {
                title: "input".to_string(),
                reference: reference.dor(),
            });
        }
        for (counted, value) in [
            ("completeCells", complete),
            ("threeNodeCells", three),
            ("nodesWithoutValue", without_value),
        ] {
            plan.activity.parameters.push(Parameter::Integer {
                title: counted.to_string(),
                value: value as i64,
            });
        }
        plan.activity.parameters.push(Parameter::Text {
            title: "cellRule".to_string(),
            value: "fixed-diagonal".to_string(),
        });

        plan.says.push(Note {
            key: "cells",
            detail: format!(
                "{complete} complete cell(s), two triangles each; {three} cell(s) of three nodes, one triangle each; {fewer} cell(s) of fewer, none - {without_value} node(s) without a value left out"
            ),
        });
        plan.says.push(Note {
            key: "orientation",
            detail: format!(
                "every triangle turns {} in plan, the way the grid's cells turn",
                sense.word()
            ),
        });
        Ok(plan)
    }

    fn reports(&self) -> Vec<Slot> {
        let number = |name: &'static str, about: &'static str| {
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
        let count = |name: &'static str, about: &'static str| {
            Slot::required(
                name,
                Need::Integer {
                    least: Some(0),
                    most: None,
                },
                about,
            )
        };
        support::frame_reports(vec![
            number("nodeCount", "nodes written - the grid's nodes with a value"),
            number("triangleCount", "triangles written"),
            count(
                "completeCells",
                "cells of four nodes with a value - two triangles each",
            ),
            count(
                "threeNodeCells",
                "cells of exactly three nodes with a value - one triangle each",
            ),
            count(
                "nodesWithoutValue",
                "nodes of the grid left out for having no value",
            ),
            Slot::required(
                "cellRule",
                Need::Choice(&["fixed-diagonal"]),
                "how a complete cell is cut: on the same diagonal in every cell",
            ),
        ])
    }
}
