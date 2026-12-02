//! Fixed-column reading - a layout declared by the caller, a cut by position.
//!
//! Every text is fabricated here, in memory. The expected cells are the ones
//! typed below, worked out by hand from the columns - never what the reader
//! returned.
//!
//! # What would make them fail
//!
//! A cut on blanks instead of positions (the time that touches its colour); a
//! number that does not read passed on as zero; a line too short for a
//! required field read as if the field were empty; a tab counted as one
//! column; a blank line or a `\r` read as data; two columns that share a
//! character accepted.

use energyml_build::fixed_columns::{Layout, read};

/// A time that fills its field (`2793.133`, columns 1-8) touches the colour that
/// follows (`163 129 237`, columns 9-19): the line reads `2793.133163 129 237`.
const TOUCHING: &str = "2793.133163 129 237 1\n";

/// **The cut is by position, never by blanks.** Cutting on blanks reads the time
/// as `2793.133163` - three digits of a colour in it - and the colour as two
/// numbers.
///
/// Break it: have `read` split the line on whitespace (take `split_whitespace`
/// cells in place of the declared characters): the time reads 2793.133163.
#[test]
fn a_time_that_touches_its_colour_is_cut_where_the_layout_says() {
    let layout = Layout::parse("z=1-8;colour=9-19;flag=21").expect("a layout");
    let table = read("faults.dat", TOUCHING, &layout).expect("a table");
    assert_eq!(table.rows.len(), 1);
    let row = &table.rows[0];
    let z = table.index("z").expect("z");
    let colour = table.index("colour").expect("colour");
    assert_eq!(table.number(row, z).expect("a number"), 2793.133);
    assert_eq!(table.text(row, colour), "163 129 237");
    assert_eq!(table.text(row, table.index("flag").expect("flag")), "1");
    // The trap, stated: a cut on blanks would have read the first word as the time.
    assert_eq!(TOUCHING.split_whitespace().next(), Some("2793.133163"));
}

/// **A number that does not read is refused, with its file line** - the line
/// counts the blank one before it, so that it is the line an editor shows.
///
/// Break it: have `number` return `0.0` for a cell that does not parse; or count
/// the lines read instead of the lines of the file.
#[test]
fn an_unreadable_number_is_refused_with_its_line() {
    let layout = Layout::parse("x=1-6;y=8-13").expect("a layout");
    let text = "  12.5   40.0\n\n  1x.5   41.0\n";
    let table = read("faults.dat", text, &layout).expect("the cut itself succeeds");
    let x = table.index("x").expect("x");
    assert_eq!(
        table.number(&table.rows[0], x).expect("the first line reads"),
        12.5
    );
    let why = table
        .number(&table.rows[1], x)
        .expect_err("the third line does not")
        .why;
    assert!(why.contains("line 3"), "{why}");
    assert!(why.contains("`x`"), "{why}");
    assert!(why.contains("1x.5"), "{why}");
    assert_eq!(
        table.rows[1].line, 3,
        "a blank line is skipped, and still counted"
    );
    assert_eq!(table.blank_lines, 1);

    // An empty cell is no number either.
    let layout = Layout::parse("x=1-6;y?=8-13").expect("a layout");
    let table = read("faults.dat", "  12.5\n", &layout).expect("the cut");
    let y = table.index("y").expect("y");
    let why = table.number(&table.rows[0], y).expect_err("nothing there").why;
    assert!(why.contains("empty"), "{why}");
}

/// A line that ends before a **required** column is refused with its number; an
/// **optional** column on the same line is an empty cell; a line that ends
/// **inside** a column is read as far as it goes.
///
/// Break it: let a required column fall back to an empty cell; or refuse a line
/// that ends inside a column.
#[test]
fn a_short_line_is_refused_only_where_a_field_is_missing() {
    let required = Layout::parse("x=1-4;note=10-14").expect("a layout");
    let why = read("faults.dat", "1234 5\n12\n", &required)
        .expect_err("the first line stops before column 10")
        .why;
    assert!(why.contains("line 1"), "{why}");
    assert!(why.contains("`note`"), "{why}");

    let optional = Layout::parse("x=1-4;note?=10-14").expect("a layout");
    let table = read("faults.dat", "1234\n1234     abc\n1234     abcde\n", &optional).expect("a table");
    let note = table.index("note").expect("note");
    assert_eq!(
        table.text(&table.rows[0], note),
        "",
        "an optional column past the end of the line is empty"
    );
    assert_eq!(
        table.text(&table.rows[1], note),
        "abc",
        "a line that ends inside the column is read as far as it goes"
    );
    assert_eq!(
        table.text(&table.rows[2], note),
        "abcde",
        "a full column is read whole"
    );
}

/// **Text no declared column covers is refused, not dropped.** A character
/// between two columns, or after the last one, is a value nobody declared;
/// the cut used to lose it without a word. The refusal names the line and the
/// column. Blanks outside the columns are fine, and declaring the line end as
/// an optional column is how a caller says it means to ignore it.
///
/// Break it: remove the coverage scan after the cut in `read` (text between
/// columns, or after the last one, then vanishes again).
#[test]
fn text_outside_every_declared_column_is_refused() {
    let layout = Layout::parse("x=1-4;y=8-11").expect("a layout");
    // Column 6 sits between the two columns.
    let why = read("faults.dat", "1234  Q 5678\n", &layout)
        .expect_err("text between the columns")
        .why;
    assert!(why.contains("line 1"), "{why}");
    assert!(why.contains("column 7"), "{why}");
    assert!(why.contains("outside every declared column"), "{why}");

    // Past the last column, on the second line of the file.
    let why = read("faults.dat", "1234   5678\n1234   5678 tail\n", &layout)
        .expect_err("text after the last column")
        .why;
    assert!(why.contains("line 2"), "{why}");
    assert!(why.contains("column 13"), "{why}");

    // Blanks outside the columns are not data.
    let table = read("faults.dat", "1234   5678      \n", &layout).expect("blanks are fine");
    assert_eq!(table.rows[0].cells, vec!["1234".to_string(), "5678".to_string()]);

    // Declaring the tail makes it a cell, and the line reads.
    let declared = Layout::parse("x=1-4;y=8-11;tail?=13-20").expect("a layout");
    let table = read("faults.dat", "1234   5678 tail\n", &declared).expect("a declared tail");
    assert_eq!(table.rows[0].cells[2], "tail");
}

/// `\r\n`, blank lines and spaces around a value are tolerated; a BOM is not
/// a character of the first column.
///
/// Break it: count `\r` as a character of the last column, or a blank line as a
/// row, or keep the BOM.
#[test]
fn line_ends_blank_lines_and_spaces_are_not_data() {
    let layout = Layout::parse("a=1-4").expect("a layout");
    let text = "\u{feff}  ab\r\n\r\n    \r\n cd \r\n";
    let table = read("faults.dat", text, &layout).expect("a table");
    let cells: Vec<&str> = table.rows.iter().map(|r| r.cells[0].as_str()).collect();
    assert_eq!(cells, vec!["ab", "cd"]);
    let lines: Vec<usize> = table.rows.iter().map(|r| r.line).collect();
    assert_eq!(lines, vec![1, 4]);
    assert_eq!(table.blank_lines, 2);
}

/// A tab is refused: it is one character to a program and several columns to
/// the eye, and the positions after it cannot be trusted.
///
/// Break it: let a line with a tab through.
#[test]
fn a_tab_is_refused_with_its_line() {
    let layout = Layout::parse("a=1-4").expect("a layout");
    let why = read("faults.dat", "ab\nc\td\n", &layout).expect_err("a tab").why;
    assert!(why.contains("line 2"), "{why}");
    assert!(why.contains("tab"), "{why}");
}

/// A layout that is wrong is refused by what is wrong in it: a column that
/// shares characters with another, a name twice, a range backwards, no `=`, a
/// column 0, nothing at all.
///
/// Break it: skip the overlap test, or accept column 0.
#[test]
fn a_layout_that_cannot_be_trusted_is_refused() {
    for (spec, word) in [
        ("x=1-6;y=6-9", "shares characters"),
        ("x=1-6;X=8-9", "twice"),
        ("x=9-3", "before it begins"),
        ("x 1-6", "no `=`"),
        ("x=0-6", "from 1"),
        ("x=a-6", "from 1"),
        ("=1-6", "name"),
        (" ; ", "no column"),
    ] {
        let why = Layout::parse(spec).expect_err(spec).why;
        assert!(why.contains(word), "`{spec}` -> {why}");
    }
}

/// A layout reads back as the text it was written from, a single column in its
/// short form, an optional one with its `?`.
///
/// Break it: drop the `?` in `spec`.
#[test]
fn a_layout_reads_back_as_written() {
    let spec = "x=3-12;flag=52;note?=60-80";
    let layout = Layout::parse(spec).expect("a layout");
    assert_eq!(layout.spec(), spec);
    assert_eq!(layout.columns.len(), 3);
    assert!(layout.columns[0].required && !layout.columns[2].required);
    assert_eq!(layout.index("FLAG"), Some(1), "a name is found whatever its case");
    // A closing `;` is a habit, not a column.
    assert_eq!(Layout::parse("x=1-2;").expect("a layout").columns.len(), 1);
}

/// Characters, not bytes: a column counts what a person sees, so a multi-byte
/// character before a field does not move it.
///
/// Break it: cut by bytes.
#[test]
fn columns_count_characters_not_bytes() {
    let layout = Layout::parse("name=1-4;value=6-9").expect("a layout");
    let table = read("faults.dat", "\u{e9}t\u{e9}! 12.5\n", &layout).expect("a table");
    assert_eq!(
        table.rows[0].cells,
        vec!["\u{e9}t\u{e9}!".to_string(), "12.5".to_string()]
    );
}
