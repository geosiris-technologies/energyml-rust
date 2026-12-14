//! `PolylineRepresentation` states in `IsClosed` whether its last node joins
//! the first (RESQML TRG v2.2, section 11.15, printed page 284: "A closed
//! polygonal chain (isClosed=True) is one in which the first vertex coincides
//! with the last one, or the first and the last vertices are connected by a
//! line segment."). The reader used to leave `Patch::closed` empty, so every
//! ring was drawn and exported open, missing its last segment - the defect
//! `PolylineSetRepresentation` had and lost with `ClosedPolylines`.
//!
//! Built by hand, no file read: three nodes on a lattice, in both schema
//! versions.

use energyml_domain::source::NoObjects;
use energyml_geometry::geometry::{self, Geometry, Patch, Topology};

/// Three nodes on a line: origin (0,0,0), step (1,0,0), two spacings of 1.
mod v201 {
    use energyml_eml_2_0::DataObjectReference;
    use energyml_resqml_2_0_1::{
        AbstractPoint3dArray, AnyPointGeometry, DoubleConstantArray, AbstractDoubleArray, NodePatch, Point3d,
        Point3dLatticeArray, Point3dOffset, PointGeometry, PolylineRepresentation,
    };

    pub fn polyline(is_closed: bool) -> PolylineRepresentation {
        PolylineRepresentation {
            uuid: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".to_string(),
            is_closed,
            node_patch: NodePatch {
                patch_index: 0,
                count: 3,
                geometry: AnyPointGeometry::PointGeometry(PointGeometry {
                    local_crs: DataObjectReference::default(),
                    points: Some(AbstractPoint3dArray::Point3dLatticeArray(Point3dLatticeArray {
                        all_dimensions_are_orthogonal: None,
                        origin: Point3d {
                            coordinate1: 0.0,
                            coordinate2: 0.0,
                            coordinate3: 0.0,
                        },
                        offset: vec![Point3dOffset {
                            offset: Point3d {
                                coordinate1: 1.0,
                                coordinate2: 0.0,
                                coordinate3: 0.0,
                            },
                            spacing: Some(AbstractDoubleArray::DoubleConstantArray(DoubleConstantArray {
                                value: 1.0,
                                count: 2,
                            })),
                        }],
                    })),
                    ..Default::default()
                }),
            },
            ..Default::default()
        }
    }
}

mod v22 {
    use energyml_eml_2_3::{
        AbstractFloatingPointArray, DataObjectReference, FloatingPointConstantArray,
    };
    use energyml_resqml_2_2::{
        AbstractPoint3dArray, AnyPointGeometry, Point3d, Point3dLatticeArray, Point3dLatticeDimension,
        PointGeometry, PolylineRepresentation,
    };

    pub fn polyline(is_closed: bool) -> PolylineRepresentation {
        PolylineRepresentation {
            uuid: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".to_string(),
            is_closed,
            node_patch_geometry: AnyPointGeometry::PointGeometry(PointGeometry {
                local_crs: DataObjectReference::default(),
                points: Some(AbstractPoint3dArray::Point3dLatticeArray(Point3dLatticeArray {
                    all_dimensions_are_orthogonal: None,
                    origin: Point3d {
                        coordinate1: 0.0,
                        coordinate2: 0.0,
                        coordinate3: 0.0,
                    },
                    dimension: vec![Point3dLatticeDimension {
                        direction: Point3d {
                            coordinate1: 1.0,
                            coordinate2: 0.0,
                            coordinate3: 0.0,
                        },
                        spacing: Some(AbstractFloatingPointArray::FloatingPointConstantArray(
                            FloatingPointConstantArray {
                                value: 1.0,
                                count: 2,
                                ..Default::default()
                            },
                        )),
                    }],
                })),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

/// An `IsClosed=true` polyline is closed: its patch states it and the drawing
/// has the segment back to the first node, which is not repeated.
///
/// To break it: put `closed: Vec::new()` back in `geometry.rs::polyline`; the
/// patch then states nothing and the drawing has two segments, not three.
#[test]
fn a_closed_polyline_is_drawn_closed_in_both_versions() {
    let found = [
        geometry::of(&v201::polyline(true), &NoObjects).expect("2.0.1 reads"),
        geometry::of(&v22::polyline(true), &NoObjects).expect("2.2 reads"),
    ];
    for geometry in found {
        assert_eq!(geometry.patches[0].closed, vec![true]);
        let drawn = geometry.drawable();
        assert_eq!(drawn.points.len(), 3, "the first node is not repeated");
        assert_eq!(drawn.lines, vec![[0, 1], [1, 2], [2, 0]]);
    }
}

/// An `IsClosed=false` polyline stays open.
///
/// To break it: state `closed: vec![true]` whatever the object holds; the
/// third segment appears.
#[test]
fn an_open_polyline_stays_open_in_both_versions() {
    let found = [
        geometry::of(&v201::polyline(false), &NoObjects).expect("2.0.1 reads"),
        geometry::of(&v22::polyline(false), &NoObjects).expect("2.2 reads"),
    ];
    for geometry in found {
        assert_eq!(geometry.patches[0].closed, vec![false]);
        assert_eq!(geometry.drawable().lines, vec![[0, 1], [1, 2]]);
    }
}

/// A ring whose last node already repeats the first is not treated apart: the
/// closing segment is of length zero, harmless, and nothing panics.
///
/// To break it: drop the `finite` guard of the closing segment in `drawable`
/// and feed a NaN node; not this test, which covers the repeat only.
#[test]
fn a_ring_that_repeats_its_first_node_gets_a_zero_length_closing_segment() {
    let ring = Geometry {
        kind: "PolylineRepresentation",
        patches: vec![Patch {
            index: 0,
            node_offset: 0,
            points: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0; 3]],
            topology: Topology::Polylines(vec![4]),
            closed: vec![true],
        }],
    };
    assert_eq!(ring.drawable().lines, vec![[0, 1], [1, 2], [2, 3], [3, 0]]);
}
