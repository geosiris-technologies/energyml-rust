# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.2](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-geometry-v0.4.1...energyml-geometry-v0.4.2) - 2026-12-17

### Added

- *(geometry)* draw a sub-representation without its cells that have no geometry
- *(geometry)* set aside split nodes that contradict the grid
- *(geometry)* prove the split-node points found at the end of Points
- *(geometry)* evaluate IJK grids with split nodes
- *(geometry)* read blocked and seismic wellbore frames, and say what a read assumed

### Fixed

- *(geometry)* keep the place of each drawn cell in the list a sub-representation names
- *(geometry)* list an unsupported representation in refused instead of skipping it
- *(geometry)* refuse IJK grids with IjGaps, split nodes or a complete radial grid by name
- *(geometry)* a per-cell property of a grid with undefined cells holds one value per declared cell, no other length
- *(geometry)* a PolylineRepresentation reads its IsClosed
- *(geometry)* per-cell properties of a grid with undefined cells are gathered through the one cell numbering
- *(geometry)* a sub-representation of cells reads its indices in the numbering of its grid, holes included

### Other

- merge main into dev, the release of 2026-12-03
- *(geometry)* format the split-node reader and drop a needless struct update
- *(geometry)* format and name the notes function type
- *(geometry)* drop an unused import

### Changed

- *(geometry)* a `SubRepresentation` of cells that names cells with no geometry in its support (undefined or unlocated) is drawn without them and a note counts them, where it was refused whole; one none of whose cells has a geometry is still refused

- *(geometry)* an `IjkGridRepresentation` with `IjGaps` or with `RadialGridIsComplete` true is refused by that name, where both were refused by a count of points that accused the file

### Fixed

- *(geometry)* a `PolylineRepresentation` states its `IsClosed` (both RESQML versions): a closed polyline is drawn and exported with the segment back to its first node, as a closed polyline of a set already was
- *(geometry)* a per-cell property of a grid with undefined cells is attached: its one value per cell number is gathered onto the drawn cells (`Geometry::cell_numbers`, the inverse of `Geometry::locate_cell`, which a sub-representation of cells reads through); any other length, the drawn cell count included, is refused with both counts

### Added

- *(geometry)* an `IjkGridRepresentation` with split nodes (`SplitNodes` in RESQML 2.0.1, `SplitNodePatch` in 2.2) is drawn: the points of the split nodes are read from the `AdditionalGridPoints` attached to nodes (or, failing those, from the end of `Points` when the count says so, each point being measured against the coordinate line of its parent node); a split node that contradicts the grid (a listed cell with no corner at its parent node, or a point off its line) is set aside whole, its cells keep their parent node and a note names it; more than half set aside is refused, and each cell listed in `CellsPerSplitNode` takes its split node in place of the corner at the parent node; the count of points is checked with the split nodes added. `SplitFaces` are not read, and a note says so. A local grid on a parent with split nodes is refused by name (closes #43)

- *(geometry)* a `BlockedWellboreRepresentation` (RESQML 2.0.1 and 2.2) and a `SeismicWellboreFrameRepresentation` (RESQML 2.2) are read like the `WellboreFrameRepresentation` they extend; a blocked wellbore is drawn without the cells it crosses, and says so
- *(geometry)* `RepresentationReader::notes` and `scene::READING_NOTES`: what a read assumed or left out without refusing, recorded in the object's metadata; a trajectory with no `Geometry`, and the frames hung on it, say that they are read vertical from their datum
- *(geometry)* `scene::of_package` lists in `refused` a representation type no reader reads (a type whose name ends in `Representation`), with its type; a CRS, a property or any other object stays out

## [0.4.1](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-geometry-v0.4.0...energyml-geometry-v0.4.1) - 2026-12-03

### Added

- *(views)* paint the wells of a section by a property, through one colour door
- *(build)* contacts by category or by threshold, along the trajectory

### Fixed

- *(geometry)* read a WellboreMarkerFrameRepresentation like the frame it extends

### Other

- one version per crate
- 0.5.0-alpha.1

### Changed

- *(geometry)* the ramp of a scene's legend takes its colours from `energyml_domain::color::ValueColours`, the one door from a value to a colour (ADR 0056); the same colours

### Added

- *(geometry)* a `WellboreMarkerFrameRepresentation` (RESQML 2.0.1 and the 2.2 draft) is read like the `WellboreFrameRepresentation` it extends: one node per `NodeMd` on its `Trajectory`, same reader and same declared node count
- *(geometry)* `well::along_hole` and `well::AlongHole`: the one door for the point of a trajectory at a measured depth - its line when it has a `Geometry`, the vertical read from its datum (flagged `is_assumed`) when it has none; `well::frame` places its nodes through it; `well::path_of` keeps refusing the second case

## [0.4.0](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-geometry-v0.3.0...energyml-geometry-v0.4.0) - 2026-11-16

### Added

- *(geometry)* [**breaking**] read a survey apart from placing it and diagnose every check; declared and stated north, rejected stations, the RESQML 2.0.1 deviation survey
- *(geometry)* around the well: the hole frame, polar layers, transverse grids, envelopes and 2D projections
- *(domain,geometry)* [**breaking**] the axis order of a CRS, the direction along a path, and one placed path for trajectories and surveys

### Fixed

- a text array is read as text, not as NaN; the section reads its wells' strata through one cache
- *(geometry,section,views)* faces keep their outward winding, tube stations their nodes, and unreadable data is said
- *(geometry)* two triangles put their shared edge's cut on the same point, so a cut through a real mesh welds into one polyline
- *(geometry)* give the eml 2.3 vertical CRS of the test fixtures the unit the schema requires; format, clippy and test fixes of the third wave
- *(geometry)* refine the locator line until the MD read back is right; format, clippy and test fixes of the second wave; ADR index in order
- *(geometry)* [**breaking**] place the head portion in the line's own frame, one vector module, say a missing CRS

### Other

- the links rustdoc refuses under -D warnings, and the dates two Energistics citations lacked
- one bucket grid in geostat replaces the full scans of the fault, section, fence and grid code
- *(analysis)* one reading of a fault trace and one hanging-wall rule; one table of hexahedron faces; one sample check for the interpolators
- *(core)* reading a field of a reflected object goes through one door, energyml_core::reflect::fields
- *(geostat)* the vector arithmetic and the plan geometry in one module, energyml_geostat::vector
- *(core)* one parser of an ETP uri, a content type and a qualified type; a reference and its object share one uri
- *(core)* one copy of each text helper - XML escaping, base64, the civil calendar, JSON quoting, plain and short numbers
- format and clippy on the first wave, and three test fixes (float tolerance, a share without a rule, a doc comment)

## [0.2.0](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-geometry-v0.1.2...energyml-geometry-v0.2.0) - 2026-10-15

### Added

- *(storage)* [**breaking**] complete the storage interface for ETP stores and servers
