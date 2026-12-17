# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.2](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-storage-v0.4.1...energyml-storage-v0.4.2) - 2026-12-17

### Other

- updated the following local packages: energyml-core

## [0.4.1](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-storage-v0.4.0...energyml-storage-v0.4.1) - 2026-12-03

### Fixed

- *(storage)* one lookup rule for addresses and references, and percent-escaped file names

### Other

- one version per crate

## [0.4.0](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-storage-v0.3.0...energyml-storage-v0.4.0) - 2026-11-16

### Added

- *(storage)* [**breaking**] give every edge a kind, EML and PRODML by the WITSML rule
- *(storage)* count the arrays read from another file, name an offered file that is missing

### Fixed

- *(storage)* the repair of array files rewrites a proxy reference that holds the file name in its UUID
- the joins of the finishing lot
- a grid column is judged where the path meets it, bytes posed on an object part replace it in the save, a negative count of cuts is refused
- *(core,storage)* no write before the check, no part lost, and a transaction rolls everything back
- *(storage)* [**breaking**] read HDF5 strings as text, and refuse rather than empty a column

### Other

- one bucket grid in geostat replaces the full scans of the fault, section, fence and grid code
- *(domain,storage,build)* fewer copies of whole buffers
- the clippy findings of wave B (an auto-deref, a slice from a reference, find on a dyn iterator, a comparison that says NaN)
- the export run and the h5 repair live in the library, the faces only call them; one reading of --h5
- *(core)* reading a field of a reflected object goes through one door, energyml_core::reflect::fields
- *(core)* one parser of an ETP uri, a content type and a qualified type; a reference and its object share one uri
- *(core)* one copy of each text helper - XML escaping, base64, the civil calendar, JSON quoting, plain and short numbers
- format and clippy on the first wave, and three test fixes (float tolerance, a share without a rule, a doc comment)

## [0.3.0](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-storage-v0.2.0...energyml-storage-v0.3.0) - 2026-10-16

### Added

- *(storage)* open an EPC as a named dataspace
- *(storage)* warn of an object whose uuid is the nil UUID
- *(storage)* [**breaking**] the store times may be unknown
- *(storage)* list the data objects held by value, each the source of what it writes
- *(storage)* state the kind of the edges a store derives, from the specification

### Fixed

- *(deps)* move to zip 9, every 7.x and 8.x release being yanked

### Other

- *(storage)* a slice of one from a reference, as clippy asks

## [0.2.0](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-storage-v0.1.2...energyml-storage-v0.2.0) - 2026-10-15

### Added

- *(mcp)* the tools of a generic read-only MCP server over the storage traits
- *(storage)* [**breaking**] references and edges are two facts, and a contract every store plays
- *(storage)* [**breaking**] complete the storage interface for ETP stores and servers

### Fixed

- *(storage)* answer the edges with either end among the objects found

### Other

- *(storage)* what a store's edges are not, and how a transaction ends when refused

## [0.1.2](https://github.com/geosiris-technologies/energyml-rust/compare/energyml-storage-v0.1.1...energyml-storage-v0.1.2) - 2026-10-14

### Added

- *(python)* build the wheels with HDF5 compiled in
