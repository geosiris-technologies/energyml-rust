//! What a data file really holds: its groups, its arrays, their attributes.
//!
//! A package lists what its objects point at. The file may hold more, and only the
//! file can say so. [`DataFile`] is the door: **one file, chosen by the caller, and
//! no other**. Nothing here searches the folder of a package, records a departure or
//! remembers where an array was found; a path that is not in this file is refused,
//! whatever a file beside it holds ([ADR 0060]).
//!
//! ```no_run
//! use energyml_storage::Backends;
//!
//! let backends = Backends::compiled_in();
//! let file = backends.data_file("model.h5")?;
//! for node in file.children("/", 0, 100)?.nodes {
//!     println!("{} ({})", node.path, node.kind.name());
//! }
//! # Ok::<(), energyml_storage::Error>(())
//! ```
//!
//! # Nothing is skipped
//!
//! Every child of a group is in the answer. A link that is not followed, an object
//! that cannot be read and a type that is not decoded are nodes like the others,
//! with their reason: a listing that dropped them would look complete.
//!
//! # A backend that reads may not list
//!
//! Listing is a trait of its own, [`ArrayBrowser`], that an [`ArrayBackend`] offers
//! through [`ArrayBackend::browser`]. One that does not is refused by name, and a
//! build without any backend answers
//! [`FeatureNotEnabled`][ExternalDataReason::FeatureNotEnabled]: never an empty list.
//!
//! # The file is not trusted
//!
//! A group may hold a million children, itself, or a chain of groups without end.
//! Children come by pages, a walk has a depth and a number of nodes
//! ([`WalkLimits`]) and enters a group once, and a read has a number of values.
//! What a bound cut is always said.
//!
//! [ADR 0060]: https://github.com/geosiris-technologies/energyml-rust/blob/main/docs/adr/0060-the-contents-of-a-data-file.md

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::array::{ArrayData, ArrayValues, ByteOrder};
use crate::backend::ArrayBackend;
use crate::error::{Error, ExternalDataReason, Result};
use crate::window::{WindowLimits, settled};

/// The most children one page of [`DataFile::children`] gives.
pub const CHILDREN_AT_ONCE: usize = 10_000;

/// How many children a walk asks for at a time.
const WALK_PAGE: usize = 1_000;

/// Lists what a data file holds. See [`ArrayBackend::browser`].
///
/// Three rules bind an implementation. It never follows a link to another file, nor
/// opens one (ADR-0058). It answers every child, readable or not. And it reads no
/// value but those of the attributes it is asked for.
pub trait ArrayBrowser: Send + Sync {
    /// `limit` children of a group, from the `skip`-th on.
    ///
    /// The order is the same from one call to the next while the file does not
    /// change.
    fn children(&self, file: &Path, group: &str, skip: usize, limit: usize) -> Result<Children>;

    /// What is at this path; an error when nothing is.
    fn describe(&self, file: &Path, path: &str) -> Result<Node>;

    /// The attributes of the object at this path, each with its first `values`
    /// values.
    fn attributes(&self, file: &Path, path: &str, values: usize) -> Result<Attributes>;
}

/// A page of the children of a group.
#[derive(Debug, Clone, PartialEq)]
pub struct Children {
    /// How many children the group has, in this page or not.
    pub total: usize,
    /// How many children come before this page.
    pub skip: usize,
    /// Whether the children come by name. A backend may keep the order of the file
    /// for a group too large to sort.
    pub by_name: bool,
    /// The page. Shorter than what was asked at the end of the group, and never
    /// longer than [`CHILDREN_AT_ONCE`].
    pub nodes: Vec<Node>,
}

/// One thing a data file holds, at one path.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Its name in its group; empty for the root.
    pub name: String,
    /// Its path in the file, spelled as [`dataset_key`][crate::array::dataset_key]
    /// spells it.
    pub path: String,
    /// What it is.
    pub kind: NodeKind,
    /// How many attributes it has. 0 for a link, whose target is not looked at.
    pub attributes: usize,
    /// Which object of the file this is, when the backend can tell. Two nodes of one
    /// file with the same mark are one object at two paths. Opaque, and good only
    /// while the file does not change.
    pub object: Option<String>,
}

/// What a [`Node`] is.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum NodeKind {
    /// A group, and how many children it has.
    Group {
        /// Links included.
        children: usize,
    },
    /// An array.
    Array(ArrayNode),
    /// A link to a path of this file. Its target is not told: the path of the link
    /// itself can be listed or read, and answers if it stays in the file.
    SymbolicLink,
    /// A link that leads to **another file**. It is not followed, and nothing here
    /// says whether that file exists (ADR-0058).
    ExternalLink,
    /// A type the file names, for its arrays to share.
    NamedType(ElementType),
    /// Something is there and cannot be described, for this reason.
    Refused(ExternalDataReason),
}

impl NodeKind {
    /// The kind in one or two words, the same on every face.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Group { .. } => "group",
            Self::Array(_) => "array",
            Self::SymbolicLink => "symbolic link",
            Self::ExternalLink => "external link",
            Self::NamedType(_) => "named type",
            Self::Refused(_) => "refused",
        }
    }
}

/// An array, described without reading its values.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ArrayNode {
    /// How many elements along each axis. Empty for a single value.
    pub shape: Vec<i64>,
    /// How far each axis may grow; `None` for one without limit.
    pub max_shape: Vec<Option<i64>>,
    /// How many elements in all. 0 for an array declared without any value, whose
    /// shape is empty too.
    pub count: u64,
    /// The type of an element.
    pub element: ElementType,
    /// The size of an element in the file, in bytes; of the reference, for a text or
    /// a list of variable length.
    pub element_bytes: u64,
    /// Which end of a number comes first, when it is known and means something.
    pub byte_order: Option<ByteOrder>,
    /// How the values are laid out.
    pub layout: Layout,
    /// The block the values are stored and read by. One value read from a compressed
    /// array costs its whole block.
    pub chunk: Option<Vec<i64>>,
    /// What each block goes through, in order: `shuffle`, `deflate(4)`.
    pub filters: Vec<String>,
    /// How many bytes the values take in the file; `None` when it is not known.
    pub stored_bytes: Option<u64>,
    /// Why this build does not read the values; `None` when it does.
    pub unreadable: Option<String>,
}

impl ArrayNode {
    /// An array of which only the shape and the type are known, every axis fixed.
    pub fn new(shape: Vec<i64>, element: ElementType) -> Self {
        Self {
            max_shape: shape.iter().copied().map(Some).collect(),
            count: count_of(&shape).unwrap_or(u64::MAX),
            shape,
            element,
            element_bytes: 0,
            byte_order: None,
            layout: Layout::Unknown,
            chunk: None,
            filters: Vec::new(),
            stored_bytes: None,
            unreadable: None,
        }
    }
}

/// How the values of an array are laid out in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Layout {
    /// In one run.
    Contiguous,
    /// By blocks ([`ArrayNode::chunk`]).
    Chunked,
    /// In the description of the array itself.
    Compact,
    /// Nowhere: assembled from other arrays of the file.
    Virtual,
    /// Not told by the backend.
    Unknown,
}

impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Contiguous => "contiguous",
            Self::Chunked => "chunked",
            Self::Compact => "compact",
            Self::Virtual => "virtual",
            Self::Unknown => "unknown",
        })
    }
}

/// The type of an element, described whether or not this build reads it.
///
/// Displayed as [`ArrayMetadata`][crate::array::ArrayMetadata] names it for the types
/// that are read (`double`, `int32`, `string`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ElementType {
    /// An integer.
    Integer {
        /// Its width.
        bits: u8,
        /// Whether it can be negative.
        signed: bool,
    },
    /// A floating-point number.
    Float {
        /// Its width.
        bits: u8,
    },
    /// True or false.
    Boolean,
    /// A text.
    Text {
        /// Its room in bytes; `None` for a text of any length.
        fixed: Option<usize>,
        /// Whether it is declared UTF-8 rather than ASCII.
        utf8: bool,
    },
    /// One name out of a list, stored as an integer.
    Enumeration {
        /// The integer.
        base: Box<ElementType>,
        /// The names, in the order of the file.
        names: Vec<String>,
    },
    /// Several named fields.
    Compound {
        /// Each field and its type, in order.
        fields: Vec<(String, ElementType)>,
    },
    /// A list of any length.
    VariableLength(Box<ElementType>),
    /// A list of one length, the same for every element.
    FixedArray {
        /// The type of its items.
        of: Box<ElementType>,
        /// How many there are.
        length: usize,
    },
    /// Anything else, in words.
    Other(String),
}

impl ElementType {
    /// The type without the detail of what it is made of: a type may nest types, and
    /// spelling them all out has no bound.
    fn brief(&self) -> String {
        match self {
            Self::Integer { bits, signed: true } => format!("int{bits}"),
            Self::Integer { bits, .. } => format!("uint{bits}"),
            Self::Float { bits: 64 } => "double".to_string(),
            Self::Float { bits: 32 } => "float".to_string(),
            Self::Float { bits } => format!("float{bits}"),
            Self::Boolean => "bool".to_string(),
            Self::Text { .. } => "string".to_string(),
            Self::Enumeration { names, .. } => format!("enumeration of {}", names.len()),
            Self::Compound { fields } => format!("compound of {}", fields.len()),
            Self::VariableLength(_) => "list".to_string(),
            Self::FixedArray { length, .. } => format!("list of {length}"),
            Self::Other(said) => said.clone(),
        }
    }
}

impl fmt::Display for ElementType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// How many names or fields are spelled out.
        const SPELLED: usize = 8;
        let listed = |parts: Vec<String>, of: usize| {
            let more = of - parts.len();
            let end = if more > 0 {
                format!(", and {more} more")
            } else {
                String::new()
            };
            format!("({}{end})", parts.join(", "))
        };
        match self {
            Self::Enumeration { base, names } => {
                let parts = names.iter().take(SPELLED).cloned().collect();
                write!(
                    f,
                    "enumeration on {} {}",
                    base.brief(),
                    listed(parts, names.len())
                )
            }
            Self::Compound { fields } => {
                let parts = fields.iter().take(SPELLED);
                let parts = parts.map(|(name, of)| format!("{name}: {}", of.brief()));
                write!(f, "compound {}", listed(parts.collect(), fields.len()))
            }
            Self::VariableLength(of) => write!(f, "list of any length of {}", of.brief()),
            Self::FixedArray { of, length } => write!(f, "list of {length} {}", of.brief()),
            plain => f.write_str(&plain.brief()),
        }
    }
}

/// The attributes of an object.
#[derive(Debug, Clone, PartialEq)]
pub struct Attributes {
    /// How many it has.
    pub total: usize,
    /// The attributes, by name. Fewer than `total` when there are too many to give.
    pub shown: Vec<Attribute>,
}

/// One attribute, with its first values.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    /// Its name.
    pub name: String,
    /// How many elements along each axis. Empty for a single value.
    pub shape: Vec<i64>,
    /// The type of an element.
    pub element: ElementType,
    /// How many elements in all.
    pub count: u64,
    /// The first values, at most as many as were asked for: the attribute holds
    /// `count` of them. Or why they are not read.
    pub values: std::result::Result<ArrayValues, String>,
}

/// One data file, read by its own paths. Got from
/// [`Backends::data_file`][crate::Backends::data_file] or
/// [`EpcStore::data_file`][crate::EpcStore::data_file].
pub struct DataFile<'a> {
    backend: &'a dyn ArrayBackend,
    path: PathBuf,
}

impl fmt::Debug for DataFile<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataFile")
            .field("backend", &self.backend.name())
            .field("path", &self.path)
            .finish()
    }
}

impl<'a> DataFile<'a> {
    pub(crate) fn new(backend: &'a dyn ArrayBackend, path: PathBuf) -> Self {
        Self { backend, path }
    }

    /// Where the file is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn browser(&self) -> Result<&dyn ArrayBrowser> {
        self.backend.browser().ok_or_else(|| Error::ExternalData {
            location: self.path.display().to_string(),
            reason: ExternalDataReason::Backend(format!(
                "the `{}` backend reads arrays but cannot list a file",
                self.backend.name()
            )),
        })
    }

    /// What is at this path.
    pub fn describe(&self, path: &str) -> Result<Node> {
        self.browser()?.describe(&self.path, path)
    }

    /// The children of a group, from the `skip`-th on: `limit` of them, and never
    /// more than [`CHILDREN_AT_ONCE`]. [`Children::total`] says how many there are.
    pub fn children(&self, group: &str, skip: usize, limit: usize) -> Result<Children> {
        self.browser()?
            .children(&self.path, group, skip, limit.min(CHILDREN_AT_ONCE))
    }

    /// The attributes of the object at this path, each with its first `values`
    /// values.
    pub fn attributes(&self, path: &str, values: usize) -> Result<Attributes> {
        self.browser()?.attributes(&self.path, path, values)
    }

    /// A window of an array **of this file**: `count` elements from `start`, one
    /// figure per axis. Empty bounds are the whole array.
    ///
    /// Refused before anything is read: a path that is not in this file; bounds whose
    /// number is not that of the axes, or that leave the array
    /// ([`Error::OutOfBounds`]); more values than `limits` allows
    /// ([`Error::TooLarge`]). Unlike [`read_window`][crate::window::read_window],
    /// nothing is clipped.
    pub fn read(&self, path: &str, start: &[i64], count: &[i64], limits: &WindowLimits) -> Result<ArrayData> {
        let location = format!("{}:{path}", self.path.display());
        let whole = self.backend.metadata(&self.path, path)?;
        let (start, count) = settled(&location, &whole.dimensions, start, count)?;
        let wanted = count_of(&count)
            .and_then(|wanted| usize::try_from(wanted).ok())
            .filter(|wanted| *wanted <= limits.max_elements);
        let Some(wanted) = wanted else {
            return Err(Error::TooLarge {
                location,
                reason: format!(
                    "a window of {count:?} holds more than the {} value(s) of the bound: ask for a smaller one",
                    limits.max_elements
                ),
            });
        };
        let data = self.backend.read(&self.path, path, &start, &count)?;
        if data.values.len() != wanted {
            return Err(Error::ExternalData {
                location,
                reason: ExternalDataReason::ShapeDisagrees {
                    promised: i64::try_from(wanted).unwrap_or(i64::MAX),
                    held: data.values.len(),
                },
            });
        }
        Ok(data)
    }

    /// Everything under a group, a group before what it holds.
    ///
    /// `visit` receives the depth of the node (1 for a child of `group`), the node,
    /// and what the walk does with it; it answers whether to go on. Links are nodes,
    /// and are not entered. A group is entered **once**, by the first path that leads
    /// to it: hard links may go round in circles.
    ///
    /// Nothing is kept but the pages being read and the marks of the groups entered,
    /// so that a file of any size is walked. An error is about `group` itself, or
    /// about a file that changed on the way.
    pub fn walk(
        &self,
        group: &str,
        limits: &WalkLimits,
        visit: &mut dyn FnMut(usize, &Node, &Inside) -> bool,
    ) -> Result<Walked> {
        let mut walked = Walked::default();
        let mut entered: HashSet<String> = self.describe(group)?.object.into_iter().collect();
        let mut open = vec![self.page(group.to_string(), 0)?];
        loop {
            let depth = open.len();
            let Some(level) = open.last_mut() else {
                return Ok(walked);
            };
            let Some(node) = level.nodes.next() else {
                match level.next < level.total {
                    true => *level = self.page(std::mem::take(&mut level.group), level.next)?,
                    false => drop(open.pop()),
                }
                continue;
            };
            if walked.nodes == limits.nodes {
                walked.stopped = Some(Stopped::Nodes(limits.nodes));
                return Ok(walked);
            }
            walked.nodes += 1;

            let mut below = None;
            let inside = match (&node.kind, &node.object) {
                (NodeKind::Group { .. }, Some(object)) if entered.contains(object) => Inside::Seen,
                (NodeKind::Group { .. }, _) if depth >= limits.depth => Inside::TooDeep,
                (NodeKind::Group { .. }, object) => match self.page(node.path.clone(), 0) {
                    Ok(page) => {
                        entered.extend(object.clone());
                        below = Some(page);
                        Inside::Entered
                    }
                    Err(why) => Inside::Refused(why.to_string()),
                },
                _ => Inside::Nothing,
            };
            if matches!(inside, Inside::TooDeep | Inside::Refused(_)) {
                walked.not_entered += 1;
            }
            if !visit(depth, &node, &inside) {
                walked.stopped = Some(Stopped::Caller);
                return Ok(walked);
            }
            open.extend(below);
        }
    }

    /// The page of a group a walk reads, from the `skip`-th child on.
    fn page(&self, group: String, skip: usize) -> Result<Level> {
        let page = self.children(&group, skip, WALK_PAGE)?;
        Ok(Level {
            group,
            next: skip.saturating_add(page.nodes.len()),
            // An empty page is the end, whatever the group says it holds.
            total: if page.nodes.is_empty() { 0 } else { page.total },
            nodes: page.nodes.into_iter(),
        })
    }
}

/// A group a walk is in.
struct Level {
    group: String,
    /// Where its next page starts.
    next: usize,
    total: usize,
    nodes: std::vec::IntoIter<Node>,
}

/// How far a walk goes. See [`DataFile::walk`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct WalkLimits {
    /// How many groups deep: 1 lists the children of the group and enters none.
    pub depth: usize,
    /// How many nodes in all.
    pub nodes: usize,
}

impl WalkLimits {
    /// These bounds.
    pub fn new(depth: usize, nodes: usize) -> Self {
        Self { depth, nodes }
    }
}

impl Default for WalkLimits {
    /// 64 groups deep and a million nodes.
    fn default() -> Self {
        Self::new(64, 1_000_000)
    }
}

/// What a walk does with a node it met.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inside {
    /// Not a group: there is nothing to enter.
    Nothing,
    /// A group whose children come next.
    Entered,
    /// A group already entered by another path; its children were given there.
    Seen,
    /// A group deeper than [`WalkLimits::depth`]: not entered.
    TooDeep,
    /// A group that could not be listed, and why.
    Refused(String),
}

/// How a walk ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Walked {
    /// How many nodes were given.
    pub nodes: usize,
    /// How many groups were left closed: too deep, or refused.
    pub not_entered: usize,
    /// What stopped the walk before the end; `None` when it reached it.
    pub stopped: Option<Stopped>,
}

impl Walked {
    /// Whether every node there is was given.
    pub fn is_complete(&self) -> bool {
        self.stopped.is_none() && self.not_entered == 0
    }
}

/// What stopped a walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// This many nodes were given, and there are more.
    Nodes(usize),
    /// The caller said so.
    Caller,
}

/// How many elements a shape holds; `None` past what can be counted.
pub(crate) fn count_of(shape: &[i64]) -> Option<u64> {
    shape.iter().try_fold(1u64, |product, length| {
        product.checked_mul(u64::try_from(*length).ok()?)
    })
}
