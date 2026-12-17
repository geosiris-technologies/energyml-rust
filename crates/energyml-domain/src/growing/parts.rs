//! An object split into its header and its parts, and composed back.

use std::collections::HashSet;

use energyml_core::any_xml::AnyXml;
use energyml_core::growing::GrowingFacet;
use energyml_core::reflect::{TypeKind, fields};
use energyml_core::registry::{DynObject, Registry};
use energyml_core::value::{FieldValue, OwnedValue, Reflect, Scalar};

use super::index::{
    HeaderIndex, PartIndex, check_against, ensure_depth, facet_of, is_decreasing, read_header_index,
};
use super::{GrowingError, Result};

/// One part, taken out of its object.
#[non_exhaustive]
pub struct Part {
    /// Its `uid`.
    pub uid: String,
    /// Where it sits.
    pub index: PartIndex,
    /// The part itself, a copy owned by the caller.
    pub body: Box<dyn DynObject>,
}

/// A growing data object taken apart.
#[non_exhaustive]
pub struct Split {
    /// The object without its parts: the same object, its part element empty.
    /// Everything else is kept as it was, the object's own `MdInterval`
    /// included.
    pub header: Box<dyn DynObject>,
    /// The index its header declares.
    pub header_index: HeaderIndex,
    /// Its parts, in document order.
    pub parts: Vec<Part>,
}

/// The header and the parts of a growing data object.
///
/// Every part is checked as [`check_part`](super::check_part) does, and two
/// parts sharing a uid are refused: an object that a store would refuse part by
/// part is refused whole. The parts keep the order of the document.
pub fn split(registry: &Registry, object: &dyn DynObject) -> Result<Split> {
    let reflect = object.as_reflect();
    let facet = facet_of(registry, reflect)?;
    let header_index = read_header_index(facet, reflect)?;
    ensure_depth(facet, &header_index)?;

    let mut seen = HashSet::new();
    let mut parts = Vec::new();
    for item in fields::objects(reflect, facet.parts.name) {
        let (uid, index) = check_against(facet, &header_index, item)?;
        unique(&mut seen, facet, &uid)?;
        let body = copy_part(registry, item)?;
        parts.push(Part { uid, index, body });
    }

    let mut header = object.clone_box();
    header
        .as_reflect_mut()
        .set_field(facet.parts.name, OwnedValue::List(Vec::new()))?;
    Ok(Split {
        header,
        header_index,
        parts,
    })
}

/// The growing data object `header` stands for, holding `parts`.
///
/// The parts are checked as [`check_part`](super::check_part) does, a uid
/// given twice is refused, and so is a header that already holds parts. They
/// are then ordered by their index in the direction the header declares:
/// `increasing` sorts by `(start, end)` upwards, `decreasing` downwards, and a
/// header that declares neither is refused.
///
/// **Ties keep the order they were given in.** Two parts with the same extent
/// are not reordered against each other (a stable sort): which one comes first
/// is the caller's, not a rule this function would invent.
///
/// Nothing else of the header is touched; in particular the object's own
/// `MdInterval`, which the schema asks a store to keep equal to the extent of
/// the parts, is left as given.
pub fn compose(
    registry: &Registry,
    header: &dyn DynObject,
    parts: Vec<Box<dyn DynObject>>,
) -> Result<Box<dyn DynObject>> {
    let reflect = header.as_reflect();
    let facet = facet_of(registry, reflect)?;
    let held = fields::objects(reflect, facet.parts.name).len();
    if held > 0 {
        return Err(GrowingError::HeaderHasParts {
            object: facet.qualified_type().to_string(),
            count: held,
        });
    }
    let header_index = read_header_index(facet, reflect)?;
    ensure_depth(facet, &header_index)?;
    let decreasing = is_decreasing(facet, &header_index)?;

    let mut seen = HashSet::new();
    let mut keyed = Vec::with_capacity(parts.len());
    for part in parts {
        let (uid, index) = check_against(facet, &header_index, part.as_reflect())?;
        unique(&mut seen, facet, &uid)?;
        keyed.push((index.bounds(), part));
    }
    // `sort_by` is stable: equal extents keep the order given.
    keyed.sort_by(|(a, _), (b, _)| {
        let order = a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1));
        if decreasing { order.reverse() } else { order }
    });

    let list = keyed
        .into_iter()
        .map(|(_, part)| OwnedValue::Object(part.into_reflect()))
        .collect();
    let mut object = header.clone_box();
    object
        .as_reflect_mut()
        .set_field(facet.parts.name, OwnedValue::List(list))?;
    Ok(object)
}

fn unique(seen: &mut HashSet<String>, facet: &GrowingFacet, uid: &str) -> Result<()> {
    if seen.insert(uid.to_string()) {
        Ok(())
    } else {
        Err(GrowingError::DuplicateUid {
            object: facet.qualified_type().to_string(),
            uid: uid.to_string(),
        })
    }
}

/// An owned copy of a part held inside its object, built as the registered
/// type of the part so that it can be written on its own.
fn copy_part(registry: &Registry, part: &dyn Reflect) -> Result<Box<dyn DynObject>> {
    let info = part.type_info();
    let entry = registry
        .by_name(info.package, info.version, info.name)
        .ok_or_else(|| {
            energyml_core::Error::UnknownType(format!("{} ({} {})", info.name, info.package, info.version))
        })?;
    let mut copy = (entry.make_default)();
    fill(copy.as_reflect_mut(), part)?;
    Ok(copy)
}

/// Copy every field of `source` into `target`, a fresh object of the same type.
///
/// Through reflection only: the reading and writing doors the JSON codec also
/// uses (`Reflect::field`, `Reflect::set_field`), so no concrete type is named.
fn fill(target: &mut dyn Reflect, source: &dyn Reflect) -> Result<()> {
    for field in source.type_info().fields {
        let Some(value) = source.field(field.name) else {
            continue;
        };
        let owned = owned(value)?;
        if matches!(owned, OwnedValue::Null) {
            // A fresh object leaves an optional field unset already.
            continue;
        }
        target.set_field(field.name, owned)?;
    }
    Ok(())
}

fn owned(value: FieldValue<'_>) -> Result<OwnedValue> {
    Ok(match value {
        FieldValue::Null => OwnedValue::Null,
        FieldValue::Scalar(Scalar::Bool(v)) => OwnedValue::Bool(v),
        FieldValue::Scalar(Scalar::Int(v)) => OwnedValue::Int(v),
        FieldValue::Scalar(Scalar::UInt(v)) => OwnedValue::UInt(v),
        FieldValue::Scalar(Scalar::Double(v)) => OwnedValue::Double(v),
        FieldValue::Scalar(Scalar::Str(v)) => OwnedValue::Str(v.to_string()),
        FieldValue::Object(object) => OwnedValue::Object(copy_object(object)?),
        FieldValue::List(items) => {
            OwnedValue::List(items.into_iter().map(owned).collect::<Result<Vec<_>>>()?)
        }
    })
}

fn copy_object(source: &dyn Reflect) -> Result<Box<dyn Reflect>> {
    // A kept-verbatim subtree has no fields to walk: it is its own value.
    if let Some(subtree) = source.downcast_ref::<AnyXml>() {
        return Ok(Box::new(subtree.clone()));
    }
    let info = source.type_info();
    if info.kind == TypeKind::Enumeration {
        // An enumeration in an object slot has no field to copy and no setter:
        // a fresh one would hold the default value, not this one.
        return Err(GrowingError::Uncopyable {
            type_name: info.name.to_string(),
            reason: "an enumeration held as an object has no reflective setter",
        });
    }
    let mut copy = info.create().ok_or_else(|| GrowingError::Uncopyable {
        type_name: info.name.to_string(),
        reason: "the type cannot be built empty",
    })?;
    fill(copy.as_mut(), source)?;
    Ok(copy)
}
