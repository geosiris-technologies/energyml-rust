//! Growing data objects: the index of a part, an object split into its header
//! and its parts and composed back, and the parts an index range selects.
//!
//! A growing data object (ETP 1.2 specification, section 11.1.1, p. 226) is a
//! header plus a set of indexed parts: a WITSML 2.1 `Trajectory` and its
//! `TrajectoryStation`s, a `MudLogReport` and its `MudlogReportInterval`s.
//! **Which** types grow, which element holds their parts and how a part is
//! indexed is not written here: it is read from the type metadata by
//! [`Registry::growing`](energyml_core::registry::Registry::growing), the one
//! door for that question, so a new WITSML release is covered by registering
//! its generated crate. This module only answers what follows from it, with
//! pure functions:
//!
//! | Function | What it answers |
//! |---|---|
//! | [`part_index`] | where a part sits: a point (`Md`) or an interval (`MdInterval`), with its unit and datum, read by the **type** of the part |
//! | [`header_index`] | the unit, datum, kind and direction the header declares |
//! | [`check_part`] | the index of a part, refused unless the part is of the object's part type and agrees with its header |
//! | [`split`] | the object without its parts, and its parts |
//! | [`compose`] | the object again, its parts ordered by index |
//! | [`select_by_range`] | the parts a `ByRange` request covers, with or without `includeOverlappingIntervals` |
//!
//! # What is refused, by name
//!
//! - a type that is not a growing data object ([`GrowingError::NotGrowing`]),
//!   WITSML 2.0 included: its schema has no `AbstractGrowingObject`, and its
//!   growing objects are left to a later decision rather than guessed;
//! - a part whose type is not the part type of its object
//!   ([`GrowingError::WrongPartType`]);
//! - a part whose unit or datum differs from the header index
//!   ([`GrowingError::UnitMismatch`], [`GrowingError::DatumMismatch`]): ETP 1.2
//!   section 11.2.2, row 13 (p. 241), *"All parts MUST have the same index unit
//!   and the same vertical datum"* and *"A store MUST reject requests with
//!   inconsistent index metadata with an appropriate error such as
//!   EINVALID_OBJECT (14) or EINVALID_ARGUMENT (5)"*.
//!
//! A store maps these refusals to `EINVALID_ARGUMENT (5)`: section 3.7.2.1,
//! item 2.a (p. 64), *"anytime an invalid argument is encountered, use error
//! code EINVALID_ARGUMENT (5)"*, and row 13 above. Chapter 11 has no sentence of
//! its own for a part of the wrong type; it is an invalid argument.
//!
//! # Where the unit and the datum are
//!
//! EML 2.3 `Abstract.xsd` and `BaseTypes.xsd`:
//!
//! - the header: `Index` (`eml:GrowingObjectIndex`) holds `IndexKind`, `Uom`,
//!   `Direction` and an optional `Datum` (a reference to the reference point);
//! - a point part: `Md` (`eml:MeasuredDepth`) holds `MeasuredDepth` (a
//!   `LengthMeasureExt`, its unit in the `uom` attribute) and an optional
//!   `Datum`;
//! - an interval part: `MdInterval` (`eml:MdInterval`) holds `MdMin`, `MdMax`,
//!   `Uom` and an optional `Datum`.
//!
//! A part `Datum` is *"Required when there is no default MD datum associated
//! with the data object this is used in"* (`BaseTypes.xsd`): a part without one
//! takes the header's. A part with one must name the header's datum (by uuid);
//! a part with one under a header without one is refused, since row 13 asks the
//! header to match the parts.

mod index;
mod parts;
mod range;

pub use energyml_core::growing::{GrowingCatalogue, GrowingFacet, GrowingPartType, IndexKind};
pub use index::{HeaderIndex, PartIndex, check_part, header_index, part_index};
pub use parts::{Part, Split, compose, split};
pub use range::{MdRange, select_by_range, selects};

/// The result of a growing-object operation.
pub type Result<T> = std::result::Result<T, GrowingError>;

/// Everything a growing-object operation refuses.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GrowingError {
    /// The object is of a known type that is not a growing data object.
    #[error("`{qualified_type}` is not a growing data object")]
    NotGrowing {
        /// Its type.
        qualified_type: String,
    },

    /// The object is of a type that is the part type of no growing data object.
    #[error("`{type_name}` is not the part type of any growing data object this build knows")]
    NotAPart {
        /// Its type.
        type_name: String,
    },

    /// The registry refused: an unknown type, a growing type this build cannot
    /// resolve (the reason is in the message), or a field that would not take
    /// its value.
    #[error(transparent)]
    Registry(#[from] energyml_core::Error),

    /// A part of another type than the part type of the object.
    #[error("a part of `{object}` must be {expected}, not {found}")]
    WrongPartType {
        /// The growing data object.
        object: String,
        /// The part type it takes.
        expected: String,
        /// The type given.
        found: String,
    },

    /// A part whose index unit is not the header's.
    #[error("part `{uid}` of `{object}` is indexed in `{part}`, where its header index is in `{header}`")]
    UnitMismatch {
        /// The growing data object.
        object: String,
        /// The part.
        uid: String,
        /// The unit of the header index.
        header: String,
        /// The unit of the part.
        part: String,
    },

    /// A part whose datum is not the header's.
    #[error(
        "part `{uid}` of `{object}` is referenced to {}, where its header index is referenced to {}",
        datum_label(.part),
        datum_label(.header)
    )]
    DatumMismatch {
        /// The growing data object.
        object: String,
        /// The part.
        uid: String,
        /// The uuid of the header's datum.
        header: Option<String>,
        /// The uuid of the part's datum.
        part: Option<String>,
    },

    /// A header index of another kind than the index of its parts.
    #[error(
        "the header index of `{object}` is of kind `{found}`, where its parts are indexed by `{expected}`"
    )]
    IndexKindMismatch {
        /// The growing data object.
        object: String,
        /// The kind the header declares.
        found: String,
        /// The kind its parts carry.
        expected: &'static str,
    },

    /// A header index whose direction gives no order to the parts.
    #[error(
        "the header index of `{object}` has direction `{direction}`, which orders no parts (EML 2.3 IndexDirection: `unordered` is not valid for a primary index)"
    )]
    Unordered {
        /// The growing data object.
        object: String,
        /// The direction it declares.
        direction: String,
    },

    /// A part whose index cannot be read, or is not a number, or is upside down.
    #[error("part `{uid}` of `{object}`: {reason}")]
    InvalidIndex {
        /// The growing data object, or the part type when no object is known.
        object: String,
        /// The part, `(no uid)` when it has none.
        uid: String,
        /// What is wrong.
        reason: String,
    },

    /// A part without its `uid`.
    #[error("a part of `{object}` has no `uid` (eml:AbstractGrowingObjectPart/@uid is required)")]
    MissingUid {
        /// The growing data object.
        object: String,
    },

    /// Two parts with one `uid`: ETP 1.2 section 11.3.5 (p. 256), *"Each part
    /// MUST be identified by a UID, which MUST be unique within the growing
    /// data object"*.
    #[error("two parts of `{object}` share the uid `{uid}`")]
    DuplicateUid {
        /// The growing data object.
        object: String,
        /// The uid.
        uid: String,
    },

    /// A header whose index cannot be read.
    #[error("the header index of `{object}`: {reason}")]
    Malformed {
        /// The growing data object.
        object: String,
        /// What is wrong.
        reason: String,
    },

    /// A header given to [`compose`] that already holds parts.
    #[error(
        "the header given for `{object}` already holds {count} part(s): a header is the object without its parts"
    )]
    HeaderHasParts {
        /// The growing data object.
        object: String,
        /// How many parts it holds.
        count: usize,
    },

    /// A value the reflective copy of a part cannot carry.
    #[error("cannot copy a value of `{type_name}`: {reason}")]
    Uncopyable {
        /// Its type.
        type_name: String,
        /// Why.
        reason: &'static str,
    },

    /// A range that is not an interval.
    #[error(
        "{start} to {end} is not an index range: both bounds must be numbers and the start must not exceed the end"
    )]
    InvalidRange {
        /// The start given.
        start: f64,
        /// The end given.
        end: f64,
    },
}

fn datum_label(datum: &Option<String>) -> String {
    match datum {
        Some(uuid) => format!("the datum `{uuid}`"),
        None => "no datum".to_string(),
    }
}
