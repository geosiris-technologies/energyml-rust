# Which representations are drawn

`energyml-geometry` reads a representation through a registry of readers
(`geometry::builtin_readers`), keyed on the name of the concept, which is the same in
RESQML 2.0.1 and 2.2. A type with no reader is **refused by name**, never drawn as
nothing. In a scene (`scene::of_package`, behind `energyml geometry` and `energyml export`)
a representation with no reader is a line of `refused`, with its uuid and its type; a CRS, a
property or an interpretation is not a shape and is not listed.

## Drawn

| Type | What is drawn |
|---|---|
| `TriangulatedSetRepresentation`, `PointSetRepresentation`, `PolylineSetRepresentation`, `Grid2dRepresentation` | triangles, points, polylines, a lattice |
| `PolylineRepresentation` | its polyline |
| `IjkGridRepresentation` | cells of eight corners, with the cells that have no geometry left out; split nodes (`SplitNodes` in 2.0.1, `SplitNodePatch` in 2.2) are applied (see below) |
| `UnstructuredGridRepresentation`, `SubRepresentation`, `PlaneSetRepresentation`, `GridConnectionSetRepresentation` | see the module documentation of `energyml-geometry` |
| `WellboreTrajectoryRepresentation`, `Trajectory` (WITSML), `DeviationSurveyRepresentation` | the line of the well |
| `WellboreFrameRepresentation`, `WellboreMarkerFrameRepresentation`, `SeismicWellboreFrameRepresentation` | the trajectory evaluated at the measured depths of the frame |
| `BlockedWellboreRepresentation` | the same, **without the cells the well crosses** |

## Drawn with a note

A read can succeed and still have assumed or left something out. The scene records it in
the object's metadata under `reading_notes` (every export carries it):

- a trajectory with no `Geometry`, and every frame hung on it, are read as a **vertical**
  well from the datum, which is an assumption and not the file's statement;
- an `IjkGridRepresentation` with **split nodes** is drawn with each listed cell at its split node
  instead of its parent node (RESQML Technical Reference Guide 2.2, `SplitNodePatch`, section 5.44,
  p. 140). The points of the split nodes are the `AdditionalGridPoints` attached to nodes (Technical
  Usage Guide 2.2, Table 9, p. 139); a 2.0.1 package that instead appends them to `Points` is read the
  same way, and the note says so. The `SplitFaces` are not read (the cells are drawn from their corners,
  which the split nodes place); the note says so too. A split node that contradicts the grid (a listed
  cell with no corner at its parent node, or, for points appended to `Points`, a point off the
  coordinate line of its parent node) is **not applied**, whole, and the note names it; more than
  half of the split nodes in that state is refused (see Refused by name);
- a `SubRepresentation` of cells that names cells with no geometry in its support (marked
  undefined, or with no located pillar) is drawn **without them**: it covers a region of the model,
  inactive cells included, and a cell with no geometry has nothing to draw. The note counts them and
  gives the first numbers; a selection none of whose cells has a geometry is refused;
- a blocked wellbore is drawn as the frame it extends (RESQML Technical Reference Guide
  2.2, `BlockedWellboreRepresentation`, section 12.1, p. 297); the grid cells it crosses are
  not drawn.

## Refused by name

- an `IjkGridRepresentation` with `IjGaps` (columns split from each other, which adds
  pillars) or with `RadialGridIsComplete` set (a grid periodic in J, which has `Nj` pillars in J and not
  `Nj + 1`). Reading them is a design that has not been made; drawing the grid as if they were
  absent would draw wrong cells without a word;
- an `IjkGridRepresentation` of which more than half of the split nodes contradict the grid, or whose split-node
  indices are out of bounds;
- a local grid (`ParentWindow`) whose parent has split nodes;
- every other representation type (`RepresentationSetRepresentation`, the surface and
  volume frameworks, `StreamlinesRepresentation`, the truncated and unstructured
  column-layer grids, the seismic post-stack representations): "is not evaluated yet".
