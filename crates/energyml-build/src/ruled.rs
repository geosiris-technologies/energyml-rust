//! Reading a **ruled** text table - a format, not a vocabulary.
//!
//! The sibling of [`crate::tabular`] for a layout that has no separator: the
//! columns are *where the text sits*. A block looks like
//!
//! ```text
//! Well A
//!   Well name   Surface name   MD
//!   ----------- -------------- --------
//!   A           Top Sand       1200.50
//! ```
//!
//! The line of dashes is the **rule**, and each run of dashes is a column: its
//! cell, on any other line of the block, is the text under that run. A name may
//! hold spaces, a cell may be empty, and nothing but the rule says where a
//! column ends - so nothing else is guessed.
//!
//! # What is read
//!
//! - a **legend**: comment lines `# CODE: label` anywhere between blocks,
//!   returned as [`Legend`] (the codes a column may hold, and what they mean);
//!   any other comment is ignored;
//! - **blocks**: a title line (any line that is neither blank nor a comment), the
//!   line of column titles, the rule, then rows until a blank line;
//! - blank lines, a byte order mark, `\r\n`, and trailing spaces are tolerated.
//!
//! # What is refused, and why by the line
//!
//! A value that lands under the wrong title is wrong forever and says nothing,
//! so whatever *could* shift a column is refused, with the file's line number
//! (the one a text editor shows):
//!
//! - text **outside every run of the rule** (in a gap, before the first column),
//!   which is how a cell too wide for its column shows itself;
//! - text **past the end of the rule**;
//! - a **tab** in a block (its width is nobody's);
//! - a block with **no rule** where its third line should have one;
//! - a column with **no title**, two columns of one title, two blocks whose
//!   titles differ (they cannot be one table), a legend code given two labels.
//!
//! A limit that is *not* detected, and is written down so nobody trusts it: a
//! cell that is too wide and whose overflow crosses a gap **on a space** reads
//! as two cells. Only the producer's discipline prevents it.
//!
//! # How it reaches an operation
//!
//! An operation takes one [`Table`]. [`Ruled::table`] flattens the blocks into
//! one, and appends three **synthetic columns** - [`BLOCK_COLUMN`],
//! [`LINE_COLUMN`] and [`LEGEND_COLUMN`] - so that a row still knows its
//! block's title and its line in the file, and the legend travels with it.
//! [`is_synthetic`] tells them from the file's own.
//!
//! TODO(verify): a `Table` has no room for a legend or a line number, so they
//! ride in columns. If `Table` gains fields, [`Ruled::table`] is the one place
//! to change.

use crate::mesh::Refused;
use crate::tabular::{Dialect, Table};

/// The synthetic column holding the title of a row's block.
pub const BLOCK_COLUMN: &str = "(block)";
/// The synthetic column holding the file's line number of a row.
pub const LINE_COLUMN: &str = "(line)";
/// The synthetic column holding the legend, encoded by [`Legend::encode`].
pub const LEGEND_COLUMN: &str = "(legend)";

/// Whether a column is one this module added, and not the file's.
pub fn is_synthetic(header: &str) -> bool {
    matches!(header, BLOCK_COLUMN | LINE_COLUMN | LEGEND_COLUMN)
}

/// The codes a column may hold, and what they mean - from the `# CODE: label`
/// comment lines.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Legend {
    entries: Vec<(String, String)>,
}

impl Legend {
    /// The `(code, label)` pairs, in the file's order.
    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    /// The label of a code, case ignored.
    pub fn label(&self, code: &str) -> Option<&str> {
        let wanted = code.trim();
        self.entries
            .iter()
            .find(|(held, _)| held.eq_ignore_ascii_case(wanted))
            .map(|(_, label)| label.as_str())
    }

    /// No code at all.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// One line per code, `code<TAB>label` - what [`LEGEND_COLUMN`] holds.
    ///
    /// A code and a label are one line of text each, so neither holds a tab nor
    /// a line break: the encoding is unambiguous.
    pub fn encode(&self) -> String {
        self.entries
            .iter()
            .map(|(code, label)| format!("{code}\t{label}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The inverse of [`Legend::encode`].
    pub fn decode(text: &str) -> Legend {
        Legend {
            entries: text
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .map(|(code, label)| (code.to_string(), label.to_string()))
                .collect(),
        }
    }
}

/// The legend a table read by [`Ruled::table`] carries - empty for any other
/// table.
pub fn legend_of(table: &Table) -> Legend {
    table
        .column(LEGEND_COLUMN)
        .and_then(|at| table.rows.first().and_then(|row| row.get(at)))
        .map(|text| Legend::decode(text))
        .unwrap_or_default()
}

/// One row of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its line in the file, from 1.
    pub line: usize,
    /// One cell per column of its block, trimmed, empty when blank.
    pub cells: Vec<String>,
}

/// A titled block: its title, its columns and its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The title line, trimmed.
    pub title: String,
    /// Where the title line is, from 1.
    pub line: usize,
    /// The column titles, in the order of the rule.
    pub headers: Vec<String>,
    /// The rows, in the file's order.
    pub rows: Vec<Row>,
}

/// A ruled file read: its legend and its blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ruled {
    /// Where it comes from - a file name.
    pub name: String,
    /// What the codes mean.
    pub legend: Legend,
    /// The blocks, in the file's order. Never empty.
    pub blocks: Vec<Block>,
}

/// A line, with its number in the file.
struct Line<'a> {
    number: usize,
    text: &'a str,
}

fn lines(text: &str) -> Vec<Line<'_>> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .map(|(at, text)| Line {
            number: at + 1,
            text: text.trim_end_matches('\r'),
        })
        .collect()
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn is_comment(text: &str) -> bool {
    text.trim_start().starts_with('#')
}

/// A line of dashes and spaces holding at least one dash.
fn is_rule(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && trimmed.contains('-') && trimmed.chars().all(|c| c == '-' || c == ' ')
}

/// The runs of dashes of a rule, as `[start, end)` character positions.
fn segments_of(rule: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut end = 0usize;
    for (at, c) in rule.chars().enumerate() {
        end = at + 1;
        match (c == '-', start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                out.push((from, at));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        out.push((from, end));
    }
    out
}

/// Whether the text looks like a ruled table: its first line that is neither
/// blank nor a comment is followed by a line of column titles and then a rule.
///
/// What an ordinary delimited file is never: its third line is not a line of
/// dashes and spaces.
pub fn recognises(text: &str) -> bool {
    let all = lines(text);
    let Some(at) = all
        .iter()
        .position(|line| !is_blank(line.text) && !is_comment(line.text))
    else {
        return false;
    };
    match (all.get(at + 1), all.get(at + 2)) {
        (Some(header), Some(rule)) => {
            !is_rule(all[at].text)
                && !is_blank(header.text)
                && !is_comment(header.text)
                && !is_rule(header.text)
                && is_rule(rule.text)
        }
        _ => false,
    }
}

/// Read a ruled file.
pub fn read(name: &str, text: &str) -> Result<Ruled, Refused> {
    let all = lines(text);
    let mut legend = Legend::default();
    let mut legend_lines: Vec<usize> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut at = 0usize;
    while at < all.len() {
        let line = &all[at];
        if is_blank(line.text) {
            at += 1;
        } else if is_comment(line.text) {
            note_legend(name, line, &mut legend, &mut legend_lines)?;
            at += 1;
        } else {
            let (block, next) = block_at(name, &all, at)?;
            blocks.push(block);
            at = next;
        }
    }
    if blocks.is_empty() {
        return Err(Refused::flat(format!(
            "{name}: no block - a ruled table is a title line, a line of column titles, a rule of dashes and its rows"
        )));
    }
    Ok(Ruled {
        name: name.to_string(),
        legend,
        blocks,
    })
}

/// A `# CODE: label` line, kept in the legend. Any other comment is ignored.
fn note_legend(
    name: &str,
    line: &Line<'_>,
    legend: &mut Legend,
    legend_lines: &mut Vec<usize>,
) -> Result<(), Refused> {
    let body = line.text.trim_start().trim_start_matches('#').trim();
    let Some((code, label)) = body.split_once(':') else {
        return Ok(());
    };
    let (code, label) = (code.trim(), label.trim());
    let is_code = !code.is_empty()
        && code.chars().count() <= 12
        && code.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if !is_code || label.is_empty() {
        return Ok(());
    }
    match legend
        .entries
        .iter()
        .position(|(held, _)| held.eq_ignore_ascii_case(code))
    {
        Some(at) if legend.entries[at].1 != label => Err(Refused::flat(format!(
            "{name}: line {} gives the code `{code}` the label `{label}`, and line {} gave it `{}` - which one a pick means cannot be told",
            line.number, legend_lines[at], legend.entries[at].1
        ))),
        Some(_) => Ok(()),
        None => {
            legend.entries.push((code.to_string(), label.to_string()));
            legend_lines.push(line.number);
            Ok(())
        }
    }
}

fn no_rule(name: &str, title: &Line<'_>) -> Refused {
    Refused::flat(format!(
        "{name}: the block that starts at line {} (`{}`) has no ruled header - the line after its column titles must be a rule of dashes whose runs are the columns, and without it nothing says where one column ends and the next begins (a blank line ends a block)",
        title.number,
        title.text.trim()
    ))
}

/// The block whose title is at `all[at]`, and the index of the line after it.
fn block_at(name: &str, all: &[Line<'_>], at: usize) -> Result<(Block, usize), Refused> {
    let title = &all[at];
    let (Some(header), Some(rule)) = (all.get(at + 1), all.get(at + 2)) else {
        return Err(no_rule(name, title));
    };
    if is_blank(header.text)
        || is_comment(header.text)
        || is_rule(header.text)
        || is_rule(title.text)
        || !is_rule(rule.text)
    {
        return Err(no_rule(name, title));
    }
    let segments = segments_of(rule.text);
    let rule_len = rule.text.chars().count();

    let headers = cells(name, header, &segments, rule, rule_len)?;
    for (rank, header_text) in headers.iter().enumerate() {
        if header_text.is_empty() {
            return Err(Refused::flat(format!(
                "{name}: column {} of the rule (line {}) has no title on line {} - a column nobody names cannot be matched to anything",
                rank + 1,
                rule.number,
                header.number
            )));
        }
    }
    for (rank, header_text) in headers.iter().enumerate() {
        if headers[..rank]
            .iter()
            .any(|other| other.eq_ignore_ascii_case(header_text))
        {
            return Err(Refused::flat(format!(
                "{name}: line {} names the column `{header_text}` more than once - a mapping keys on the column name, so two columns of one name cannot be told apart",
                header.number
            )));
        }
    }

    let mut rows = Vec::new();
    let mut next = at + 3;
    while next < all.len() && !is_blank(all[next].text) {
        let line = &all[next];
        rows.push(Row {
            line: line.number,
            cells: cells(name, line, &segments, rule, rule_len)?,
        });
        next += 1;
    }
    Ok((
        Block {
            title: title.text.trim().to_string(),
            line: title.number,
            headers,
            rows,
        },
        next,
    ))
}

/// The cells of one line under the runs of the rule - or the refusal that says
/// which character is where it should not be.
fn cells(
    name: &str,
    line: &Line<'_>,
    segments: &[(usize, usize)],
    rule: &Line<'_>,
    rule_len: usize,
) -> Result<Vec<String>, Refused> {
    if line.text.contains('\t') {
        return Err(Refused::flat(format!(
            "{name}: line {} holds a tab - the width of a tab is not the file's, so where its cells fall cannot be read",
            line.number
        )));
    }
    let chars: Vec<char> = line.text.chars().collect();
    for (at, c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            continue;
        }
        if at >= rule_len {
            return Err(Refused::flat(format!(
                "{name}: line {} runs on to column {} with `{c}`, past the end of the rule of line {} (column {}) - text beyond the last column would be lost, or read under the wrong title",
                line.number,
                at + 1,
                rule.number,
                rule_len
            )));
        }
        if !segments.iter().any(|(start, end)| at >= *start && at < *end) {
            return Err(Refused::flat(format!(
                "{name}: line {} has `{c}` at column {}, where the rule of line {} has no column - a cell wider than its column, or a column out of line with its rule",
                line.number,
                at + 1,
                rule.number
            )));
        }
    }
    Ok(segments
        .iter()
        .map(|(start, end)| {
            let end = (*end).min(chars.len());
            if *start >= end {
                String::new()
            } else {
                chars[*start..end].iter().collect::<String>().trim().to_string()
            }
        })
        .collect())
}

impl Ruled {
    /// The blocks as one table.
    ///
    /// Every block must have the same column titles (case ignored): a table has
    /// one header, and merging two layouts would put cells under titles they do
    /// not belong to. The three synthetic columns are appended - see the module.
    ///
    /// `decimal` is the decimal separator the numbers are written with; this
    /// format states none.
    pub fn table(&self, decimal: char) -> Result<Table, Refused> {
        let first = &self.blocks[0];
        if let Some(clash) = first.headers.iter().find(|header| is_synthetic(header)) {
            return Err(Refused::flat(format!(
                "{}: the file has a column titled `{clash}`, which this reader uses for its own bookkeeping",
                self.name
            )));
        }
        for block in &self.blocks[1..] {
            let same = block.headers.len() == first.headers.len()
                && block
                    .headers
                    .iter()
                    .zip(&first.headers)
                    .all(|(a, b)| a.eq_ignore_ascii_case(b));
            if !same {
                return Err(Refused::flat(format!(
                    "{}: the block at line {} (`{}`) has other column titles than the block at line {} (`{}`) - they are not one table, and their cells cannot share a header",
                    self.name, block.line, block.title, first.line, first.title
                )));
            }
        }
        let legend = self.legend.encode();
        let mut headers = first.headers.clone();
        headers.extend([
            BLOCK_COLUMN.to_string(),
            LINE_COLUMN.to_string(),
            LEGEND_COLUMN.to_string(),
        ]);
        let mut rows = Vec::new();
        let mut lines = Vec::new();
        for block in &self.blocks {
            for row in &block.rows {
                lines.push(row.line);
                let mut cells = row.cells.clone();
                cells.push(block.title.clone());
                cells.push(row.line.to_string());
                cells.push(legend.clone());
                rows.push(cells);
            }
        }
        Ok(Table {
            name: self.name.clone(),
            headers,
            rows,
            lines,
            dialect: Dialect {
                separator: ' ',
                comment: None,
                skip: 0,
                header: true,
                decimal,
            },
        })
    }
}
