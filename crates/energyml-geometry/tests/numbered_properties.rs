//! A per-cell property of a grid with undefined cells has one value per cell
//! **number** of the grid (RESQML TRG v2.2, section 5.1, printed page 93:
//! `CellGeometryIsDefined` is grid metadata, the grid keeps its Ni x Nj x Nk
//! cells), while the reader draws only the defined ones. `attributes_for`
//! gathers the values of the drawn cells through the geometry's own numbering
//! (`Geometry::cell_numbers`), the inverse of what a sub-representation uses
//! (`Geometry::locate_cell`).
//!
//! Built by hand, no file read: a 2 x 2 x 1 grid whose cell 1 is undefined, so
//! the cells 0, 2 and 3 are drawn.

use energyml_domain::source::NoObjects;
use energyml_eml_2_3::{DataObjectReference, FloatingPointXmlArray, IndexableElement};
use energyml_geometry::AttributeScope;
use energyml_geometry::geometry::{Geometry, Patch, Topology};
use energyml_geometry::scene::{self, SceneObject};
use energyml_resqml_2_2::{AbstractValueArray, ContinuousProperty};

const OBJECT: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

/// Eight nodes and `cells` hexahedra over them; `index` empty is a whole grid.
fn grid(cells: usize, index: Vec<u32>) -> SceneObject {
    SceneObject {
        uuid: OBJECT.to_string(),
        uri: format!("eml:///resqml22.IjkGridRepresentation({OBJECT})"),
        title: String::new(),
        qualified_type: "resqml22.IjkGridRepresentation".to_string(),
        geometry: Geometry {
            kind: "IjkGridRepresentation",
            patches: vec![Patch {
                index: 0,
                node_offset: 0,
                points: vec![[0.0; 3]; 8],
                topology: Topology::Hexahedra {
                    cells: vec![[0, 1, 2, 3, 4, 5, 6, 7]; cells],
                    dimensions: [2, 2, 1],
                    index,
                },
                closed: vec![],
            }],
        },
        crs: None,
        interpretation: None,
        feature: None,
        metadata: Default::default(),
        attributes: Vec::new(),
    }
}

/// A scalar property on the cells, holding `values`.
fn property(values: Vec<f64>) -> ContinuousProperty {
    ContinuousProperty {
        uuid: "dddddddd-dddd-4ddd-8ddd-dddddddddddd".to_string(),
        supporting_representation: DataObjectReference {
            uuid: OBJECT.to_string(),
            ..Default::default()
        },
        indexable_element: IndexableElement::Cells,
        value_count_per_indexable_element: vec![1],
        values_for_patch: vec![AbstractValueArray::FloatingPointXmlArray(FloatingPointXmlArray {
            count_per_value: 1,
            values,
            ..Default::default()
        })],
        ..Default::default()
    }
}

/// Four values for the four numbered cells, one of them undefined: the three
/// drawn cells take the values of their numbers 0, 2 and 3, not of the
/// positions 0, 1 and 2.
///
/// To break it: skip the gather in `attributes_for` (keep `values` as read);
/// the property is then refused (4 values for 3 cells) and `found` is empty.
/// Or gather `values[at]` instead of `values[cell_numbers()[at]]`: the
/// attached values are `[10, 20, 30]`.
#[test]
fn a_property_with_a_value_per_numbered_cell_is_gathered_onto_the_drawn_cells() {
    let object = grid(3, vec![0, 2, 3]);
    let (found, notes) =
        scene::attributes_for(&object, &[&property(vec![10.0, 20.0, 30.0, 40.0])], &NoObjects);
    assert_eq!(found.len(), 1, "attached, not refused: {notes:?}");
    assert_eq!(found[0].scope, AttributeScope::Cells);
    assert_eq!(found[0].values, vec![10.0, 30.0, 40.0]);
}

/// Three values on the same grid: as many as cells are **drawn**, but the grid
/// declares 4, and a property holds one value per declared cell. A file that
/// wrote the defined cells alone is malformed: refused, with both counts, not
/// guessed.
///
/// To break it: accept the drawn count again in `attributes_for` (a `fits`
/// test on `cell_count` before the declared one); the three values are then
/// attached and `found` is not empty.
#[test]
fn a_property_as_long_as_the_drawn_cells_is_refused() {
    let object = grid(3, vec![0, 2, 3]);
    let (found, notes) = scene::attributes_for(&object, &[&property(vec![1.0, 2.0, 3.0])], &NoObjects);
    assert!(found.is_empty(), "{found:?}");
    let note = notes.join(" | ");
    assert!(note.contains("3 value(s) for 4 cell(s)"), "{note}");
    assert!(
        note.contains("declares 4 cell(s) and 3 of them are drawn"),
        "{note}"
    );
}

/// Any other length stays refused, by its numbers, and says both counts.
///
/// To break it: accept any length at most the span in the gather; the two
/// values are then attached and `found` is not empty.
#[test]
fn a_property_of_another_length_is_refused_with_both_counts() {
    let object = grid(3, vec![0, 2, 3]);
    let (found, notes) = scene::attributes_for(&object, &[&property(vec![1.0, 2.0])], &NoObjects);
    assert!(found.is_empty(), "{found:?}");
    let note = notes.join(" | ");
    assert!(note.contains("2 value(s) for 4 cell(s)"), "{note}");
    assert!(note.contains("declares 4 cell(s)"), "{note}");
}

/// A grid with no hole: the values are the cells', unchanged.
///
/// To break it: gather even when `numbering_span() == cell_count()` with a
/// wrong base (for instance `+ 1`); the values then shift or are refused.
#[test]
fn a_grid_without_a_hole_keeps_its_values() {
    let object = grid(4, Vec::new());
    let (found, notes) = scene::attributes_for(&object, &[&property(vec![5.0, 6.0, 7.0, 8.0])], &NoObjects);
    assert_eq!(found.len(), 1, "{notes:?}");
    assert_eq!(found[0].values, vec![5.0, 6.0, 7.0, 8.0]);
}

/// The two directions of the numbering agree: the number of each drawn cell
/// locates back to its position.
///
/// To break it: make `locate_cell` skip the `position_of` translation and
/// return `number - start`; number 3 then answers position 3, past the
/// three drawn cells.
#[test]
fn numbers_and_positions_are_inverse() {
    let geometry = grid(3, vec![0, 2, 3]).geometry;
    assert_eq!(geometry.numbering_span(), 4);
    assert_eq!(geometry.cell_numbers(), vec![0, 2, 3]);
    for (position, number) in geometry.cell_numbers().into_iter().enumerate() {
        assert_eq!(geometry.locate_cell(number), Some((0, position)));
    }
    assert_eq!(
        geometry.locate_cell(1),
        None,
        "an undefined cell is drawn nowhere"
    );
    assert_eq!(geometry.locate_cell(4), None, "past the grid");
}
