//! `isocontours` on a 2D grid, its levels by spacing, and what its activity
//! records.
//!
//! The rule under test is written in `energyml_geostat::grid_cells` and in the
//! module doc of `ops/isocontours.rs`: a grid is contoured cell by cell, each
//! complete cell cut on the diagonal from its first corner to its third (ring
//! `a = (i, j)`, `b = (i, j + 1)`, `c = (i + 1, j + 1)`, `d = (i + 1, j)`), a
//! cell touching a node without a value skipped whole. The levels with a
//! `spacing` are every `start + k * spacing` inside the range.
//!
//! Every grid is built here, small enough for its contour to be derived by
//! hand; the expected numbers come from that derivation, never from a run.

use energyml_build::operation::{Choices, Fitness, Identity, Plan, Registry, When};
use energyml_build::pieces::{Known, Pieces, Ref, Source};
use energyml_domain::provenance::Parameter;
use energyml_geometry::geometry::{Geometry, Patch, Topology};
use std::sync::Arc;

fn when() -> When {
    When {
        creation: "2026-12-20T00:00:00Z".into(),
        originator: "test".into(),
    }
}

const GRID: &str = "cccccccc-0000-4000-8000-000000000003";
const FRAME: &str = "aaaaaaaa-0000-4000-8000-000000000001";

/// A grid of `fast x slow` nodes 10 apart, row by row (the fast axis x first),
/// `z` given per node - `NaN` for a node without a value, as a lattice's hole
/// is read.
fn grid(fast: usize, slow: usize, z: &[f64]) -> Geometry {
    assert_eq!(z.len(), fast * slow, "one z per node");
    let mut points = Vec::new();
    for row in 0..slow {
        for column in 0..fast {
            points.push([10.0 * column as f64, 10.0 * row as f64, z[row * fast + column]]);
        }
    }
    Geometry {
        kind: "grid2d",
        patches: vec![Patch {
            index: 0,
            node_offset: 0,
            points,
            topology: Topology::Grid {
                fastest: fast,
                slowest: slow,
            },
            closed: Vec::new(),
        }],
    }
}

/// The grid as an object of the package: a `Grid2dRepresentation` titled
/// `title`, under a compound frame of vertical unit `uom` counting `up`.
fn of_the_package(geometry: Geometry, title: &str, uom: &str, up: Option<bool>) -> Pieces {
    Pieces::empty()
        .with(
            "shape",
            Source::Shape {
                geometry: Arc::new(geometry),
                closed: None,
            },
        )
        .with(
            "shape (object)",
            Source::Object(Known {
                reference: Some(Ref::new(GRID, "resqml22.Grid2dRepresentation", title)),
                crs: Some(Ref::new(FRAME, "eml23.LocalEngineeringCompoundCrs", "The frame")),
                vertical_uom: Some(uom.into()),
                vertical_up: up,
                ..Default::default()
            }),
        )
}

fn plan(bag: &Pieces, choices: Choices) -> Plan {
    Registry::new()
        .plan("isocontours", bag, &choices, &Identity::derived(), &when())
        .unwrap_or_else(|why| panic!("{why}"))
}

/// The contour's points, every line of every level.
fn points(plan: &Plan) -> Vec<[f64; 3]> {
    plan.shapes[0]
        .geometry
        .patches
        .iter()
        .flat_map(|patch| patch.points.iter().copied())
        .collect()
}

/// The contour's lines, each as its points.
fn lines(plan: &Plan) -> Vec<Vec<[f64; 3]>> {
    let patch = &plan.shapes[0].geometry.patches[0];
    let Topology::Polylines(runs) = &patch.topology else {
        panic!("polylines")
    };
    let mut out = Vec::new();
    let mut at = 0usize;
    for run in runs {
        out.push(patch.points[at..at + *run as usize].to_vec());
        at += *run as usize;
    }
    out
}

fn near(p: [f64; 3], x: f64, y: f64) -> bool {
    (p[0] - x).abs() < 1e-9 && (p[1] - y).abs() < 1e-9
}

fn doubles<'a>(plan: &'a Plan, title: &str) -> Vec<(f64, Option<&'a str>)> {
    plan.activity
        .parameters
        .iter()
        .filter_map(|p| match p {
            Parameter::Double {
                title: named,
                value,
                uom,
            } if named == title => Some((*value, uom.as_deref())),
            _ => None,
        })
        .collect()
}

fn text<'a>(plan: &'a Plan, title: &str) -> Option<&'a str> {
    plan.activity.parameters.iter().find_map(|p| match p {
        Parameter::Text { title: named, value } if named == title => Some(value.as_str()),
        _ => None,
    })
}

fn objects<'a>(plan: &'a Plan, title: &str) -> Vec<&'a serde_json::Value> {
    plan.activity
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
}

/// A 3 x 3 grid with `z` = the column (0, 1, 2), so the contours are the
/// vertical lines `x = 5` (level 0.5) and `x = 15` (level 1.5), and node 8,
/// the corner `(2, 2)`, without a value: the cell `(1, 1)` has three corners
/// and is skipped whole.
fn holed_ramp() -> Geometry {
    let rows = [[0.0, 1.0, 2.0], [0.0, 1.0, 2.0], [0.0, 1.0, f64::NAN]];
    grid(3, 3, &rows.concat())
}

/// **A 2D grid is contoured, no longer sent to `triangulate`.** It used to be
/// refused (*this shape has no triangle*).
///
/// Break it: read only `Topology::Triangles` in `field_of` again.
#[test]
fn a_grid_is_offered_to_the_contour_lines() {
    let bag = of_the_package(holed_ramp(), "Horizon", "m", Some(true));
    let registry = Registry::new();
    let offer = registry
        .offers(&bag)
        .into_iter()
        .find(|o| o.operation.name() == "isocontours")
        .expect("offered");
    assert_eq!(offer.fitness, Fitness::Fit);
}

/// **The lines stop at a cell touching a hole.** By hand: level 0.5 is
/// `x = 5` across the cells `(0, 0)` and `(1, 0)`, from `y = 0` to `y = 20`;
/// level 1.5 is `x = 15` across the cell `(0, 1)` only, from `y = 0` to
/// `y = 10`, because the cell `(1, 1)` (three corners with a value) is skipped
/// whole. The levels are `0.5 + k` inside `[0, 2]`: 0.5 and 1.5.
///
/// Break it: contour a three-corner cell through its one triangle (the line at
/// `x = 15` then runs on to `y = 15`), or let `complete_cells` keep it.
#[test]
fn a_grid_is_contoured_cell_by_cell_and_a_holed_cell_is_skipped_whole() {
    let bag = of_the_package(holed_ramp(), "Horizon", "m", Some(true));
    let written = plan(&bag, Choices::new().set("spacing", 1.0).set("start", 0.5));

    let levels: Vec<f64> = doubles(&written, "level").into_iter().map(|(v, _)| v).collect();
    assert_eq!(levels, vec![0.5, 1.5]);
    let all = points(&written);
    assert!(!all.is_empty(), "a line was cut");
    for p in &all {
        let on_first = (p[0] - 5.0).abs() < 1e-9 && p[1] > -1e-9 && p[1] < 20.0 + 1e-9;
        let on_second = (p[0] - 15.0).abs() < 1e-9 && p[1] > -1e-9 && p[1] < 10.0 + 1e-9;
        assert!(on_first || on_second, "{p:?} is on neither contour");
    }
    // Both ends of both lines are reached: the first through two cells, the
    // second stopping at the edge of the skipped cell.
    for (x, y) in [(5.0, 0.0), (5.0, 20.0), (15.0, 0.0), (15.0, 10.0)] {
        assert!(all.iter().any(|p| near(*p, x, y)), "({x}, {y}) is reached");
    }
    let note = written
        .says
        .iter()
        .find(|n| n.key == "cells-skipped")
        .expect("said");
    assert!(note.detail.contains("1 of the 4"), "{}", note.detail);
}

/// **A saddle is decided by the diagonal, once.** One cell, `a = (0, 0)` and
/// `c = (10, 10)` at 1, `b = (10, 0)` and `d = (0, 10)` at 0, contoured at 0.5:
/// the diagonal `a-c` joins the two high corners, so each low corner is cut off
/// by its own line - `(5, 0)-(10, 5)` round `b`, `(5, 10)-(0, 5)` round `d`. The
/// other diagonal would give `(5, 0)-(0, 5)` and `(10, 5)-(5, 10)`.
///
/// Break it: cut the cell on `b-d` in `grid_cells::cut`.
#[test]
fn a_saddle_cell_joins_the_corners_of_its_diagonal() {
    let saddle = grid(2, 2, &[1.0, 0.0, 0.0, 1.0]);
    let bag = of_the_package(saddle, "Saddle", "m", Some(true));
    let written = plan(&bag, Choices::new().set("spacing", 1.0).set("start", 0.5));

    let mut found = lines(&written);
    assert_eq!(found.len(), 2, "{found:?}");
    for line in &mut found {
        assert_eq!(line.len(), 2, "one segment each: {line:?}");
        line.sort_by(|p, q| p[0].total_cmp(&q[0]));
    }
    let round_b = found
        .iter()
        .any(|l| near(l[0], 5.0, 0.0) && near(l[1], 10.0, 5.0));
    let round_d = found
        .iter()
        .any(|l| near(l[0], 0.0, 5.0) && near(l[1], 5.0, 10.0));
    assert!(round_b && round_d, "{found:?}");
}

/// **A grid with no complete cell is refused by name**, rather than read as a
/// flat surface or a surface no level crosses.
///
/// Break it: drop the empty-triangles refusal at the head of `plan`.
#[test]
fn a_grid_without_a_complete_cell_is_refused_by_name() {
    let holed = grid(2, 2, &[0.0, 1.0, 2.0, f64::NAN]);
    let bag = of_the_package(holed, "Horizon", "m", Some(true));
    let why = Registry::new()
        .plan(
            "isocontours",
            &bag,
            &Choices::new(),
            &Identity::derived(),
            &when(),
        )
        .expect_err("refused");
    assert!(why.message().contains("no complete cell"), "{why}");
}

/// **A spacing gives round levels**, counted from `start`: over the range
/// `[0, 2]` of the grid below, a spacing of 0.4 from 0.1 gives 0.1, 0.5, 0.9,
/// 1.3, 1.7 (2.1 is out). The spacing and the start are recorded in the unit of
/// the contoured values - the frame's vertical unit here - and `count`, not
/// used, is not.
///
/// Break it: ignore `start`, or record `count` beside `spacing`.
#[test]
fn a_spacing_gives_the_levels_counted_from_its_start() {
    let bag = of_the_package(holed_ramp(), "Horizon", "m", Some(true));
    let written = plan(&bag, Choices::new().set("spacing", 0.4).set("start", 0.1));
    let levels: Vec<f64> = doubles(&written, "level").into_iter().map(|(v, _)| v).collect();
    let wanted = [0.1, 0.5, 0.9, 1.3, 1.7];
    assert_eq!(levels.len(), wanted.len(), "{levels:?}");
    for (got, want) in levels.iter().zip(wanted) {
        assert!((got - want).abs() < 1e-9, "{levels:?}");
    }
    assert_eq!(doubles(&written, "spacing"), vec![(0.4, Some("m"))]);
    assert_eq!(doubles(&written, "start"), vec![(0.1, Some("m"))]);
    assert!(
        doubles(&written, "count").is_empty(),
        "no count where a spacing was given"
    );
}

/// **`count` and `spacing` are alternatives**: both given is refused by name,
/// and `start` alone (no spacing to count from) too.
///
/// Break it: declare `spacing` without its `without = ["count"]`.
#[test]
fn a_count_beside_a_spacing_is_refused_and_a_start_needs_a_spacing() {
    let bag = of_the_package(holed_ramp(), "Horizon", "m", Some(true));
    let both = Registry::new()
        .plan(
            "isocontours",
            &bag,
            &Choices::new().set("count", 4).set("spacing", 1.0),
            &Identity::derived(),
            &when(),
        )
        .expect_err("both refused");
    assert!(both.message().contains("alternatives"), "{both}");

    let alone = Registry::new()
        .plan(
            "isocontours",
            &bag,
            &Choices::new().set("start", 0.5),
            &Identity::derived(),
            &when(),
        )
        .expect_err("a start without a spacing");
    assert!(alone.message().contains("`spacing`"), "{alone}");
}

/// **The activity records what was contoured** - the surface as its `input`
/// and the frame under `crs`, once each - and the title is the surface's, in
/// its frame's own domain: a horizon in milliseconds is a time.
///
/// Break it: leave the frame under `input` (two `input`, no `crs`), suggest the
/// title from the slot's name (`shape`), or label `the elevation` whatever the
/// frame.
#[test]
fn the_activity_names_the_surface_contoured_and_its_domain() {
    let bag = of_the_package(holed_ramp(), "Horizon T1", "ms", Some(false));
    let written = plan(&bag, Choices::new().set("count", 2));

    let inputs = objects(&written, "input");
    assert_eq!(inputs.len(), 1, "{inputs:?}");
    assert_eq!(inputs[0]["Uuid"], GRID);
    let frames = objects(&written, "crs");
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert_eq!(frames[0]["Uuid"], FRAME);

    let lines = written
        .objects
        .iter()
        .find(|one| one.qualified_type == "resqml22.PolylineSetRepresentation")
        .expect("the lines");
    assert_eq!(lines.title, "Contour lines - Horizon T1");
    assert_eq!(text(&written, "contoured"), Some("the time"));
}

/// The two other domains: a frame counting down in metres is a depth, one
/// counting up an elevation.
///
/// Break it: test the direction before the unit in `domain_of`, or swap the
/// two words.
#[test]
fn the_contoured_label_follows_the_frame_s_direction() {
    let depth = plan(
        &of_the_package(holed_ramp(), "Horizon", "m", Some(false)),
        Choices::new().set("count", 2),
    );
    assert_eq!(text(&depth, "contoured"), Some("the depth"));
    let elevation = plan(
        &of_the_package(holed_ramp(), "Horizon", "m", Some(true)),
        Choices::new().set("count", 2),
    );
    assert_eq!(text(&elevation, "contoured"), Some("the elevation"));
}

// -- read from a package: a horizon in time -----------------------------------

/// **A horizon in time, read from a package, is contoured as a time, in its
/// time unit.** The frame is an eml 2.3 `LocalEngineeringCompoundCrs` whose
/// `VerticalAxis` counts down in `ms` with `IsTime` set, over a `VerticalCrs`
/// in `m`: the axis says how the stored z counts (common TRG 2.3 §12.34 p. 338),
/// the `VerticalCrs` only how its datum counts (§12.35 p. 339). The grid is
/// written in a package and read by the boundary (`read::pieces_of_object`),
/// as a run on a real package reads it - nothing of `Known` is typed here.
///
/// The frame is written by `crs` (`axis` = `time`, which writes the datum in
/// metres); the grid by hand: 3 x 3 nodes 10 apart, its z a
/// `FloatingPointLatticeArray` (`2000 + 10 i`, `i` the fast axis), so no array
/// is read from a file. With `spacing` 10 from `start` 2005 over the range
/// `[2000, 2020]`, the levels are `2005 + 10 k` inside it: 2005 and 2015.
///
/// Break it: fill `Known::vertical_uom` from `Crs::vertical_uom` again in
/// `read.rs` (the datum's `m`: `contoured` then says `the depth` and every
/// unit reads `m`).
#[test]
fn a_time_horizon_read_from_a_package_is_contoured_as_a_time_in_its_unit() {
    let schemas = Arc::new(energyml_schemas::all());
    let mut store = energyml_build::epc::open(None, "time.epc", schemas.clone()).expect("an empty package");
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
    assert!(made.invalid.is_empty(), "{:#?}", made.invalid);
    assert!(made.refused.is_empty(), "{:?}", made.refused);
    let compound = frame.of_role("crs").next().expect("the compound").clone();
    // The datum is in metres and the axis in milliseconds: the case itself.
    let axis = &compound.json["VerticalAxis"];
    assert_eq!(
        (&axis["Uom"], &axis["IsTime"], &axis["Direction"]),
        (
            &serde_json::json!("ms"),
            &serde_json::json!(true),
            &serde_json::json!("down")
        )
    );
    // Read back by the CRS reader (not the operation): a time system whose
    // datum is counted in metres - the two units the defect confused.
    let stored = store
        .get_object(&compound.uuid)
        .expect("the compound is in the package");
    let read_frame = energyml_domain::crs::read_with(stored.as_reflect(), &store).expect("the frame reads");
    assert!(read_frame.is_time());
    assert_eq!(read_frame.vertical_uom.as_deref(), Some("m"), "the datum's unit");
    assert_eq!(read_frame.vertical_axis_uom(), Some("ms"), "the axis's unit");

    let point = |x: f64, y: f64| serde_json::json!({"$type": "resqml22.Point3d", "Coordinate1": x, "Coordinate2": y, "Coordinate3": 0.0});
    let spacing = |value: f64| serde_json::json!({"$type": "eml23.FloatingPointConstantArray", "Value": value, "Count": 2});
    let grid = serde_json::json!({
        "$type": "resqml22.Grid2dRepresentation",
        "uuid": GRID,
        "schemaVersion": "2.2",
        "Citation": {
            "$type": "eml23.Citation",
            "Title": "Horizon T1",
            "Originator": "test",
            "Creation": "2026-12-20T00:00:00Z",
            "Format": "test",
        },
        "SurfaceRole": "pick",
        "FastestAxisCount": 3,
        "SlowestAxisCount": 3,
        "Geometry": {
            "$type": "resqml22.PointGeometry",
            "LocalCrs": {
                "$type": "eml23.DataObjectReference",
                "Uuid": compound.uuid,
                "QualifiedType": compound.qualified_type,
                "Title": compound.title,
            },
            "Points": {
                "$type": "resqml22.Point3dZValueArray",
                "SupportingGeometry": {
                    "$type": "resqml22.Point3dLatticeArray",
                    "Origin": point(0.0, 0.0),
                    "Dimension": [
                        {"$type": "resqml22.Point3dLatticeDimension", "Direction": point(0.0, 1.0), "Spacing": spacing(10.0)},
                        {"$type": "resqml22.Point3dLatticeDimension", "Direction": point(1.0, 0.0), "Spacing": spacing(10.0)},
                    ],
                },
                "ZValues": {
                    "$type": "eml23.FloatingPointLatticeArray",
                    "StartValue": 2000.0,
                    "Offset": [
                        {"$type": "eml23.FloatingPointConstantArray", "Value": 0.0, "Count": 2},
                        {"$type": "eml23.FloatingPointConstantArray", "Value": 10.0, "Count": 2},
                    ],
                },
            },
        },
    });
    let read = energyml_core::json::read_value(&grid, &schemas).expect("the grid reads");
    store.put(read.root).expect("the grid is a part");

    let read = energyml_build::read::in_slot(
        "shape",
        energyml_build::read::pieces_of_object(&store, GRID).expect("the grid reads back"),
    );
    let mut bag = Pieces::empty();
    for (name, source) in read {
        bag = bag.with(name, source);
    }
    let known = bag
        .objects()
        .map(|(_, known)| known)
        .next()
        .expect("what is known of the grid");
    assert_eq!(
        known.vertical_uom.as_deref(),
        Some("ms"),
        "the axis's unit, not the datum's"
    );
    assert_eq!(known.vertical_up, Some(false));

    let written = plan(&bag, Choices::new().set("spacing", 10.0).set("start", 2005.0));
    assert_eq!(text(&written, "contoured"), Some("the time"));
    assert_eq!(doubles(&written, "spacing"), vec![(10.0, Some("ms"))]);
    assert_eq!(doubles(&written, "start"), vec![(2005.0, Some("ms"))]);
    let levels = doubles(&written, "level");
    assert_eq!(levels.len(), 2, "{levels:?}");
    for ((got, uom), want) in levels.iter().zip([2005.0, 2015.0]) {
        assert!((got - want).abs() < 1e-9, "{levels:?}");
        assert_eq!(*uom, Some("ms"));
    }
    assert_eq!(doubles(&written, "low"), vec![(levels[0].0, Some("ms"))]);
    assert_eq!(doubles(&written, "high"), vec![(levels[1].0, Some("ms"))]);
}

/// **A time frame read as an object of a package says its axis unit.** The
/// frame is an eml 2.3 compound whose `VerticalAxis` counts in `ms` with
/// `IsTime` set, over a `VerticalCrs` in `m`: the axis says how a stored z
/// counts (common TRG 2.3 §12.34 p. 338), the `VerticalCrs` only how its datum
/// counts (§12.35 p. 339). So the `Known` the boundary gives for the frame
/// itself (`read::known_of_object`, the CRS branch) names `ms`, and its
/// placement keeps `m` for the datum and `ms` for the axis. Written by `crs`
/// and read back, no file read.
///
/// Breaks if: `read.rs` fills `Known::vertical_uom` from `Crs::vertical_uom`
/// (the datum's `m`) instead of `Crs::vertical_axis_uom()` in the CRS branch of
/// `known_of_object_but_whole`.
#[test]
fn a_time_frame_read_as_an_object_says_the_unit_of_its_axis() {
    let schemas = Arc::new(energyml_schemas::all());
    let mut store = energyml_build::epc::open(None, "time-frame.epc", schemas).expect("an empty package");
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
    assert!(made.invalid.is_empty(), "{:#?}", made.invalid);
    assert!(made.refused.is_empty(), "{:?}", made.refused);
    let compound = frame.of_role("crs").next().expect("the compound").clone();

    let known = energyml_build::read::known_of_object(&store, &compound.uuid).expect("the frame reads");
    let placement = known
        .placement
        .as_ref()
        .expect("the boundary reads the placement");
    assert!(placement.is_time(), "{placement:?}");
    // The datum counts in metres: the unit the defect put in the axis's place.
    assert_eq!(placement.vertical_uom.as_deref(), Some("m"), "the datum's unit");
    assert_eq!(
        known.vertical_uom.as_deref(),
        Some("ms"),
        "the axis's unit, not the datum's"
    );
}
