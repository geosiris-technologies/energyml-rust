//! The index of a part and of a header, read by type.

use energyml_core::growing::{GrowingFacet, GrowingPartType, IndexKind};
use energyml_core::identity;
use energyml_core::reflect::{Binding, TypeInfo, fields};
use energyml_core::registry::Registry;
use energyml_core::value::Reflect;

use super::{GrowingError, Result};

/// `measured depth`, the `eml:DataIndexKind` of a depth-indexed growing object
/// (EML 2.3 `CommonEnumerations.xsd`). ETP 1.2 section 11.2.2, row 12 (p. 241):
/// *"Indexes for growing data objects MUST be only "DateTime" or "MeasuredDepth""*.
const MEASURED_DEPTH: &str = "measured depth";

/// `eml:IndexDirection` values that order parts (EML 2.3 `CommonEnumerations.xsd`).
const INCREASING: &str = "increasing";
const DECREASING: &str = "decreasing";

/// Where a part sits along its object's index.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PartIndex {
    /// One measured depth (`eml:AbstractMdGrowingPart/Md`).
    Point {
        /// The depth.
        md: f64,
        /// Its unit, as written (`m`, `ft`).
        uom: String,
        /// The uuid of the datum the part names, `None` when it names none and
        /// takes its object's.
        datum: Option<String>,
    },
    /// A measured-depth interval (`eml:AbstractMdIntervalGrowingPart/MdInterval`).
    Interval {
        /// `MdMin`.
        min: f64,
        /// `MdMax`.
        max: f64,
        /// Its unit, as written.
        uom: String,
        /// The uuid of the datum the part names, `None` when it names none.
        datum: Option<String>,
    },
}

impl PartIndex {
    /// The extent of the part: `(md, md)` for a point, `(min, max)` for an
    /// interval - the `mdTop` and `mdBase` of ETP 1.2 section 11.2.2.1.2.
    pub fn bounds(&self) -> (f64, f64) {
        match self {
            PartIndex::Point { md, .. } => (*md, *md),
            PartIndex::Interval { min, max, .. } => (*min, *max),
        }
    }

    /// The unit, as written.
    pub fn uom(&self) -> &str {
        match self {
            PartIndex::Point { uom, .. } | PartIndex::Interval { uom, .. } => uom,
        }
    }

    /// The uuid of the datum the part names.
    pub fn datum(&self) -> Option<&str> {
        match self {
            PartIndex::Point { datum, .. } | PartIndex::Interval { datum, .. } => datum.as_deref(),
        }
    }
}

/// The index a growing data object declares for its parts
/// (`eml:AbstractGrowingObject/Index`, an `eml:GrowingObjectIndex`).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct HeaderIndex {
    /// `IndexKind`, as written: `measured depth`.
    pub kind: String,
    /// `Uom`, as written.
    pub uom: String,
    /// `Direction`, as written: `increasing` or `decreasing`.
    pub direction: String,
    /// The uuid of `Datum`, when the header names one.
    pub datum: Option<String>,
}

/// The index of a part, read by the part's **type**: the registry knows which
/// part types exist and which element of each holds its index.
///
/// Refused: a type that is the part type of no growing data object, and an
/// index that is absent, not a finite number, or an interval whose `MdMin`
/// exceeds its `MdMax`. The unit and datum are returned as written; whether
/// they agree with an object is [`check_part`]'s question.
pub fn part_index(registry: &Registry, part: &dyn Reflect) -> Result<PartIndex> {
    let info = part.type_info();
    let (facet, part_type) =
        registry
            .growing_catalogue()
            .part(info)
            .ok_or_else(|| GrowingError::NotAPart {
                type_name: type_label(info),
            })?;
    let uid = fields::text(part, part_type.uid_field.name);
    read_part_index(facet, part_type, part, uid.as_deref())
}

/// The index the header of a growing data object declares.
pub fn header_index(registry: &Registry, object: &dyn Reflect) -> Result<HeaderIndex> {
    let facet = facet_of(registry, object)?;
    read_header_index(facet, object)
}

/// The index of `part`, when it may be a part of `object`: of the object's part
/// type, in the unit of its header index, on its datum. See the module for the
/// rules and their sources.
pub fn check_part(registry: &Registry, object: &dyn Reflect, part: &dyn Reflect) -> Result<PartIndex> {
    let facet = facet_of(registry, object)?;
    let header = read_header_index(facet, object)?;
    ensure_depth(facet, &header)?;
    check_against(facet, &header, part).map(|(_, index)| index)
}

/// What makes `object` a growing data object, or the refusal.
pub(super) fn facet_of<'r>(registry: &'r Registry, object: &dyn Reflect) -> Result<&'r GrowingFacet> {
    let info = object.type_info();
    registry
        .growing_of(info)?
        .ok_or_else(|| GrowingError::NotGrowing {
            qualified_type: type_label(info),
        })
}

/// `witsml21.Trajectory`, or the type name and its package version for a type
/// with no qualified type of its own.
pub(super) fn type_label(info: &TypeInfo) -> String {
    match info.qualified_type {
        Some(qualified) => qualified.to_string(),
        None => format!("{} ({} {})", info.name, info.package, info.version),
    }
}

pub(super) fn read_header_index(facet: &GrowingFacet, object: &dyn Reflect) -> Result<HeaderIndex> {
    let malformed = |reason: String| GrowingError::Malformed {
        object: facet.qualified_type().to_string(),
        reason,
    };
    let index = fields::object(object, facet.header_index.name)
        .ok_or_else(|| malformed(format!("no `{}` element", facet.header_index.xml_name)))?;
    let read = |name: &str| fields::text(index, name).ok_or_else(|| malformed(format!("no `{name}`")));
    Ok(HeaderIndex {
        kind: read("IndexKind")?,
        uom: read("Uom")?,
        direction: read("Direction")?,
        datum: identity::reference_uuid(index, "Datum"),
    })
}

/// Refuse a header whose index kind is not the depth its parts carry.
pub(super) fn ensure_depth(facet: &GrowingFacet, header: &HeaderIndex) -> Result<()> {
    // Both kinds this build reads are measured depths; a time kind is refused
    // by the catalogue before this point.
    if header.kind != MEASURED_DEPTH {
        return Err(GrowingError::IndexKindMismatch {
            object: facet.qualified_type().to_string(),
            found: header.kind.clone(),
            expected: MEASURED_DEPTH,
        });
    }
    Ok(())
}

/// Whether the header orders its parts downwards; refused when it orders them
/// not at all.
pub(super) fn is_decreasing(facet: &GrowingFacet, header: &HeaderIndex) -> Result<bool> {
    match header.direction.as_str() {
        INCREASING => Ok(false),
        DECREASING => Ok(true),
        _ => Err(GrowingError::Unordered {
            object: facet.qualified_type().to_string(),
            direction: header.direction.clone(),
        }),
    }
}

/// The uid and index of `part`, refused unless it is of the facet's part type
/// and agrees with `header`.
pub(super) fn check_against(
    facet: &GrowingFacet,
    header: &HeaderIndex,
    part: &dyn Reflect,
) -> Result<(String, PartIndex)> {
    let object = facet.qualified_type().to_string();
    let info = part.type_info();
    let Some(part_type) = facet.part_type(info) else {
        return Err(GrowingError::WrongPartType {
            object,
            expected: facet
                .part_types
                .iter()
                .map(|p| type_label(p.info))
                .collect::<Vec<_>>()
                .join(" or "),
            found: type_label(info),
        });
    };
    let uid = fields::text(part, part_type.uid_field.name).ok_or_else(|| GrowingError::MissingUid {
        object: object.clone(),
    })?;
    let index = read_part_index(facet, part_type, part, Some(uid.as_str()))?;

    if index.uom() != header.uom {
        return Err(GrowingError::UnitMismatch {
            object,
            uid,
            header: header.uom.clone(),
            part: index.uom().to_string(),
        });
    }
    let same_datum = match (header.datum.as_deref(), index.datum()) {
        // No datum on the part: it takes its object's.
        (_, None) => true,
        (Some(header), Some(part)) => header.eq_ignore_ascii_case(part),
        (None, Some(_)) => false,
    };
    if !same_datum {
        return Err(GrowingError::DatumMismatch {
            object,
            uid,
            header: header.datum.clone(),
            part: index.datum().map(str::to_string),
        });
    }
    Ok((uid, index))
}

fn read_part_index(
    facet: &GrowingFacet,
    part_type: &GrowingPartType,
    part: &dyn Reflect,
    uid: Option<&str>,
) -> Result<PartIndex> {
    let invalid = |reason: String| GrowingError::InvalidIndex {
        object: facet.qualified_type().to_string(),
        uid: uid.unwrap_or("(no uid)").to_string(),
        reason,
    };
    let element = part_type.index_field.xml_name;
    let holder = fields::object(part, part_type.index_field.name)
        .ok_or_else(|| invalid(format!("no `{element}` element")))?;
    let finite = |value: Option<f64>, what: &str| match value {
        Some(v) if v.is_finite() => Ok(v),
        Some(v) => Err(invalid(format!("`{what}` is {v}, not a finite number"))),
        None => Err(invalid(format!("no `{what}`"))),
    };
    let datum = identity::reference_uuid(holder, "Datum");

    match facet.index {
        IndexKind::Md => {
            // `eml:MeasuredDepth/MeasuredDepth`, a `LengthMeasureExt`: the value
            // is its text, the unit its `uom` attribute.
            let measure = fields::object(holder, "MeasuredDepth")
                .ok_or_else(|| invalid(format!("no `{element}/MeasuredDepth`")))?;
            let md = finite(text_number(measure), "MeasuredDepth")?;
            let uom = fields::text(measure, "uom")
                .ok_or_else(|| invalid(format!("no `{element}/MeasuredDepth/@uom`")))?;
            Ok(PartIndex::Point { md, uom, datum })
        }
        IndexKind::MdInterval => {
            let min = finite(fields::number(holder, "MdMin"), "MdMin")?;
            let max = finite(fields::number(holder, "MdMax"), "MdMax")?;
            if min > max {
                return Err(invalid(format!("`MdMin` {min} is greater than `MdMax` {max}")));
            }
            let uom = fields::text(holder, "Uom").ok_or_else(|| invalid(format!("no `{element}/Uom`")))?;
            Ok(PartIndex::Interval { min, max, uom, datum })
        }
        // `IndexKind` is non-exhaustive: a kind added later is refused until it is read here.
        other => Err(invalid(format!(
            "the index kind {other:?} is not read by this build"
        ))),
    }
}

/// The number a measure holds as its text content.
fn text_number(measure: &dyn Reflect) -> Option<f64> {
    let field = measure
        .type_info()
        .fields
        .iter()
        .find(|f| f.binding == Binding::Text)?;
    fields::number(measure, field.name)
}
