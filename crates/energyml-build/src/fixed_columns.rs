//! Reading text laid out in **fixed columns** that the caller declares.
//!
//! The counterpart of [`crate::tabular`] for files that carry no header and no
//! separator: each field sits at known character positions, and only a
//! description written elsewhere (a README, a format sheet) says which. What a
//! column means is the caller's; this module cuts the text where it was told
//! to, and refuses, **with the file line**, whatever it cannot cut safely.
//!
//! # Why the cut is by position and never by blanks
//!
//! A number that fills its field touches the next one: a time of
//! `2793.133` followed by a colour field that begins `163 129 237` is written
//! `2793.133163 129 237`. Splitting on blanks reads that time as
//! `2793.133163` and the colour as two numbers, and nothing flags it - the
//! package is written, complete-looking, and wrong. Cutting at the declared
//! columns reads `2793.133` and `163 129 237`.
//!
//! # The layout
//!
//! A layout is text, `name=start-end` entries separated by `;`, columns
//! counted **from 1** in **characters**, both ends included:
//!
//! ```text
//! x=3-12;y=14-24;z=26-36;flag=52;note?=60-80
//! ```
//!
//! - `flag=52` is the single column 52;
//! - a name followed by `?` is **optional**: a line too short to reach it
//!   holds an empty cell there. Any other column is **required**, and a line
//!   that ends before it begins is refused - a missing field would otherwise
//!   leave the next value to be read from nothing;
//! - two columns may not share a character, and a name may not be declared
//!   twice: both are what a mistyped number looks like.
//!
//! # Tolerance
//!
//! The cell is trimmed (spaces around a value are not part of it), `\r\n` is a
//! line end, and a line of blanks is skipped (counted, not read). A line that
//! ends inside a column is read as far as it goes: files whose trailing blanks
//! were trimmed are common, and the cell is what is there. A **tab** is
//! refused: it is one character to a program and eight columns to the eye, so
//! the positions of the line after it cannot be trusted.

use crate::mesh::Refused;

/// One declared column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Its name, as written in the layout.
    pub name: String,
    /// The first character, counted from 1.
    pub start: usize,
    /// The last character, counted from 1, included.
    pub end: usize,
    /// Whether a line must reach it - see the module.
    pub required: bool,
}

/// The columns of a file, in the order declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The columns.
    pub columns: Vec<Column>,
}

impl Layout {
    /// Read a layout from its text - `x=3-12;y=14-24;note?=60-80`.
    pub fn parse(spec: &str) -> Result<Layout, Refused> {
        let mut columns: Vec<Column> = Vec::new();
        for (at, piece) in spec.split(';').enumerate() {
            let piece = piece.trim();
            if piece.is_empty() {
                // A closing `;` is a habit, not a column.
                continue;
            }
            let bad = |why: &str| {
                Refused::flat(format!(
                    "column layout, entry {} (`{piece}`): {why} - an entry is `name=start-end`, columns counted from 1",
                    at + 1
                ))
            };
            let Some((name, range)) = piece.split_once('=') else {
                return Err(bad("there is no `=`"));
            };
            let name = name.trim();
            let (name, required) = match name.strip_suffix('?') {
                Some(bare) => (bare.trim_end(), false),
                None => (name, true),
            };
            let word = !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
            if !word {
                return Err(bad(
                    "the name is made of letters, digits and `_`, and begins with a letter",
                ));
            }
            let range = range.trim();
            let (first, last) = match range.split_once('-') {
                Some((first, last)) => (first.trim(), last.trim()),
                None => (range, range),
            };
            let number = |text: &str, what: &str| -> Result<usize, Refused> {
                text.parse::<usize>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| bad(&format!("the {what} `{text}` is not a column number from 1")))
            };
            let start = number(first, "first column")?;
            let end = number(last, "last column")?;
            if end < start {
                return Err(bad(&format!("it ends at {end}, before it begins at {start}")));
            }
            if let Some(twin) = columns.iter().find(|one| one.name.eq_ignore_ascii_case(name)) {
                return Err(bad(&format!(
                    "`{name}` is declared twice (already at {}-{})",
                    twin.start, twin.end
                )));
            }
            if let Some(over) = columns.iter().find(|one| start <= one.end && one.start <= end) {
                return Err(bad(&format!(
                    "{start}-{end} shares characters with `{}` ({}-{}): one character carries one value",
                    over.name, over.start, over.end
                )));
            }
            columns.push(Column {
                name: name.to_string(),
                start,
                end,
                required,
            });
        }
        if columns.is_empty() {
            return Err(Refused::flat(
                "column layout: no column is declared - the layout is `name=start-end` entries separated by `;`",
            ));
        }
        Ok(Layout { columns })
    }

    /// The layout back as text, as [`Layout::parse`] reads it.
    pub fn spec(&self) -> String {
        self.columns
            .iter()
            .map(|c| {
                let optional = if c.required { "" } else { "?" };
                if c.start == c.end {
                    format!("{}{optional}={}", c.name, c.start)
                } else {
                    format!("{}{optional}={}-{}", c.name, c.start, c.end)
                }
            })
            .collect::<Vec<_>>()
            .join(";")
    }

    /// The rank of a column, by name, ignoring case.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
    }
}

/// One line of the file, cut into cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its line in the file, counted from 1.
    pub line: usize,
    /// The cells, trimmed, in the layout's order.
    pub cells: Vec<String>,
}

/// A file cut by a layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// The file's name, for a message.
    pub name: String,
    /// The layout it was cut by.
    pub layout: Layout,
    /// The lines that held something, in file order.
    pub rows: Vec<Row>,
    /// How many blank lines were skipped.
    pub blank_lines: usize,
}

/// Cut `text` by `layout`.
pub fn read(name: &str, text: &str, layout: &Layout) -> Result<Table, Refused> {
    let text = text.trim_start_matches('\u{feff}');
    let mut rows: Vec<Row> = Vec::new();
    let mut blank_lines = 0usize;
    for (rank, raw) in text.lines().enumerate() {
        let at = rank + 1;
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() {
            blank_lines += 1;
            continue;
        }
        if line.contains('\t') {
            return Err(Refused::flat(format!(
                "{name}: line {at} holds a tab: a tab is one character to a program and several columns to the eye, so the positions after it cannot be trusted - replace it with blanks"
            )));
        }
        let chars: Vec<char> = line.chars().collect();
        let mut cells: Vec<String> = Vec::with_capacity(layout.columns.len());
        for column in &layout.columns {
            if chars.len() < column.start {
                if column.required {
                    return Err(Refused::flat(format!(
                        "{name}: line {at} has {} character(s) and the column `{}` begins at {} - the line is too short for a field it must carry",
                        chars.len(),
                        column.name,
                        column.start
                    )));
                }
                cells.push(String::new());
                continue;
            }
            let end = column.end.min(chars.len());
            let cell: String = chars[column.start - 1..end].iter().collect();
            cells.push(cell.trim().to_string());
        }
        // A character no column covers is data nobody declared: dropping it
        // would lose a value without a word, so the line is refused instead.
        // Whoever means to ignore a line end declares it as an optional column.
        for (rank, c) in chars.iter().enumerate() {
            let place = rank + 1;
            if c.is_whitespace() {
                continue;
            }
            if !layout
                .columns
                .iter()
                .any(|column| column.start <= place && place <= column.end)
            {
                return Err(Refused::flat(format!(
                    "{name}: line {at}, column {place}: text at column {place} lies outside every declared column - declare it (an optional column `name?={place}-...` when it is to be ignored)"
                )));
            }
        }
        rows.push(Row { line: at, cells });
    }
    Ok(Table {
        name: name.to_string(),
        layout: layout.clone(),
        rows,
        blank_lines,
    })
}

impl Table {
    /// The rank of a column, by name.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.layout.index(name)
    }

    /// The cell of a row, in the column of that rank.
    pub fn text<'a>(&self, row: &'a Row, column: usize) -> &'a str {
        row.cells.get(column).map(String::as_str).unwrap_or("")
    }

    /// A cell read as a finite number, or the refusal that names the file, the
    /// line and the columns.
    pub fn number(&self, row: &Row, column: usize) -> Result<f64, Refused> {
        let cell = self.text(row, column);
        let place = &self.layout.columns[column];
        let wrong = |why: &str| {
            Refused::flat(format!(
                "{}: line {}, columns {}-{} (`{}`): {why} - a number is written with `.` for its decimal separator",
                self.name, row.line, place.start, place.end, place.name
            ))
        };
        if cell.is_empty() {
            return Err(wrong("the cell is empty where a number is expected"));
        }
        match cell.parse::<f64>() {
            Ok(value) if value.is_finite() => Ok(value),
            Ok(_) => Err(wrong(&format!("`{cell}` is not a finite number"))),
            Err(_) => Err(wrong(&format!("`{cell}` is not a number"))),
        }
    }

    /// A cell read as a whole number, or the refusal that names it.
    pub fn integer(&self, row: &Row, column: usize) -> Result<i64, Refused> {
        let cell = self.text(row, column);
        let place = &self.layout.columns[column];
        cell.parse::<i64>().map_err(|_| {
            Refused::flat(format!(
                "{}: line {}, columns {}-{} (`{}`): `{cell}` is not a whole number",
                self.name, row.line, place.start, place.end, place.name
            ))
        })
    }
}
