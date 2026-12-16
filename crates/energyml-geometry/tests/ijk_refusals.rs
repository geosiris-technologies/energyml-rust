//! An IJK grid whose topology this reader does not read is **refused by what it holds**, and not by a count that
//! accuses the file.
//!
//! Built by hand, no file read, and no array either: the refusal comes before any point is read, so a grid whose
//! `Points` are missing proves it. The control is the same grid without the field, which fails later and
//! differently ("no `Points`").
//!
//! The rules the cases rest on (RESQML Technical Reference Guide 2.2, `IjkGridRepresentation`):
//!
//! - `RadialGridIsComplete`: "If TRUE, then NJL=NJ. Otherwise, NJL=NJ+1" - one pillar fewer in J than the reader counts;
//! - `IjGaps`: columns "split from each other, which is modeled by introducing additional (split) pillars";
//!
//! Split nodes (`SplitNodePatch`, `SplitNodes` in RESQML 2.0.1) used to be in this list; they are read now
//! (`tests/split_nodes.rs`).

use energyml_core::registry::DynObject;
use energyml_domain::source::{ArraySource, ObjectSource};
use energyml_geometry::geometry;

/// A source that holds nothing: every refusal tested here comes before any lookup.
struct Nothing;

impl ObjectSource for Nothing {
    fn object(&self, _uuid: &str) -> Option<Box<dyn DynObject>> {
        None
    }
}

impl ArraySource for Nothing {
    fn locate(&self, _object: &dyn energyml_core::value::Reflect) -> Vec<energyml_storage::ArrayLocation> {
        Vec::new()
    }
    fn metadata(
        &self,
        location: &energyml_storage::ArrayLocation,
    ) -> energyml_domain::Result<energyml_storage::ArrayMetadata> {
        Err(energyml_domain::Error::Missing(location.field_path.clone()))
    }
    fn read(
        &self,
        location: &energyml_storage::ArrayLocation,
    ) -> energyml_domain::Result<energyml_storage::ArrayData> {
        Err(energyml_domain::Error::Missing(location.field_path.clone()))
    }
    fn read_into(
        &self,
        location: &energyml_storage::ArrayLocation,
        _out: &mut energyml_storage::array::ArrayBuffer<'_>,
    ) -> energyml_domain::Result<energyml_storage::ArrayMetadata> {
        Err(energyml_domain::Error::Missing(location.field_path.clone()))
    }
}

mod v201 {
    use super::*;
    use energyml_resqml_2_0_1::{IjGaps, IjkGridGeometry, IjkGridRepresentation, SplitNodePatch};

    fn grid(geometry: IjkGridGeometry) -> IjkGridRepresentation {
        IjkGridRepresentation {
            ni: 2,
            nj: 3,
            nk: 1,
            geometry: Some(geometry),
            ..Default::default()
        }
    }

    fn refusal(grid: &IjkGridRepresentation) -> String {
        geometry::of(grid, &Nothing)
            .expect_err("the grid is refused")
            .to_string()
    }

    /// Break it: remove the `IjGaps` test from `refuse_unread_topology` and the message becomes the control's.
    #[test]
    fn ij_gaps_are_refused_by_name() {
        let said = refusal(&grid(IjkGridGeometry {
            ij_gaps: Some(IjGaps {
                split_pillar_count: Some(1),
                ..Default::default()
            }),
            ..Default::default()
        }));
        assert!(said.contains("IjGaps"), "{said}");
        assert!(!said.contains("point(s)"), "{said}");
    }

    /// Split nodes are not a refusal of the topology any more: they are read (`tests/split_nodes.rs`). The grid fails on
    /// what it lacks, here its `Points`.
    ///
    /// Break it: bring back a refusal of `SplitNodes` in `refuse_unread_topology` and the message names them.
    #[test]
    fn split_nodes_are_not_refused_by_name() {
        let said = refusal(&grid(IjkGridGeometry {
            split_nodes: Some(SplitNodePatch {
                count: 1,
                ..Default::default()
            }),
            ..Default::default()
        }));
        assert!(said.contains("no `Points`"), "{said}");
    }

    /// Break it: read `RadialGridIsComplete` as `Some(false)` only, or drop the check.
    #[test]
    fn a_complete_radial_grid_is_refused_by_name_and_an_incomplete_one_is_not() {
        let mut radial = grid(IjkGridGeometry::default());
        radial.radial_grid_is_complete = Some(true);
        let said = refusal(&radial);
        assert!(said.contains("RadialGridIsComplete"), "{said}");

        radial.radial_grid_is_complete = Some(false);
        let later = refusal(&radial);
        assert!(!later.contains("RadialGridIsComplete"), "{later}");
    }

    /// The control: none of the three, and the grid fails on what it really lacks.
    ///
    /// Break it: make `refuse_unread_topology` refuse every grid and this fails, so the three tests above cannot
    /// pass by refusing everything.
    #[test]
    fn a_plain_grid_is_not_refused_for_its_topology() {
        let said = refusal(&grid(IjkGridGeometry::default()));
        assert!(said.contains("no `Points`"), "{said}");
    }
}

mod v22 {
    use super::*;
    use energyml_resqml_2_2::{IjGaps, IjkGridGeometry, IjkGridRepresentation, SplitNodePatch};

    fn grid(geometry: IjkGridGeometry) -> IjkGridRepresentation {
        IjkGridRepresentation {
            ni: 2,
            nj: 3,
            nk: 1,
            geometry: Some(geometry),
            ..Default::default()
        }
    }

    fn refusal(grid: &IjkGridRepresentation) -> String {
        geometry::of(grid, &Nothing)
            .expect_err("the grid is refused")
            .to_string()
    }

    /// Break it: see `v201::ij_gaps_are_refused_by_name`.
    #[test]
    fn ij_gaps_are_refused_by_name() {
        let said = refusal(&grid(IjkGridGeometry {
            ij_gaps: Some(IjGaps {
                split_pillar_count: 1,
                ..Default::default()
            }),
            ..Default::default()
        }));
        assert!(said.contains("IjGaps"), "{said}");
        assert!(!said.contains("point(s)"), "{said}");
    }

    /// Break it: see `v201::split_nodes_are_not_refused_by_name`.
    #[test]
    fn a_split_node_patch_is_not_refused_by_name() {
        let said = refusal(&grid(IjkGridGeometry {
            split_node_patch: Some(SplitNodePatch {
                count: 1,
                ..Default::default()
            }),
            ..Default::default()
        }));
        assert!(said.contains("no `Points`"), "{said}");
    }

    /// Break it: see `v201::a_complete_radial_grid_is_refused_by_name_and_an_incomplete_one_is_not`.
    #[test]
    fn a_complete_radial_grid_is_refused_by_name() {
        let mut radial = grid(IjkGridGeometry::default());
        radial.radial_grid_is_complete = Some(true);
        let said = refusal(&radial);
        assert!(said.contains("RadialGridIsComplete"), "{said}");
    }
}
