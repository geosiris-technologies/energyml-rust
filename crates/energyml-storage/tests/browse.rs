//! The contents of a data file, whatever the backend: the door, its refusals, the
//! bounds of a walk and of a read (ADR-0060). HDF5 itself is in `browse_hdf5`.
//!
//! The file of these tests is a tree held in memory, so that it can be what no writer
//! would write: a group that holds itself, a branch without end.

use std::path::Path;

use energyml_storage::array::{ArrayBuffer, ArrayData, ArrayMetadata, ArrayValues};
use energyml_storage::browse::{
    ArrayBrowser, ArrayNode, Attributes, CHILDREN_AT_ONCE, Children, ElementType, Node, NodeKind, Stopped,
    WalkLimits,
};
use energyml_storage::window::WindowLimits;
use energyml_storage::{ArrayBackend, Backends, Error, ExternalDataReason, Result};

/// A backend that makes its file up. `/` holds the array `values` (0 to 11, by 4 rows
/// of 3), the group `loop`, which is `/` again when it is marked, and the group
/// `deep`, which holds a group `deep`, without end. `/many` holds a million arrays,
/// and `/broken` cannot be listed.
struct Tree {
    /// Whether the tree lists itself.
    lists: bool,
    /// Whether it can tell one group from another.
    marks: bool,
    /// What a read returns too few of.
    short: usize,
}

const TREE: Tree = Tree {
    lists: true,
    marks: true,
    short: 0,
};

fn failure(path: &str, reason: ExternalDataReason) -> Error {
    Error::ExternalData {
        location: format!("tree:{path}"),
        reason,
    }
}

impl Tree {
    fn node(&self, path: &str) -> Result<Node> {
        let name = path.rsplit('/').next().unwrap_or_default();
        let group = |children, mark: &str| {
            let mark = self.marks.then(|| mark.to_string());
            (NodeKind::Group { children }, mark)
        };
        let array = || NodeKind::Array(ArrayNode::new(vec![4, 3], ElementType::Float { bits: 64 }));
        let (kind, object) = match name {
            "" | "loop" => group(3, "root"),
            "deep" => group(1, path),
            "many" => group(1_000_000, "many"),
            "broken" => group(1, "broken"),
            "values" => (array(), None),
            name if path.starts_with("/many/") && name.parse::<usize>().is_ok() => (array(), None),
            _ => return Err(failure(path, ExternalDataReason::PathMissing(path.to_string()))),
        };
        Ok(Node {
            name: name.to_string(),
            path: path.to_string(),
            kind,
            attributes: 0,
            object,
        })
    }
}

impl ArrayBackend for Tree {
    fn name(&self) -> &'static str {
        "tree"
    }
    fn handles(&self, _mime: Option<&str>, file: &Path) -> bool {
        file.extension().is_some_and(|e| e == "tree")
    }
    fn metadata(&self, _file: &Path, path: &str) -> Result<ArrayMetadata> {
        match self.node(path)?.kind {
            NodeKind::Array(array) => Ok(ArrayMetadata::new(array.shape, "double")),
            _ => Err(failure(path, ExternalDataReason::PathMissing(path.to_string()))),
        }
    }
    fn read(&self, _file: &Path, _path: &str, start: &[i64], count: &[i64]) -> Result<ArrayData> {
        let mut values = Vec::new();
        for row in start[0]..start[0] + count[0] {
            for column in start[1]..start[1] + count[1] {
                values.push((row * 3 + column) as f64);
            }
        }
        values.truncate(values.len() - self.short);
        Ok(ArrayData {
            metadata: ArrayMetadata::new(count.to_vec(), "double"),
            values: ArrayValues::F64(values),
        })
    }
    fn read_into(
        &self,
        _file: &Path,
        path: &str,
        _start: &[i64],
        _count: &[i64],
        _out: &mut ArrayBuffer<'_>,
    ) -> Result<ArrayMetadata> {
        Err(failure(
            path,
            ExternalDataReason::Backend("not asked".to_string()),
        ))
    }
    fn browser(&self) -> Option<&dyn ArrayBrowser> {
        self.lists.then_some(self)
    }
}

impl ArrayBrowser for Tree {
    fn children(&self, _file: &Path, group: &str, skip: usize, limit: usize) -> Result<Children> {
        let NodeKind::Group { children: total } = self.node(group)?.kind else {
            return Err(failure(
                group,
                ExternalDataReason::Backend("not a group".to_string()),
            ));
        };
        let base = group.trim_end_matches('/');
        let names: Vec<String> = match group.rsplit('/').next() {
            Some("broken") => {
                return Err(failure(group, ExternalDataReason::Backend("damaged".to_string())));
            }
            Some("many") => (skip..total.min(skip + limit)).map(|n| n.to_string()).collect(),
            Some("deep") => vec!["deep".to_string()],
            _ => ["deep", "loop", "values"].map(str::to_string).to_vec(),
        };
        let first = if group.ends_with("many") { 0 } else { skip };
        Ok(Children {
            total,
            skip,
            by_name: true,
            nodes: names
                .iter()
                .skip(first)
                .take(limit)
                .map(|name| self.node(&format!("{base}/{name}")))
                .collect::<Result<_>>()?,
        })
    }
    fn describe(&self, _file: &Path, path: &str) -> Result<Node> {
        self.node(path)
    }
    fn attributes(&self, _file: &Path, _path: &str, _values: usize) -> Result<Attributes> {
        Ok(Attributes {
            total: 0,
            shown: Vec::new(),
        })
    }
}

fn with(backend: Tree) -> Backends {
    let mut backends = Backends::none();
    backends.push(Box::new(backend));
    backends
}

fn reason(why: Error) -> ExternalDataReason {
    match why {
        Error::ExternalData { reason, .. } => reason,
        other => panic!("another error: {other}"),
    }
}

#[test]
fn a_build_that_reads_no_data_file_says_so_and_lists_nothing() {
    let backends = Backends::none();
    // Whether the file is there or not: the missing capability comes first.
    let why = backends.data_file("no-such-file.h5").expect_err("no backend");
    assert!(
        matches!(
            reason(why),
            ExternalDataReason::FeatureNotEnabled { feature: "hdf5", .. }
        ),
        "the capability is named"
    );
    // A backend of another format does not make this build read HDF5.
    let backends = with(TREE);
    let why = backends
        .data_file("no-such-file.h5")
        .expect_err("no HDF5 backend");
    assert!(matches!(
        reason(why),
        ExternalDataReason::FeatureNotEnabled { feature: "hdf5", .. }
    ));
    let why = backends
        .data_file("no-such-file.txt")
        .expect_err("nothing to read");
    assert_eq!(reason(why), ExternalDataReason::FileMissing);
    // Break it: answer a missing file first in `Backends::data_file`.
}

#[test]
fn a_backend_that_reads_and_does_not_list_is_named() {
    let backends = with(Tree { lists: false, ..TREE });
    let file = backends.data_file("a.tree").expect("a backend takes it");
    for why in [
        file.children("/", 0, 10).expect_err("it cannot list"),
        file.describe("/").expect_err("nor describe"),
        file.attributes("/", 1).expect_err("nor give attributes"),
    ] {
        assert!(why.to_string().contains("`tree` backend"), "{why}");
        assert!(why.to_string().contains("cannot list"), "{why}");
    }
    // Reading by a path one knows is another matter.
    let limits = WindowLimits::new(100);
    assert_eq!(file.read("/values", &[], &[], &limits).unwrap().values.len(), 12);
    // Break it: answer an empty page when there is no browser.
}

#[test]
fn a_page_is_bounded_whatever_is_asked() {
    let backends = with(TREE);
    let file = backends.data_file("a.tree").unwrap();
    let page = file.children("/many", 5, usize::MAX - 5).unwrap();
    assert_eq!(page.nodes.len(), CHILDREN_AT_ONCE);
    assert_eq!(page.nodes[0].name, "5");
    assert_eq!(page.total, 1_000_000, "and the answer says how many there are");
    // Break it: pass `limit` as it is in `DataFile::children`.
}

/// The nodes a walk gives, as `depth path what`, and how it ends.
fn walked(tree: Tree, group: &str, limits: WalkLimits) -> (Vec<String>, energyml_storage::browse::Walked) {
    let backends = with(tree);
    let file = backends.data_file("a.tree").unwrap();
    let mut seen = Vec::new();
    let end = file
        .walk(group, &limits, &mut |depth, node, inside| {
            seen.push(format!("{depth} {} {inside:?}", node.path));
            true
        })
        .expect("a walk");
    assert_eq!(end.nodes, seen.len());
    (seen, end)
}

#[test]
fn a_group_that_holds_itself_is_entered_once_and_a_branch_without_end_stops() {
    let (seen, end) = walked(TREE, "/", WalkLimits::new(3, 100));
    assert_eq!(
        seen,
        [
            "1 /deep Entered",
            "2 /deep/deep Entered",
            "3 /deep/deep/deep TooDeep",
            "1 /loop Seen",
            "1 /values Nothing",
        ]
    );
    assert_eq!((end.not_entered, end.stopped), (1, None));
    assert!(!end.is_complete(), "a group was left closed");
    // Break it: do not put the first group in `entered`.
}

#[test]
fn a_walk_ends_even_when_groups_cannot_be_told_apart() {
    let tree = Tree { marks: false, ..TREE };
    let (_, end) = walked(tree, "/", WalkLimits::new(4, 1_000));
    assert_eq!(end.stopped, None, "{end:?}");
    assert!(end.nodes < 100 && end.not_entered > 0, "{end:?}");
    // Break it: enter a group without a mark whatever its depth.
}

#[test]
fn a_walk_says_what_it_left() {
    // More nodes than allowed, on the second page of the walk.
    let (seen, end) = walked(TREE, "/many", WalkLimits::new(9, 2_500));
    assert_eq!(seen.last().unwrap(), "1 /many/2499 Nothing");
    assert_eq!(end.stopped, Some(Stopped::Nodes(2_500)));
    assert!(!end.is_complete());

    // The group asked for cannot be listed: that is the answer.
    let backends = with(TREE);
    let file = backends.data_file("a.tree").unwrap();
    let walk = file.walk("/broken", &WalkLimits::default(), &mut |_, _, _| true);
    assert!(walk.expect_err("damaged").to_string().contains("damaged"));

    // The caller stops it.
    let mut met = 0;
    let end = file
        .walk("/many", &WalkLimits::default(), &mut |_, _, _| {
            met += 1;
            met < 3
        })
        .unwrap();
    assert_eq!((met, end.nodes, end.stopped), (3, 3, Some(Stopped::Caller)));
    // Break it: count the nodes of each page rather than of the walk.
}

#[test]
fn a_window_is_the_one_asked_or_a_refusal() {
    let backends = with(TREE);
    let file = backends.data_file("a.tree").unwrap();
    let limits = WindowLimits::new(6);
    let read = file.read("/values", &[1, 0], &[2, 3], &limits).unwrap();
    assert_eq!(read.to_f64(), [3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);

    let outside: [(&[i64], &[i64]); 5] = [
        // One figure for two axes, then on one side only.
        (&[0], &[12]),
        (&[0, 0], &[4]),
        // Past the last row, before the first, and a sum that overflows.
        (&[3, 0], &[2, 3]),
        (&[-1, 0], &[1, 1]),
        (&[0, 1], &[1, i64::MAX]),
    ];
    for (start, count) in outside {
        let why = file
            .read("/values", start, count, &limits)
            .expect_err("not a window of this array");
        assert!(
            matches!(why, Error::OutOfBounds { .. }),
            "{start:?} {count:?}: {why}"
        );
    }
    let why = file
        .read("/values", &[], &[], &limits)
        .expect_err("12 values, 6 allowed");
    assert!(matches!(why, Error::TooLarge { .. }), "{why}");

    // A backend that comes back with less is not believed.
    let backends = with(Tree { short: 1, ..TREE });
    let file = backends.data_file("a.tree").unwrap();
    let why = file
        .read("/values", &[1, 0], &[2, 3], &limits)
        .expect_err("short");
    assert_eq!(
        reason(why),
        ExternalDataReason::ShapeDisagrees { promised: 6, held: 5 }
    );
    // Break it: hand the bounds to the backend without `settled`.
}

#[test]
fn a_type_is_said_in_a_line_whatever_it_is_made_of() {
    let float = |bits| ElementType::Float { bits };
    let fields = |n: usize| (0..n).map(|k| (format!("f{k}"), float(64))).collect::<Vec<_>>();
    for (element, said) in [
        (float(64), "double".to_string()),
        (float(32), "float".to_string()),
        (
            ElementType::Integer {
                bits: 16,
                signed: false,
            },
            "uint16".to_string(),
        ),
        (
            ElementType::Compound { fields: fields(2) },
            "compound (f0: double, f1: double)".to_string(),
        ),
        (
            ElementType::VariableLength(Box::new(ElementType::Compound { fields: fields(500) })),
            "list of any length of compound of 500".to_string(),
        ),
        (
            ElementType::Enumeration {
                base: Box::new(ElementType::Integer {
                    bits: 8,
                    signed: true,
                }),
                names: vec!["sand".to_string(), "shale".to_string()],
            },
            "enumeration on int8 (sand, shale)".to_string(),
        ),
    ] {
        assert_eq!(element.to_string(), said);
    }
    let wide = ElementType::Compound { fields: fields(500) }.to_string();
    assert!(wide.ends_with("f7: double, and 492 more)"), "{wide}");
    // Break it: spell every field out.
}
