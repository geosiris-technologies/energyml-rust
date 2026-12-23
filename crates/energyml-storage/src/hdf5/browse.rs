//! What an HDF5 file holds, listed and described ([`ArrayBrowser`]).
//!
//! Everything goes through [`Opened`]: the links of a group are read without being
//! followed, and an object is described only once its path is known to stay in the
//! file. Asking the library about a child **by its name** is already following its
//! link, so the kind of the link is looked at first, and only an ordinary one goes
//! further.
//!
//! # The bounds
//!
//! The names, counts and sizes of a file are what its author wrote. Here a page holds
//! what was asked for, an attribute is measured before it is read
//! ([`ATTRIBUTE_BYTES`], [`ATTRIBUTE_TEXTS`]), and a type is described down to
//! [`TYPE_DEPTH`]. What a bound leaves out is said in the answer.

use std::path::Path;

use hdf5::types::TypeDescriptor;
use hdf5::{LinkType, LocationType};

use super::inside::{Opened, links_in};
use super::{Hdf5Backend, Selection, external, open, order_of, text_of, undecoded, values_of};
use crate::array::{ArrayValues, dataset_key};
use crate::browse::{
    ArrayBrowser, ArrayNode, Attribute, Attributes, Children, ElementType, Layout, Node, NodeKind, count_of,
};
use crate::error::{Error, ExternalDataReason, Result};

/// The most memory one attribute may take to be read: the library reads an attribute
/// whole, whatever part of it is wanted.
const ATTRIBUTE_BYTES: u64 = 16 << 20;

/// The most texts of variable length an attribute may hold to be read. Their length
/// is known only once they are read, and a small file can name one long text many
/// times.
const ATTRIBUTE_TEXTS: u64 = 256;

/// The most bytes of text given back for the attributes of one object, together.
const TEXT_BYTES: usize = 1 << 20;

/// The most attributes described for one object.
const ATTRIBUTES_SHOWN: usize = 1_000;

/// How many types inside one another are described.
const TYPE_DEPTH: usize = 16;

impl ArrayBrowser for Hdf5Backend {
    fn children(&self, file: &Path, group: &str, skip: usize, limit: usize) -> Result<Children> {
        let opened = open(file)?;
        let group = dataset_key(group);
        let links = opened.links(file, &group, skip, limit)?;
        Ok(Children {
            total: links.total,
            skip,
            by_name: links.by_name,
            nodes: links
                .page
                .into_iter()
                .map(|(name, link)| child(&opened, file, &group, name, link))
                .collect(),
        })
    }

    fn describe(&self, file: &Path, path: &str) -> Result<Node> {
        let opened = open(file)?;
        let path = dataset_key(path);
        let (group, name) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
        if name.is_empty() {
            return object(&opened, file, String::new(), path);
        }
        match opened.link(file, group, name)? {
            Some(link) => Ok(child(&opened, file, group, name.to_string(), link)),
            None => Err(Error::ExternalData {
                location: file.display().to_string(),
                reason: ExternalDataReason::PathMissing(path),
            }),
        }
    }

    fn attributes(&self, file: &Path, path: &str, values: usize) -> Result<Attributes> {
        let opened = open(file)?;
        let path = dataset_key(path);
        let fail = |why: hdf5::Error| external(file, &path, ExternalDataReason::Backend(why.to_string()));
        let info = opened.object(file, &path)?;
        let object = opened.file().open_by_token(info.token).map_err(fail)?;
        let names = object.attr_names().map_err(fail)?;
        let mut room = TEXT_BYTES;
        Ok(Attributes {
            total: names.len(),
            shown: names
                .iter()
                .take(ATTRIBUTES_SHOWN)
                .map(|name| attribute(&object, name, values, &mut room, file, &path))
                .collect(),
        })
    }
}

/// A child of a group, from its link. Never an error: what cannot be described is a
/// node that says why.
fn child(opened: &Opened, file: &Path, group: &str, name: String, link: LinkType) -> Node {
    let path = format!("{}/{name}", group.trim_end_matches('/'));
    let bare = |kind: NodeKind| Node {
        name: name.clone(),
        path: path.clone(),
        kind,
        attributes: 0,
        object: None,
    };
    match link {
        LinkType::Soft => bare(NodeKind::SymbolicLink),
        LinkType::External => bare(NodeKind::ExternalLink),
        LinkType::Hard => match unusable(&name) {
            Some(why) => bare(NodeKind::Refused(ExternalDataReason::Backend(why.to_string()))),
            None => object(opened, file, name.clone(), path.clone())
                .unwrap_or_else(|why| bare(NodeKind::Refused(reason_of(why)))),
        },
    }
}

/// Why a child cannot be asked for by its name; `None` for an ordinary one.
///
/// The library takes a name for a path. One that holds a separator, or that was not
/// text, would lead to something else than this child, maybe through a link to
/// another file.
fn unusable(name: &str) -> Option<&'static str> {
    if name.is_empty() || name == "." || name.contains('/') {
        return Some("its name is not one the format allows, and would lead elsewhere");
    }
    name.contains(char::REPLACEMENT_CHARACTER)
        .then_some("its name is not UTF-8, and cannot be asked for")
}

/// The object at a path that no link leads out of. An error when it cannot even be
/// told what it is.
fn object(opened: &Opened, file: &Path, name: String, path: String) -> Result<Node> {
    let info = opened.object(file, &path)?;
    let kind = match info.loc_type {
        LocationType::Group => opened.group_at(file, &path).and_then(|group| {
            let children = links_in(&group)
                .map_err(|why| external(file, &path, ExternalDataReason::Backend(why.to_string())))?;
            Ok(NodeKind::Group { children })
        }),
        LocationType::Dataset => opened
            .dataset(file, &path)
            .and_then(|dataset| array(&dataset, file, &path))
            .map(NodeKind::Array),
        LocationType::NamedDatatype => opened
            .file()
            .open_by_token(info.token)
            .and_then(|object| object.as_datatype())
            .map(|dtype| NodeKind::NamedType(type_of(&dtype).0))
            .map_err(|why| external(file, &path, ExternalDataReason::Backend(why.to_string()))),
        // `TypeMap`, that the binding names from HDF5 1.12 on only.
        #[allow(unreachable_patterns)]
        _ => Err(external(
            file,
            &path,
            ExternalDataReason::Backend("a kind of object this backend does not know".to_string()),
        )),
    };
    Ok(Node {
        name,
        path,
        kind: kind.unwrap_or_else(|why| {
            NodeKind::Refused(match reason_of(why) {
                // Its header was just read: this is damage, not an absence.
                ExternalDataReason::PathMissing(_) => {
                    ExternalDataReason::Backend("something is there and cannot be opened".to_string())
                }
                reason => reason,
            })
        }),
        attributes: info.num_attrs,
        object: Some(format!("{:?}", info.token)),
    })
}

fn reason_of(why: Error) -> ExternalDataReason {
    match why {
        Error::ExternalData { reason, .. } => reason,
        other => ExternalDataReason::Backend(other.to_string()),
    }
}

/// An array from its header. The dataset was judged: asking for its shape opens no
/// other file.
fn array(dataset: &hdf5::Dataset, file: &Path, path: &str) -> Result<ArrayNode> {
    let bad = |why: String| external(file, path, ExternalDataReason::Backend(why));
    let fail = |why: hdf5::Error| bad(why.to_string());
    let space = dataset.space().map_err(fail)?;
    let dtype = dataset.dtype().map_err(fail)?;
    let plist = dataset.create_plist().map_err(fail)?;
    let shape = lengths(&space.shape()).map_err(bad)?;
    let empty = space.is_null();
    let count = match empty {
        true => 0,
        false => count_of(&shape).ok_or_else(|| bad(format!("{shape:?} is more than can be counted")))?,
    };

    let (element, descriptor) = type_of(&dtype);
    let layout = match plist.get_layout().map_err(fail)? {
        hdf5::dataset::Layout::Contiguous => Layout::Contiguous,
        hdf5::dataset::Layout::Chunked => Layout::Chunked,
        hdf5::dataset::Layout::Compact => Layout::Compact,
        hdf5::dataset::Layout::Virtual => Layout::Virtual,
    };
    let chunk = plist.get_chunk().map_err(fail)?;
    let (filters, unavailable) = match filters_of(&plist) {
        Some(filters) => {
            let missing = filters
                .iter()
                .find(|filter| !hdf5::filters::Filter::get_info(filter.id()).decode_enabled);
            let missing = missing.map(|filter| {
                format!(
                    "its values go through `{}`, which this build cannot undo",
                    filter_name(filter)
                )
            });
            (filters.iter().map(filter_name).collect(), missing)
        }
        None => (
            vec!["unknown".to_string()],
            (!plist.all_filters_avail())
                .then(|| "its values go through a filter this build does not have".to_string()),
        ),
    };
    let unreadable = match &descriptor {
        _ if empty => Some("it is declared without any value".to_string()),
        None => Some(format!("it holds {element}")),
        Some(descriptor) => undecoded(descriptor).or(unavailable),
    };

    let mut node = ArrayNode::new(shape, element);
    node.max_shape = space
        .maxdims()
        .into_iter()
        .map(|most| most.map(|most| i64::try_from(most).unwrap_or(i64::MAX)))
        .collect();
    node.count = count;
    node.element_bytes = dtype.size() as u64;
    node.byte_order = order_of(&dtype);
    node.layout = layout;
    node.chunk = chunk.map(|chunk| lengths(&chunk)).transpose().map_err(bad)?;
    node.filters = filters;
    // The library does not answer for a virtual dataset, which stores nothing.
    node.stored_bytes = (layout != Layout::Virtual).then(|| dataset.storage_size());
    node.unreadable = unreadable;
    Ok(node)
}

fn lengths(shape: &[usize]) -> std::result::Result<Vec<i64>, String> {
    shape
        .iter()
        .map(|length| i64::try_from(*length).map_err(|_| format!("an axis of {length} elements")))
        .collect()
}

/// What the values of a dataset go through; `None` when the binding cannot tell.
///
/// The binding has room for 32 parameters per filter and panics past them, which a
/// file is free to hold: caught, so that one array does not stop the listing.
fn filters_of(plist: &hdf5::plist::DatasetCreate) -> Option<Vec<hdf5::filters::Filter>> {
    let read = std::panic::AssertUnwindSafe(|| plist.get_filters());
    std::panic::catch_unwind(read).ok()?.ok()
}

/// A step of the storage, in words. The numbers are those of the registry of HDF5
/// filters.
fn filter_name(filter: &hdf5::filters::Filter) -> String {
    use hdf5::filters::Filter as F;
    match filter {
        F::Deflate(level) => format!("deflate({level})"),
        F::Shuffle => "shuffle".to_string(),
        F::Fletcher32 => "fletcher32".to_string(),
        F::SZip(..) => "szip".to_string(),
        F::NBit => "nbit".to_string(),
        F::ScaleOffset(_) => "scaleoffset".to_string(),
        other => match other.id() {
            32000 => "lzf".to_string(),
            32001 => "blosc".to_string(),
            32004 => "lz4".to_string(),
            32008 => "bitshuffle".to_string(),
            32013 => "zfp".to_string(),
            32015 => "zstd".to_string(),
            id => format!("filter {id}"),
        },
    }
}

/// A type as the trait describes it, and as the binding does when it can.
fn type_of(dtype: &hdf5::Datatype) -> (ElementType, Option<TypeDescriptor>) {
    match dtype.to_descriptor() {
        Ok(descriptor) => (element_of(&descriptor), Some(descriptor)),
        Err(why) => (
            ElementType::Other(format!(
                "a type of {} byte(s) that is not described ({why})",
                dtype.size()
            )),
            None,
        ),
    }
}

/// The type of an element, without anything of the binding.
pub(super) fn element_of(descriptor: &TypeDescriptor) -> ElementType {
    nested(descriptor, TYPE_DEPTH)
}

fn nested(descriptor: &TypeDescriptor, depth: usize) -> ElementType {
    use TypeDescriptor as T;
    let Some(depth) = depth.checked_sub(1) else {
        return ElementType::Other("a type nested too deep to be described".to_string());
    };
    let bits = |bytes: usize| u8::try_from(bytes * 8).unwrap_or(u8::MAX);
    let text = |fixed, utf8| ElementType::Text { fixed, utf8 };
    match descriptor {
        T::Integer(size) => ElementType::Integer {
            bits: bits(*size as usize),
            signed: true,
        },
        T::Unsigned(size) => ElementType::Integer {
            bits: bits(*size as usize),
            signed: false,
        },
        T::Float(size) => ElementType::Float {
            bits: bits(*size as usize),
        },
        T::Boolean => ElementType::Boolean,
        T::FixedAscii(size) => text(Some(*size), false),
        T::FixedUnicode(size) => text(Some(*size), true),
        T::VarLenAscii => text(None, false),
        T::VarLenUnicode => text(None, true),
        T::Enum(of) => ElementType::Enumeration {
            base: Box::new(ElementType::Integer {
                bits: bits(of.size as usize),
                signed: of.signed,
            }),
            names: of
                .members
                .iter()
                .map(|member| text_of(member.name.as_bytes()))
                .collect(),
        },
        T::Compound(of) => ElementType::Compound {
            fields: of
                .fields
                .iter()
                .map(|field| (text_of(field.name.as_bytes()), nested(&field.ty, depth)))
                .collect(),
        },
        T::VarLenArray(of) => ElementType::VariableLength(Box::new(nested(of, depth))),
        T::FixedArray(of, length) => ElementType::FixedArray {
            of: Box::new(nested(of, depth)),
            length: *length,
        },
        // References, and what a later binding adds.
        other => ElementType::Other(other.to_string()),
    }
}

/// One attribute. Never an error, for the same reason as [`child`].
fn attribute(
    object: &hdf5::Location,
    name: &str,
    wanted: usize,
    room: &mut usize,
    file: &Path,
    path: &str,
) -> Attribute {
    // The binding takes a name for UTF-8 without looking.
    let shown = text_of(name.as_bytes());
    let unknown = |why: String| Attribute {
        name: shown.clone(),
        shape: Vec::new(),
        element: ElementType::Other("not known".to_string()),
        count: 0,
        values: Err(why),
    };
    if shown.as_bytes() != name.as_bytes() {
        return unknown("its name is not UTF-8, and cannot be asked for".to_string());
    }
    let header = || -> hdf5::Result<_> {
        let held = object.attr(name)?;
        let (space, dtype) = (held.space()?, held.dtype()?);
        Ok((held, space, dtype))
    };
    let (held, space, dtype) = match header() {
        Ok(header) => header,
        Err(why) => return unknown(why.to_string()),
    };
    let shape = match lengths(&space.shape()) {
        Ok(shape) => shape,
        Err(why) => return unknown(why),
    };
    let count = match space.is_null() {
        true => 0,
        false => count_of(&shape).unwrap_or(u64::MAX),
    };
    let (element, descriptor) = type_of(&dtype);
    let values = match descriptor {
        Some(descriptor) => {
            let location = format!("{path}@{shown}");
            head(&held, &descriptor, count, wanted, room, file, &location)
        }
        None => Err(format!("it holds {element}")),
    };
    Attribute {
        name: shown,
        shape,
        element,
        count,
        values,
    }
}

/// The first values of an attribute, once its size is known to be reasonable.
fn head(
    held: &hdf5::Attribute,
    descriptor: &TypeDescriptor,
    count: u64,
    wanted: usize,
    room: &mut usize,
    file: &Path,
    location: &str,
) -> std::result::Result<ArrayValues, String> {
    if let Some(why) = undecoded(descriptor) {
        return Err(why);
    }
    let of_any_length = matches!(
        descriptor,
        TypeDescriptor::VarLenAscii | TypeDescriptor::VarLenUnicode
    );
    if of_any_length && count > ATTRIBUTE_TEXTS {
        return Err(format!(
            "it holds {count} texts, and an attribute is read up to {ATTRIBUTE_TEXTS}"
        ));
    }
    // A fixed text is read through a room that may be wider than it (`fixed_ascii`),
    // at most this much.
    let each = match descriptor {
        TypeDescriptor::FixedAscii(size) | TypeDescriptor::FixedUnicode(size) => size.max(&4) * 4,
        plain => plain.size(),
    };
    let bytes = count.saturating_mul(each as u64);
    if bytes > ATTRIBUTE_BYTES {
        return Err(format!(
            "it holds {count} values, and an attribute is read up to {} MiB",
            ATTRIBUTE_BYTES >> 20
        ));
    }
    let whole = Selection {
        start: Vec::new(),
        count: Vec::new(),
        whole: true,
    };
    // Fits: `count` is bounded just above.
    let mut values = values_of(held, descriptor, &whole, count as usize, file, location)
        .map_err(|why| reason_of(why).to_string())?;
    cut(&mut values, wanted);
    if let ArrayValues::Text(texts) = &values {
        let taken: usize = texts.iter().map(String::len).sum();
        *room = room.checked_sub(taken).ok_or_else(|| {
            format!(
                "it holds {taken} bytes of text, and the attributes of an object are given up to {} together",
                TEXT_BYTES
            )
        })?;
    }
    Ok(values)
}

/// Keep the first `len` values.
fn cut(values: &mut ArrayValues, len: usize) {
    match values {
        ArrayValues::F64(v) => v.truncate(len),
        ArrayValues::F32(v) => v.truncate(len),
        ArrayValues::I64(v) => v.truncate(len),
        ArrayValues::I32(v) => v.truncate(len),
        ArrayValues::I16(v) => v.truncate(len),
        ArrayValues::I8(v) => v.truncate(len),
        ArrayValues::U64(v) => v.truncate(len),
        ArrayValues::U32(v) => v.truncate(len),
        ArrayValues::U16(v) => v.truncate(len),
        ArrayValues::U8(v) => v.truncate(len),
        ArrayValues::Text(v) => v.truncate(len),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The library takes a name for a path, so a name made by hand could go through a
    /// link to another file.
    #[test]
    fn a_name_that_would_lead_elsewhere_is_not_asked_for() {
        for name in ["", ".", "elsewhere/values", "/values", "caf\u{fffd}"] {
            assert!(unusable(name).is_some(), "`{name}`");
        }
        for name in ["values", "..", "a.b", "points patch 0", "gr\u{e8}s"] {
            assert!(unusable(name).is_none(), "`{name}`");
        }
        // Break it: accept a name with a separator.
    }

    #[test]
    fn a_type_is_described_down_to_a_depth() {
        let mut deep = TypeDescriptor::Boolean;
        for _ in 0..200 {
            deep = TypeDescriptor::VarLenArray(Box::new(deep));
        }
        let mut described = element_of(&deep);
        let mut depth = 0;
        while let ElementType::VariableLength(of) = described {
            described = *of;
            depth += 1;
        }
        assert_eq!(depth, TYPE_DEPTH);
        assert!(matches!(described, ElementType::Other(_)), "{described:?}");
        // Break it: pass `TYPE_DEPTH` down instead of `depth`.
    }
}
