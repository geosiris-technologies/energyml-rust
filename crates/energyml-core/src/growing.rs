//! Which object types are growing data objects, read from the type metadata.
//!
//! ETP 1.2 leaves the list of growing data objects to each ML (ETP 1.2
//! specification, section 11.1.1, p. 226, and section 11.2.2, row 11, p. 240:
//! *"Data objects that are growing data objects are identified in the relevant
//! ML's ETP implementation specification"*). The schemas say it too, and in a
//! form a program can read: from EML 2.3 on, a growing data object derives from
//! `eml:AbstractGrowingObject`, and its parts from `eml:AbstractGrowingObjectPart`
//! (EML 2.3 `Abstract.xsd`). This module reads that inheritance from the
//! [`TypeInfo`] of the registered types, so that a release which adds a growing
//! type, or a whole new ML version, is picked up with no list to edit here.
//!
//! # What is read, and how
//!
//! | Question | Read from |
//! |---|---|
//! | is this type a growing data object | a top-level type whose `base` chain reaches `AbstractGrowingObject`, `AbstractMdGrowingObject` or `AbstractTimeGrowingObject` |
//! | which element holds its parts | the one element field whose type derives from `AbstractGrowingObjectPart` (or one of its abstract subtypes) |
//! | what indexes a part | the abstract part type it derives from: `AbstractMdGrowingPart` gives a point (`Md`, `eml:MeasuredDepth`), `AbstractMdIntervalGrowingPart` an interval (`MdInterval`, `eml:MdInterval`) |
//! | which element holds that index | the one element field of the part whose **type** is the index type, checked against the element name EML declares for it |
//! | which element holds the header index | the one element field of the object typed `eml:GrowingObjectIndex` |
//!
//! The only names written here are the names of the **abstract EML types**
//! (`Abstract.xsd`), which are what the schemas use to say "this grows". No
//! growing object type and no part type is named.
//!
//! # Why the base names are matched as names
//!
//! The generated code links a concrete type to the per-package abstract enum
//! (`witsml21.Trajectory` has `base` = the WITSML 2.1 `AbstractMdGrowingObject`
//! choice), and that enum has no `base` of its own. The chain therefore stops
//! one step below `AbstractGrowingObject`, and the step is recognised by its
//! XML name, in the `eml` package or in the type's own package. A generator
//! that one day links the choices to their EML base needs no change here: the
//! longer chain still meets one of the names.
//!
//! # What is refused, by name
//!
//! A type that derives from a growing base but cannot be resolved - no part
//! field, two candidate part fields, a part indexed by time (no WITSML 2.1 type
//! is), an index element whose type or name is not the one EML declares - is
//! kept as [`UnresolvedGrowing`] with the reason, and asking for it is an error
//! that says so. It is never treated as "not growing", and never resolved by a
//! guess.

use std::collections::HashMap;

use crate::error::{Error, Result};
use crate::reflect::{Binding, FieldInfo, FieldType, TypeInfo};

/// The abstract EML types a growing data object derives from (EML 2.3
/// `Abstract.xsd`).
const GROWING_OBJECT_BASES: &[&str] = &[
    "AbstractGrowingObject",
    "AbstractMdGrowingObject",
    "AbstractTimeGrowingObject",
];

/// The root of every part type (EML 2.3 `Abstract.xsd`).
const PART_ROOT: &str = "AbstractGrowingObjectPart";

/// The type of the header index of every growing data object (EML 2.3
/// `Abstract.xsd`, `AbstractGrowingObject/Index`).
const HEADER_INDEX_TYPE: &str = "GrowingObjectIndex";

/// One abstract part type of EML 2.3 `Abstract.xsd`, the element it adds and
/// the type of that element.
struct PartBase {
    /// The abstract part type.
    name: &'static str,
    /// What this build reads it as; `None` for a kind it does not read yet.
    index: Option<IndexKind>,
    /// The element the abstract type declares.
    element: &'static str,
    /// The type of that element.
    element_type: &'static str,
}

/// Every abstract part type EML 2.3 defines, with its index.
///
/// `TimeStamp` is a string type, so the time point is listed for its name only:
/// it is refused before its type is looked at.
const PART_BASES: &[PartBase] = &[
    PartBase {
        name: "AbstractMdGrowingPart",
        index: Some(IndexKind::Md),
        element: "Md",
        element_type: "MeasuredDepth",
    },
    PartBase {
        name: "AbstractMdIntervalGrowingPart",
        index: Some(IndexKind::MdInterval),
        element: "MdInterval",
        element_type: "MdInterval",
    },
    PartBase {
        name: "AbstractTimeGrowingPart",
        index: None,
        element: "Time",
        element_type: "TimeStamp",
    },
    PartBase {
        name: "AbstractTimeIntervalGrowingPart",
        index: None,
        element: "TimeInterval",
        element_type: "DateTimeInterval",
    },
];

/// How the parts of a growing data object are indexed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum IndexKind {
    /// One measured depth per part: `eml:AbstractMdGrowingPart/Md`, an
    /// `eml:MeasuredDepth` (a `TrajectoryStation` in WITSML 2.1).
    Md,
    /// A measured-depth interval per part: `eml:AbstractMdIntervalGrowingPart/MdInterval`,
    /// an `eml:MdInterval` with `MdMin`, `MdMax`, `Uom` and `Datum`.
    MdInterval,
}

impl IndexKind {
    /// Whether a part covers an interval rather than a point.
    pub fn is_interval(self) -> bool {
        self == IndexKind::MdInterval
    }

    /// The abstract EML part type that defines this kind.
    pub fn abstract_part(self) -> &'static str {
        self.base().map(|b| b.name).unwrap_or_default()
    }

    /// The element of the part that holds the index, as EML declares it.
    pub fn element(self) -> &'static str {
        self.base().map(|b| b.element).unwrap_or_default()
    }

    /// The EML type of that element.
    pub fn element_type(self) -> &'static str {
        self.base().map(|b| b.element_type).unwrap_or_default()
    }

    fn base(self) -> Option<&'static PartBase> {
        PART_BASES.iter().find(|b| b.index == Some(self))
    }
}

/// One concrete part type a growing data object accepts.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct GrowingPartType {
    /// The part type.
    pub info: &'static TypeInfo,
    /// The field of the part that holds its index (`Md` or `MdInterval`).
    pub index_field: &'static FieldInfo,
    /// The `uid` attribute every part carries (`eml:AbstractGrowingObjectPart/@uid`).
    pub uid_field: &'static FieldInfo,
}

/// What makes a type a growing data object: where its parts are, what they are
/// and how they are indexed.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GrowingFacet {
    /// The growing data object type.
    pub object: &'static TypeInfo,
    /// The field of the object that holds its header index
    /// (`eml:AbstractGrowingObject/Index`, an `eml:GrowingObjectIndex`).
    pub header_index: &'static FieldInfo,
    /// The field of the object that holds its parts.
    pub parts: &'static FieldInfo,
    /// The type that field declares.
    pub part: &'static TypeInfo,
    /// Every concrete type the field accepts: one in WITSML 2.1.
    pub part_types: Vec<GrowingPartType>,
    /// How the parts are indexed.
    pub index: IndexKind,
}

impl GrowingFacet {
    /// The qualified type of the object, `witsml21.Trajectory`.
    pub fn qualified_type(&self) -> &'static str {
        self.object.qualified_type.unwrap_or(self.object.name)
    }

    /// The ML package of the object, `witsml`.
    pub fn package(&self) -> &'static str {
        self.object.package
    }

    /// The ML version of the object, `2.1`.
    pub fn version(&self) -> &'static str {
        self.object.version
    }

    /// The XML name of the element that holds the parts, `TrajectoryStation`.
    pub fn parts_element(&self) -> &'static str {
        self.parts.xml_name
    }

    /// The accepted part type `info` is, if it is one.
    pub fn part_type(&self, info: &TypeInfo) -> Option<&GrowingPartType> {
        self.part_types.iter().find(|p| same_type(p.info, info))
    }
}

/// A type that derives from a growing base and could not be resolved.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct UnresolvedGrowing {
    /// The type.
    pub object: &'static TypeInfo,
    /// Why it could not be resolved.
    pub reason: String,
}

type TypeKey = (&'static str, &'static str, &'static str);

fn key(info: &TypeInfo) -> TypeKey {
    (info.package, info.version, info.name)
}

#[derive(Clone, Copy, Debug)]
enum Slot {
    Facet(usize),
    Unresolved(usize),
}

/// Every growing data object type among a set of types.
///
/// Built from the registered types by [`Registry::growing_catalogue`], once,
/// and read through [`Registry::growing`].
///
/// [`Registry::growing_catalogue`]: crate::registry::Registry::growing_catalogue
/// [`Registry::growing`]: crate::registry::Registry::growing
#[derive(Debug, Default)]
pub struct GrowingCatalogue {
    facets: Vec<GrowingFacet>,
    unresolved: Vec<UnresolvedGrowing>,
    by_object: HashMap<TypeKey, Slot>,
    by_part: HashMap<TypeKey, (usize, usize)>,
}

impl GrowingCatalogue {
    /// The growing data objects among `types`; types that are not top-level are
    /// ignored.
    pub fn from_types<I: IntoIterator<Item = &'static TypeInfo>>(types: I) -> Self {
        let mut catalogue = Self::default();
        for info in types {
            if !info.is_top_level || !derives_from_growing_object(info) {
                continue;
            }
            let at = key(info);
            if catalogue.by_object.contains_key(&at) {
                continue;
            }
            match resolve(info) {
                Ok(facet) => {
                    let index = catalogue.facets.len();
                    for (position, part) in facet.part_types.iter().enumerate() {
                        catalogue
                            .by_part
                            .entry(key(part.info))
                            .or_insert((index, position));
                    }
                    catalogue.by_object.insert(at, Slot::Facet(index));
                    catalogue.facets.push(facet);
                }
                Err(reason) => {
                    let index = catalogue.unresolved.len();
                    catalogue.by_object.insert(at, Slot::Unresolved(index));
                    catalogue
                        .unresolved
                        .push(UnresolvedGrowing { object: info, reason });
                }
            }
        }
        catalogue
    }

    /// Every resolved growing data object type, in the order met.
    pub fn facets(&self) -> &[GrowingFacet] {
        &self.facets
    }

    /// Every type that derives from a growing base and could not be resolved.
    pub fn unresolved(&self) -> &[UnresolvedGrowing] {
        &self.unresolved
    }

    /// The qualified type of every resolved growing data object type.
    pub fn qualified_types(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.facets.iter().map(GrowingFacet::qualified_type)
    }

    /// What makes `info` a growing data object.
    ///
    /// `Ok(None)`: it is not one. An error: it derives from a growing base and
    /// this build cannot resolve it (the reason is in the message).
    pub fn of(&self, info: &TypeInfo) -> Result<Option<&GrowingFacet>> {
        match self.by_object.get(&key(info)) {
            None => Ok(None),
            Some(Slot::Facet(index)) => Ok(Some(&self.facets[*index])),
            Some(Slot::Unresolved(index)) => {
                let unresolved = &self.unresolved[*index];
                Err(Error::Other(format!(
                    "`{}` is a growing data object this build does not handle: {}",
                    unresolved.object.qualified_type.unwrap_or(unresolved.object.name),
                    unresolved.reason
                )))
            }
        }
    }

    /// The growing data object type a part type belongs to, and how it is read;
    /// `None` when `info` is the part type of no resolved growing data object.
    pub fn part(&self, info: &TypeInfo) -> Option<(&GrowingFacet, &GrowingPartType)> {
        let (facet, position) = self.by_part.get(&key(info))?;
        let facet = &self.facets[*facet];
        Some((facet, &facet.part_types[*position]))
    }
}

/// Whether two descriptions are the same type: one static, or the same
/// package, version and name.
fn same_type(a: &TypeInfo, b: &TypeInfo) -> bool {
    std::ptr::eq(a, b) || (a.package == b.package && a.version == b.version && a.name == b.name)
}

/// The type and its bases, nearest first. Bounded, and a type met twice stops
/// the walk: a cycle in generated metadata must not hang a lookup.
fn lineage(info: &'static TypeInfo) -> Vec<&'static TypeInfo> {
    let mut out = vec![info];
    let mut next = info.base;
    while let Some(base) = next {
        let base = base();
        if out.len() >= 64 || out.iter().any(|known| std::ptr::eq(*known, base)) {
            break;
        }
        out.push(base);
        next = base.base;
    }
    out
}

/// Whether `ancestor` is one of the abstract types `names`, declared in `eml`
/// or in the package of the type being resolved.
fn is_named_base(ancestor: &TypeInfo, package: &str, names: &[&str]) -> bool {
    names.contains(&ancestor.xml_name) && (ancestor.package == "eml" || ancestor.package == package)
}

fn derives_from_growing_object(info: &'static TypeInfo) -> bool {
    lineage(info)
        .iter()
        .skip(1)
        .any(|ancestor| is_named_base(ancestor, info.package, GROWING_OBJECT_BASES))
}

fn is_part_base(ancestor: &TypeInfo, package: &str) -> bool {
    is_named_base(ancestor, package, &[PART_ROOT])
        || PART_BASES
            .iter()
            .any(|b| is_named_base(ancestor, package, &[b.name]))
}

fn describe(info: &TypeInfo) -> String {
    format!(
        "`{}` ({} {})",
        info.qualified_type.unwrap_or(info.name),
        info.package,
        info.version
    )
}

/// Whether `field` is an element holding an object of the EML type `xml_name`.
fn holds_eml_type(field: &FieldInfo, xml_name: &str) -> bool {
    field.binding == Binding::Element
        && matches!(field.ty, FieldType::Object(_))
        && field
            .ty
            .type_info()
            .is_some_and(|ty| ty.xml_name == xml_name && ty.package == "eml")
}

/// The one field in `found`, or why there is not exactly one.
fn exactly_one(
    found: Vec<&'static FieldInfo>,
    what: &str,
    owner: &TypeInfo,
) -> std::result::Result<&'static FieldInfo, String> {
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("{} has no {what}", describe(owner))),
        many => Err(format!(
            "{} has {} candidate {what}s ({}): choosing one would be a guess",
            describe(owner),
            many.len(),
            many.iter().map(|f| f.xml_name).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The concrete types `field` accepts, when it holds growing parts.
fn part_candidates(field: &'static FieldInfo, package: &str) -> Option<Vec<&'static TypeInfo>> {
    if field.binding != Binding::Element {
        return None;
    }
    let declared = match field.ty {
        FieldType::Object(info) => info(),
        _ => return None,
    };
    let reaches = |info: &'static TypeInfo| lineage(info).iter().any(|a| is_part_base(a, package));
    let concrete = field.accepted_types();
    (reaches(declared) || concrete.iter().copied().any(&reaches)).then_some(concrete)
}

/// How a concrete part type is indexed, from the abstract EML part it derives
/// from, and where the index is, from the type of its fields.
fn resolve_part(part: &'static TypeInfo) -> std::result::Result<(IndexKind, GrowingPartType), String> {
    let base = lineage(part)
        .into_iter()
        .find_map(|ancestor| PART_BASES.iter().find(|b| is_named_base(ancestor, part.package, &[b.name])))
        .ok_or_else(|| {
            format!(
                "the part type {} derives from none of the abstract part types EML declares an index for ({})",
                describe(part),
                PART_BASES.iter().map(|b| b.name).collect::<Vec<_>>().join(", ")
            )
        })?;
    let kind = base.index.ok_or_else(|| {
        format!(
            "the part type {} is indexed by `{}` ({}), an index kind this build does not read yet",
            describe(part),
            base.element,
            base.name
        )
    })?;
    let index_field = exactly_one(
        part.fields
            .iter()
            .filter(|f| holds_eml_type(f, base.element_type))
            .collect(),
        &format!("`eml:{}` element", base.element_type),
        part,
    )?;
    if index_field.xml_name != base.element {
        return Err(format!(
            "the `eml:{}` element of {} is `{}`, where `{}` declares `{}`",
            base.element_type,
            describe(part),
            index_field.xml_name,
            base.name,
            base.element
        ));
    }
    let uid_field = part
        .fields
        .iter()
        .find(|f| f.binding == Binding::Attribute && f.xml_name == "uid")
        .ok_or_else(|| format!("the part type {} has no `uid` attribute", describe(part)))?;
    Ok((
        kind,
        GrowingPartType {
            info: part,
            index_field,
            uid_field,
        },
    ))
}

fn resolve(object: &'static TypeInfo) -> std::result::Result<GrowingFacet, String> {
    let header_index = exactly_one(
        object
            .fields
            .iter()
            .filter(|f| holds_eml_type(f, HEADER_INDEX_TYPE))
            .collect(),
        &format!("`eml:{HEADER_INDEX_TYPE}` element"),
        object,
    )?;

    let mut candidates: Vec<(&'static FieldInfo, Vec<&'static TypeInfo>)> = object
        .fields
        .iter()
        .filter_map(|f| part_candidates(f, object.package).map(|types| (f, types)))
        .collect();
    let parts = exactly_one(
        candidates.iter().map(|(f, _)| *f).collect(),
        "growing part element",
        object,
    )?;
    let concrete = candidates.pop().map(|(_, types)| types).unwrap_or_default();
    if !parts.occurs.is_collection() {
        return Err(format!(
            "the part element `{}` of {} holds at most one part",
            parts.xml_name,
            describe(object)
        ));
    }
    let part = parts.ty.type_info().ok_or_else(|| {
        format!(
            "the part element `{}` of {} has no type",
            parts.xml_name,
            describe(object)
        )
    })?;
    if concrete.is_empty() {
        return Err(format!(
            "the part element `{}` of {} accepts no concrete type",
            parts.xml_name,
            describe(object)
        ));
    }

    let mut index = None;
    let mut part_types = Vec::with_capacity(concrete.len());
    for info in concrete {
        let (kind, part_type) = resolve_part(info)?;
        if let Some(seen) = index
            && seen != kind
        {
            return Err(format!(
                "the part element `{}` of {} accepts parts indexed by {seen:?} and by {kind:?}",
                parts.xml_name,
                describe(object)
            ));
        }
        index = Some(kind);
        part_types.push(part_type);
    }
    let index = index.ok_or_else(|| format!("{} has no part type", describe(object)))?;

    Ok(GrowingFacet {
        object,
        header_index,
        parts,
        part,
        part_types,
        index,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The accessors of [`IndexKind`] read the one table of EML abstract part
    /// types (EML 2.3 `Abstract.xsd`, `AbstractMdGrowingPart` declares `Md` of
    /// type `eml:MeasuredDepth`, `AbstractMdIntervalGrowingPart` declares
    /// `MdInterval` of type `eml:MdInterval`).
    ///
    /// Break it: swap the `element` of the two rows of `PART_BASES`.
    #[test]
    fn each_index_kind_reads_its_row_of_the_eml_table() {
        assert_eq!(IndexKind::Md.abstract_part(), "AbstractMdGrowingPart");
        assert_eq!(IndexKind::Md.element(), "Md");
        assert_eq!(IndexKind::Md.element_type(), "MeasuredDepth");
        assert_eq!(
            IndexKind::MdInterval.abstract_part(),
            "AbstractMdIntervalGrowingPart"
        );
        assert_eq!(IndexKind::MdInterval.element(), "MdInterval");
        assert_eq!(IndexKind::MdInterval.element_type(), "MdInterval");
        assert!(IndexKind::MdInterval.is_interval());
        assert!(!IndexKind::Md.is_interval());
    }
}
