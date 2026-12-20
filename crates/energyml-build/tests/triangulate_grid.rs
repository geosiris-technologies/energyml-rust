//! `triangulate-grid-by-cells`: a 2D grid written as a triangulated surface,
//! cut cell by cell.
//!
//! The rule under test (`energyml_geostat::grid_cells`, and the request it
//! answers): the nodes with a value are kept and renumbered compactly; a cell
//! `a = (i, j)`, `b = (i, j + 1)`, `c = (i + 1, j + 1)`, `d = (i + 1, j)` with
//! four corners with a value gives `(a, b, c)` and `(a, c, d)`, with three it
//! gives those three in that cyclic order, with fewer nothing. RESQML 2.2
//! `Structural.xsd`: *"The orientation of all the triangles of this
//! representation must be consistent"* (`TriangulatedSetRepresentation`), and
//! every surface representation has a `SurfaceRole` (`minOccurs="1"`, `map` or
//! `pick`).
//!
//! The grids are built here, 3 x 3 nodes 10 apart, and every expected triangle
//! is derived by hand from the rule above.

use energyml_build::operation::{Choices, Fitness, Identity, Plan, Registry, When};
use energyml_build::pieces::{Known, Pieces, Ref, Source};
use energyml_domain::provenance::Parameter;
use energyml_geometry::geometry::{Geometry, Patch, Topology};
use serde_json::json;
use std::sync::Arc;

fn when() -> When {
    When {
        creation: "2026-12-20T00:00:00Z".into(),
        originator: "test".into(),
    }
}

const GRID: &str = "cccccccc-0000-4000-8000-000000000003";
const FRAME: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const HORIZON: &str = "dddddddd-0000-4000-8000-000000000004";

/// A 3 x 3 grid 10 apart, row by row (x the fast axis), `z` per node, `NaN`
/// for a node without a value. Node `n` is at column `n % 3`, row `n / 3`.
fn grid(z: [f64; 9]) -> Geometry {
    let mut points = Vec::new();
    for row in 0..3 {
        for column in 0..3 {
            points.push([10.0 * column as f64, 10.0 * row as f64, z[row * 3 + column]]);
        }
    }
    Geometry {
        kind: "grid2d",
        patches: vec![Patch {
            index: 0,
            node_offset: 0,
            points,
            topology: Topology::Grid {
                fastest: 3,
                slowest: 3,
            },
            closed: Vec::new(),
        }],
    }
}

/// The grid as an object of the package, with its frame, its interpretation
/// and the `SurfaceRole` it states (`None`: it states none).
fn of_the_package(geometry: Geometry, role: Option<&str>) -> Pieces {
    of_the_package_representing(
        geometry,
        role,
        Some(Ref::new(
            HORIZON,
            "resqml22.HorizonInterpretation",
            "Horizon T1 interpretation",
        )),
    )
}

/// The same grid, representing `interpretation` (`None`: nothing).
fn of_the_package_representing(
    geometry: Geometry,
    role: Option<&str>,
    interpretation: Option<Ref>,
) -> Pieces {
    let json = role.map(|role| json!({ "SurfaceRole": role }));
    Pieces::empty()
        .with(
            "grid",
            Source::Shape {
                geometry: Arc::new(geometry),
                closed: None,
            },
        )
        .with(
            "grid (object)",
            Source::Object(Known {
                reference: Some(Ref::new(GRID, "resqml22.Grid2dRepresentation", "Horizon T1")),
                crs: Some(Ref::new(FRAME, "eml23.LocalEngineeringCompoundCrs", "The frame")),
                interpretation,
                vertical_uom: Some("ms".into()),
                vertical_up: Some(false),
                json,
                ..Default::default()
            }),
        )
}

fn plan(bag: &Pieces, choices: Choices) -> Plan {
    Registry::new()
        .plan(
            "triangulate-grid-by-cells",
            bag,
            &choices,
            &Identity::derived(),
            &when(),
        )
        .unwrap_or_else(|why| panic!("{why}"))
}

/// The triangles of the shape the plan carries.
fn triangles(plan: &Plan) -> Vec<[u32; 3]> {
    let patch = &plan.shapes[0].geometry.patches[0];
    let Topology::Triangles(list) = &patch.topology else {
        panic!("triangles")
    };
    list.clone()
}

fn number(plan: &Plan, title: &str) -> Option<f64> {
    plan.activity.parameters.iter().find_map(|p| match p {
        Parameter::Double {
            title: named, value, ..
        } if named == title => Some(*value),
        Parameter::Integer { title: named, value } if named == title => Some(*value as f64),
        _ => None,
    })
}

fn representation(plan: &Plan) -> &serde_json::Value {
    &plan
        .objects
        .iter()
        .find(|one| one.role == "representation")
        .expect("the surface")
        .json
}

/// **A hole is left out, the others kept in their order, and a cell of three
/// corners gives one triangle.** Node 8 has no value. By hand: cell `(0, 0)` is
/// nodes 0, 1, 4, 3 - `(0, 1, 4)`, `(0, 4, 3)`; cell `(0, 1)` is 1, 2, 5, 4 -
/// `(1, 2, 5)`, `(1, 5, 4)`; cell `(1, 0)` is 3, 4, 7, 6 - `(3, 4, 7)`,
/// `(3, 7, 6)`; cell `(1, 1)` is 4, 5, 8, 7 without 8 - `(4, 5, 7)`. The hole
/// being the last node, the others keep their numbers.
///
/// Break it: keep `Cut::One`'s corners sorted, or cut on the diagonal `b-d`.
#[test]
fn a_hole_at_a_corner_leaves_one_triangle_in_its_cell() {
    let z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, f64::NAN];
    let written = plan(&of_the_package(grid(z), Some("pick")), Choices::new());
    assert_eq!(
        triangles(&written),
        vec![
            [0, 1, 4],
            [0, 4, 3],
            [1, 2, 5],
            [1, 5, 4],
            [3, 4, 7],
            [3, 7, 6],
            [4, 5, 7]
        ]
    );
    // x, y from the lattice, z unchanged.
    let points = &written.shapes[0].geometry.patches[0].points;
    assert_eq!(points.len(), 8);
    assert_eq!(points[7], [10.0, 20.0, 8.0]);
    assert_eq!(number(&written, "nodeCount"), Some(8.0));
    assert_eq!(number(&written, "triangleCount"), Some(7.0));
    assert_eq!(number(&written, "completeCells"), Some(3.0));
    assert_eq!(number(&written, "threeNodeCells"), Some(1.0));
    assert_eq!(number(&written, "nodesWithoutValue"), Some(1.0));
}

/// **The nodes after a hole are renumbered compactly.** Node 4, the centre,
/// has no value: every cell has three corners. By hand: `(0, 1, 3)`,
/// `(1, 2, 5)`, `(3, 7, 6)`, `(5, 8, 7)`, then 5, 6, 7, 8 become 4, 5, 6, 7:
/// `(0, 1, 3)`, `(1, 2, 4)`, `(3, 6, 5)`, `(4, 7, 6)`.
///
/// Break it: number the kept nodes by their index in the grid.
#[test]
fn the_nodes_after_a_hole_are_renumbered() {
    let z = [1.0, 2.0, 3.0, 4.0, f64::NAN, 6.0, 7.0, 8.0, 9.0];
    let written = plan(&of_the_package(grid(z), Some("map")), Choices::new());
    assert_eq!(
        triangles(&written),
        vec![[0, 1, 3], [1, 2, 4], [3, 6, 5], [4, 7, 6]]
    );
    let points = &written.shapes[0].geometry.patches[0].points;
    assert_eq!(points[4], [20.0, 10.0, 6.0], "node 5 is the fifth kept");
    assert_eq!(number(&written, "completeCells"), Some(0.0));
    assert_eq!(number(&written, "threeNodeCells"), Some(4.0));
}

/// **The surface stands where the grid stands**: the same `LocalCrs`, the same
/// `RepresentedObject`, the same `SurfaceRole`; and the activity's `input` is
/// the grid, its frame under `crs`.
///
/// Break it: drop the `SurfaceRole` the operation sets, or the suggestion of
/// the grid's interpretation.
#[test]
fn the_surface_keeps_the_grid_s_frame_interpretation_and_role() {
    let z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let written = plan(&of_the_package(grid(z), Some("pick")), Choices::new());
    let surface = representation(&written);
    assert_eq!(surface["$type"], "resqml22.TriangulatedSetRepresentation");
    assert_eq!(surface["SurfaceRole"], "pick");
    assert_eq!(surface["RepresentedObject"]["Uuid"], HORIZON);
    assert_eq!(surface["TrianglePatch"][0]["Geometry"]["LocalCrs"]["Uuid"], FRAME);
    assert_eq!(surface["TrianglePatch"][0]["NodeCount"], 9);

    let objects = |title: &str| -> Vec<&serde_json::Value> {
        written
            .activity
            .parameters
            .iter()
            .filter_map(|p| match p {
                Parameter::Object {
                    title: named,
                    reference,
                } if named == title => Some(reference),
                _ => None,
            })
            .collect()
    };
    let inputs = objects("input");
    assert_eq!(inputs.len(), 1, "{inputs:?}");
    assert_eq!(inputs[0]["Uuid"], GRID);
    assert_eq!(objects("crs").len(), 1);
}

/// **The role is asked, never chosen, when the grid states none** - RESQML
/// requires one - and given, it is written.
///
/// Break it: give `surfaceRole` a default.
#[test]
fn a_grid_without_a_role_asks_for_one() {
    let z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let bag = of_the_package(grid(z), None);
    let why = Registry::new()
        .plan(
            "triangulate-grid-by-cells",
            &bag,
            &Choices::new(),
            &Identity::derived(),
            &when(),
        )
        .expect_err("a role is asked");
    assert!(why.message().contains("surfaceRole"), "{why}");
    let written = plan(&bag, Choices::new().set("surfaceRole", "map"));
    assert_eq!(representation(&written)["SurfaceRole"], "map");
}

/// **Every triangle turns the same way in plan**, measured on what was
/// written: the signed area in XY of each triangle, from the shape's own
/// points, has one sign - the business rule of a triangulated set.
///
/// Break it: give `Cut::One` its corners in another order (the three-corner
/// cell then turns the other way, and the operation refuses).
#[test]
fn every_triangle_written_turns_the_same_way() {
    let z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, f64::NAN];
    let written = plan(&of_the_package(grid(z), Some("map")), Choices::new());
    let points = &written.shapes[0].geometry.patches[0].points;
    let signs: Vec<bool> = triangles(&written)
        .iter()
        .map(|&[i, j, k]| {
            let (p, q, r) = (points[i as usize], points[j as usize], points[k as usize]);
            (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]) > 0.0
        })
        .collect();
    assert!(signs.iter().all(|s| *s == signs[0]), "{signs:?}");
    let note = written
        .says
        .iter()
        .find(|n| n.key == "orientation")
        .expect("said");
    assert!(note.detail.contains("counter-clockwise"), "{}", note.detail);
}

/// **What is no grid is sent where it belongs, by name**: triangles to
/// `triangles`, a cloud to `triangulate`.
///
/// Break it: let `check` take any topology.
#[test]
fn what_is_no_grid_is_refused_naming_the_operation_that_takes_it() {
    let shaped = |topology: Topology| {
        let geometry = Geometry {
            kind: "x",
            patches: vec![Patch {
                index: 0,
                node_offset: 0,
                points: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
                topology,
                closed: Vec::new(),
            }],
        };
        let registry = Registry::new();
        let bag = of_the_package(geometry, Some("map"));
        let offer = registry
            .offers(&bag)
            .into_iter()
            .find(|o| o.operation.name() == "triangulate-grid-by-cells")
            .expect("listed");
        match offer.fitness {
            Fitness::Unfit(why) => why.message,
            other => panic!("refused, not {other:?}"),
        }
    };
    let triangulated = shaped(Topology::Triangles(vec![[0, 1, 2]]));
    assert!(triangulated.contains("`triangles`"), "{triangulated}");
    let cloud = shaped(Topology::Points);
    assert!(cloud.contains("`triangulate`"), "{cloud}");
}

/// **A grid with no cell of three corners is refused**, not written empty.
///
/// Break it: return an empty mesh from `grid_cells::triangulate`.
#[test]
fn a_grid_with_nothing_to_cut_is_refused() {
    let nan = f64::NAN;
    let z = [1.0, nan, 3.0, nan, nan, nan, 7.0, nan, 9.0];
    let why = Registry::new()
        .plan(
            "triangulate-grid-by-cells",
            &of_the_package(grid(z), Some("map")),
            &Choices::new(),
            &Identity::derived(),
            &when(),
        )
        .expect_err("refused");
    assert!(why.message().contains("no triangle to make"), "{why}");
}

// -- the grid's own frame and interpretation ----------------------------------

const OTHER_FRAME: &str = "aaaaaaaa-0000-4000-8000-0000000000f2";
const OTHER_HORIZON: &str = "dddddddd-0000-4000-8000-0000000000f4";

fn refused(bag: &Pieces, choices: Choices) -> String {
    Registry::new()
        .plan(
            "triangulate-grid-by-cells",
            bag,
            &choices,
            &Identity::derived(),
            &when(),
        )
        .expect_err("refused")
        .message()
}

/// **Another frame than the grid's is refused, naming both.** The grid's local
/// numbers are written as they are (module doc, *What it keeps of the grid*): under
/// another `LocalCrs` they would stand elsewhere without anything failing.
///
/// Break it: drop the `crs` comparison in `the_grid_s_own` (the surface is then
/// written under the other frame, and the plan succeeds).
#[test]
fn a_frame_other_than_the_grid_s_is_refused_naming_both() {
    let z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let bag = of_the_package(grid(z), Some("map"));
    let other = json!({
        "$type": "eml23.DataObjectReference",
        "Uuid": OTHER_FRAME,
        "QualifiedType": "eml23.LocalEngineeringCompoundCrs",
        "Title": "Another frame",
    });
    let why = refused(&bag, Choices::new().set("crs", other));
    assert!(
        why.contains("`crs`") && why.contains(OTHER_FRAME) && why.contains(FRAME),
        "{why}"
    );
}

/// **Another interpretation than the grid's is refused, naming both**, and the
/// grid's is written when none is given: a surface cut from the cells of a grid
/// represents what the grid represents.
///
/// Break it: drop the `interpretation` comparison in `the_grid_s_own` (the
/// surface then represents the other horizon).
#[test]
fn an_interpretation_other_than_the_grid_s_is_refused_naming_both() {
    let z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let bag = of_the_package(grid(z), Some("map"));
    let other = json!({
        "$type": "eml23.DataObjectReference",
        "Uuid": OTHER_HORIZON,
        "QualifiedType": "resqml22.HorizonInterpretation",
        "Title": "Another horizon",
    });
    let why = refused(&bag, Choices::new().set("interpretation", other));
    assert!(
        why.contains("`interpretation`") && why.contains(OTHER_HORIZON) && why.contains(HORIZON),
        "{why}"
    );
}

/// **A grid that represents nothing is refused unless an interpretation is
/// named**, and nothing is ever created for it: with one named, the surface
/// represents it, and the plan holds no feature and no interpretation.
///
/// Break it: drop the refusal of `(None, None)` in `the_grid_s_own` (the first
/// plan then succeeds, the surface representing nothing), or ignore the
/// interpretation given.
#[test]
fn a_grid_that_represents_nothing_needs_an_interpretation_named() {
    let z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let bag = of_the_package_representing(grid(z), Some("map"), None);
    let why = refused(&bag, Choices::new());
    assert!(why.contains("interpretation"), "{why}");

    let named = json!({
        "$type": "eml23.DataObjectReference",
        "Uuid": OTHER_HORIZON,
        "QualifiedType": "resqml22.HorizonInterpretation",
        "Title": "Another horizon",
    });
    let written = plan(&bag, Choices::new().set("interpretation", named));
    assert_eq!(
        representation(&written)["RepresentedObject"]["Uuid"],
        OTHER_HORIZON
    );
    assert!(
        written.objects.iter().all(|one| one.role == "representation"),
        "nothing but the surface is written: {:?}",
        written.objects.iter().map(|one| &one.role).collect::<Vec<_>>()
    );
}
