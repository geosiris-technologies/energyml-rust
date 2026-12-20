//! The cells of a 2D grid, cut into triangles by **one rule**.
//!
//! A cell of a lattice is four nodes, and a triangle mesh or a marching
//! triangles pass needs three. Cutting a cell in two is a decision the grid
//! does not make, so it is made here, once, and every caller that cuts a cell
//! (the `triangulate-grid-by-cells` operation, the contour of a grid) goes
//! through [`cut`]: two rules would be two places where the same cell is cut
//! two ways.
//!
//! # The ring of a cell
//!
//! A cell is given by its corners **in ring order** `a, b, c, d`: for the cell
//! `(i, j)` of a grid read row by row, the fast axis `j` first, that is
//! `a = (i, j)`, `b = (i, j + 1)`, `c = (i + 1, j + 1)`, `d = (i + 1, j)` -
//! the order in which the build crate's `Faces::of` lists the cells of a
//! `Topology::Grid`, and the RESQML IJ node ordering of a column
//! `(0,0), (1,0), (1,1), (0,1)` (RESQML Technical Usage Guide 2.2, draft,
//! §9.11.3, Figure 9-18, p. 152), here for the cell of a 2D grid. The same
//! paragraph says why the sense is measured below rather than assumed: that
//! ordering *"may appear to be either a clockwise or counter-clockwise
//! direction when viewed in a spatial (XY) context"*, and *"there is no direct
//! specification of a clockwise or counter-clockwise data ordering"*.
//!
//! # The rule
//!
//! - **four corners with a value**: two triangles `(a, b, c)` and `(a, c, d)`
//!   - the diagonal `a-c`, the **same in every cell**;
//! - **exactly three**: one triangle, those three in the ring's order (`a`
//!   missing gives `(b, c, d)`, `b` missing `(a, c, d)`, `c` missing
//!   `(a, b, d)`, `d` missing `(a, b, c)`);
//! - **fewer**: nothing - a cell with two corners has no surface to carry.
//!
//! The ring's order is kept in every triangle, so **every triangle turns the
//! way its cell turns**: on a lattice, whose cells are all the same
//! parallelogram, that is one orientation for the whole mesh, which is what a
//! `TriangulatedSetRepresentation` asks - *"BUSINESS RULE: The orientation of
//! all the triangles of this representation must be consistent."* (RESQML 2.2
//! `Structural.xsd`, `TriangulatedSetRepresentation`). It is **measured**
//! anyway, on what was made ([`triangulate`] refuses a mixed or a flat
//! result by name): a lattice whose two directions are parallel, or a grid
//! whose nodes do not lie on a lattice, would break it, and an assumption
//! would not see it.
//!
//! # Why the diagonal `a-c`
//!
//! It is the rule of the specification the operation was asked with (a grid
//! of a seismic horizon cut cell by cell, two triangles `(a,b,c)`, `(a,c,d)`),
//! and it is the cut the geometry crate already makes to **draw** a grid
//! (`Geometry::drawable` cuts each cell along the diagonal from `(row, column)`
//! to `(row + 1, column + 1)`): on the complete cells a triangulated grid
//! therefore lies exactly on the grid as it was drawn, and a contour of the
//! grid exactly on the contour of its triangulation. Along a hole they differ:
//! a cell with three nodes is one triangle in the triangulation and no cell of
//! the grid's contour, which follows only the complete cells.
//!
//! TODO: the two other diagonals the specification names as options - one
//! alternating from cell to cell, and the shorter in z (to follow a fault
//! better) - are not written. Each would be a value of a closed choice passed
//! to [`cut`], never a second function.
//!
//! # A saddle
//!
//! A cell whose diagonal corners are on one side of a level and the other two
//! on the other side is the ambiguous case of marching squares. Cut by this
//! rule, it is not ambiguous: the two corners of the diagonal `a-c` are always
//! **joined**, whatever their side, and the contour cuts off `b` and `d` each
//! by its own segment. That is a decision, and it is this one, written once.

use crate::Error;

/// How one cell is cut - see the module's rule.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cut {
    /// Four corners with a value: `(a, b, c)` and `(a, c, d)`.
    Two([[u32; 3]; 2]),
    /// Exactly three: one triangle, in the ring's order.
    One([u32; 3]),
    /// Fewer than three: no triangle.
    Nothing,
}

/// One cell, cut: `corners` in ring order `a, b, c, d`, `valid` saying which
/// of them have a value.
pub fn cut(corners: [u32; 4], valid: [bool; 4]) -> Cut {
    let [a, b, c, d] = corners;
    match valid.iter().filter(|one| **one).count() {
        4 => Cut::Two([[a, b, c], [a, c, d]]),
        3 => {
            // The three kept, in the ring's order: dropping one corner of a
            // ring leaves the other three in the order they went round.
            let mut kept = [0u32; 3];
            let mut at = 0usize;
            for (corner, has) in corners.iter().zip(valid) {
                if has {
                    kept[at] = *corner;
                    at += 1;
                }
            }
            Cut::One(kept)
        }
        _ => Cut::Nothing,
    }
}

/// Which way the triangles turn, seen from above (`z` up, in plan).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sense {
    /// A positive signed area in the XY plane.
    CounterClockwise,
    /// A negative one.
    Clockwise,
}

impl Sense {
    /// The word a note or a report says it with.
    pub fn word(self) -> &'static str {
        match self {
            Sense::CounterClockwise => "counter-clockwise",
            Sense::Clockwise => "clockwise",
        }
    }
}

/// A grid triangulated by its cells.
#[derive(Clone, PartialEq, Debug)]
pub struct ByCells {
    /// The nodes kept - those with a value - **renumbered compactly**, in their
    /// order in the grid; each `[x, y, z]` as the grid gave it.
    pub points: Vec<[f64; 3]>,
    /// The triangles, three indices into `points` each.
    pub triangles: Vec<[u32; 3]>,
    /// Cells with four corners with a value - two triangles each.
    pub complete: usize,
    /// Cells with exactly three - one triangle each.
    pub three: usize,
    /// Cells with fewer - none.
    pub fewer: usize,
    /// Nodes of the grid left out because they have no value.
    pub without_value: usize,
    /// Which way every triangle turns in plan - measured, one for all.
    pub sense: Sense,
}

/// Whether node `at` of `points` (`[x, y, z, …]`) has a value: its three
/// coordinates are numbers. A hole of a grid is a `NaN`, and a node with no
/// location cannot be a corner of a triangle.
fn has_value(points: &[f64], at: usize) -> bool {
    points[at * 3..at * 3 + 3].iter().all(|one| one.is_finite())
}

/// The cells `quads` (four node indices each, in ring order) as quads checked
/// against a grid of `nodes` nodes.
fn cells_of(quads: &[u32], nodes: usize) -> Result<&[[u32; 4]], Error> {
    if !quads.len().is_multiple_of(4) {
        return Err(Error::NotQuads { given: quads.len() });
    }
    if let Some(&past) = quads.iter().find(|at| **at as usize >= nodes) {
        return Err(Error::NodeOutOfRange {
            at: past as usize,
            nodes,
        });
    }
    Ok(quads.as_chunks::<4>().0)
}

/// **A grid triangulated by its cells**: the nodes with a value kept and
/// renumbered, every cell cut by [`cut`], the orientation measured.
///
/// `points` is `[x, y, z, …]`, `quads` four node indices per cell in ring
/// order. Refused by name: a malformed input, no cell with three corners with
/// a value ([`Error::NoCell`]), a triangle with no area in plan
/// ([`Error::FlatTriangle`]) and triangles that do not all turn the same way
/// ([`Error::OrientationMixed`]) - the business rule of a triangulated set,
/// checked here rather than asserted.
pub fn triangulate(points: &[f64], quads: &[u32]) -> Result<ByCells, Error> {
    if !points.len().is_multiple_of(3) {
        return Err(Error::NotTriples { given: points.len() });
    }
    let nodes = points.len() / 3;
    let cells = cells_of(quads, nodes)?;

    // The compact numbering: a node with a value gets the next rank, a node
    // without one none (`u32::MAX`, never read for such a node).
    let mut rank = vec![u32::MAX; nodes];
    let mut kept: Vec<[f64; 3]> = Vec::new();
    for (at, slot) in rank.iter_mut().enumerate() {
        if has_value(points, at) {
            *slot = kept.len() as u32;
            kept.push([points[at * 3], points[at * 3 + 1], points[at * 3 + 2]]);
        }
    }
    let without_value = nodes - kept.len();

    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let (mut complete, mut three, mut fewer) = (0usize, 0usize, 0usize);
    for &cell in cells {
        let valid = cell.map(|at| rank[at as usize] != u32::MAX);
        match cut(cell, valid) {
            Cut::Two(pair) => {
                complete += 1;
                for one in pair {
                    triangles.push(one.map(|at| rank[at as usize]));
                }
            }
            Cut::One(one) => {
                three += 1;
                triangles.push(one.map(|at| rank[at as usize]));
            }
            Cut::Nothing => fewer += 1,
        }
    }
    if triangles.is_empty() {
        return Err(Error::NoCell {
            cells: cells.len(),
            without_value,
        });
    }
    let sense = orientation(&kept, &triangles)?;
    Ok(ByCells {
        points: kept,
        triangles,
        complete,
        three,
        fewer,
        without_value,
        sense,
    })
}

/// **Which way every triangle turns in plan** - one answer for all of them, or
/// a refusal naming what breaks it: a triangle of no area, or both senses
/// present (with the count of each).
///
/// The sign of the signed area in the XY plane, computed for each triangle: a
/// property of the triangles made, not of the rule that made them.
pub fn orientation(points: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<Sense, Error> {
    let (mut counter, mut clockwise) = (0usize, 0usize);
    for (at, &[i, j, k]) in triangles.iter().enumerate() {
        let (p, q, r) = (points[i as usize], points[j as usize], points[k as usize]);
        let area = (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
        if area > 0.0 {
            counter += 1;
        } else if area < 0.0 {
            clockwise += 1;
        } else {
            // Zero, or not a number: no sense at all.
            return Err(Error::FlatTriangle { triangle: at });
        }
    }
    match (counter, clockwise) {
        (_, 0) => Ok(Sense::CounterClockwise),
        (0, _) => Ok(Sense::Clockwise),
        _ => Err(Error::OrientationMixed { counter, clockwise }),
    }
}

/// **The triangles a contour is drawn across**: each **complete** cell cut by
/// [`cut`], its two triangles in the grid's own numbering (three indices each,
/// flat), and the count of cells skipped because a corner has no value.
///
/// A cell touching a node without a value is skipped **whole**, a three-corner
/// cell included: a contour drawn through such a cell would run into a part of
/// the grid that has no value. `has_value` says which nodes do - the
/// contoured value, which may be a field's rather than the third coordinate.
pub fn complete_cells(
    quads: &[u32],
    nodes: usize,
    has_value: impl Fn(u32) -> bool,
) -> Result<(Vec<u32>, usize), Error> {
    let cells = cells_of(quads, nodes)?;
    let mut triangles: Vec<u32> = Vec::new();
    let mut skipped = 0usize;
    for &cell in cells {
        match cut(cell, cell.map(&has_value)) {
            Cut::Two(pair) => triangles.extend(pair.iter().flatten()),
            Cut::One(_) | Cut::Nothing => skipped += 1,
        }
    }
    Ok((triangles, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 x 2 lattice of one cell: `a = (0,0)`, `b = (1,0)` along the fast
    /// axis x, `c = (1,1)`, `d = (0,1)` - row by row, the cell's ring is
    /// `[0, 1, 3, 2]`.
    fn one_cell(z: [f64; 4]) -> (Vec<f64>, Vec<u32>) {
        let rows = [
            [0.0, 0.0, z[0]],
            [1.0, 0.0, z[1]],
            [0.0, 1.0, z[2]],
            [1.0, 1.0, z[3]],
        ];
        (rows.concat(), vec![0, 1, 3, 2])
    }

    /// The rule, written out: two triangles on the diagonal a-c, one in the
    /// ring's order for each missing corner, none below three. The expected
    /// triples are read off the module's rule, not off a run.
    ///
    /// Break it: cut on the diagonal b-d, or sort the three kept corners.
    #[test]
    fn a_cell_is_cut_as_the_rule_says() {
        let ring = [10, 11, 12, 13];
        assert_eq!(cut(ring, [true; 4]), Cut::Two([[10, 11, 12], [10, 12, 13]]));
        assert_eq!(cut(ring, [false, true, true, true]), Cut::One([11, 12, 13]));
        assert_eq!(cut(ring, [true, false, true, true]), Cut::One([10, 12, 13]));
        assert_eq!(cut(ring, [true, true, false, true]), Cut::One([10, 11, 13]));
        assert_eq!(cut(ring, [true, true, true, false]), Cut::One([10, 11, 12]));
        assert_eq!(cut(ring, [true, false, true, false]), Cut::Nothing);
        assert_eq!(cut(ring, [false; 4]), Cut::Nothing);
    }

    /// The nodes without a value are left out and the others renumbered
    /// compactly, in their order; a three-corner cell gives one triangle.
    ///
    /// A 3 x 2 lattice (fast axis of 3), node 2 a hole: cell 0 (nodes 0, 1,
    /// 4, 3) is complete, cell 1 (nodes 1, 2, 5, 4) has three corners. Kept
    /// nodes 0, 1, 3, 4, 5 become 0, 1, 2, 3, 4.
    ///
    /// Break it: keep the hole's node, or number the kept nodes by their
    /// grid index.
    #[test]
    fn the_holes_are_left_out_and_the_rest_renumbered() {
        let points = [
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 2.0],
            [2.0, 0.0, f64::NAN],
            [0.0, 1.0, 4.0],
            [1.0, 1.0, 5.0],
            [2.0, 1.0, 6.0],
        ]
        .concat();
        let quads = vec![0, 1, 4, 3, 1, 2, 5, 4];
        let made = triangulate(&points, &quads).expect("no refusal");
        assert_eq!(made.points.len(), 5);
        assert_eq!(made.without_value, 1);
        assert_eq!(made.points[2], [0.0, 1.0, 4.0], "node 3 is the third kept");
        assert_eq!((made.complete, made.three, made.fewer), (1, 1, 0));
        // Cell 0: (0,1,4) and (0,4,3) renumbered; cell 1 without node 2: (1,5,4).
        assert_eq!(made.triangles, vec![[0, 1, 3], [0, 3, 2], [1, 4, 3]]);
        assert_eq!(made.sense, Sense::CounterClockwise);
    }

    /// Every triangle turns the way the cell's ring turns - the three-corner
    /// one included - so a ring wound the other way gives the other sense,
    /// one for all.
    ///
    /// Break it: give the one-triangle case its corners in another order.
    #[test]
    fn every_triangle_turns_the_way_its_cell_turns() {
        let (points, quads) = one_cell([0.0, 1.0, 2.0, 3.0]);
        assert_eq!(
            triangulate(&points, &quads).expect("no refusal").sense,
            Sense::CounterClockwise
        );
        let reversed = vec![0, 2, 3, 1];
        assert_eq!(
            triangulate(&points, &reversed).expect("no refusal").sense,
            Sense::Clockwise
        );
        let (holed, _) = one_cell([0.0, f64::NAN, 2.0, 3.0]);
        let made = triangulate(&holed, &reversed).expect("no refusal");
        assert_eq!(made.three, 1);
        assert_eq!(made.sense, Sense::Clockwise);
    }

    /// Triangles that do not all turn the same way are refused with both
    /// counts, and a flat one by its rank - never assumed away.
    ///
    /// Break it: return the sense of the first triangle.
    #[test]
    fn a_mixed_or_a_flat_orientation_is_refused_by_name() {
        let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [2.0, 0.0, 0.0]];
        assert_eq!(
            orientation(&points, &[[0, 1, 2], [0, 2, 1]]),
            Err(Error::OrientationMixed {
                counter: 1,
                clockwise: 1
            })
        );
        assert_eq!(
            orientation(&points, &[[0, 1, 2], [0, 1, 3]]),
            Err(Error::FlatTriangle { triangle: 1 })
        );
        // A grid whose cells fold over: the second cell's ring is wound the
        // other way, as a lattice folding back on itself would be.
        let grid = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
        ]
        .concat();
        let folded = vec![0, 1, 4, 3, 1, 4, 5, 2];
        assert!(matches!(
            triangulate(&grid, &folded),
            Err(Error::OrientationMixed { .. })
        ));
    }

    /// A grid with no cell of three corners with a value is refused, with what
    /// it holds - not answered by an empty mesh.
    ///
    /// Break it: return `Ok` with no triangle.
    #[test]
    fn a_grid_with_no_cell_to_cut_is_refused() {
        let (points, quads) = one_cell([0.0, f64::NAN, f64::NAN, 3.0]);
        assert_eq!(
            triangulate(&points, &quads),
            Err(Error::NoCell {
                cells: 1,
                without_value: 2
            })
        );
    }

    /// The contour's triangles are those of the complete cells only: a
    /// three-corner cell is skipped whole, and counted.
    ///
    /// Break it: keep `Cut::One` in `complete_cells`.
    #[test]
    fn a_contour_takes_the_complete_cells_only() {
        let quads = vec![0, 1, 4, 3, 1, 2, 5, 4];
        let values = [1.0, 2.0, f64::NAN, 4.0, 5.0, 6.0];
        let (triangles, skipped) =
            complete_cells(&quads, 6, |at| !values[at as usize].is_nan()).expect("no refusal");
        assert_eq!(triangles, vec![0, 1, 4, 0, 4, 3]);
        assert_eq!(skipped, 1);
    }

    /// Break it: drop the multiple-of-four check, or the bound on the indices.
    #[test]
    fn a_malformed_input_is_refused_by_name() {
        assert_eq!(triangulate(&[0.0; 5], &[]), Err(Error::NotTriples { given: 5 }));
        assert_eq!(
            triangulate(&[0.0; 12], &[0, 1, 2]),
            Err(Error::NotQuads { given: 3 })
        );
        assert_eq!(
            triangulate(&[0.0; 12], &[0, 1, 2, 9]),
            Err(Error::NodeOutOfRange { at: 9, nodes: 4 })
        );
    }
}
