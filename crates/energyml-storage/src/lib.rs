//! Reading EnergyML data stores behind one abstraction: an EPC file today, an
//! ETP v1.2 dataspace later.
//!
//! # The shape, in one paragraph
//!
//! [`EnergymlStorage`] is the mother trait, and it is drawn after the **ETP
//! protocol**, not after a zip file - addressing by URI, plural operations,
//! partial responses. An EPC fits inside that shape (a file *is* a dataspace);
//! the reverse would not have been true. [`EpcStore`] implements it, and also
//! carries a complete **synchronous** API so that an application which only
//! reads local files never has to write `async`. The reasoning is in
//! ADR-0002.
//!
//! ```no_run
//! use std::sync::Arc;
//! use energyml_core::registry::Registry;
//! use energyml_storage::EpcStore;
//!
//! let mut registry = Registry::new();
//! // energyml_resqml_2_0_1::register(&mut registry); - the application chooses
//! // which versions it knows: nothing is hard-wired here.
//!
//! let store = EpcStore::open("model.epc", Arc::new(registry))?;
//! for summary in store.resources() {
//!     let header = store.header(&summary.uri)?;
//!     println!("{} - {}", header.summary.qualified_type, header.display_name());
//! }
//! # Ok::<(), energyml_storage::Error>(())
//! ```
//!
//! # Three levels, and a listing needs all three
//!
//! | Level | Call | What it opens |
//! |---|---|---|
//! | identity | [`EpcStore::resources`] | the package index only |
//! | citation | [`EpcStore::header`] | the first bytes of the part |
//! | object | [`EpcStore::get_object`] | the whole part |
//!
//! An interface listing a two-gigabyte EPC lives at level 2, and getting there
//! cheaply is the point of the split.
//!
//! # Tolerant, and never silent
//!
//! Real packages break the specification. This reader accepts what it can and
//! records every departure as a [`Diagnostic`] - the same rule the code
//! generator follows for the schema constructs it cannot map: *nothing is lost
//! in silence*.
//!
//! # Writing
//!
//! An open package is **modifiable**: [`EpcStore::edit`] hands out a borrow and
//! marks the object, [`EpcStore::put`] and [`EpcStore::remove`] add and delete,
//! and nothing touches the archive until [`EpcStore::save`]. Saving does not
//! patch the old package, it **rebuilds** one - `[Content_Types].xml`, every
//! `.rels` in both directions, `docProps/core.xml` - because a description that
//! no longer matches is worse than none. Transactions are one more layer of the
//! same in-memory stack, so a rollback really undoes.
//!
//! # External arrays
//!
//! An object points at its numbers; it does not hold them. [`EpcStore`] finds
//! every pointer, in both the spellings EnergyML uses, and reads them through
//! an [`ArrayBackend`]. HDF5 is one, behind the **optional `hdf5` feature** -
//! without it an EPC is still read, edited and written, and only reading an
//! array fails, saying which capability is missing rather than pretending the
//! data is absent. A WebAssembly application supplies its own backend over
//! h5wasm and nothing here changes.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod array;
pub mod backend;
pub mod browse;
pub mod capabilities;
pub mod changes;
pub mod context;
/// The rules every implementation of the storage traits is held to, played by
/// each implementation's tests (design note `deux-sources-un-contrat.md` §4).
#[cfg(feature = "contract")]
pub mod contract;
#[cfg(feature = "contract")]
mod contract_support;
/// The rules of objects contained by value (WITSML containers), played on a
/// WITSML model written from the ETP 1.2 specification and the XSD.
#[cfg(feature = "contract")]
pub mod contract_witsml;
/// The name a package gives a data file: relative to its folder.
mod data_name;
pub mod dataspaces;
pub mod epc;
pub mod error;
/// Which file names written in a document may reach the file system.
pub mod external_name;
pub mod extract;
pub mod graph;
#[cfg(feature = "hdf5")]
pub mod hdf5;
/// Bringing part of another package into the open one: a quote, then the writing.
pub mod import;
/// The kind of an edge, primary or secondary, and what each answer rests on.
pub mod kinds;
/// Percent-escapes undone in one place, for file names carried by a URI.
pub mod percent;
pub mod raw;
/// Changing what a part declares itself to be, without parsing what it holds.
pub mod relabel;
pub mod rename;
pub mod repair;
pub mod resource;
pub mod search;
pub mod storage;
pub mod window;
pub mod write;

pub use array::{
    ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ArrayPointer, ArrayPointers, ArrayValues,
    NoProxies, ProxyResolver, ProxyTarget, Resolution,
};
pub use backend::{ArrayBackend, ArrayDeparture, Backends, Candidate, ExternalFiles, Origin};
pub use browse::{ArrayBrowser, DataFile};
pub use capabilities::{Capabilities, EdgeKindCoverage, StoreTimes};
pub use changes::EnergymlChanges;
pub use context::{Context, DeletedFilter, DeletedResource, Found, Navigable, Scope};
pub use dataspaces::EnergymlDataspaces;
pub use epc::overlay::SavePolicy;
pub use epc::{EpcStore, SaveOptions, Unreadable};
pub use error::{Diagnostic, Error, ExternalDataReason, FileReference, Result, Severity};
pub use external_name::NameRefusal;
pub use graph::{Edge, EdgeKind, RefIssue, RefIssueKind};
pub use kinds::{Judged, KindBasis, KindRules, StandardRules};
pub use raw::{RawFormat, RawObject};
pub use rename::{Applied as Renamed, FileMove, Rename};
pub use resource::{ActiveStatus, CustomValue, Dataspace, ObjectHeader, ObjectSummary, Relationship};
pub use storage::{Contents, EnergymlStorage, LocalPackage};
pub use write::{EnergymlWriter, Put, Transaction, TransactionRequest};
