//! EnergyML concepts that are the same in every version.
//!
//! The layer between the storage of objects and what an application wants to
//! do with them. Everything here reads the *generated* types through
//! reflection, so one implementation covers RESQML 2.0.1 and 2.2, WITSML 2.0
//! and 2.1, PRODML, and the next release to the extent it spells things the way
//! its predecessors did.
//!
//! | Module | What it answers |
//! |---|---|
//! | [`units`] | how much is `1000 ft` in metres |
//! | [`crs`] | where is this object, and which way does z count |
//! | [`reproject`] | how do I get that into WGS 84 (a seam - see the module) |
//! | [`values`] | give me the numbers, whichever of the twenty array forms this is |
//! | [`stats`] | what is in those numbers - extremes, distribution, how much is `NaN` |
//! | [`metadata`] | give me that value, even if it lives three objects away |
//! | [`property`] | what do these numbers hang on, and how many should there be |
//! | [`property_kind`] | what kind of quantity is it, and what is it a kind *of* |
//! | [`color`] | what colour is this drawn in, and who said so |
//! | [`palettes`] | what colour is this drawn in when the file says none |
//! | [`table`] | what does the integer 3 mean here, and which row does this cell name |
//! | [`table_structure`] | how these tables hold together: links, row trees, key-value sheets |
//! | [`forest`] | which node hangs under which, and which loop |
//! | [`md_extent`] | from which MD to which, and on which reference |
//! | [`well_strata`] | which unit is this well in, from which MD to which |
//! | [`frame_values`] | what is this property worth along this well: its support, its values, the row of its table, the value at an MD |
//! | [`limits`] | where does one unit, one category or one side of a threshold end and the next begin, and at which MD |
//! | [`well_members`] | what does this well have: trajectories, frames, tops, properties |
//! | [`strata_by_md`] | and on its other frames and trajectories, looked up by MD |
//! | [`series`] | what does this log or time series say, sample by sample |
//! | [`along_md`] | where an MD falls between the nodes, and what the value is there |
//! | [`component_axes`] | what each component of a vector property stands for |
//! | [`activity`] | what an activity did, with which parameters, and what its template says of them |
//! | [`growing`] | where a part of a growing object sits, the object split into its header and parts and back, and the parts an index range covers |
//!
//! # The rule the whole crate follows
//!
//! **Read by shape, never by version.** A field is found by its name and its
//! binding, not by matching a concrete generated type. Two hard-won reasons:
//!
//! 1. The same concept is spelled differently across versions - RESQML 2.0.1's
//!    `XOffset` is eml 2.3's `OriginProjectedCoordinate1`, two objects away -
//!    and a reader that knows only one spelling returns a **plausible empty
//!    answer** rather than an error.
//! 2. The generated Rust identifiers are not stable even when the wire format
//!    is. `LengthUom::Mm` is the megametre in eml 2.0 and the millimetre in
//!    eml 2.3; the string `"Mm"` means the same thing in both. Matching the
//!    variant is a factor of 10⁹ waiting to happen. See [`units`].
//!
//! # And the rule that follows from it
//!
//! **What cannot be read is named, never defaulted.** A unit outside the
//! table, a system with no EPSG code, an azimuth from an unsupported
//! reference: each is an error that says what was missing. The alternative -
//! returning the value untouched - is indistinguishable from success, and puts
//! models in the wrong place with every coordinate still looking reasonable.
//!
//! # Layering
//!
//! Above `energyml-storage`, below `energyml-geometry`. It has no native
//! dependencies and builds for `wasm32-unknown-unknown`, which is checked in
//! CI rather than assumed.

#![doc(html_no_source)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod activity;
pub mod along_md;
pub mod attachments;
pub mod check;
pub mod color;
/// The colour cascade under the inheritance order: the walk of `inherit`, asked
/// *"does this object carry a colour?"*, and the path that answered.
pub mod color_inherit;
/// The colour of an object per target - walked once, resumed on demand, kept
/// between questions and invalidated by the objects a change touched.
pub mod color_walks;
pub mod component_axes;
pub mod crs;
/// The narrow XML reader and the `PropertyKindDictionary` scan built on it.
///
/// Private, and both files are included verbatim by `build.rs` so the
/// build-time compaction and the run-time loader can never drift apart. They
/// share one module here for the same reason: in the build script they are one
/// scope, so they must be one scope here too.
#[allow(dead_code)]
mod scan {
    include!("raw_xml.rs");
    include!("dictionary_xml.rs");
}
pub mod error;
pub mod forest;
// What a property is worth along a wellbore frame, read once: its support,
// its values, the row of its category table, the value at an MD, a table
// column as a property (ADR 0049). The module's own `//!` is its documentation:
// a `///` here would resolve its links in this scope.
pub mod frame_values;
pub mod geolts;
pub mod geolts_rank;
/// Growing data objects (a WITSML 2.1 `Trajectory` and its stations): the index
/// of a part, split and compose, and the selection by index range.
pub mod growing;
/// What an object inherits, by which path - the order of ADR-0009, over the
/// package index.
pub mod inherit;
pub mod integrity;
// The limits between two runs of values along a wellbore: classify a suite (units,
// codes, a table column, a threshold), find every switch with its rank, place each
// limit in MD (ADR 0051). The module's own `//!` is its documentation.
pub mod limits;
pub mod md_extent;
pub mod metadata;
/// What the module keeps of a package: links and property sheets, never the
/// objects (ADR-0010).
pub mod package_index;
pub mod palettes;
pub mod property;
pub mod property_kind;
/// Recording that an operation happened: the canonical activity templates, and
/// the activity built from one. See the module for why it is here rather than
/// in the JavaScript face.
pub mod provenance;
pub mod provenance_graph;

// Provenance a package records outside its activities (the NWDF tables of the
// UDAR converter), shown as written and compared with the activities.
pub mod provenance_verbatim;
pub mod reproject;
pub mod rules;
pub mod select;
pub mod series;
pub mod source;
pub mod stats;
/// A wellbore's stratigraphy carried by measured depth onto its other
/// representations - the frames that state no unit, and the trajectories.
pub mod strata_by_md;
pub mod stratigraphy;
pub mod table;
pub mod table_structure;
pub mod units;
pub mod values;
pub mod water_analysis;
/// Who a wellbore has: its trajectories, frames, marker frames and properties,
/// from the inventory and the references alone (ADR 0040).
pub mod well_members;
/// Which stratigraphic unit each interval of a wellbore frame belongs to, and
/// the colour the file gives it - what a well is coloured by, section by
/// section.
pub mod well_strata;
pub mod wellbore_table;

pub use crs::{Crs, CrsKind, VerticalDirection, VerticalQuantity};
pub use error::{Error, Result};
pub use metadata::{Metadata, Spec};
pub use source::{ArraySource, ObjectSource};
pub use values::{Family, Values};
