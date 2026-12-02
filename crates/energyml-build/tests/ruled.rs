//! The ruled table reader, against fabricated files.
//!
//! Every file is built here, in memory, with invented wells and surfaces. The
//! lines are laid out by [`row`] and [`rule`] from a list of column widths, so
//! the positions the tests rely on (where a gap is, how long the rule is) are
//! computed and not counted by eye.
//!
//! # The fabricated file
//!
//! Columns, in widths `[12, 18, 5, 3, 8]`, indented by two spaces: that puts the
//! first column at character positions 2 to 13, its gap at 14, and ends the rule
//! at position 51 (so a character at position 52 or more is past it).

use energyml_build::ruled;
use energyml_build::tabular::{self, Dialect};

const WIDTHS: [usize; 5] = [12, 18, 5, 3, 8];
const INDENT: usize = 2;
const HEADERS: [&str; 5] = ["Well name", "Surface name", "Obs#", "Qlf", "MD"];

/// A line of the table: each cell padded to its column, one space between.
fn row(cells: &[&str]) -> String {
    let mut line = " ".repeat(INDENT);
    for (rank, width) in WIDTHS.iter().enumerate() {
        let text = cells.get(rank).copied().unwrap_or("");
        line.push_str(&format!("{text:<width$}", width = *width));
        if rank + 1 < WIDTHS.len() {
            line.push(' ');
        }
    }
    line
}

/// The rule: a run of dashes per column.
fn rule() -> String {
    let runs: Vec<String> = WIDTHS.iter().map(|w| "-".repeat(*w)).collect();
    format!("{}{}", " ".repeat(INDENT), runs.join(" "))
}

/// A line with one character replaced.
fn with_char(line: &str, at: usize, c: char) -> String {
    let mut chars: Vec<char> = line.chars().collect();
    chars[at] = c;
    chars.into_iter().collect()
}

/// The reference file. Line numbers, from 1:
///
/// ```text
///  1 # Qlf column
///  2 # NR: Not reached
///  3 # NL: Not logged
///  4
///  5 Well Aster 1
///  6   <titles>
///  7   <rule>
///  8   Aster 1 ... 1200.50          (no qualifier)
///  9   Aster 1 ... NR, no depth
/// 10
/// 11 Well Borealis/2 B
/// 12   <titles>
/// 13   <rule>
/// 14   Borealis/2 B ... NL, 1310.00
/// ```
fn lines() -> Vec<String> {
    vec![
        "# Qlf column".to_string(),
        "# NR: Not reached".to_string(),
        "# NL: Not logged".to_string(),
        String::new(),
        "Well Aster 1".to_string(),
        row(&HEADERS),
        rule(),
        row(&["Aster 1", "Alpha Sand Top", "1", "", "1200.50"]),
        row(&["Aster 1", "Beta Shale Top", "1", "NR", ""]),
        String::new(),
        "Well Borealis/2 B".to_string(),
        row(&HEADERS),
        rule(),
        row(&["Borealis/2 B", "Alpha Sand Top", "2", "NL", "1310.00"]),
    ]
}

fn text(lines: &[String]) -> String {
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn read(lines: &[String]) -> Result<ruled::Ruled, String> {
    ruled::read("picks.dat", &text(lines)).map_err(|why| why.to_string())
}

fn failure(lines: &[String]) -> String {
    match read(lines) {
        Ok(read) => panic!("expected a refusal, read {} block(s)", read.blocks.len()),
        Err(why) => why,
    }
}

// -- what is read -----------------------------------------------------------------

#[test]
fn blocks_cells_and_legend_are_read_under_their_rule() {
    let read = read(&lines()).expect("reads");
    assert_eq!(read.blocks.len(), 2);

    let first = &read.blocks[0];
    assert_eq!(first.title, "Well Aster 1");
    assert_eq!(first.line, 5);
    assert_eq!(first.headers, HEADERS);
    assert_eq!(first.rows.len(), 2);
    assert_eq!(first.rows[0].line, 8);
    // A name with a space, an empty cell, a decimal.
    assert_eq!(
        first.rows[0].cells,
        ["Aster 1", "Alpha Sand Top", "1", "", "1200.50"]
    );
    // An empty last cell, though the line ends where the cell does.
    assert_eq!(first.rows[1].line, 9);
    assert_eq!(first.rows[1].cells, ["Aster 1", "Beta Shale Top", "1", "NR", ""]);

    let second = &read.blocks[1];
    assert_eq!(second.title, "Well Borealis/2 B");
    assert_eq!(second.line, 11);
    assert_eq!(second.rows[0].line, 14);
    assert_eq!(
        second.rows[0].cells,
        ["Borealis/2 B", "Alpha Sand Top", "2", "NL", "1310.00"]
    );

    // The legend: codes with their labels; the heading line is not one.
    assert_eq!(read.legend.label("NR"), Some("Not reached"));
    assert_eq!(read.legend.label("nl"), Some("Not logged"));
    assert_eq!(read.legend.label("FP"), None);
    assert_eq!(read.legend.entries().len(), 2);
}

#[test]
fn the_blocks_become_one_table_that_keeps_each_rows_block_line_and_legend() {
    let read = read(&lines()).expect("reads");
    let table = read.table('.').expect("one table");

    assert_eq!(table.headers.len(), HEADERS.len() + 3);
    assert_eq!(table.headers[..HEADERS.len()], HEADERS);
    assert_eq!(table.rows.len(), 3);
    for header in [ruled::BLOCK_COLUMN, ruled::LINE_COLUMN, ruled::LEGEND_COLUMN] {
        assert!(ruled::is_synthetic(header));
        assert!(table.column(header).is_some(), "{header}");
    }
    assert!(!ruled::is_synthetic("MD"));

    let block = table.column(ruled::BLOCK_COLUMN).expect("block");
    let line = table.column(ruled::LINE_COLUMN).expect("line");
    assert_eq!(table.rows[0][block], "Well Aster 1");
    assert_eq!(table.rows[2][block], "Well Borealis/2 B");
    assert_eq!(table.rows[0][line], "8");
    assert_eq!(table.rows[1][line], "9");
    assert_eq!(table.rows[2][line], "14");

    // The legend travels with the table and comes back whole.
    let legend = ruled::legend_of(&table);
    assert_eq!(legend, read.legend);
    assert_eq!(legend.label("NR"), Some("Not reached"));
    // The numbers are read with the decimal the caller gave.
    assert_eq!(table.dialect.number("1200.50"), Some(1200.5));
    let comma = read.table(',').expect("table");
    assert_eq!(comma.dialect.number("1200,50"), Some(1200.5));
}

#[test]
fn blank_lines_carriage_returns_trailing_spaces_and_a_byte_order_mark_are_tolerated() {
    let mut messy = vec![String::new(), String::new()];
    messy.extend(lines().into_iter().map(|line| format!("{line}   ")));
    messy.push(String::new());
    messy.push(String::new());
    let messy = format!("\u{feff}{}", messy.join("\r\n"));

    let tidy = read(&lines()).expect("tidy");
    let read = ruled::read("picks.dat", &messy).expect("messy reads");
    assert_eq!(read.blocks.len(), tidy.blocks.len());
    for (a, b) in read.blocks.iter().zip(&tidy.blocks) {
        assert_eq!(a.title, b.title);
        assert_eq!(a.headers, b.headers);
        let cells = |block: &ruled::Block| block.rows.iter().map(|r| r.cells.clone()).collect::<Vec<_>>();
        assert_eq!(cells(a), cells(b));
    }
    assert_eq!(read.legend, tidy.legend);
    // Two blank lines were added in front: every line number moved by two.
    assert_eq!(read.blocks[0].rows[0].line, 10);
}

#[test]
fn a_ruled_table_is_recognised_and_a_delimited_one_is_not() {
    assert!(ruled::recognises(&text(&lines())));
    assert!(!ruled::recognises("a,b,c\n1,2,3\n4,5,6\n"));
    assert!(!ruled::recognises("a b\n- -\n"));
    assert!(!ruled::recognises(""));
    // An ordinary table still reads through the delimited reader.
    let table = tabular::read("p.csv", "a,b\n1,2\n", Dialect::default()).expect("reads");
    assert_eq!(table.rows, vec![vec!["1".to_string(), "2".to_string()]]);
}

// -- what is refused ----------------------------------------------------------------

#[test]
fn text_in_the_gap_between_two_columns_is_refused_with_its_line() {
    let mut broken = lines();
    // Position 14 is the gap after the first column (2 + 12): a name too wide.
    broken[7] = with_char(&broken[7], 14, 'x');
    let why = failure(&broken);
    assert!(why.contains("line 8"), "{why}");
    assert!(why.contains("column 15"), "{why}");
    assert!(why.contains("picks.dat"), "{why}");
}

#[test]
fn text_before_the_first_column_is_refused_with_its_line() {
    let mut broken = lines();
    broken[13] = with_char(&broken[13], 0, 'x');
    let why = failure(&broken);
    assert!(why.contains("line 14"), "{why}");
}

#[test]
fn text_past_the_end_of_the_rule_is_refused_with_its_line() {
    let mut broken = lines();
    let long = format!("{}   zzz", broken[7]);
    broken[7] = long;
    let why = failure(&broken);
    assert!(why.contains("line 8"), "{why}");
    assert!(why.contains("past the end of the rule"), "{why}");
}

#[test]
fn trailing_spaces_past_the_rule_are_not_text() {
    let mut padded = lines();
    padded[7] = format!("{}{}", padded[7], " ".repeat(30));
    let read = read(&padded).expect("spaces are not text");
    assert_eq!(read.blocks[0].rows[0].cells[4], "1200.50");
}

#[test]
fn a_block_with_no_rule_is_refused_with_the_line_of_its_title() {
    // The title, the titles, and then a row where the rule should be.
    let mut broken = lines();
    broken.truncate(4);
    broken.push("Well Orphan".to_string());
    broken.push(row(&HEADERS));
    broken.push(row(&["Orphan", "Alpha Sand Top", "1", "", "10.00"]));
    let why = failure(&broken);
    assert!(why.contains("line 5"), "{why}");
    assert!(why.contains("no ruled header"), "{why}");
    assert!(why.contains("Well Orphan"), "{why}");

    // A title with nothing after it at all.
    let alone = failure(&["Well Lonely".to_string()]);
    assert!(alone.contains("line 1"), "{alone}");
    assert!(alone.contains("no ruled header"), "{alone}");
}

#[test]
fn a_tab_in_a_block_is_refused_with_its_line() {
    let mut broken = lines();
    // A tab where a gap should be: its width is nobody's.
    broken[7] = with_char(&broken[7], 14, '\t');
    let why = failure(&broken);
    assert!(why.contains("line 8"), "{why}");
    assert!(why.contains("tab"), "{why}");
}

#[test]
fn a_column_with_no_title_and_a_repeated_title_are_refused() {
    let mut nameless = lines();
    nameless[5] = row(&["Well name", "", "Obs#", "Qlf", "MD"]);
    let why = failure(&nameless);
    assert!(why.contains("column 2"), "{why}");
    assert!(why.contains("no title"), "{why}");

    let mut twice = lines();
    twice[5] = row(&["Well name", "Surface name", "Obs#", "qlf", "Qlf"]);
    let why = failure(&twice);
    assert!(why.contains("line 6"), "{why}");
    assert!(why.contains("more than once"), "{why}");
}

#[test]
fn a_code_given_two_labels_is_refused_and_a_file_with_no_block_too() {
    let mut conflicting = lines();
    conflicting.insert(3, "# NR: Not reached at all".to_string());
    let why = failure(&conflicting);
    assert!(why.contains("NR"), "{why}");
    assert!(why.contains("line 4") && why.contains("line 2"), "{why}");

    // The same label twice is no conflict.
    let mut repeated = lines();
    repeated.insert(3, "# NR: Not reached".to_string());
    assert!(read(&repeated).is_ok());

    let nothing = failure(&["# only a legend".to_string(), "# NR: Not reached".to_string()]);
    assert!(nothing.contains("no block"), "{nothing}");
}

#[test]
fn blocks_with_other_column_titles_do_not_make_one_table() {
    let mut other = lines();
    other[11] = row(&["Well name", "Surface name", "Obs#", "Qlf", "Depth"]);
    let read = read(&other).expect("each block reads alone");
    let why = read.table('.').expect_err("two layouts").to_string();
    assert!(why.contains("line 11"), "{why}");
    assert!(why.contains("other column titles"), "{why}");
}

#[test]
fn a_file_that_uses_the_bookkeeping_titles_is_refused_as_a_table() {
    let mut clash = lines();
    clash[5] = row(&["Well name", "Surface name", "Obs#", "Qlf", "(line)"]);
    clash[11] = clash[5].clone();
    let read = read(&clash).expect("reads");
    let why = read.table('.').expect_err("a clash").to_string();
    assert!(why.contains("(line)"), "{why}");
}
