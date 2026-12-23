//! Reading an OpenWorks ASCII export - a format, not a vocabulary.
//!
//! The counterpart of [`crate::tabular`] for the exports an OpenWorks
//! interpretation project writes (`HorizonExport`, fault and 2D exports): a
//! commented block that **describes the file**, a few lines of single values,
//! then delimited rows. What the values mean (a horizon, a fault, which
//! column is a time) is the caller's; this module returns what the file says
//! and knows nothing of EnergyML.
//!
//! # Why the header is read rather than counted
//!
//! The comment block declares, item by item, which line and which field
//! carries what:
//!
//! ```text
//! #     Item:surveyName      line number: 3 delimiter field number: 1
//! #     Item:x               line number: 8 delimiter field number: 3
//! #     Item:surveyType       constant:3D Survey
//! ```
//!
//! Counting lines instead - "skip 58 rows" - breaks on the first export with
//! one more comment line, and a count that includes or excludes the comments
//! is a convention nobody writes down: one reading of it silently drops the
//! first data rows. So the rows are found from the declaration, and every
//! departure from it is refused **with its line number**.
//!
//! # What the line numbers mean
//!
//! The items of the **highest** line number are the repeated data line; the
//! items of lower line numbers are single values, one per line, before the
//! data. They are matched **in line order** to the first non-comment lines of
//! the file. The absolute numbers are not used: in the exports this was
//! written against, the first single value is declared at line 3 and is the
//! first line after the comment block.
//! TODO(verify): what lines 1 and 2 of a record are in the OpenWorks format
//! definition (`.afm.xml`); no document of the format was available.
//!
//! # Records
//!
//! One file may hold **several records** - the single values, then their
//! rows, then the single values of the next one, under the one comment block.
//! A record starts again where a line that is not a row (it has one field, the
//! declared line holding several) follows rows. Each record is returned on its
//! own; which one means what is the caller's.
//!
//! # Tolerance
//!
//! Spaces around a field are not part of it, `\r\n` is a line end, and one
//! empty field after a trailing delimiter is accepted. A blank line among the
//! rows is skipped; a blank line **where a single value is due** is that value,
//! empty - skipping it would make the first row that value, and every value
//! after it one line late. A few lines before the comment block (at most
//! [`PREAMBLE_LINES`], none shaped like a row) are set aside and returned, so
//! the caller can say so. Anything else that does not line up with the
//! declaration is a refusal - a single value that has the shape of a row
//! included, since that is what a missing value line looks like.

use crate::mesh::Refused;
use crate::tabular::{Dialect, Table};

/// One `Item:` of the comment block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Its name, as written (`x`, `surveyName`, `line`).
    pub name: String,
    /// `line number: N`, when the item is read from the file.
    pub line: Option<usize>,
    /// `delimiter field number: N`, when the item is read from the file.
    pub field: Option<usize>,
    /// `constant:VALUE`, when the item is a constant of the export.
    pub constant: Option<String>,
}

/// What the comment block says of the file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Header {
    /// `Section name:` - `3DHorizon`, `2DHorizon`, a fault section…
    pub section: Option<String>,
    /// The field delimiter; `None` means fields are separated by blanks.
    pub delimiter: Option<char>,
    /// `Source cartographic system name:`, as written.
    pub source_system: Option<String>,
    /// `Target export data file cartographic system name:`, as written.
    pub target_system: Option<String>,
    /// `Export measurement system name:`, as written.
    pub measurement_system: Option<String>,
    /// Every item, in the order declared.
    pub items: Vec<Item>,
}

/// One record of an export: its single values and its rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// The single values, by item name: those read from their own line, and
    /// the constants.
    pub values: Vec<(String, String)>,
    /// The rows, under the names of the data items (field order). A field
    /// the declaration does not name is called by its number, from 1.
    pub table: Table,
    /// The file line of each row, for a refusal that names it.
    pub lines: Vec<usize>,
    /// The file line the record starts at: its first single value, or its
    /// first row when it declares none.
    pub start: usize,
}

impl Record {
    /// A single value, by item name, ignoring case.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// An export read: its header and its records, in file order.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    /// What the comment block declares.
    pub header: Header,
    /// The non-blank lines before the comment block, with their file line:
    /// set aside, not read.
    pub preamble: Vec<(usize, String)>,
    /// The records, at least one.
    pub records: Vec<Record>,
}

/// How many lines may stand before the comment block. A stray line or two is
/// what a file handled by hand carries (`=` on the first line was seen); more
/// than that is no longer a header at the top.
pub const PREAMBLE_LINES: usize = 3;

/// The rank (from 0) of the first comment line, when no more than
/// [`PREAMBLE_LINES`] non-blank lines come before it.
fn comment_start(text: &str) -> Option<usize> {
    let mut before = 0usize;
    for (rank, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.starts_with('#') {
            return Some(rank);
        }
        if !line.is_empty() {
            before += 1;
            if before > PREAMBLE_LINES {
                return None;
            }
        }
    }
    None
}

/// Whether this text declares itself an OpenWorks export: a `#` block at the
/// top (after at most [`PREAMBLE_LINES`] stray lines) with at least one
/// `Item:` declaration.
///
/// Read from the bytes on purpose, unlike the formats decided by their name:
/// `.dat` is an extension many unrelated formats share, so the name cannot
/// say which one this is, and the header is the export **stating** it.
pub fn recognises(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}');
    let Some(start) = comment_start(text) else {
        return false;
    };
    text.lines()
        .skip(start)
        .take_while(|l| l.trim_start().starts_with('#') || l.trim().is_empty())
        .any(|l| {
            l.trim_start()
                .trim_start_matches('#')
                .trim_start()
                .starts_with("Item:")
        })
}

/// Read an export.
pub fn read(name: &str, text: &str) -> Result<Export, Refused> {
    let text = text.trim_start_matches('\u{feff}');
    let mut header = Header::default();
    let mut default_delimiter: Option<Option<char>> = None;
    let mut local_delimiter: Option<Option<char>> = None;
    let mut blanks = false;
    let mut body_start = None;

    let Some(comments) = comment_start(text) else {
        return Err(Refused::flat(format!(
            "{name}: no comment block within the first {} lines, so this is not an OpenWorks export \
             (or its header was removed): nothing says which field carries what",
            PREAMBLE_LINES + 1
        )));
    };
    let preamble: Vec<(usize, String)> = text
        .lines()
        .enumerate()
        .take(comments)
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(rank, l)| (rank + 1, l.trim().to_string()))
        .collect();

    for (rank, raw) in text.lines().enumerate().skip(comments) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some(comment) = line.strip_prefix('#') else {
            body_start = Some(rank);
            break;
        };
        let said = comment.trim().trim_start_matches('>').trim();
        if let Some(item) = said.strip_prefix("Item:") {
            header.items.push(item_of(name, rank + 1, item)?);
        } else if let Some(v) = after(said, "Section name:") {
            header.section = Some(v);
        } else if let Some(v) = after(said, "Source cartographic system name:") {
            header.source_system = Some(v);
        } else if let Some(v) = after(said, "Target export data file cartographic system name:") {
            header.target_system = Some(v);
        } else if let Some(v) = after(said, "Export measurement system name:")
            .or_else(|| after(said, "Export measurment system name:"))
        {
            // The second spelling is the one the exports actually write.
            header.measurement_system = Some(v);
        } else if let Some(v) = after(said, "local delimiter:") {
            local_delimiter = Some(delimiter_of(&v));
        } else if let Some(v) = after(said, "Default delimiter:") {
            default_delimiter = Some(delimiter_of(&v));
        } else if let Some(v) = after(said, "whitespace:") {
            blanks = v.eq_ignore_ascii_case("true");
        }
    }

    if header.items.is_empty() {
        return Err(Refused::flat(format!(
            "{name}: no `Item:` declaration in the leading comment block, so this is not an OpenWorks export \
             (or its header was removed): nothing says which field carries what"
        )));
    }
    header.delimiter = if blanks {
        None
    } else {
        local_delimiter.or(default_delimiter).unwrap_or(None)
    };

    // Which items are single values, which the repeated data line.
    let read_items: Vec<&Item> = header.items.iter().filter(|i| i.line.is_some()).collect();
    let Some(data_line) = read_items.iter().filter_map(|i| i.line).max() else {
        return Err(Refused::flat(format!(
            "{name}: every item is a constant, so no line of the file is declared to carry data"
        )));
    };
    let mut data: Vec<&Item> = read_items
        .iter()
        .copied()
        .filter(|i| i.line == Some(data_line))
        .collect();
    data.sort_by_key(|i| i.field.unwrap_or(1));
    for pair in data.windows(2) {
        if pair[0].field == pair[1].field {
            return Err(Refused::flat(format!(
                "{name}: items `{}` and `{}` are both declared at line {data_line}, field {} - one field carries one value",
                pair[0].name,
                pair[1].name,
                pair[0].field.unwrap_or(1)
            )));
        }
    }
    let mut singles: Vec<&Item> = read_items
        .iter()
        .copied()
        .filter(|i| i.line != Some(data_line))
        .collect();
    singles.sort_by_key(|i| i.line);
    for pair in singles.windows(2) {
        if pair[0].line == pair[1].line {
            return Err(Refused::flat(format!(
                "{name}: items `{}` and `{}` are both declared alone on line {} - a single value has its own line",
                pair[0].name,
                pair[1].name,
                pair[0].line.unwrap_or(0)
            )));
        }
    }

    let width = data.iter().filter_map(|i| i.field).max().unwrap_or(1);
    let headers: Vec<String> = (1..=width)
        .map(|f| {
            data.iter()
                .find(|i| i.field.unwrap_or(1) == f)
                .map(|i| i.name.clone())
                .unwrap_or_else(|| f.to_string())
        })
        .collect();

    // A line said to be the shape of a row: when one stands where a single value
    // is, read lines before it are not what the header declares.
    let delimiter = header.delimiter;
    let split = |line: &str| -> Vec<String> {
        let mut cells: Vec<String> = match delimiter {
            Some(d) => line.split(d).map(|c| c.trim().to_string()).collect(),
            None => line.split_whitespace().map(str::to_string).collect(),
        };
        if cells.len() == width + 1 && cells[width].is_empty() {
            cells.pop();
        }
        cells
    };
    for (at, line) in &preamble {
        let cells = split(line);
        if width > 1 && cells.len() == width && cells.iter().all(|c| !c.is_empty()) {
            return Err(Refused::flat(format!(
                "{name}: line {at}, before the comment block, has the shape of a row ({width} fields) - \
                 data above the header is not something this reading can place"
            )));
        }
    }

    // The body: records of the single values in line order, then the rows.
    let constants: Vec<(String, String)> = header
        .items
        .iter()
        .filter_map(|i| i.constant.clone().map(|c| (i.name.clone(), c)))
        .collect();
    let mut records: Vec<Record> = Vec::new();
    let mut current = Draft::new(&constants);
    for (rank, raw) in text.lines().enumerate().skip(body_start.unwrap_or(usize::MAX)) {
        let at = rank + 1;
        let line = raw.trim();
        let due = singles.get(current.read);
        if line.is_empty() {
            // Where a single value is due, once the record has begun, a blank
            // line is that value. Elsewhere it separates nothing and is skipped.
            if let Some(item) = due
                && current.read > 0
            {
                current.values.push((item.name.clone(), String::new()));
                current.read += 1;
            }
            continue;
        }
        if line.starts_with('#') {
            return Err(Refused::flat(format!(
                "{name}: line {at} is a comment after the data began - the comment block is at the top, \
                 and a comment among the rows is not something this reading can place"
            )));
        }
        if let Some(item) = due {
            let cells = split(line);
            if width > 1 && cells.len() == width && cells.iter().all(|c| !c.is_empty()) {
                return Err(Refused::flat(format!(
                    "{name}: line {at} has the shape of a row where the value of `{}` is due - \
                     the line of that value is missing, and reading on would put every value one line late",
                    item.name
                )));
            }
            current.start.get_or_insert(at);
            current.values.push((item.name.clone(), line.to_string()));
            current.read += 1;
            continue;
        }
        let cells = split(line);
        if cells.len() != width {
            // Rows then one field again: the single values of the next record.
            if !singles.is_empty() && !current.rows.is_empty() && width > 1 && cells.len() == 1 {
                records.push(current.finish(name, &headers, delimiter));
                current = Draft::new(&constants);
                current.start = Some(at);
                current.values.push((singles[0].name.clone(), line.to_string()));
                current.read = 1;
                continue;
            }
            return Err(Refused::flat(format!(
                "{name}: line {at} has {} field(s) where the header declares {width} ({}) - \
                 a row that does not line up would put every value after the gap under the wrong item",
                cells.len(),
                headers.join(", ")
            )));
        }
        if let Some(empty) = cells.iter().position(String::is_empty) {
            return Err(Refused::flat(format!(
                "{name}: line {at} leaves `{}` empty - the export declares no absent value, so an empty field is not one",
                headers[empty]
            )));
        }
        current.start.get_or_insert(at);
        current.rows.push(cells);
        current.lines.push(at);
    }
    if let Some(missing) = singles.get(current.read) {
        let of = if records.is_empty() {
            String::new()
        } else {
            format!(" of the record starting line {}", current.start.unwrap_or(0))
        };
        return Err(Refused::flat(format!(
            "{name}: the file ends before the line of `{}`{of}, which the header declares",
            missing.name
        )));
    }
    if !records.is_empty() && current.rows.is_empty() {
        return Err(Refused::flat(format!(
            "{name}: the record starting line {} has its single values and no row - \
             a record cut after its values is not a record",
            current.start.unwrap_or(0)
        )));
    }
    records.push(current.finish(name, &headers, delimiter));

    Ok(Export {
        header,
        preamble,
        records,
    })
}

/// A record being read.
struct Draft {
    values: Vec<(String, String)>,
    /// How many of the declared single values are read.
    read: usize,
    rows: Vec<Vec<String>>,
    lines: Vec<usize>,
    start: Option<usize>,
}

impl Draft {
    fn new(constants: &[(String, String)]) -> Draft {
        Draft {
            values: constants.to_vec(),
            read: 0,
            rows: Vec::new(),
            lines: Vec::new(),
            start: None,
        }
    }

    fn finish(self, name: &str, headers: &[String], delimiter: Option<char>) -> Record {
        Record {
            values: self.values,
            table: Table {
                name: name.to_string(),
                headers: headers.to_vec(),
                rows: self.rows,
                lines: self.lines.clone(),
                dialect: Dialect {
                    separator: delimiter.unwrap_or(' '),
                    comment: Some('#'),
                    skip: 0,
                    header: false,
                    decimal: '.',
                },
            },
            lines: self.lines,
            start: self.start.unwrap_or(0),
        }
    }
}

/// `Item:NAME line number: N delimiter field number: M`, or `Item:NAME constant:VALUE`.
fn item_of(name: &str, at: usize, said: &str) -> Result<Item, Refused> {
    let said = said.trim();
    let (item, rest) = match said.find(|c: char| c.is_whitespace()) {
        Some(cut) => (&said[..cut], said[cut..].trim()),
        None => (said, ""),
    };
    let bad = |why: &str| {
        Refused::flat(format!(
            "{name}: line {at} declares an item that cannot be read: {why}"
        ))
    };
    if item.is_empty() {
        return Err(bad("it has no name"));
    }
    if let Some(constant) = rest.strip_prefix("constant:") {
        return Ok(Item {
            name: item.to_string(),
            line: None,
            field: None,
            constant: Some(constant.trim().to_string()),
        });
    }
    let number = |key: &str| -> Result<Option<usize>, Refused> {
        match rest.find(key) {
            None => Ok(None),
            Some(start) => {
                let digits: String = rest[start + key.len()..]
                    .trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                match digits.parse::<usize>() {
                    Ok(0) | Err(_) => Err(bad(&format!("`{key}` is not followed by a number from 1"))),
                    Ok(n) => Ok(Some(n)),
                }
            }
        }
    };
    let line = number("line number:")?;
    let field = number("delimiter field number:")?;
    if line.is_none() {
        return Err(bad(&format!(
            "`{item}` gives neither a line number nor a constant, so nothing says where its value is"
        )));
    }
    Ok(Item {
        name: item.to_string(),
        line,
        field,
        constant: None,
    })
}

/// The text after a key, unquoted, when the line starts with it.
fn after(said: &str, key: &str) -> Option<String> {
    let rest = said.strip_prefix(key)?;
    Some(rest.trim().trim_matches('"').to_string())
}

/// A declared delimiter: one character, or none for blanks.
fn delimiter_of(said: &str) -> Option<char> {
    let mut chars = said.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_whitespace() => Some(c),
        _ => None,
    }
}
