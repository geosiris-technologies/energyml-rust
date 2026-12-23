//! `energyml h5` - where each array's numbers really are, and - with `--fix` - a
//! package that says so. With `--list`, what a data file really holds.
//!
//! The reading side is permissive on purpose: a renamed package still reads,
//! because the search opens the files beside it and asks which one holds the
//! dataset. That is the right behaviour and it has a cost - **every reader
//! pays for the search, every time**, and every reader that is not this one
//! simply fails. So this command exists to write the answer down: run it once
//! after renaming, and the package is ordinary again.
//!
//! It is also the answer to "which file is this reading, actually", which is a
//! question a permissive reader has a duty to be able to answer plainly.
//!
//! **No decision here.** The survey, the plan, the rewrite and the verdict are
//! `energyml_storage::repair`'s, the listing and its bounds `energyml_storage::browse`'s;
//! this module asks, prints and chooses the exit code.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use energyml_storage::array::ArrayValues;
use energyml_storage::browse::{ArrayNode, Attribute, Inside, Node, NodeKind, Stopped, WalkLimits, Walked};
use energyml_storage::repair::{self, PlanOptions, Repair, Row, UnopenedFile};
use energyml_storage::{ArrayPointers, Backends, DataFile, EpcStore};

use crate::{Modes, open};

#[derive(clap::Args)]
pub struct H5Args {
    /// The EPC file; with `--list`, the data file itself (`model.h5`).
    pub file: PathBuf,
    /// Write a package whose declarations name the files the search found.
    ///
    /// The point of the whole exercise: a package that has been renamed reads
    /// anyway, but every reader after you pays for the search. This writes the
    /// answer down once.
    ///
    /// The names are relative to the folder of the package. When several files
    /// hold the same arrays, the fix is refused: designate one with `--h5`.
    #[arg(long, value_name = "OUT.epc")]
    pub fix: Option<PathBuf>,
    /// With `--fix`: also name a data file that is outside the folder of the package.
    ///
    /// By a path that climbs (`../data/x.h5`) on the same volume, by an absolute one
    /// otherwise. Such a name may lead nowhere on another computer. Without this
    /// option the name is left as it is, and the command says so.
    #[arg(long, requires = "fix")]
    pub outside: bool,
    /// Ask for a path for every file the search could not find.
    ///
    /// Off by default so the command is usable in a script. With it, anything
    /// still missing is asked for by name, once, and what you type is used for
    /// the rest of the run.
    #[arg(long)]
    pub interactive: bool,
    /// List what a data file holds: groups, arrays, links, with shapes and types.
    ///
    /// FILE is then the data file, not the package, and it is read alone: an array no
    /// object points at is listed too, and a link to another file is named and not
    /// followed. What cannot be read is listed with the reason.
    #[arg(long, conflicts_with_all = ["fix", "interactive"])]
    pub list: bool,
    /// With `--list`: start at this group instead of the root.
    #[arg(long, value_name = "PATH", requires = "list")]
    pub group: Option<String>,
    /// With `--list`: how many groups deep to go; 1 lists the group alone. By default 64.
    #[arg(long, value_name = "N", requires = "list")]
    pub depth: Option<usize>,
    /// With `--list`: stop after this many entries, and say so. By default 1000000.
    #[arg(long, value_name = "N", requires = "list")]
    pub limit: Option<usize>,
    /// With `--list`: also give the attributes, each with its first values.
    #[arg(long, requires = "list")]
    pub attributes: bool,
}

pub fn run(args: H5Args, modes: Modes) -> Result<ExitCode> {
    if args.list {
        list(&args)?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut store = open(&args.file, &modes)?;
    store.answers_itself();

    let mut pointers = pointers_of(&store);
    let rows = repair::survey_of(&store, &pointers);
    if rows.is_empty() {
        println!("no external array in this package");
        return Ok(ExitCode::SUCCESS);
    }
    for line in lines(&rows) {
        println!("{line}");
    }

    // Anything still missing, asked for by name - once, and reused for the
    // rest of the run.
    let mut missing = rows.values().any(|row| row.missing > 0);
    if args.interactive && missing {
        ask(&mut store, &rows);
        // Ask again, now that the caller has said where things are.
        pointers = pointers_of(&store);
        missing = repair::survey_of(&store, &pointers)
            .values()
            .any(|row| row.missing > 0);
    }
    let found = match missing {
        false => ExitCode::SUCCESS,
        true => ExitCode::from(1),
    };

    let Some(out) = args.fix else {
        return Ok(found);
    };

    let options = PlanOptions {
        outside: args.outside,
    };
    let plan = repair::plan_of(&store, &pointers, &options);
    for line in left_lines(&plan) {
        eprintln!("{line}");
    }
    let Some(fixed) = repair::write(&mut store, &plan, &out)? else {
        println!("{}", nothing_written(&plan));
        return Ok(found);
    };
    for (declared, name) in &fixed.renamed {
        println!("`{declared}` → `{name}`");
    }
    for diagnostic in &fixed.diagnostics {
        eprintln!("  [{:?}] {}", diagnostic.severity, diagnostic.message);
    }
    println!(
        "{} declaration(s) rewritten → {}",
        fixed.declarations,
        out.display()
    );
    let written = open(&out, &modes)?;
    let lost = fixed.lost(&written);
    if lost > 0 {
        eprintln!(
            "warning: {} array pointer(s) named a file before and name none now (was {}). \
             The package used an `externalResource` relationship the writer does not reproduce; \
             `{}` still reads, because the search finds the file, but another tool may not.",
            lost,
            fixed.before,
            out.display()
        );
        return Ok(ExitCode::from(1));
    }
    Ok(found)
}

/// How many values of an attribute are printed.
const ATTRIBUTE_VALUES: usize = 8;

/// Print what a data file holds, a group before its children.
fn list(args: &H5Args) -> Result<()> {
    let backends = Backends::compiled_in();
    let file = backends.data_file(&args.file)?;
    let group = args.group.as_deref().unwrap_or("/");
    let usual = WalkLimits::default();
    let limits = WalkLimits::new(
        args.depth.unwrap_or(usual.depth),
        args.limit.unwrap_or(usual.nodes),
    );

    let top = file.describe(group)?;
    println!("{}", printable(&top.path));
    attributes(&file, &top, 1, args.attributes);
    let end = file.walk(group, &limits, &mut |depth, node, inside| {
        println!("{}{}", "  ".repeat(depth), node_line(node, inside));
        attributes(&file, node, depth + 1, args.attributes);
        true
    })?;
    if let Some(line) = end_line(&end) {
        eprintln!("{line}");
    }
    Ok(())
}

/// Print the attributes of a node, when they are asked for and there are some.
fn attributes(file: &DataFile<'_>, node: &Node, depth: usize, asked: bool) {
    if !asked || node.attributes == 0 {
        return;
    }
    let indent = "  ".repeat(depth);
    match file.attributes(&node.path, ATTRIBUTE_VALUES) {
        Ok(found) => {
            for one in &found.shown {
                println!("{indent}@{}", attribute_line(one));
            }
            if found.total > found.shown.len() {
                println!("{indent}@... {} more", found.total - found.shown.len());
            }
        }
        Err(why) => println!("{indent}@... {why}"),
    }
}

/// A name of the file, its control characters spelled out: a terminal obeys them.
fn printable(name: &str) -> String {
    name.chars()
        .flat_map(|c| match c.is_control() {
            true => c.escape_default().collect::<Vec<_>>(),
            false => vec![c],
        })
        .collect()
}

fn node_line(node: &Node, inside: &Inside) -> String {
    let name = printable(&node.name);
    match &node.kind {
        NodeKind::Group { children } => {
            let left = match inside {
                Inside::Seen => ", already listed above at another path".to_string(),
                Inside::TooDeep => ", not entered: deeper than `--depth`".to_string(),
                Inside::Refused(why) => format!(", not listed: {why}"),
                _ => String::new(),
            };
            format!("{name}/  {children} child(ren){left}")
        }
        NodeKind::Array(array) => format!("{name}  {}", array_line(array)),
        NodeKind::SymbolicLink => format!("{name}  symbolic link, not followed"),
        NodeKind::ExternalLink => format!("{name}  link to another file, not followed"),
        NodeKind::NamedType(element) => format!("{name}  type {}", printable(&element.to_string())),
        NodeKind::Refused(why) => format!("{name}  NOT READ: {}", printable(&why.to_string())),
        other => format!("{name}  {}", other.name()),
    }
}

/// The shape as `18200 x 3`; the count of an array without axes.
fn shape_of(shape: &[i64], count: u64) -> String {
    match (shape, count) {
        ([], 0) => "no value".to_string(),
        ([], _) => "one value".to_string(),
        _ => shape.iter().map(i64::to_string).collect::<Vec<_>>().join(" x "),
    }
}

fn array_line(array: &ArrayNode) -> String {
    let mut out = vec![
        printable(&array.element.to_string()),
        shape_of(&array.shape, array.count),
    ];
    if let Some(chunk) = &array.chunk {
        out.push(format!("blocks of {}", shape_of(chunk, 1)));
    }
    if !array.filters.is_empty() {
        out.push(array.filters.join(", "));
    }
    if let Some(bytes) = array.stored_bytes {
        out.push(format!("{bytes} bytes"));
    }
    if let Some(why) = &array.unreadable {
        out.push(format!("values not read: {}", printable(why)));
    }
    out.join("  ")
}

fn attribute_line(one: &Attribute) -> String {
    let name = printable(&one.name);
    let values = match &one.values {
        Ok(values) => values,
        Err(why) => return format!("{name}  NOT READ: {}", printable(why)),
    };
    let mut shown: Vec<String> = match values {
        ArrayValues::Text(texts) => texts.iter().map(|text| format!("{text:?}")).collect(),
        ArrayValues::F64(v) => v.iter().map(f64::to_string).collect(),
        ArrayValues::F32(v) => v.iter().map(f32::to_string).collect(),
        ArrayValues::I64(v) => v.iter().map(i64::to_string).collect(),
        ArrayValues::I32(v) => v.iter().map(i32::to_string).collect(),
        ArrayValues::I16(v) => v.iter().map(i16::to_string).collect(),
        ArrayValues::I8(v) => v.iter().map(i8::to_string).collect(),
        ArrayValues::U64(v) => v.iter().map(u64::to_string).collect(),
        ArrayValues::U32(v) => v.iter().map(u32::to_string).collect(),
        ArrayValues::U16(v) => v.iter().map(u16::to_string).collect(),
        ArrayValues::U8(v) => v.iter().map(u8::to_string).collect(),
        other => vec![format!("{} value(s) of {}", other.len(), other.element_type())],
    };
    let more = one.count.saturating_sub(values.len() as u64);
    if more > 0 {
        shown.push(format!("and {more} more"));
    }
    format!("{name} = {}", shown.join(", "))
}

/// What the listing left out, for stderr; `None` when it is whole.
fn end_line(end: &Walked) -> Option<String> {
    if let Some(Stopped::Nodes(limit)) = end.stopped {
        return Some(format!(
            "warning: stopped after {limit} entries, and the file holds more: raise `--limit`, or name a `--group`"
        ));
    }
    (end.not_entered > 0).then(|| {
        format!(
            "warning: {} group(s) were not entered: the list is not the whole file",
            end.not_entered
        )
    })
}

/// Every pointer of the package: no progress shown, nothing to cancel.
fn pointers_of(store: &EpcStore) -> ArrayPointers {
    store
        .array_pointers(&mut |_, _| {}, &|| false)
        .unwrap_or_default()
}

/// Ask for a path for each name some arrays of which are nowhere.
fn ask(store: &mut EpcStore, rows: &BTreeMap<String, Row>) {
    use std::io::Write;
    for (declared, _) in rows.iter().filter(|(_, row)| row.missing > 0) {
        print!("path for `{}` (blank to skip): ", shown(declared));
        std::io::stdout().flush().ok();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_err() {
            break;
        }
        let path = line.trim();
        if path.is_empty() {
            continue;
        }
        store.external_files_mut().set(declared.clone(), path);
    }
}

fn shown(declared: &str) -> &str {
    match declared.is_empty() {
        true => "(unnamed)",
        false => declared,
    }
}

/// What the survey says: one line per file found for a name, one for the arrays that
/// are nowhere, then what makes the answer uncertain.
fn lines(rows: &BTreeMap<String, Row>) -> Vec<String> {
    let mut out = Vec::new();
    for (declared, row) in rows {
        let name = shown(declared);
        for file in &row.files {
            let why = match file.resolution.agrees() {
                true => String::new(),
                false => format!("  [{}]", file.resolution.origin.describe()),
            };
            out.push(format!(
                "{name}  {} pointer(s)  → {}{why}",
                file.pointers,
                file.resolution.path.display()
            ));
        }
        if row.missing > 0 {
            out.push(format!(
                "{name}  {} pointer(s)  → NOT FOUND  (looking for `{}`)",
                row.missing_pointers, row.example
            ));
        }
        out.extend(row.unopened.iter().map(unopened_line));
        out.extend(row.also_in.iter().map(|rival| {
            format!(
                "  {} of these dataset(s) are also in {}",
                rival.datasets,
                rival.path.display()
            )
        }));
    }
    out
}

fn unopened_line(file: &UnopenedFile) -> String {
    format!("  could not be opened: {} ({})", file.path.display(), file.reason)
}

/// What a fix leaves as it is, for stderr.
fn left_lines(plan: &Repair) -> Vec<String> {
    let mut out: Vec<String> = plan
        .left
        .iter()
        .map(|left| {
            let remedy = match left.why {
                repair::LeftWhy::Outside => "; copy it beside the package, or pass `--outside`",
                _ => "; copy it beside the package",
            };
            format!(
                "warning: `{}` is left as it is, {} pointer(s) read from {}: {}{remedy}",
                shown(&left.declared),
                left.pointers,
                left.path.display(),
                left.why
            )
        })
        .collect();
    out.extend(plan.missing.iter().map(|missing| {
        format!(
            "warning: {} pointer(s) of `{}` are in no file, and go on naming it",
            missing.pointers,
            shown(&missing.declared)
        )
    }));
    if !plan.unread.is_empty() {
        out.push(format!(
            "warning: {} object(s) could not be read, and are not corrected",
            plan.unread.len()
        ));
    }
    out
}

/// Why no package was written: everything is right, or nothing could be corrected.
fn nothing_written(plan: &Repair) -> &'static str {
    match plan.is_right() {
        true => "nothing to fix: every array names the file it is in",
        false => "nothing was written: no name could be corrected",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use energyml_storage::repair::{FoundFile, LeftName, LeftWhy, MissingName, RivalFile};
    use energyml_storage::{Origin, Resolution};

    fn found(path: &str, origin: Origin, pointers: usize) -> FoundFile {
        FoundFile {
            resolution: Resolution {
                declared: "model.h5".to_string(),
                path: path.into(),
                origin,
            },
            datasets: pointers,
            pointers,
        }
    }

    #[test]
    fn each_file_the_missing_arrays_and_the_doubts_have_a_line() {
        let row = Row {
            files: vec![
                found("model.h5", Origin::Declared, 4),
                found("other.h5", Origin::Neighbour, 2),
            ],
            missing: 3,
            missing_pointers: 5,
            example: "/lost".to_string(),
            unopened: vec![UnopenedFile {
                path: "bad.h5".into(),
                reason: "not a file of this format".to_string(),
            }],
            also_in: vec![RivalFile {
                path: "copy.h5".into(),
                datasets: 2,
            }],
            ..Default::default()
        };
        assert_eq!(
            lines(&BTreeMap::from([("model.h5".to_string(), row)])),
            [
                "model.h5  4 pointer(s)  → model.h5",
                "model.h5  2 pointer(s)  → other.h5  [another file in the package's folder]",
                "model.h5  5 pointer(s)  → NOT FOUND  (looking for `/lost`)",
                "  could not be opened: bad.h5 (not a file of this format)",
                "  2 of these dataset(s) are also in copy.h5",
            ]
        );
        // Break it: print the first file of a row only.
    }

    #[test]
    fn what_is_left_out_of_a_listing_is_said_in_words() {
        use energyml_storage::ExternalDataReason;
        use energyml_storage::browse::ElementType;

        let node = |name: &str, kind| Node {
            name: name.to_string(),
            path: format!("/{name}"),
            kind,
            attributes: 0,
            object: None,
        };
        let mut grid = ArrayNode::new(vec![18200, 3], ElementType::Float { bits: 64 });
        grid.chunk = Some(vec![1024, 3]);
        grid.filters = vec!["shuffle".to_string(), "deflate(4)".to_string()];
        grid.stored_bytes = Some(120);
        let group = NodeKind::Group { children: 2 };
        let refused = NodeKind::Refused(ExternalDataReason::Backend("damaged".to_string()));
        for (node, inside, said) in [
            (
                node("grid", NodeKind::Array(grid)),
                Inside::Nothing,
                "grid  double  18200 x 3  blocks of 1024 x 3  shuffle, deflate(4)  120 bytes",
            ),
            (
                node("far", NodeKind::ExternalLink),
                Inside::Nothing,
                "far  link to another file, not followed",
            ),
            (node("bad", refused), Inside::Nothing, "bad  NOT READ: damaged"),
            (node("a", group.clone()), Inside::Entered, "a/  2 child(ren)"),
            (
                node("b\u{1b}[2J", group),
                Inside::TooDeep,
                "b\\u{1b}[2J/  2 child(ren), not entered: deeper than `--depth`",
            ),
        ] {
            assert_eq!(node_line(&node, &inside), said);
        }
        let head = Attribute {
            name: "codes".to_string(),
            shape: vec![10],
            element: ElementType::Boolean,
            count: 10,
            values: Ok(ArrayValues::U8(vec![1, 0])),
        };
        assert_eq!(attribute_line(&head), "codes = 1, 0, and 8 more");

        let mut end = Walked::default();
        assert_eq!(end_line(&end), None);
        end.not_entered = 2;
        assert!(end_line(&end).is_some_and(|line| line.contains("2 group(s)")));
        end.stopped = Some(Stopped::Nodes(50));
        assert!(end_line(&end).is_some_and(|line| line.contains("after 50")));
        // Break it: print a refused node by its name alone, or a name as it is.
    }

    #[test]
    fn a_file_that_is_not_found_is_not_nothing_to_fix() {
        let mut plan = Repair::default();
        assert!(nothing_written(&plan).starts_with("nothing to fix"));
        plan.missing.push(MissingName {
            declared: "model.h5".to_string(),
            datasets: 3,
            pointers: 5,
            unopened: Vec::new(),
        });
        assert!(nothing_written(&plan).starts_with("nothing was written"));
        let said = left_lines(&plan);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("5 pointer(s) of `model.h5` are in no file"),
            "{said:?}"
        );
        // Break it: answer "nothing to fix" whenever nothing is rewritten.
    }

    #[test]
    fn a_name_left_says_why_and_what_to_do() {
        let mut plan = Repair::default();
        for why in [LeftWhy::Outside, LeftWhy::OtherMachine] {
            plan.left.push(LeftName {
                declared: "model.h5".to_string(),
                path: "elsewhere/x.h5".into(),
                why,
                datasets: 1,
                pointers: 1,
            });
        }
        let said = left_lines(&plan);
        assert!(said[0].contains("--outside"), "{said:?}");
        assert!(
            !said[1].contains("--outside") && said[1].contains("another machine"),
            "the option would change nothing there: {said:?}"
        );
        // Break it: offer `--outside` for a file on another machine.
    }
}
