//! IJK grids: pillars, split coordinate lines, and cells.
//!
//! The most numerous representation in the reference corpus - 30 of them - and
//! the one a reservoir application is really asking for.
//!
//! # The model, in one paragraph
//!
//! An IJK grid is not a box of points. It is a set of **coordinate lines**
//! (pillars) running through the model, each carrying `Nk + 1` points, one per
//! layer boundary. There are `(Ni + 1) × (Nj + 1)` pillars in the regular
//! lattice, and a cell takes its eight corners from the four pillars around it
//! at two consecutive levels. The `Points` array is therefore shaped
//! `(Nk + 1) × lines × 3` and indexed `k × lines + line` - layer first, pillar
//! second.
//!
//! # Faults, which is where it gets interesting
//!
//! A fault means two cells that share a pillar do **not** share its points:
//! the rock is displaced. RESQML expresses that with **split coordinate
//! lines** - extra lines appended after the regular pillars, each saying which
//! pillar it duplicates and which columns use it instead.
//!
//! So resolving a corner is a lookup, not an index:
//!
//! ```text
//! line = split line for (pillar, column), if one is declared
//!      = the pillar itself, otherwise
//! ```
//!
//! Getting that wrong does not fail. It produces a grid that draws, with the
//! cells on one side of every fault pulled onto the other side's pillars -
//! plausible everywhere except at the faults, which is exactly where anyone
//! looking at the model is looking. The reference package is called *"two
//! faulted sugar cubes"* for a reason: two cells, one fault, and the two
//! answers differ by the 50 m throw.
//!
//! # Two spellings
//!
//! RESQML 2.0.1 calls the element `SplitCoordinateLines`; RESQML 2.2 calls it
//! `ColumnLayerSplitCoordinateLines`. Same structure inside. Both are accepted,
//! which is the rule [`crate::readers`] states: a version that respells the
//! insides is handled *inside* the reader.
//!
//! # Split nodes
//!
//! A split node is one more node on a coordinate line, which the cells that list it use in place of the node it
//! duplicates (RESQML 2.0.1 `SplitNodes`, 2.2 `SplitNodePatch`; the stair-step reverse faults that split
//! coordinate lines cannot express). Reading is three steps, written out on `SplitNodes`: the extra points
//! (`AdditionalGridPoints` on nodes), the parent node of each split node, and for each listed cell the swap of the
//! corner at the parent for the split node. A cell that is not listed keeps the parent node. The point count is
//! checked with the split nodes added, so a file with the wrong number of points is still refused.
//!
//! # Winding is measured, not assumed
//!
//! VTK requires the first four corners of a hexahedron to form a face whose
//! right-hand normal points at the opposite face. Whether the natural IJK order
//! satisfies that depends on `GridIsRighthanded`, on `KDirection`, and on
//! whether the CRS flipped z - three flags that interact, and each of the eight
//! combinations is a chance to be wrong.
//!
//! So it is **computed**, per cell, from the cell's own signed volume - see
//! `oriented`. A cell that comes out inside-out renders as a hole, which is
//! another failure that looks like working software with nothing in it.
//!
//! Per cell rather than per grid, and the corpus says why it has to be. In
//! `h+g_PaleoGTM` the grid `01e02598` declares `GridIsRighthanded = true`, and
//! 379 of its 29 401 cells come out wound the other way: pillar row `j = 49`
//! has folded back past `j = 48` - its y values sit *below* both neighbouring
//! rows - so twenty-four columns of that grid are reversed in plan view. That
//! is the file's own geometry, confirmed against the HDF5 with `h5py`, and a
//! reader that took the flag as the answer would emit those cells inside out.

use std::collections::HashMap;

use energyml_core::value::{FieldValue, Reflect};
use energyml_domain::values;

use crate::error::{Error, Result};
use crate::geometry::{Patch, Topology, field_object};
use crate::points::{self, Point};
use crate::source::ValueSource;
use crate::values::scalar_i64;

/// Read an `IjkGridRepresentation` into one patch of cells.
pub fn read(representation: &dyn Reflect, source: &dyn ValueSource) -> Result<Vec<Patch>> {
    read_noted(representation, source).map(|(patches, _)| patches)
}

/// [`read`], and what the reading measured that deserves a note (the points of split nodes found off their lines).
fn read_noted(representation: &dyn Reflect, source: &dyn ValueSource) -> Result<(Vec<Patch>, Vec<String>)> {
    let at = "IjkGridRepresentation";
    let mut notes: Vec<String> = Vec::new();
    let ni = dimension(representation, "Ni", at)?;
    let nj = dimension(representation, "Nj", at)?;
    let nk = dimension(representation, "Nk", at)?;
    refuse_unread_topology(representation, at)?;

    let Some(geometry) = field_object(representation, "Geometry") else {
        // A grid may legitimately have none: a **local grid** is a refinement
        // of a window of its parent, and its points are derived from the
        // parent's rather than stored. See [`crate::parent`].
        return crate::parent::ijk_grid(representation, source, [ni, nj, nk], at)
            .map(|patches| (patches, notes));
    };
    let Some(array) = field_object(geometry, "Points") else {
        return Err(Error::malformed(at, "a geometry with no `Points`"));
    };

    // The splits are read **before** the points, and that ordering is the fix
    // for a real bug rather than a tidiness: a parametric array cannot evaluate
    // a faulted grid without knowing which pillar each split line duplicates.
    // See [`crate::parametric::read_on_lines`].
    let pillars = (ni + 1) * (nj + 1);
    let splits = split_lines(geometry, source, pillars, at)?;
    let lines = pillars + splits.count;

    let where_ = format!("{at}.Geometry.Points");
    // The geometry names the CRS its numbers are in, and a parametric pillar
    // stores a depth where a coordinate goes: the same clause as a well's
    // vertical line (`parametric::Vertical`).
    let vertical = crate::parametric::Vertical::read(geometry, source);
    let parametric = array.type_info().name.ends_with("ParametricArray");
    let mut coordinates = if parametric {
        // Coordinate line `c` evaluates against parametric line `c` for a
        // pillar, and against the line of the pillar it duplicates for a split.
        let on: Vec<usize> = (0..pillars).chain(splits.of_pillar.iter().copied()).collect();
        crate::parametric::read_on_lines(array, source, &where_, Some(&on), vertical)?
    } else {
        points::read(array, source, &where_, vertical)?
    };
    let tops = layer_tops(representation, source, nk, at)?;
    let levels = tops.last().map(|top| top + 2).unwrap_or(nk + 1);

    // The split nodes (RESQML 2.0.1 `SplitNodes`, 2.2 `SplitNodePatch`) extend the nodes of the coordinate lines:
    // their points come after them (see [`SplitNodes`]), their parents and cells say which corner of which cell
    // they replace.
    let split_nodes = split_nodes(geometry, source, at)?;
    let on_nodes = match &split_nodes {
        Some(split) => additional_node_points(geometry, source, split, vertical, at)?,
        None => None,
    };
    // Without `AdditionalGridPoints`, the points of the split nodes can only be at the end of `Points` (the layout
    // some producers write); a parametric array cannot say so, it has one point per line and level.
    let appended = match (&split_nodes, &on_nodes) {
        (Some(split), None) if parametric => {
            return Err(Error::malformed(
                at,
                format!(
                    "{} split node(s) on a parametric grid, and no `AdditionalGridPoints` on nodes to place them",
                    split.count
                ),
            ));
        }
        (Some(split), None) => split.count,
        _ => 0,
    };

    // The shape is the one thing that says whether this reader understood the
    // file at all, so it is checked before anything is indexed.
    let base = levels * lines;
    if coordinates.len() != base + appended {
        return Err(Error::malformed(
            at,
            format!(
                "{} point(s) for a {ni}×{nj}×{nk} grid with {pillars} pillar(s), {} split \
                 line(s), {levels} level(s) and {} split node(s): expected {}",
                coordinates.len(),
                splits.count,
                split_nodes.as_ref().map_or(0, |split| split.count),
                base + appended
            ),
        ));
    }
    if let Some(split) = &split_nodes {
        split.check(base, ni * nj * nk, at)?;
    }
    // **A split node that contradicts the grid is not applied, and said.** Two ways to contradict it: one of its
    // cells has no corner at its parent node, or (with the points at the end of `Points`, which is not the
    // standard's layout, so it is proved here) its point is not on the coordinate line of its parent node: the
    // polyline of the `levels` nodes of that line, within 1 % of its length (a relative margin keeps its meaning from
    // a 50 m grid to a 5 km one; see [`off_line`]). Measured on a public RESQML 2.0.1 model of a North Sea field that
    // has this layout: 93 of its 95 split nodes are consistent on both counts (their points exactly on their lines,
    // 0 m in plan, and every listed cell with a corner at the parent) and the 2 others are the 2 whose points are 40 m
    // off their lines, where a point taken at random is 2.7 km from any line. The whole node is set aside, never
    // applied to some of its cells only. More than half set aside is not this layout and is refused.
    let mut keep = Vec::new();
    if let Some(split) = &split_nodes {
        let off = if appended > 0 {
            off_line(&coordinates, split, base, lines, levels)
        } else {
            Vec::new()
        };
        let corners = |cell: usize| -> [usize; 8] {
            let (layer, column) = (cell / (ni * nj), cell % (ni * nj));
            let (i, j) = (column % ni, column / ni);
            let top = tops[layer];
            let mut nodes = [0usize; 8];
            for (corner, (ci, cj)) in [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
                .iter()
                .enumerate()
            {
                let pillar = cj * (ni + 1) + ci;
                let line = splits.line_for(pillar, column).unwrap_or(pillar);
                nodes[corner] = top * lines + line;
                nodes[corner + 4] = (top + 1) * lines + line;
            }
            nodes
        };
        let mut set_aside: Vec<(usize, &str)> = Vec::new();
        let (mut off_count, mut orphan_count) = (0, 0);
        for index in 0..split.count {
            let is_off = off.contains(&index);
            let orphan = split.cells[index]
                .iter()
                .any(|cell| !corners(*cell).contains(&split.parents[index]));
            off_count += usize::from(is_off);
            orphan_count += usize::from(orphan);
            keep.push(!is_off && !orphan);
            if is_off || orphan {
                set_aside.push((
                    index,
                    match (is_off, orphan) {
                        (true, true) => "its point is not on the coordinate line of its parent node, and a listed cell has no corner there",
                        (true, false) => "its point is not on the coordinate line of its parent node",
                        _ => "a listed cell has no corner at its parent node",
                    },
                ));
            }
        }
        if set_aside.len() * 2 > split.count {
            return Err(Error::malformed(
                at,
                format!(
                    "{} of the {} split nodes are inconsistent with the grid ({off_count} with a point that does not lie on \
                     the coordinate line of its parent node, {orphan_count} listed on a cell with no corner at its parent \
                     node): this layout is not understood",
                    set_aside.len(),
                    split.count
                ),
            ));
        }
        if !set_aside.is_empty() {
            let named: Vec<String> = set_aside
                .iter()
                .take(5)
                .map(|(index, why)| format!("split node {index} ({why})"))
                .collect();
            notes.push(format!(
                "{} of the {} split nodes are not applied, and their cells keep their parent node: {}{}",
                set_aside.len(),
                split.count,
                named.join("; "),
                if set_aside.len() > named.len() {
                    "; ..."
                } else {
                    ""
                }
            ));
        }
    }
    // Cell number -> (parent node, split node) to swap, in the file's own numbering of cells.
    let replacements = match &split_nodes {
        Some(split) => split.replacements(base, &keep),
        None => HashMap::new(),
    };
    if let Some(extra) = on_nodes {
        coordinates.extend(extra);
    }

    // The two flags the standard makes authoritative. Read here rather than
    // inferred from the coordinates, because RESQML says in as many words that
    // they win:
    //
    //   `PillarGeometryIsDefined` - "Indicator that a pillar has at least one
    //   node with a defined cell geometry. **If the indicator does not indicate
    //   that the pillar geometry is defined, then this over-rides any other
    //   node geometry specification.**" (RESQML TRG v2.2 §5.1; mandatory)
    //
    //   `CellGeometryIsDefined` - "Indicator that a cell has a defined
    //   geometry. **If the indicator shows that the cell geometry is NOT
    //   defined, then this attribute overrides any other node geometry
    //   specification.**" (§5.1; optional)
    //
    // Note what they do *not* say: neither promises the coordinates will be
    // NaN. A writer may mark a cell undefined and still leave finite numbers on
    // its pillars, and until these were read such a grid came out whole. The
    // NaN check below stays - it catches the writers that mark nothing.
    let pillar_defined = flags(geometry, source, "PillarGeometryIsDefined", at)?;
    let cell_defined = flags(geometry, source, "CellGeometryIsDefined", at)?;

    let mut cells: Vec<[u32; 8]> = Vec::with_capacity(ni * nj * nk);

    let mut numbering: Vec<u32> = Vec::new();
    let mut skipped = 0usize;
    let mut layer = 0usize;
    for top in &tops {
        for j in 0..nj {
            for i in 0..ni {
                let column = j * ni + i;
                // Cell index in RESQML's own order - i fastest, then j, then k
                // - which is the order both flag arrays are in.
                let cell_index = layer * nj * ni + column;
                if says_undefined(&cell_defined, cell_index) {
                    skipped += 1;
                    continue;
                }
                // The four pillars around this column, anticlockwise seen from
                // above: (i,j), (i+1,j), (i+1,j+1), (i,j+1).
                let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                let mut node = [0u32; 8];
                // Not `k` and `k + 1`: a K gap inserts an extra level between
                // two layers, so the level a cell's top sits at comes from
                // `tops` rather than from the loop counter.
                let (top, bottom) = (*top, top + 1);
                let mut undefined_pillar = false;
                for (corner, (ci, cj)) in corners.iter().enumerate() {
                    let pillar = cj * (ni + 1) + ci;
                    undefined_pillar |= says_undefined(&pillar_defined, pillar);
                    let line = splits.line_for(pillar, column).unwrap_or(pillar);
                    node[corner] = (top * lines + line) as u32;
                    node[corner + 4] = (bottom * lines + line) as u32;
                }
                // A split node replaces its parent node in each cell it lists, and in no other: a cell that is not
                // listed keeps the parent node. (Every swap finds its corner: a node whose cell has none was set aside.)
                if let Some(swaps) = replacements.get(&cell_index) {
                    for &(parent, split) in swaps {
                        if let Some(corner) = node.iter().position(|n| *n == parent) {
                            node[corner] = split;
                        }
                    }
                }
                // Two reasons a cell has no shape, and both end the same way.
                // The flag is the standard's answer and outranks the numbers;
                // the NaN is what a writer that states no flag leaves behind.
                // Counted rather than drawn.
                if undefined_pillar
                    || node
                        .iter()
                        .any(|n| !coordinates[*n as usize].iter().all(|c| c.is_finite()))
                {
                    skipped += 1;
                    continue;
                }
                // **Which cell this is, in the file's own numbering.** Kept
                // because the push above is conditional: a cell the flag marks
                // undefined, or whose pillars carry no location, is skipped -
                // so a position in `cells` is not the number RESQML calls the
                // cell as soon as a grid has one hole. Anything addressing a
                // cell by that number (a grid connection set names pairs of
                // them) would otherwise be right on an unbroken grid and
                // quietly wrong on the faulted ones.
                numbering.push(cell_index as u32);
                cells.push(oriented(node, &coordinates));
            }
        }
        layer += 1;
    }

    if cells.is_empty() && skipped > 0 {
        return Err(Error::malformed(
            at,
            format!("all {skipped} cell(s) have at least one undefined pillar"),
        ));
    }

    Ok((
        vec![Patch {
            index: 0,
            node_offset: 0,
            points: coordinates,
            topology: Topology::Hexahedra {
                cells,
                dimensions: [ni, nj, nk],
                // Empty when nothing was dropped: a position *is* the index then,
                // and a grid of ten million cells does not pay for a list saying so.
                index: if skipped == 0 { Vec::new() } else { numbering },
            },
            closed: Vec::new(),
        }],
        notes,
    ))
}

/// The split nodes (by number) whose point, taken from the end of `Points`, is not on the coordinate line of its parent.
///
/// The line of a parent node is the polyline of its `levels` nodes (`k * lines + line`, nodes with no location left
/// out). A point is on it when its 3D distance to the polyline is at most **1 % of the length of the polyline**:
/// the points of a real model are on the line to rounding (0 m in plan), so the margin only has to be wide against a
/// file whose points were not placed on lines at all, and a relative margin keeps its meaning from a 50 m grid to a
/// 5 km one. A line of length zero (all its nodes collocated) has no length to take a share of: a floor of 1e-3 (a
/// millimetre in a metre CRS) applies to it and to any shorter 1 %. A point with no location, or a line with no
/// located node, is off.
fn off_line(
    coordinates: &[Point],
    split: &SplitNodes,
    base: usize,
    lines: usize,
    levels: usize,
) -> Vec<usize> {
    let sub = |a: Point, b: Point| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut off = Vec::new();
    for (index, parent) in split.parents.iter().enumerate() {
        let line: Vec<Point> = (0..levels)
            .map(|k| coordinates[k * lines + parent % lines])
            .filter(|node| node.iter().all(|c| c.is_finite()))
            .collect();
        let point = coordinates[base + index];
        let mut length = 0.0;
        let mut nearest = f64::INFINITY;
        for segment in line.windows(2) {
            let along = sub(segment[1], segment[0]);
            let squared = dot(along, along);
            length += squared.sqrt();
            let t = if squared > 0.0 {
                (dot(sub(point, segment[0]), along) / squared).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let foot = [
                segment[0][0] + t * along[0],
                segment[0][1] + t * along[1],
                segment[0][2] + t * along[2],
            ];
            let away = sub(point, foot);
            nearest = nearest.min(dot(away, away).sqrt());
        }
        if line.len() == 1 {
            let away = sub(point, line[0]);
            nearest = dot(away, away).sqrt();
        }
        if nearest.is_nan() || nearest > (0.01 * length).max(1e-3) {
            off.push(index);
        }
    }
    off
}

/// **Refuse, by name, a grid whose topology this reader does not read.**
///
/// Two things in an `IjkGridRepresentation` change the number of pillars, and neither is read. Each used to end
/// with a message about the **number of points**, which accuses the file, and the reason for this function is that
/// they are refused here by what they are:
///
/// - `RadialGridIsComplete = true` makes the grid periodic in J: `NJ` pillars in J and not `NJ + 1` (RESQML TRG 2.2,
///   `IjkGridRepresentation.RadialGridIsComplete`: "If TRUE, then NJL=NJ. Otherwise, NJL=NJ+1").
/// - `IjGaps` says adjacent columns are split from each other, "modeled by introducing additional (split) pillars"
///   (same schema, `IjGaps`), which are further coordinate lines the reader does not look for.
///
/// Reading them is a design (which adjacency a closing column has, which cell takes which split pillar), and until it
/// is made the refusal says what the file holds. TODO(verify): the technical reference page of `IjGaps`.
///
/// Split nodes (`SplitNodes` in RESQML 2.0.1, `SplitNodePatch` in 2.2) are **not** refused: they are read, see
/// [`SplitNodes`].
fn refuse_unread_topology(representation: &dyn Reflect, at: &str) -> Result<()> {
    if energyml_core::reflect::fields::flag(representation, "RadialGridIsComplete") == Some(true) {
        return Err(Error::unsupported(
            "a complete radial grid (`RadialGridIsComplete` is true: periodic in J, `Nj` pillars in J instead of `Nj + 1`)",
            at,
        ));
    }
    let Some(geometry) = field_object(representation, "Geometry") else {
        return Ok(());
    };
    if field_object(geometry, "IjGaps").is_some() {
        return Err(Error::unsupported(
            "a grid with `IjGaps` (adjacent columns split from each other, which adds pillars and coordinate lines)",
            at,
        ));
    }
    Ok(())
}

/// The two spellings of the split nodes of a grid's geometry: RESQML 2.0.1 and RESQML 2.2.
const SPLIT_NODE_FIELDS: &[&str] = &["SplitNodes", "SplitNodePatch"];

/// The split-node element of a grid's geometry, in whichever spelling it has.
fn split_node_element(geometry: &dyn Reflect) -> Option<&dyn Reflect> {
    SPLIT_NODE_FIELDS
        .iter()
        .find_map(|field| field_object(geometry, field))
}

/// **Refuse, by name, a parent grid with split nodes**: a local grid derives its points from its parent's window
/// ([`crate::parent`]), which reads the parent's coordinate-line nodes and not its split nodes, so a window over
/// a cell that uses one would be derived from the wrong corner.
pub(crate) fn refuse_split_nodes_of_parent(geometry: &dyn Reflect, at: &str) -> Result<()> {
    if split_node_element(geometry).is_some() {
        return Err(Error::unsupported(
            "a parent grid with split nodes (`SplitNodes` / `SplitNodePatch`)",
            at,
        ));
    }
    Ok(())
}

/// What a read of an `IjkGridRepresentation` assumed or left out ([`crate::readers::RepresentationReader::notes`]).
///
/// Cheap and infallible: it looks at the document and reads no array.
pub(crate) fn notes(representation: &dyn Reflect, source: &dyn ValueSource) -> Vec<String> {
    let mut notes = Vec::new();
    let Some(geometry) = field_object(representation, "Geometry") else {
        return notes;
    };
    let Some(element) = split_node_element(geometry) else {
        return notes;
    };
    if field_object(element, "SplitFaces").is_some() {
        notes.push(
            "the split faces of the split nodes (`SplitFaces`) are not read: the geometry of a cell comes from its \
             corners, which the split nodes alone place, and the split faces only add faces to the numbering that a \
             property or a relation attached to faces would use"
                .to_string(),
        );
    }
    // What the read measured (points off their lines): the grid is read again, which only a grid with split nodes pays.
    if let Ok((_, measured)) = read_noted(representation, source) {
        notes.extend(measured);
    }
    if nodes_attachments(geometry).is_empty() {
        notes.push(
            "the points of the split nodes were read from the end of `Points` (one per split node, after the nodes of \
             the coordinate lines), where the grid has no `AdditionalGridPoints` on nodes, which is where the standard \
             puts them"
                .to_string(),
        );
    }
    notes
}

/// The `AdditionalGridPoints` of a geometry that are attached to nodes.
fn nodes_attachments(geometry: &dyn Reflect) -> Vec<&dyn Reflect> {
    energyml_core::reflect::fields::objects(geometry, "AdditionalGridPoints")
        .into_iter()
        .filter(|extra| {
            energyml_core::reflect::fields::text(*extra, "Attachment").as_deref() == Some("nodes")
        })
        .collect()
}

/// The split nodes of a column-layer grid: extra nodes on coordinate lines, which the cells that list them use in
/// place of their parent node.
///
/// What the standard says, and where:
///
/// - **What a split node is.** `SplitNodePatch`: "Optional construction used to introduce additional nodes on
///   coordinate lines", with `ParentNodeIndices` ("Parent coordinate line node index for each of the split nodes")
///   and `CellsPerSplitNode` ("Cell indices for each of the split nodes ... List-of-lists construction used to
///   support split nodes shared between multiple cells") (RESQML TRG v2.2 section 5.44, printed page 140; TRG v2.0.1
///   section 7.3.50, printed page 116).
/// - **How they are indexed.** The nodes of the coordinate lines are `CoordinateLineCount x NKL`, "first index
///   cycling fastest" - node `k * lines + line`, which is the layout of `Points` - and the split nodes are counted
///   after them: "(+) SplitNodeCount", "stored as a separate patch ... the relative patch ordering always starts with
///   the multi-dimensional patch, i.e., 2D+1D nodes, not 1D+2D" (RESQML Technical Usage Guide v2.2, Table 7 on
///   printed page 135 and section 9.5.2 on page 136). So split node `s` is node `levels * lines + s`. The cells are
///   `NI x NJ x NK`, i fastest, and the cells `CellGeometryIsDefined` marks undefined keep their number.
/// - **Where their points are.** In `AdditionalGridPoints` with `Attachment` = `nodes` ("Used to specify geometry
///   for the split nodes and truncation nodes", Usage Guide v2.2 Table 9, page 139; Usage Guide v2.0.1 Table 9, page
///   141; the schema's own documentation of the enumeration value: "Additional grid geometry may be attached to
///   split or truncated node patches for column layer grids. All other node geometry attachment should be done
///   through the Points array"), tied to the patch by `RepresentationPatchIndex` where there is more than one (TRG
///   v2.2 section 5.8, page 102; TRG v2.0.1 section 7.3.17, page 98). The standard writes no other place. A package
///   whose `Points` array is longer than the coordinate-line nodes by exactly the split-node `Count` is read with the
///   split-node points at its end, which is the same indexing without the separate attachment, and says so in a note.
///   TODO(verify): that layout is not in the standard; it is what a reported package of RESQML 2.0.1 holds.
/// - **One patch.** The points on nodes are taken as the split nodes' own, in split-node order, when one set is
///   attached to nodes, or when the patch index of the `AdditionalGridPoints` names the split-node patch (2.0.1).
///   TODO(verify): the order of the split and truncation nodes of one set; a truncated grid is not read here.
/// - **Split faces.** `SplitFaces` (`ParentFaceIndices` with `CellIndices` in 2.0.1, `CellPerSplitFace` in 2.2) add
///   faces to the numbering of faces, "Used to implicitly define cell geometry" like the rest of the patch (TRG v2.2
///   section 5.43, page 139). What is drawn is the eight corners of each cell, which the split nodes place; the faces
///   are derived from those corners, so the split faces change nothing of it. They are not read, and a note says so.
pub(crate) struct SplitNodes {
    /// How many split nodes there are.
    pub(crate) count: usize,
    /// The coordinate-line node each split node duplicates, in split-node order.
    parents: Vec<usize>,
    /// The cells that use each split node in place of its parent, in split-node order.
    cells: Vec<Vec<usize>>,
    /// `PatchIndex` of the patch in RESQML 2.0.1, where the patch has one (2.2 dropped it).
    patch_index: Option<i64>,
}

impl SplitNodes {
    /// Refuse indices that no reading could place: a parent past the nodes of the coordinate lines, a cell past the grid.
    /// Those say the file cannot be read, where an inconsistent split node says the node is wrong.
    fn check(&self, base: usize, cells: usize, at: &str) -> Result<()> {
        for (split, (parent, listed)) in self.parents.iter().zip(&self.cells).enumerate() {
            if *parent >= base {
                return Err(Error::malformed(
                    at,
                    format!(
                        "split node {split} has parent node {parent}, past the {base} node(s) of the coordinate lines"
                    ),
                ));
            }
            for cell in listed {
                if *cell >= cells {
                    return Err(Error::malformed(
                        at,
                        format!("split node {split} lists cell {cell}, past the {cells} cell(s) of the grid"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// For each cell, which `(parent node, split node)` pairs apply to it, as indices into the nodes of the patch
    /// (`base` coordinate-line nodes first, then the split nodes). A split node that is not kept applies to no cell:
    /// the whole node is set aside, never a part of it.
    fn replacements(&self, base: usize, keep: &[bool]) -> HashMap<usize, Vec<(u32, u32)>> {
        let mut swaps: HashMap<usize, Vec<(u32, u32)>> = HashMap::new();
        for (split, (parent, listed)) in self.parents.iter().zip(&self.cells).enumerate() {
            if !keep[split] {
                continue;
            }
            for cell in listed {
                swaps
                    .entry(*cell)
                    .or_default()
                    .push((*parent as u32, (base + split) as u32));
            }
        }
        swaps
    }
}

/// Read `SplitNodes` / `SplitNodePatch` of a geometry. `None` when it has none (or a count of zero).
fn split_nodes(geometry: &dyn Reflect, source: &dyn ValueSource, at: &str) -> Result<Option<SplitNodes>> {
    let Some(element) = split_node_element(geometry) else {
        return Ok(None);
    };
    let count = scalar_i64(element, "Count").unwrap_or(0).max(0) as usize;
    if count == 0 {
        return Ok(None);
    }
    let Some(parents) = field_object(element, "ParentNodeIndices") else {
        return Err(Error::malformed(at, "split nodes with no `ParentNodeIndices`"));
    };
    let parents = crate::values::read_integers(parents, source, &format!("{at}.ParentNodeIndices"))?;
    if parents.len() != count {
        return Err(Error::malformed(
            at,
            format!(
                "{count} split node(s) declared, {} parent node index/indices given",
                parents.len()
            ),
        ));
    }
    let Some(jagged) = field_object(element, "CellsPerSplitNode") else {
        return Err(Error::malformed(at, "split nodes with no `CellsPerSplitNode`"));
    };
    let rows = values::jagged(jagged, source, &format!("{at}.CellsPerSplitNode"))?;
    if rows.len() != count {
        return Err(Error::malformed(
            at,
            format!("{count} split node(s) declared, {} row(s) of cells", rows.len()),
        ));
    }
    // A negative index is a corrupt file, refused by name, as for the split coordinate lines.
    let index = |value: i64, what: &str| {
        usize::try_from(value)
            .map_err(|_| Error::malformed(at, format!("{what} is {value}: an index cannot be negative")))
    };
    let mut of_parent = Vec::with_capacity(count);
    for (split, value) in parents.iter().enumerate() {
        of_parent.push(index(*value, &format!("the parent node of split node {split}"))?);
    }
    let mut cells = Vec::with_capacity(count);
    for (split, row) in rows.iter().enumerate() {
        let Some(listed) = row.integer() else {
            return Err(Error::malformed(at, "the cells of a split node are not integers"));
        };
        let mut row = Vec::with_capacity(listed.len());
        for cell in listed {
            row.push(index(*cell, &format!("a cell of split node {split}"))?);
        }
        cells.push(row);
    }
    Ok(Some(SplitNodes {
        count,
        parents: of_parent,
        cells,
        patch_index: scalar_i64(element, "PatchIndex"),
    }))
}

/// The points of the split nodes, from the `AdditionalGridPoints` attached to nodes. `None` when there is none.
fn additional_node_points(
    geometry: &dyn Reflect,
    source: &dyn ValueSource,
    split: &SplitNodes,
    vertical: crate::parametric::Vertical,
    at: &str,
) -> Result<Option<Vec<Point>>> {
    let mut found = nodes_attachments(geometry);
    if found.is_empty() {
        return Ok(None);
    }
    if found.len() > 1 {
        // More than one set of points on nodes: the patch index says which one is the split nodes' (the others would
        // be truncation nodes), and without it the choice would be a guess.
        let tied: Vec<&dyn Reflect> = found
            .iter()
            .copied()
            .filter(|extra| {
                split.patch_index.is_some()
                    && scalar_i64(*extra, "RepresentationPatchIndex") == split.patch_index
            })
            .collect();
        if tied.len() != 1 {
            return Err(Error::unsupported(
                "several `AdditionalGridPoints` on nodes that the patch index of the split nodes does not tell apart",
                at,
            ));
        }
        found = tied;
    }
    let where_ = format!("{at}.Geometry.AdditionalGridPoints");
    let Some(array) = field_object(found[0], "Points") else {
        return Err(Error::malformed(
            at,
            "`AdditionalGridPoints` on nodes with no `Points`",
        ));
    };
    if array.type_info().name.ends_with("ParametricArray") {
        return Err(Error::unsupported(
            "split-node points given by a parametric array",
            where_,
        ));
    }
    let points = points::read(array, source, &where_, vertical)?;
    if points.len() != split.count {
        return Err(Error::malformed(
            at,
            format!(
                "{} point(s) in the `AdditionalGridPoints` on nodes for {} split node(s)",
                points.len(),
                split.count
            ),
        ));
    }
    Ok(Some(points))
}

/// Put the eight corners in the order VTK asks for.
///
/// The rule VTK states: the right-hand normal of face `(0,1,2,3)` points at
/// face `(4,5,6,7)`. Rather than deduce that from `GridIsRighthanded`,
/// `KDirection` and whatever the CRS did to z, it is measured on the cell
/// itself - see the module header for why the flags cannot answer it.
///
/// # What is measured, and why it is not the face normal
///
/// The obvious reading of VTK's sentence is arithmetic: take the normal of
/// face `(0,1,2,3)` and dot it with the vector to the centre of `(4,5,6,7)`.
/// That was the first implementation, and it was later found to give a
/// **negative answer for both orderings** of the same cell - so it swapped,
/// changed nothing, and emitted the cell inside out.
///
/// The cause is that a cell corner is not a plane. `h+g_PaleoGTM` has cells
/// whose quadrilateral face is warped through 33 m while the cell itself is
/// 2 m thick, because one of its four pillars is collapsed over seventeen of
/// the nineteen levels. The face's normal is then dominated by its own tilt
/// rather than by the direction of the cell, and dotting it against a 2 m
/// separation says nothing.
///
/// So the quantity measured is the **signed volume** of the trilinear
/// hexahedron, by the divergence theorem over its six faces, each split into
/// four triangles at its own centre. It is the same statement - VTK's rule and
/// a positive volume agree on any cell where the rule is well defined - but it
/// is a property of the whole cell rather than of one of its faces, and it
/// **negates exactly** when the two faces are swapped. That last point is what
/// makes the decision total: one of the two orderings is right unless the
/// volume is zero, and a zero-volume cell has no right answer to give.
///
/// A 5-tetrahedron decomposition would be the cheaper spelling and is wrong
/// here: it picks a diagonal, so on a warped cell it is not symmetric under
/// the swap and the two orderings disagree about the magnitude as well as the
/// sign.
pub(crate) fn oriented(node: [u32; 8], points: &[Point]) -> [u32; 8] {
    if signed_volume(node, points) < 0.0 {
        [
            node[4], node[5], node[6], node[7], node[0], node[1], node[2], node[3],
        ]
    } else {
        // Zero included: a cell that pinches out to nothing is drawn in the
        // order it arrived rather than flipped on the sign of a rounding error.
        node
    }
}

/// The signed volume of the hexahedron `node` describes, positive when its
/// corners are in the order VTK asks for.
///
/// The points are taken relative to the cell's own mean before anything is
/// multiplied. Without that the sum is a difference of terms of order
/// `coordinate³` - a corpus grid sits at x ≈ 13 000 m, so the terms run to
/// 10¹² while the answer is 10² - and the sign of a thin cell would be decided
/// by cancellation rather than by its shape.
fn signed_volume(node: [u32; 8], points: &[Point]) -> f64 {
    // Each face wound so its right-hand normal points *out* of the cell when
    // the corners are in VTK's order.
    let mut origin = [0.0f64; 3];
    for index in node {
        let point = points[index as usize];
        for (axis, value) in origin.iter_mut().enumerate() {
            *value += point[axis] / 8.0;
        }
    }
    let at = |corner: usize| {
        let point = points[node[corner] as usize];
        [point[0] - origin[0], point[1] - origin[1], point[2] - origin[2]]
    };

    let mut volume = 0.0;
    for face in crate::shape::HEXAHEDRON_FACES {
        let mut middle = [0.0f64; 3];
        for corner in face {
            let point = at(corner);
            for (axis, value) in middle.iter_mut().enumerate() {
                *value += point[axis] / 4.0;
            }
        }
        // Triangle fan from the face's own centre, so a warped face is
        // integrated rather than approximated by one plane.
        for index in 0..4 {
            let (a, b) = (at(face[index]), at(face[(index + 1) % 4]));
            let u = [a[0] - middle[0], a[1] - middle[1], a[2] - middle[2]];
            let w = [b[0] - middle[0], b[1] - middle[1], b[2] - middle[2]];
            let normal = crate::vector::cross(u, w);
            volume += (normal[0] * middle[0] + normal[1] * middle[1] + normal[2] * middle[2]) / 6.0;
        }
    }
    volume
}

/// Which extra coordinate line a column uses in place of a pillar.
#[derive(Default)]
pub(crate) struct Splits {
    /// How many split lines there are, appended after the regular pillars.
    pub(crate) count: usize,
    /// `(pillar, column)` → the line index to use instead of `pillar`.
    lookup: HashMap<(usize, usize), usize>,
    /// Which pillar each split line duplicates, in split order.
    ///
    /// A split coordinate line is a second column of points on **the same
    /// geometric line** as the pillar it splits. The lookup above answers "what
    /// line does this column use"; this answers "what line *is* this", which is
    /// what a parametric evaluation needs and what the lookup cannot say
    /// without being searched backwards.
    pub(crate) of_pillar: Vec<usize>,
}

impl Splits {
    fn line_for(&self, pillar: usize, column: usize) -> Option<usize> {
        self.lookup.get(&(pillar, column)).copied()
    }

    /// A column inside the given window of parent cells that uses a split line,
    /// if there is one.
    ///
    /// What a local grid asks before deriving its geometry from this grid: a
    /// child node on a pillar the fault has split has one position per side,
    /// and [`crate::parent`] refuses rather than pick. A split line used by a
    /// column *outside* the window changes nothing here - the window's own
    /// pillars still hold the values its columns use.
    pub(crate) fn within(&self, ni: usize, origin: [usize; 2], span: [usize; 2]) -> Option<usize> {
        self.lookup
            .keys()
            .map(|(_, column)| *column)
            .filter(|column| {
                let (i, j) = (column % ni.max(1), column / ni.max(1));
                i >= origin[0] && i < origin[0] + span[0] && j >= origin[1] && j < origin[1] + span[1]
            })
            .min()
    }
}

/// The two spellings of the same element.
const SPLIT_FIELDS: &[&str] = &["SplitCoordinateLines", "ColumnLayerSplitCoordinateLines"];

pub(crate) fn split_lines(
    geometry: &dyn Reflect,
    source: &dyn ValueSource,
    pillars: usize,
    at: &str,
) -> Result<Splits> {
    let Some(element) = SPLIT_FIELDS
        .iter()
        .find_map(|field| field_object(geometry, field))
    else {
        // No faults. The common case for a synthetic grid, and not an error.
        return Ok(Splits::default());
    };
    let count = scalar_i64(element, "Count").unwrap_or(0).max(0) as usize;
    if count == 0 {
        return Ok(Splits::default());
    }

    let Some(indices) = field_object(element, "PillarIndices") else {
        return Err(Error::malformed(
            at,
            "split coordinate lines with no `PillarIndices`",
        ));
    };
    let split_of = crate::values::read_integers(indices, source, &format!("{at}.PillarIndices"))?;
    if split_of.len() != count {
        return Err(Error::malformed(
            at,
            format!(
                "{count} split coordinate line(s) declared, {} pillar index/indices given",
                split_of.len()
            ),
        ));
    }

    let Some(jagged) = field_object(element, "ColumnsPerSplitCoordinateLine") else {
        return Err(Error::malformed(
            at,
            "split coordinate lines with no `ColumnsPerSplitCoordinateLine`",
        ));
    };
    // A jagged array: one row per split line, holding the columns that use it.
    // Rows differ in length because a split line may serve one column at the
    // edge of a fault or three at a corner.
    let rows = values::jagged(jagged, source, &format!("{at}.ColumnsPerSplitCoordinateLine"))?;
    if rows.len() != count {
        return Err(Error::malformed(
            at,
            format!(
                "{count} split coordinate line(s) declared, {} row(s) of columns",
                rows.len()
            ),
        ));
    }

    // The lookup holds the **absolute** line index, not the split's own: split
    // lines are appended after the regular pillars, so line `n` of the splits
    // is line `pillars + n` of the points array. Storing the relative index and
    // adding later is the same mistake in a place that is harder to see.
    // A negative index is a corrupt file, refused by name: clamped to 0 it would
    // silently split the first pillar instead (`[geometry G15]`).
    let index = |value: i64, what: &str| {
        usize::try_from(value)
            .map_err(|_| Error::malformed(at, format!("{what} is {value}: an index cannot be negative")))
    };
    let mut of_pillar = Vec::with_capacity(split_of.len());
    for (split, value) in split_of.iter().enumerate() {
        of_pillar.push(index(*value, &format!("the pillar of split line {split}"))?);
    }
    let mut lookup = HashMap::new();
    for (split, row) in rows.iter().enumerate() {
        let pillar = of_pillar[split];
        let Some(columns) = row.integer() else {
            return Err(Error::malformed(
                at,
                "the columns of a split line are not integers",
            ));
        };
        for column in columns {
            let column = index(*column, &format!("a column of split line {split}"))?;
            lookup.insert((pillar, column), pillars + split);
        }
    }
    Ok(Splits {
        count,
        lookup,
        of_pillar,
    })
}

/// Which level each layer's top sits at.
///
/// Without gaps this is just `k`. With them it is not, and the difference is a
/// whole extra plane of points.
///
/// A **K gap** is a stratigraphic hiatus: two layers that are not in contact,
/// with a void between them. RESQML represents it by giving the grid an extra
/// level of coordinate-line points, so `Points` holds `Nk + 1 + gaps` levels
/// rather than `Nk + 1`, and layer `k` no longer sits between levels `k` and
/// `k + 1`.
///
/// Reading a gapped grid as if it had none does not fail - it produces cells
/// spanning the void, each one layer too tall, and a model whose total
/// thickness is wrong by the size of the gaps.
pub(crate) fn layer_tops(
    representation: &dyn Reflect,
    source: &dyn ValueSource,
    nk: usize,
    at: &str,
) -> Result<Vec<usize>> {
    let Some(gaps) = field_object(representation, "KGaps") else {
        return Ok((0..nk).collect());
    };
    let count = scalar_i64(gaps, "Count").unwrap_or(0).max(0) as usize;
    if count == 0 {
        return Ok((0..nk).collect());
    }
    let Some(array) = field_object(gaps, "GapAfterLayer") else {
        return Err(Error::malformed(at, "`KGaps` with no `GapAfterLayer`"));
    };
    // One flag per interface between layers, so `Nk - 1` of them.
    let after = values::read(array, source, &format!("{at}.KGaps.GapAfterLayer"))?;
    let after = after
        .boolean()
        .ok_or_else(|| Error::malformed(at, "`GapAfterLayer` is not a boolean array"))?
        .to_vec();
    if after.len() + 1 != nk {
        return Err(Error::malformed(
            at,
            format!(
                "`GapAfterLayer` holds {} flag(s) for {nk} layer(s): expected {}",
                after.len(),
                nk.saturating_sub(1)
            ),
        ));
    }
    let declared = after.iter().filter(|gap| **gap).count();
    if declared != count {
        return Err(Error::malformed(
            at,
            format!("`KGaps` declares {count} gap(s), `GapAfterLayer` marks {declared}"),
        ));
    }

    let mut tops = Vec::with_capacity(nk);
    let mut level = 0usize;
    for k in 0..nk {
        tops.push(level);
        level += 1;
        if after.get(k).copied().unwrap_or(false) {
            level += 1; // the void: one level belongs to neither layer
        }
    }
    Ok(tops)
}

fn dimension(object: &dyn Reflect, field: &str, at: &str) -> Result<usize> {
    match scalar_i64(object, field) {
        Some(value) if value > 0 => Ok(value as usize),
        Some(value) => Err(Error::malformed(at, format!("`{field}` is {value}"))),
        None => Err(Error::malformed(at, format!("no `{field}`"))),
    }
}

/// One of the grid's `…IsDefined` boolean arrays, when it holds one.
///
/// `None` covers three cases that are all the same answer - the field is
/// absent, it is not a boolean array, or it could not be read (its external
/// dataset is missing, say). In every one of them **nothing is known**, and the
/// caller falls back to the coordinates. Treating an unreadable flag as `false`
/// would delete a grid because a `.h5` was not at hand.
///
/// An array that **was read** and holds text is another matter
/// (`[geometry G5]`): the file states flags in a form that is no flag, and
/// "all defined" would be a guess, so it is refused by name. A numeric mask is
/// taken as flags (non-zero is defined), as `values::read_flags` does.
fn flags(
    geometry: &dyn Reflect,
    source: &dyn ValueSource,
    field: &str,
    at: &str,
) -> Result<Option<Vec<bool>>> {
    let Some(FieldValue::Object(array)) = geometry.field(field) else {
        return Ok(None);
    };
    let Ok(values) = values::read(array, source, field) else {
        return Ok(None);
    };
    if let Some(flags) = values.boolean() {
        return Ok(Some(flags.to_vec()));
    }
    match values.to_f64() {
        Some(mask) => Ok(Some(mask.into_iter().map(|x| x != 0.0).collect())),
        None => Err(Error::malformed(
            at,
            format!("`{field}` holds text, not a set of flags"),
        )),
    }
}

/// Whether a flag array says this element is **not** defined.
///
/// Out of range is *not* "undefined": a flag array shorter than the grid is a
/// malformed file, and reading past its end as `false` would erase the cells it
/// says nothing about. Silence means the coordinates decide.
fn says_undefined(flags: &Option<Vec<bool>>, index: usize) -> bool {
    flags
        .as_ref()
        .and_then(|flags| flags.get(index))
        .is_some_and(|defined| !defined)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube already in VTK's order, and the same cube with its two
    /// faces exchanged.
    ///
    /// The ground truth here is arithmetic, not a measurement: face `(0,1,2,3)`
    /// of this cube lies at z = 0 wound anticlockwise seen from above, so its
    /// right-hand normal points at z = 1, which is where face `(4,5,6,7)` is.
    /// That is VTK's rule met, so `oriented` must leave it alone - and must put
    /// the exchanged one back.
    fn cube() -> Vec<Point> {
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ]
    }

    #[test]
    fn a_cube_in_vtks_order_is_left_alone_and_its_mirror_is_put_back() {
        let points = cube();
        let right = [0, 1, 2, 3, 4, 5, 6, 7];
        let wrong = [4, 5, 6, 7, 0, 1, 2, 3];
        assert_eq!(oriented(right, &points), right);
        assert_eq!(oriented(wrong, &points), right);
        // And the measure itself is the volume, in the unit the cube states.
        assert!((signed_volume(right, &points) - 1.0).abs() < 1e-12);
        assert!((signed_volume(wrong, &points) + 1.0).abs() < 1e-12);
    }

    /// The cell that made this function change, kept with its own numbers.
    ///
    /// `h+g_PaleoGTM`, grid `01e02598`, cell 26447: one of its four pillars is
    /// collapsed over seventeen of the grid's nineteen levels, so the cell is
    /// 20 m thick at one corner and 2 m at the other three while its faces are
    /// warped through 33 m. The old measure - the normal of face `(0,1,2,3)`
    /// against the vector to face `(4,5,6,7)` - is **negative for both**
    /// orderings of this cell (-3389.9 natural, -626.3 swapped), so it swapped
    /// and emitted the cell inside out.
    ///
    /// The coordinates below are the file's own, read back from the HDF5 and
    /// checked against `h5py` before being written here. What the assertion
    /// claims is not one of them: it is that the ordering `oriented` returns is
    /// the one with the positive volume, and that the two orderings disagree
    /// about the sign - which is the property the old measure lacked.
    #[test]
    fn the_twisted_cell_of_a_collapsed_pillar_is_oriented_by_its_volume() {
        // Level 16 first, which is the order the reader assembles.
        let points: Vec<Point> = vec![
            [13591.28125, 13687.5, 3637.706298828125],
            [13568.0126953125, 13850.400390625, 3622.7626953125],
            [13585.7861328125, 13711.5, 3628.719482421875],
            [13591.95703125, 13574.7880859375, 3645.5654296875],
            [13608.0986328125, 13687.5, 3658.21923828125],
            [13569.248046875, 13850.7216796875, 3624.921875],
            [13586.5732421875, 13712.0, 3630.77099609375],
            [13593.09375, 13575.03515625, 3647.5302734375],
        ];
        let natural = [0, 1, 2, 3, 4, 5, 6, 7];
        let swapped = [4, 5, 6, 7, 0, 1, 2, 3];

        let (a, b) = (signed_volume(natural, &points), signed_volume(swapped, &points));
        assert!(
            a > 0.0 && b < 0.0,
            "the two orderings must disagree about the sign: {a} and {b}"
        );
        // Symmetric to the last bit that a f64 can carry at this magnitude.
        assert!((a + b).abs() < 1e-6 * a.abs(), "{a} is not the negative of {b}");
        assert_eq!(oriented(natural, &points), natural);
        assert_eq!(oriented(swapped, &points), natural);

        // And the measure this replaced, kept so its failure stays visible:
        // it calls both orderings wrong, which is how the cell escaped.
        assert!(face_normal_measure(natural, &points) < 0.0);
        assert!(face_normal_measure(swapped, &points) < 0.0);
    }

    /// The measure `oriented` used originally, kept only so the test above can
    /// state what was wrong with it.
    fn face_normal_measure(node: [u32; 8], points: &[Point]) -> f64 {
        let at = |corner: usize| points[node[corner] as usize];
        let mut normal = [0.0f64; 3];
        for index in 0..4 {
            let (current, next) = (at(index), at((index + 1) % 4));
            normal[0] += (current[1] - next[1]) * (current[2] + next[2]);
            normal[1] += (current[2] - next[2]) * (current[0] + next[0]);
            normal[2] += (current[0] - next[0]) * (current[1] + next[1]);
        }
        let centre = |from: usize| {
            let mut sum = [0.0f64; 3];
            for corner in from..from + 4 {
                let point = at(corner);
                for (axis, value) in sum.iter_mut().enumerate() {
                    *value += point[axis] / 4.0;
                }
            }
            sum
        };
        let (a, b) = (centre(0), centre(4));
        (0..3).map(|axis| normal[axis] * (b[axis] - a[axis])).sum()
    }

    /// A cell that pinches out to nothing keeps the order it arrived in.
    ///
    /// Not a preference: `h+g_PaleoGTM` has eleven of them, where a layer has
    /// closed completely, and their volume is zero to the last bit. There is no
    /// right answer to give, so the one thing worth promising is that the same
    /// file yields the same cell twice.
    #[test]
    fn a_flat_cell_is_not_flipped_by_a_rounding_error() {
        let flat: Vec<Point> = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let node = [0, 1, 2, 3, 4, 5, 6, 7];
        assert_eq!(signed_volume(node, &flat), 0.0);
        assert_eq!(oriented(node, &flat), node);
    }
}
