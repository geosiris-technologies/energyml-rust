//! A sub-representation of cells on a grid that has undefined cells.
//!
//! The indices of a sub-representation are numbers in its support's own
//! numbering (RESQML TRG v2.2, section 8.9, printed page 246: "a set of
//! potentially non-consecutive indices of the topological support of the
//! representation"). The grid reader drops the cells that
//! `CellGeometryIsDefined` marks undefined (TRG v2.2, section 5.1, printed page
//! 93: "grid metadata"; the grid still has Ni x Nj x Nk cells), so reading an
//! index as a position in the drawn cells is right on a whole grid and wrong,
//! or refused, on every grid with a hole.
//!
//! The grid is built here: 2 x 2 x 1 cells, 3 x 3 pillars over 2 levels, every
//! cell a box of 100 x 50 x 200 whose corners say which cell it is.

use energyml_core::registry::DynObject;
use energyml_core::value::{FieldValue, Reflect, Scalar};
use energyml_domain::source::{ArraySource, ObjectSource};
use energyml_eml_2_0::{DataObjectReference, Hdf5Dataset};
use energyml_geometry::{Topology, geometry};
use energyml_resqml_2_0_1::{
    AbstractBooleanArray, AbstractIntegerArray, AbstractPoint3dArray, BooleanHdf5Array, ElementIndices,
    IjkGridGeometry, IjkGridRepresentation, IndexableElements, IntegerHdf5Array, Point3dHdf5Array,
    SubRepresentation, SubRepresentationPatch,
};
use energyml_storage::array::{ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ArrayValues};

const GRID: &str = "11111111-1111-1111-1111-111111111111";
const CRS: &str = "22222222-2222-2222-2222-222222222222";
const PROXY: &str = "33333333-3333-3333-3333-333333333333";
const POINTS: &str = "/grid/Points";
const DEFINED: &str = "/grid/CellGeometryIsDefined";
const PICKED: &str = "/sub/Indices";

fn dor(uuid: &str) -> DataObjectReference {
    DataObjectReference {
        uuid: uuid.to_string(),
        ..Default::default()
    }
}

fn dataset(path: &str) -> Hdf5Dataset {
    Hdf5Dataset {
        path_in_hdf_file: path.to_string(),
        hdf_proxy: dor(PROXY),
    }
}

/// The store: the grid, its flags (or none), and the indices a sub-representation names.
struct Store {
    /// `CellGeometryIsDefined`, one flag per cell, in RESQML's order (i fastest).
    flags: Option<Vec<i64>>,
    picked: Vec<i64>,
}

impl ObjectSource for Store {
    fn object(&self, uuid: &str) -> Option<Box<dyn DynObject>> {
        (uuid == GRID).then(|| {
            Box::new(IjkGridRepresentation {
                uuid: GRID.to_string(),
                ni: 2,
                nj: 2,
                nk: 1,
                geometry: Some(IjkGridGeometry {
                    local_crs: dor(CRS),
                    points: Some(AbstractPoint3dArray::Point3dHdf5Array(Point3dHdf5Array {
                        coordinates: dataset(POINTS),
                    })),
                    grid_is_righthanded: true,
                    cell_geometry_is_defined: self.flags.as_ref().map(|_| {
                        AbstractBooleanArray::BooleanHdf5Array(BooleanHdf5Array {
                            values: dataset(DEFINED),
                        })
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }) as Box<dyn DynObject>
        })
    }
}

fn path_of(object: &dyn Reflect) -> Option<String> {
    if let Some(FieldValue::Scalar(Scalar::Str(path))) = object.field("PathInHdfFile") {
        return Some(path.to_string());
    }
    for field in object.type_info().fields {
        if let Some(FieldValue::Object(child)) = object.field(field.name)
            && let Some(found) = path_of(child)
        {
            return Some(found);
        }
    }
    None
}

/// Pillar `(i, j)` at level `k` is at `(100 i, 50 j, 200 k)`.
fn pillars() -> Vec<f64> {
    let mut out = Vec::new();
    for k in 0..2 {
        for j in 0..3 {
            for i in 0..3 {
                out.extend([100.0 * i as f64, 50.0 * j as f64, 200.0 * k as f64]);
            }
        }
    }
    out
}

impl ArraySource for Store {
    fn locate(&self, object: &dyn Reflect) -> Vec<ArrayLocation> {
        path_of(object)
            .map(|path| ArrayLocation {
                file: "memory".to_string(),
                path_in_file: path,
                mime: None,
                start: Vec::new(),
                count: Vec::new(),
                proxy_uuid: Some(PROXY.to_string()),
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
        let (values, shape, kind) = match location.path_in_file.as_str() {
            POINTS => (ArrayValues::F64(pillars()), vec![2, 3, 3, 3], "double"),
            DEFINED => {
                let flags = self.flags.clone().unwrap_or_default();
                let n = flags.len() as i64;
                (ArrayValues::I64(flags), vec![n], "int64")
            }
            PICKED => (
                ArrayValues::I64(self.picked.clone()),
                vec![self.picked.len() as i64],
                "int64",
            ),
            other => return Err(energyml_domain::Error::Missing(other.to_string())),
        };
        Ok(ArrayData {
            metadata: ArrayMetadata::new(shape, kind.to_string()),
            values,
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

/// A RESQML 2.0.1 sub-representation of the grid's cells, naming `picked`.
fn cells_of_grid(picked: &[i64]) -> SubRepresentation {
    SubRepresentation {
        uuid: "55555555-5555-5555-5555-555555555555".to_string(),
        supporting_representation: dor(GRID),
        sub_representation_patch: vec![SubRepresentationPatch {
            patch_index: 0,
            count: picked.len() as u64,
            element_indices: vec![ElementIndices {
                indexable_element: IndexableElements::Cells,
                indices: Some(AbstractIntegerArray::IntegerHdf5Array(IntegerHdf5Array {
                    null_value: -1,
                    values: dataset(PICKED),
                })),
            }],
        }],
        ..Default::default()
    }
}

/// The eight corners of the cell RESQML numbers `number`, sorted: cell `n` is
/// at `i = n % 2`, `j = n / 2` (i fastest), a box of 100 x 50 x 200.
fn corners_of(number: usize) -> Vec<[f64; 3]> {
    let (i, j) = ((number % 2) as f64, (number / 2) as f64);
    let mut out = Vec::new();
    for dk in [0.0, 200.0] {
        for dj in [0.0, 50.0] {
            for di in [0.0, 100.0] {
                out.push([100.0 * i + di, 50.0 * j + dj, dk]);
            }
        }
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    out
}

fn drawn_corners(found: &energyml_geometry::Geometry) -> Vec<Vec<[f64; 3]>> {
    let patch = &found.patches[0];
    let Topology::Hexahedra { cells, .. } = &patch.topology else {
        panic!("cells come out as hexahedra");
    };
    cells
        .iter()
        .map(|cell| {
            let mut c: Vec<[f64; 3]> = cell.iter().map(|n| patch.points[*n as usize]).collect();
            c.sort_by(|a, b| a.partial_cmp(b).unwrap());
            c
        })
        .collect()
}

/// Cell 1 is undefined, so the grid draws cells 0, 2 and 3, and the indices
/// `[0, 2, 3]` are numbers of the whole grid.
///
/// To break it: read an index as a position in the drawn cells again (index
/// `cells[i]` in `parent.rs`, `select`, branch `Cells`). Index 3 is then past the
/// three drawn cells and the object is refused, and `[2]` draws cell 3.
#[test]
fn indices_are_cell_numbers_of_the_grid_holes_included() {
    let store = Store {
        flags: Some(vec![1, 0, 1, 1]),
        picked: vec![0, 2, 3],
    };
    let sub = cells_of_grid(&store.picked);
    let found = geometry::of(&sub, &store).expect("the three defined cells are drawn");
    assert_eq!(
        drawn_corners(&found),
        vec![corners_of(0), corners_of(2), corners_of(3)]
    );
}

/// The same, for the one cell the hole shifts: a position-based reader picks cell 3 for `[2]`.
///
/// To break it: as above; the box drawn for `[2]` is then the one of cell 3.
#[test]
fn a_number_after_a_hole_is_not_its_position() {
    let store = Store {
        flags: Some(vec![1, 0, 1, 1]),
        picked: vec![2],
    };
    let found = geometry::of(&cells_of_grid(&store.picked), &store).expect("cell 2 is defined");
    assert_eq!(drawn_corners(&found), vec![corners_of(2)]);
}

/// A sub-representation naming undefined cells is **drawn without them**, and a note counts them: a compartment covers
/// a region of the model, inactive cells included, so naming one is not a fault of the file, and a cell with no
/// geometry has nothing to draw.
///
/// Cell 1 is undefined; the cells `[0, 1, 3]` are named: two are drawn (0 and 3), one is left out.
///
/// To break it: refuse the whole object again when one cell has no geometry (in `select`, return the error for the first
/// cell left out): the object is then an error and this fails. Or drop the note (`note` in `select`).
#[test]
fn naming_an_undefined_cell_draws_the_others_and_says_so() {
    let store = Store {
        flags: Some(vec![1, 0, 1, 1]),
        picked: vec![0, 1, 3],
    };
    let sub = cells_of_grid(&store.picked);
    let found = geometry::of(&sub, &store).expect("the cells that have a geometry are drawn");
    assert_eq!(drawn_corners(&found), vec![corners_of(0), corners_of(3)]);
    let notes = energyml_geometry::Readers::builtin().notes(&sub, &store);
    assert!(
        notes.iter().any(|note| note.contains("1 of the 3 cells named have no geometry")
            && note.contains("first: 1")),
        "{notes:?}"
    );
}

/// A selection **none** of whose cells has a geometry is refused, by what it holds.
///
/// To break it: drop the `chosen.is_empty()` refusal in `select`: an empty patch is returned and this fails.
#[test]
fn naming_only_undefined_cells_is_refused() {
    let store = Store {
        flags: Some(vec![1, 0, 1, 1]),
        picked: vec![1],
    };
    let error = geometry::of(&cells_of_grid(&store.picked), &store)
        .unwrap_err()
        .to_string();
    assert!(error.contains("none of the 1 cell(s) named has a geometry"), "{error}");
}

/// An index past the grid is still refused as before.
///
/// To break it: drop the range check at the top of `select`; the lookup then
/// refuses with the "no geometry" message instead and this assertion fails.
#[test]
fn an_index_past_the_grid_is_still_refused_as_outside() {
    let store = Store {
        flags: Some(vec![1, 0, 1, 1]),
        picked: vec![4],
    };
    let error = geometry::of(&cells_of_grid(&store.picked), &store)
        .unwrap_err()
        .to_string();
    assert!(error.contains("4 into 4 `cells`"), "{error}");
}

/// A grid with no hole behaves as before: the numbers are the positions.
///
/// To break it: make the numbering of a whole grid start at 1 in `select`; the
/// cells drawn are then the wrong ones.
#[test]
fn a_grid_without_a_hole_reads_its_indices_as_before() {
    let store = Store {
        flags: None,
        picked: vec![1, 3],
    };
    let found = geometry::of(&cells_of_grid(&store.picked), &store).expect("a whole grid");
    assert_eq!(drawn_corners(&found), vec![corners_of(1), corners_of(3)]);
}
