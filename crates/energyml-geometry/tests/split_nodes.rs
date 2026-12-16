//! An IJK grid with **split nodes** (`SplitNodes` in RESQML 2.0.1, `SplitNodePatch` in 2.2) is drawn: the cells that
//! list a split node take its point in place of the corner at its parent node, and no other cell does.
//!
//! The rules the cases rest on (all quoted from the standard, none read from a file):
//!
//! - RESQML Technical Reference Guide v2.2, section 5.44 `SplitNodePatch`, printed page 140 (v2.0.1: section 7.3.50,
//!   page 116): `ParentNodeIndices` is the "Parent coordinate line node index for each of the split nodes"; `CellsPerSplitNode`
//!   is the "Cell indices for each of the split nodes ... List-of-lists construction used to support split nodes shared
//!   between multiple cells".
//! - RESQML Technical Usage Guide v2.2, Table 7 (printed page 135): the nodes of the coordinate lines are
//!   `CoordinateLineCount x NKL`, the first index cycling fastest, so the node at level `k` of line `l` is `k * lines + l`;
//!   the cells are `NI x NJ x NK`, i fastest; section 9.5.2 (page 136): the split nodes come after them, "2D+1D nodes,
//!   not 1D+2D"; and the coordinate lines "first follow the pillars, with any additional split coordinate lines coming
//!   last".
//! - Usage Guide v2.2 Table 9 (page 139; v2.0.1 Table 9, page 141): the points of the split nodes are the
//!   `AdditionalGridPoints` with the attachment `nodes`.
//!
//! # The grid
//!
//! 2 x 1 x 1 cells, 3 x 2 = 6 pillars, 2 levels, one split coordinate line, so 7 lines and `2 * 7 = 14` nodes on lines.
//!
//! ```text
//! pillar = j * 3 + i         lines 0..5 at (100 i, 50 j), level 0 at z = 0, level 1 at z = 200
//! line 6 = split of pillar 4 (the pillar at (100, 50)), used by column 1 only, at (110, 50)
//! node(k, line) = 7 k + line     (k = 0: 0..6, k = 1: 7..13)
//! ```
//!
//! Two split nodes, numbered after those 14: node 14 and node 15.
//!
//! ```text
//! node 14 = split of node 8  = (level 1, line 1), the pillar at (100, 0): cells 0 and 1 (shared), at (100, 0, 150)
//! node 15 = split of node 6  = (level 0, line 6), the split line:          cell 1 only,           at (110, 50, 120)
//! ```
//!
//! Corners of a cell, top then bottom, from the pillars (i, j), (i+1, j), (i+1, j+1), (i, j+1):
//!
//! ```text
//! cell 0 (column 0, lines 0 1 4 3):  top    (0,0,0)   (100,0,0)   (100,50,0)   (0,50,0)
//!                                    bottom (0,0,200) N14=(100,0,150) (100,50,200) (0,50,200)
//! cell 1 (column 1, lines 1 2 5 6):  top    (100,0,0) (200,0,0)   (200,50,0)   N15=(110,50,120)
//!                                    bottom N14=(100,0,150) (200,0,200) (200,50,200) (110,50,200)
//! ```
//!
//! Each split-node point is on the coordinate line of its parent node: node 14 on line 1 (x, y = 100, 0; z between 0 and
//! 200), node 15 on line 6 (x, y = 110, 50).
//!
//! Cell 0 has no corner on line 6, so it keeps the pillar 4 of the regular lattice.

use energyml_core::registry::DynObject;
use energyml_core::value::{FieldValue, Reflect, Scalar};
use energyml_domain::source::{ArraySource, ObjectSource};
use energyml_geometry::{Readers, Topology, geometry};
use energyml_storage::array::{ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ArrayValues};

type Corners = Vec<[f64; 3]>;

/// Where the points of the split nodes are written.
#[derive(Clone, Copy, PartialEq)]
enum Placement {
    /// `AdditionalGridPoints` attached to nodes: what the standard says.
    Additional,
    /// At the end of `Points`: the layout the issue describes for a real RESQML 2.0.1 package.
    Appended,
}

/// One split node: the node it duplicates, the cells that use it, its point.
#[derive(Clone)]
struct Node {
    parent: i64,
    cells: Vec<i64>,
    at: [f64; 3],
}

#[derive(Clone)]
struct Case {
    nodes: Vec<Node>,
    placement: Placement,
    /// Points left out of the end of the array that holds the split-node points.
    missing: usize,
    /// Split-node points put somewhere else than on the line of their parent: `(split node, point)`.
    moved: Vec<(usize, [f64; 3])>,
    /// Whether the patch also carries `SplitFaces` (nothing in them is read).
    faces: bool,
}

/// Node 14: shared by the two cells. Node 15: on the split line, cell 1 only.
fn both_nodes() -> Vec<Node> {
    vec![
        Node {
            parent: 8,
            cells: vec![0, 1],
            at: [100.0, 0.0, 150.0],
        },
        Node {
            parent: 6,
            cells: vec![1],
            at: [110.0, 50.0, 120.0],
        },
    ]
}

fn case(placement: Placement) -> Case {
    Case {
        nodes: both_nodes(),
        placement,
        missing: 0,
        moved: Vec::new(),
        faces: false,
    }
}

const POINTS: &str = "/grid/Points";
const EXTRA: &str = "/grid/AdditionalPoints";
const PARENTS: &str = "/grid/ParentNodeIndices";
const CELLS: &str = "/grid/CellsPerSplitNode/elements";
const CELLS_END: &str = "/grid/CellsPerSplitNode/cumulativeLength";
const SPLIT_PILLARS: &str = "/grid/SplitPillars";
const SPLIT_COLUMNS: &str = "/grid/SplitColumns/elements";
const SPLIT_COLUMNS_END: &str = "/grid/SplitColumns/cumulativeLength";

/// The 14 nodes on the lines: line `l` at level `k` is `7 k + l`.
fn line_nodes() -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for z in [0.0, 200.0] {
        for (x, y) in [
            (0.0, 0.0),
            (100.0, 0.0),
            (200.0, 0.0),
            (0.0, 50.0),
            (100.0, 50.0),
            (200.0, 50.0),
            (110.0, 50.0),
        ] {
            out.push([x, y, z]);
        }
    }
    out
}

/// What the file holds, by path.
struct Arrays(Vec<(&'static str, ArrayValues, Vec<i64>, &'static str)>);

fn floats(path: &'static str, points: Vec<[f64; 3]>) -> (&'static str, ArrayValues, Vec<i64>, &'static str) {
    let rows = points.len() as i64;
    (
        path,
        ArrayValues::F64(points.into_iter().flatten().collect()),
        vec![rows, 3],
        "double",
    )
}

fn integers(path: &'static str, values: Vec<i64>) -> (&'static str, ArrayValues, Vec<i64>, &'static str) {
    let n = values.len() as i64;
    (path, ArrayValues::I64(values), vec![n], "int64")
}

fn arrays(case: &Case) -> Arrays {
    let mut nodes: Vec<[f64; 3]> = case.nodes.iter().map(|node| node.at).collect();
    for (split, at) in &case.moved {
        nodes[*split] = *at;
    }
    let mut on_lines = line_nodes();
    let cut = |points: &mut Vec<[f64; 3]>| points.truncate(points.len() - case.missing);
    let mut out = Vec::new();
    match case.placement {
        Placement::Appended => {
            on_lines.extend(nodes);
            cut(&mut on_lines);
        }
        Placement::Additional => {
            cut(&mut nodes);
            out.push(floats(EXTRA, nodes));
        }
    }
    out.push(floats(POINTS, on_lines));
    out.push(integers(
        PARENTS,
        case.nodes.iter().map(|node| node.parent).collect(),
    ));
    out.push(integers(
        CELLS,
        case.nodes.iter().flat_map(|node| node.cells.clone()).collect(),
    ));
    let mut end = 0;
    out.push(integers(
        CELLS_END,
        case.nodes
            .iter()
            .map(|node| {
                end += node.cells.len() as i64;
                end
            })
            .collect(),
    ));
    // The split coordinate line: line 6 duplicates pillar 4 and serves column 1.
    out.push(integers(SPLIT_PILLARS, vec![4]));
    out.push(integers(SPLIT_COLUMNS, vec![1]));
    out.push(integers(SPLIT_COLUMNS_END, vec![1]));
    Arrays(out)
}

fn path_of(object: &dyn Reflect) -> Option<String> {
    for name in ["PathInHdfFile", "PathInExternalFile"] {
        if let Some(FieldValue::Scalar(Scalar::Str(path))) = object.field(name) {
            return Some(path.to_string());
        }
    }
    for field in object.type_info().fields {
        match object.field(field.name) {
            Some(FieldValue::Object(child)) => {
                if let Some(found) = path_of(child) {
                    return Some(found);
                }
            }
            Some(FieldValue::List(items)) => {
                for item in items {
                    if let FieldValue::Object(child) = item
                        && let Some(found) = path_of(child)
                    {
                        return Some(found);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

impl ObjectSource for Arrays {
    fn object(&self, _uuid: &str) -> Option<Box<dyn DynObject>> {
        None
    }
}

impl ArraySource for Arrays {
    fn locate(&self, object: &dyn Reflect) -> Vec<ArrayLocation> {
        path_of(object)
            .map(|path| ArrayLocation {
                file: "memory".to_string(),
                path_in_file: path,
                mime: None,
                start: Vec::new(),
                count: Vec::new(),
                proxy_uuid: None,
                field_path: "Values".to_string(),
                resource_uri: None,
            })
            .into_iter()
            .collect()
    }

    fn metadata(&self, location: &ArrayLocation) -> energyml_domain::Result<ArrayMetadata> {
        Ok(self.read(location)?.metadata)
    }

    fn read(&self, location: &ArrayLocation) -> energyml_domain::Result<ArrayData> {
        let Some((_, values, shape, kind)) = self.0.iter().find(|(path, ..)| *path == location.path_in_file)
        else {
            return Err(energyml_domain::Error::Missing(location.path_in_file.clone()));
        };
        Ok(ArrayData {
            metadata: ArrayMetadata::new(shape.clone(), kind.to_string()),
            values: values.clone(),
        })
    }

    fn read_into(
        &self,
        location: &ArrayLocation,
        _out: &mut ArrayBuffer<'_>,
    ) -> energyml_domain::Result<ArrayMetadata> {
        self.metadata(location)
    }
}

fn sorted(mut corners: Corners) -> Corners {
    corners.sort_by(|a, b| a.partial_cmp(b).unwrap());
    corners
}

/// The corners of every drawn cell, each sorted, in cell order; and the node indices of the cells.
fn drawn(found: &energyml_geometry::Geometry) -> (Vec<Corners>, Vec<[u32; 8]>) {
    let patch = &found.patches[0];
    let Topology::Hexahedra { cells, .. } = &patch.topology else {
        panic!("a grid comes out as hexahedra");
    };
    let corners = cells
        .iter()
        .map(|cell| sorted(cell.iter().map(|node| patch.points[*node as usize]).collect()))
        .collect();
    (corners, cells.clone())
}

/// The corners the module header works out, by hand, for cell 0.
fn cell_0() -> Corners {
    sorted(vec![
        [0.0, 0.0, 0.0],
        [100.0, 0.0, 0.0],
        [100.0, 50.0, 0.0],
        [0.0, 50.0, 0.0],
        [0.0, 0.0, 200.0],
        [100.0, 0.0, 150.0],
        [100.0, 50.0, 200.0],
        [0.0, 50.0, 200.0],
    ])
}

/// Cell 1 with both split nodes.
fn cell_1() -> Corners {
    sorted(vec![
        [100.0, 0.0, 0.0],
        [200.0, 0.0, 0.0],
        [200.0, 50.0, 0.0],
        [110.0, 50.0, 120.0],
        [100.0, 0.0, 150.0],
        [200.0, 0.0, 200.0],
        [200.0, 50.0, 200.0],
        [110.0, 50.0, 200.0],
    ])
}

fn said(result: energyml_geometry::Result<energyml_geometry::Geometry>) -> String {
    result.expect_err("the grid is refused").to_string()
}

mod v201 {
    use super::*;
    use energyml_eml_2_0::{DataObjectReference, Hdf5Dataset};
    use energyml_resqml_2_0_1::{
        AbstractIntegerArray, AbstractPoint3dArray, AbstractValueArray, AdditionalGridPoints,
        ColumnLayerSplitCoordinateLines, GridGeometryAttachment, IjkGridGeometry, IjkGridRepresentation,
        IntegerHdf5Array, Point3dHdf5Array, ResqmlJaggedArray, SplitFaces, SplitNodePatch,
    };

    fn dataset(path: &str) -> Hdf5Dataset {
        Hdf5Dataset {
            path_in_hdf_file: path.to_string(),
            hdf_proxy: DataObjectReference::default(),
        }
    }

    fn ints(path: &str) -> AbstractIntegerArray {
        AbstractIntegerArray::IntegerHdf5Array(IntegerHdf5Array {
            null_value: -1,
            values: dataset(path),
        })
    }

    fn items(path: &str) -> AbstractValueArray {
        AbstractValueArray::IntegerHdf5Array(IntegerHdf5Array {
            null_value: -1,
            values: dataset(path),
        })
    }

    fn points(path: &str) -> AbstractPoint3dArray {
        AbstractPoint3dArray::Point3dHdf5Array(Point3dHdf5Array {
            coordinates: dataset(path),
        })
    }

    fn grid(case: &Case) -> IjkGridRepresentation {
        IjkGridRepresentation {
            ni: 2,
            nj: 1,
            nk: 1,
            geometry: Some(IjkGridGeometry {
                points: Some(points(POINTS)),
                grid_is_righthanded: true,
                split_coordinate_lines: Some(ColumnLayerSplitCoordinateLines {
                    count: 1,
                    pillar_indices: Some(ints(SPLIT_PILLARS)),
                    columns_per_split_coordinate_line: ResqmlJaggedArray {
                        elements: Some(items(SPLIT_COLUMNS)),
                        cumulative_length: Some(ints(SPLIT_COLUMNS_END)),
                    },
                    ..Default::default()
                }),
                split_nodes: Some(SplitNodePatch {
                    patch_index: 1,
                    count: case.nodes.len() as u64,
                    parent_node_indices: Some(ints(PARENTS)),
                    cells_per_split_node: ResqmlJaggedArray {
                        elements: Some(items(CELLS)),
                        cumulative_length: Some(ints(CELLS_END)),
                    },
                    split_faces: case.faces.then(SplitFaces::default),
                }),
                additional_grid_points: if case.placement == Placement::Additional {
                    vec![AdditionalGridPoints {
                        representation_patch_index: Some(1),
                        attachment: GridGeometryAttachment::Nodes,
                        points: Some(points(EXTRA)),
                    }]
                } else {
                    Vec::new()
                },
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn draw(case: &Case) -> energyml_geometry::Result<energyml_geometry::Geometry> {
        geometry::of(&grid(case), &arrays(case))
    }

    /// The points are in `AdditionalGridPoints` on nodes, as the standard says.
    ///
    /// Break it: in `ijk::read`, leave out `node[corner] = split` and the cells come out at their parent nodes
    /// (cell 0 keeps (100,0,200), cell 1 keeps (100,0,200) and (110,50,0)).
    #[test]
    fn a_cell_takes_the_split_node_in_place_of_its_parent_node() {
        let found = draw(&case(Placement::Additional)).expect("the grid is drawn");
        let (corners, _) = drawn(&found);
        assert_eq!(corners, vec![cell_0(), cell_1()]);
    }

    /// A split node shared by two cells is one node, not two copies.
    ///
    /// Break it: in `SplitNodes::replacements`, give each listed cell its own index (for instance `base + split +
    /// cell`): the two cells no longer share a node and the grid would tear along that corner.
    #[test]
    fn a_shared_split_node_is_one_node_for_both_cells() {
        let found = draw(&case(Placement::Additional)).expect("the grid is drawn");
        let (_, nodes) = drawn(&found);
        let shared: Vec<u32> = nodes[0]
            .iter()
            .filter(|n| nodes[1].contains(n))
            .copied()
            .collect();
        // The cells share the two nodes of the pillar 1 at the top and the split node 14 at the bottom: node 1 (level
        // 0, line 1), and node 14 which replaced node 8.
        assert!(shared.contains(&14), "node 14 is shared: {shared:?}");
        assert!(
            !shared.contains(&8),
            "the parent node 8 is used by no cell: {shared:?}"
        );
    }

    /// The layout the issue describes for a real package: the split-node points at the end of `Points`, with a note.
    ///
    /// Break it: stop extending `coordinates` with the split-node points (or read them from the front of `Points`).
    #[test]
    fn points_at_the_end_of_points_are_read_and_a_note_says_so() {
        let appended = case(Placement::Appended);
        let found = draw(&appended).expect("the grid is drawn");
        let (corners, _) = drawn(&found);
        assert_eq!(corners, vec![cell_0(), cell_1()]);

        let notes = Readers::builtin().notes(&grid(&appended), &arrays(&appended));
        assert!(
            notes.iter().any(|note| note.contains("end of `Points`")),
            "{notes:?}"
        );
        let standard = case(Placement::Additional);
        assert!(
            Readers::builtin()
                .notes(&grid(&standard), &arrays(&standard))
                .is_empty()
        );
    }

    /// Only the listed cells move.
    ///
    /// One split node, at the parent node 8, listing cell 0 alone: cell 1 has a corner at node 8 too and keeps it.
    ///
    /// Break it: replace the parent node in every cell that has it, whatever `CellsPerSplitNode` says (in the cell
    /// loop, test `node.contains(&parent)` instead of the list of the cell): cell 1 moves to (100,0,150).
    #[test]
    fn a_cell_that_is_not_listed_keeps_its_parent_node() {
        let mut one = case(Placement::Additional);
        one.nodes = vec![Node {
            parent: 8,
            cells: vec![0],
            at: [100.0, 0.0, 150.0],
        }];
        let found = draw(&one).expect("the grid is drawn");
        let (corners, _) = drawn(&found);
        let unmoved_cell_1 = sorted(vec![
            [100.0, 0.0, 0.0],
            [200.0, 0.0, 0.0],
            [200.0, 50.0, 0.0],
            [110.0, 50.0, 0.0],
            [100.0, 0.0, 200.0],
            [200.0, 0.0, 200.0],
            [200.0, 50.0, 200.0],
            [110.0, 50.0, 200.0],
        ]);
        assert_eq!(corners, vec![cell_0(), unmoved_cell_1]);
    }

    /// The count of points is checked with the split nodes added: one point too few is a wrong file, and is said so.
    ///
    /// Break it: compare `coordinates.len()` to `base` only (drop `+ appended`) for the appended layout, or loosen
    /// the check to `<`: the grid is then drawn, or fails on an index, instead of being refused here.
    #[test]
    fn a_point_missing_is_still_refused_by_the_count() {
        let mut short = case(Placement::Appended);
        short.missing = 1;
        let message = said(draw(&short));
        assert!(
            message.contains("15 point(s)")
                && message.contains("2 split node(s)")
                && message.contains("expected 16"),
            "{message}"
        );

        // In `AdditionalGridPoints`: one point for two split nodes.
        let mut short = case(Placement::Additional);
        short.missing = 1;
        let message = said(draw(&short));
        assert!(
            message.contains("1 point(s) in the `AdditionalGridPoints` on nodes for 2 split node(s)"),
            "{message}"
        );
    }

    /// A split node with a listed cell that has no corner at its parent node contradicts the grid: it is **set aside
    /// whole** (its other cell keeps the parent node too), the grid is read, and a note names the node.
    ///
    /// Node 1 (parent 6, the split line) also lists cell 0, which has no corner on line 6. Node 0 is consistent and
    /// is applied: cell 0 has the corner (100,0,150), and cell 1, whose node 1 is set aside, keeps the node 6 at
    /// (110,50,0) and takes the node 14 at (100,0,150).
    ///
    /// Break it: apply a node to the cells that do have its parent (drop `keep[split]` in `replacements`): cell 1 gets
    /// (110,50,120). Or drop the corner test in `read_noted`: the node is applied.
    #[test]
    fn a_node_with_a_cell_that_lacks_its_parent_is_set_aside_with_a_note() {
        let mut wrong = case(Placement::Additional);
        wrong.nodes[1].cells = vec![0, 1];
        let found = draw(&wrong).expect("the grid is read, without the node");
        let cell_1 = sorted(vec![
            [100.0, 0.0, 0.0],
            [200.0, 0.0, 0.0],
            [200.0, 50.0, 0.0],
            [110.0, 50.0, 0.0],
            [100.0, 0.0, 150.0],
            [200.0, 0.0, 200.0],
            [200.0, 50.0, 200.0],
            [110.0, 50.0, 200.0],
        ]);
        assert_eq!(drawn(&found).0, vec![cell_0(), cell_1]);
        let notes = Readers::builtin().notes(&grid(&wrong), &arrays(&wrong));
        assert!(
            notes
                .iter()
                .any(|note| note.contains("1 of the 2 split nodes are not applied")
                    && note.contains("split node 1 (a listed cell has no corner at its parent node)")),
            "{notes:?}"
        );
    }

    /// More than half of the split nodes inconsistent is not this layout: refused by name.
    ///
    /// Break it: use `>=` or a larger share in the test of the half (`set_aside.len() * 2 > split.count`).
    #[test]
    fn more_than_half_inconsistent_is_refused() {
        let mut wrong = case(Placement::Additional);
        wrong.nodes[0].parent = 6;
        wrong.nodes[1].cells = vec![0, 1];
        let message = said(draw(&wrong));
        assert!(
            message.contains("2 of the 2 split nodes are inconsistent"),
            "{message}"
        );
    }

    /// A parent that is not a node of the coordinate lines, or a cell the grid does not have, is refused by number.
    ///
    /// Break it: remove the two bounds in `SplitNodes::replacements`.
    #[test]
    fn indices_past_the_grid_are_refused() {
        let mut far = case(Placement::Additional);
        far.nodes[0].parent = 14;
        assert!(
            said(draw(&far)).contains("parent node 14, past the 14 node(s)"),
            "the parent is past the nodes of the lines"
        );
        let mut far = case(Placement::Additional);
        far.nodes[0].cells = vec![0, 2];
        assert!(said(draw(&far)).contains("lists cell 2, past the 2 cell(s)"));
    }

    /// `SplitFaces` are not read, and the grid is drawn all the same, with a note.
    ///
    /// Break it: have `ijk::notes` push nothing for `SplitFaces`.
    #[test]
    fn split_faces_are_not_needed_and_a_note_says_they_are_not_read() {
        let mut with_faces = case(Placement::Additional);
        with_faces.faces = true;
        let found = draw(&with_faces).expect("the grid is drawn");
        assert_eq!(drawn(&found).0, vec![cell_0(), cell_1()]);
        let notes = Readers::builtin().notes(&grid(&with_faces), &arrays(&with_faces));
        assert!(
            notes.iter().any(|note| note.contains("`SplitFaces`")),
            "{notes:?}"
        );
    }

    /// The fallback layout is **proved at run time**: each point at the end of `Points` must lie on the coordinate line
    /// of its parent node (here both do: 0 away, against a threshold of 1 % of the line, 2 for a line of 200), and then
    /// no note of deviation is made.
    ///
    /// Break it: make `off_line` return every split node as off the line, and the grid is refused.
    #[test]
    fn points_on_their_lines_make_no_note_of_deviation() {
        let appended = case(Placement::Appended);
        assert!(draw(&appended).is_ok());
        let notes = Readers::builtin().notes(&grid(&appended), &arrays(&appended));
        assert!(
            !notes
                .iter()
                .any(|note| note.contains("not on the coordinate line")),
            "{notes:?}"
        );
    }

    /// Points that are far from their lines (moved, or swapped: node 14 at the place of node 15 and the other way) are
    /// not the split nodes of this grid: the layout is not understood, and the grid is refused by name.
    ///
    /// Break it: make `off_line` return nothing (or take a threshold of 1e9): the grid is drawn at wrong corners.
    #[test]
    fn points_off_their_lines_are_refused_by_name() {
        let message = "split nodes are inconsistent with the grid";
        let mut far = case(Placement::Appended);
        far.moved = vec![(0, [5000.0, 5000.0, 5000.0]), (1, [5000.0, 5000.0, 5000.0])];
        assert!(said(draw(&far)).contains(message));

        let mut swapped = case(Placement::Appended);
        swapped.moved = vec![(0, [110.0, 50.0, 120.0]), (1, [100.0, 0.0, 150.0])];
        assert!(said(draw(&swapped)).contains(message));

        // The points of `AdditionalGridPoints` are the standard's own place and are not measured.
        let mut standard = case(Placement::Additional);
        standard.moved = far.moved.clone();
        assert!(draw(&standard).is_ok());
    }

    /// One point of two off its line: the node is set aside whole (its cell keeps the parent node), the grid is
    /// drawn, and a note counts it (with the first indices).
    ///
    /// Break it: refuse as soon as one is off (`>=` for `>`), apply the node all the same (ignore `keep`), or drop the
    /// note.
    #[test]
    fn one_point_off_its_line_is_set_aside_with_a_note() {
        let mut one = case(Placement::Appended);
        one.moved = vec![(1, [5000.0, 5000.0, 5000.0])];
        let found = draw(&one).expect("the grid is drawn");
        let (corners, _) = drawn(&found);
        assert!(
            !corners[1].contains(&[5000.0, 5000.0, 5000.0]),
            "{:?}",
            corners[1]
        );
        assert!(
            corners[1].contains(&[110.0, 50.0, 0.0]),
            "the parent node is kept: {:?}",
            corners[1]
        );
        assert!(
            corners[0].contains(&[100.0, 0.0, 150.0]),
            "node 0 is applied: {:?}",
            corners[0]
        );
        let notes = Readers::builtin().notes(&grid(&one), &arrays(&one));
        assert!(
            notes
                .iter()
                .any(|note| note.contains("1 of the 2 split nodes are not applied")
                    && note.contains("split node 1 (its point is not on the coordinate line")),
            "{notes:?}"
        );
    }
}

mod v22 {
    use super::*;
    use energyml_eml_2_3::{
        AbstractIntegerArray, AbstractValueArray, ExternalDataArray, ExternalDataArrayPart, IntegerXmlArray,
        JaggedArray,
    };
    use energyml_resqml_2_2::{
        AbstractPoint3dArray, AdditionalGridPoints, ColumnLayerSplitCoordinateLines, GridGeometryAttachment,
        IjkGridGeometry, IjkGridRepresentation, Point3dExternalArray, SplitFaces, SplitNodePatch,
    };

    fn xml(values: &[i64]) -> IntegerXmlArray {
        IntegerXmlArray {
            count_per_value: 1,
            null_value: -1,
            values: values.to_vec(),
            ..Default::default()
        }
    }

    fn ints(values: &[i64]) -> AbstractIntegerArray {
        AbstractIntegerArray::IntegerXmlArray(xml(values))
    }

    fn jagged(elements: &[i64], ends: &[i64]) -> JaggedArray {
        JaggedArray {
            elements: Some(AbstractValueArray::IntegerXmlArray(xml(elements))),
            cumulative_length: Some(ints(ends)),
        }
    }

    fn points(path: &str, rows: i64) -> AbstractPoint3dArray {
        AbstractPoint3dArray::Point3dExternalArray(Point3dExternalArray {
            coordinates: ExternalDataArray {
                external_data_array_part: vec![ExternalDataArrayPart {
                    count: vec![rows, 3],
                    path_in_external_file: path.to_string(),
                    start_index: vec![0, 0],
                    uri: "memory".to_string(),
                    mime_type: None,
                }],
            },
        })
    }

    fn grid(case: &Case) -> IjkGridRepresentation {
        let parents: Vec<i64> = case.nodes.iter().map(|node| node.parent).collect();
        let cells: Vec<i64> = case.nodes.iter().flat_map(|node| node.cells.clone()).collect();
        let mut end = 0;
        let ends: Vec<i64> = case
            .nodes
            .iter()
            .map(|node| {
                end += node.cells.len() as i64;
                end
            })
            .collect();
        let extra = case.nodes.len() as i64 - case.missing as i64;
        let appended = if case.placement == Placement::Appended {
            extra
        } else {
            0
        };
        IjkGridRepresentation {
            ni: 2,
            nj: 1,
            nk: 1,
            geometry: Some(IjkGridGeometry {
                points: Some(points(POINTS, 14 + appended)),
                grid_is_righthanded: true,
                column_layer_split_coordinate_lines: Some(ColumnLayerSplitCoordinateLines {
                    count: 1,
                    pillar_indices: Some(ints(&[4])),
                    columns_per_split_coordinate_line: jagged(&[1], &[1]),
                }),
                split_node_patch: Some(SplitNodePatch {
                    count: case.nodes.len() as i64,
                    parent_node_indices: Some(ints(&parents)),
                    cells_per_split_node: jagged(&cells, &ends),
                    split_faces: case.faces.then(SplitFaces::default),
                }),
                additional_grid_points: if case.placement == Placement::Additional {
                    vec![AdditionalGridPoints {
                        representation_patch_index: None,
                        attachment: GridGeometryAttachment::Nodes,
                        points: Some(points(EXTRA, extra)),
                    }]
                } else {
                    Vec::new()
                },
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn draw(case: &Case) -> energyml_geometry::Result<energyml_geometry::Geometry> {
        geometry::of(&grid(case), &arrays(case))
    }

    /// The same grid in RESQML 2.2 (`SplitNodePatch`, `ColumnLayerSplitCoordinateLines`): the same corners, by the
    /// same function.
    ///
    /// Break it: see `v201::a_cell_takes_the_split_node_in_place_of_its_parent_node`; and spell only `SplitNodes` in
    /// `SPLIT_NODE_FIELDS`, and the 2.2 grid is drawn at its parent nodes with a count of points that fails.
    #[test]
    fn a_cell_takes_the_split_node_in_place_of_its_parent_node() {
        let found = draw(&case(Placement::Additional)).expect("the grid is drawn");
        let (corners, nodes) = drawn(&found);
        assert_eq!(corners, vec![cell_0(), cell_1()]);
        assert!(nodes[0].contains(&14) && nodes[1].contains(&14));
    }

    /// Break it: see `v201::a_cell_that_is_not_listed_keeps_its_parent_node`.
    #[test]
    fn a_cell_that_is_not_listed_keeps_its_parent_node() {
        let mut one = case(Placement::Additional);
        one.nodes = vec![Node {
            parent: 8,
            cells: vec![0],
            at: [100.0, 0.0, 150.0],
        }];
        let found = draw(&one).expect("the grid is drawn");
        let (corners, _) = drawn(&found);
        assert!(corners[1].contains(&[100.0, 0.0, 200.0]), "{:?}", corners[1]);
        assert!(corners[0].contains(&[100.0, 0.0, 150.0]), "{:?}", corners[0]);
    }

    /// Break it: see `v201::a_point_missing_is_still_refused_by_the_count`.
    #[test]
    fn a_point_missing_is_still_refused_by_the_count() {
        let mut short = case(Placement::Appended);
        short.missing = 1;
        let message = said(draw(&short));
        assert!(
            message.contains("15 point(s)") && message.contains("expected 16"),
            "{message}"
        );
    }

    /// Break it: see `v201::split_faces_are_not_needed_and_a_note_says_they_are_not_read`.
    #[test]
    fn split_faces_are_not_read_and_a_note_says_so() {
        let mut with_faces = case(Placement::Additional);
        with_faces.faces = true;
        assert!(draw(&with_faces).is_ok());
        let notes = Readers::builtin().notes(&grid(&with_faces), &arrays(&with_faces));
        assert!(
            notes.iter().any(|note| note.contains("`SplitFaces`")),
            "{notes:?}"
        );
    }
}
