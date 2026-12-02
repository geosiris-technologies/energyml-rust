//! Reading an OpenWorks ASCII export. Every file is fabricated here, in the
//! shape of a horizon export: a comment block that declares the items, the
//! single values, then the rows.

use energyml_build::openworks::{read, recognises};

/// A small horizon export, written the way the format writes it - the comment
/// block's spacing, its spelling of "measurment", trailing blanks included.
fn export(rows: &str) -> String {
    format!(
        "#\n\
         # Export measurment system name: Metric Standard\n\
         #\n\
         # Source cartographic system name: ED50_UTM31N_P23031\n\
         # Target export data file cartographic system name: ED50_UTM31N_P23031\n\
         #\n\
         #   Comments list:\n\
         #     comment:\"#\"\n\
         #   Default delimiter:\",\"\n\
         #   Whitespace not set\n\
         #   > Section name:3DHorizon\n\
         #     Delimited:\n\
         #       repeating:false\n\
         #       delimiter:,\n\
         #       whitespace:false\n\
         #     local delimiter:\",\"\n\
         #     Item:surveyName                line number: 3 delimiter field number: 1       \n\
         #     Item:horizonName               line number: 4 delimiter field number: 1       \n\
         #     Item:dataDomain                line number: 5 delimiter field number: 1       \n\
         #     Item:line                      line number: 6 delimiter field number: 1       \n\
         #     Item:trace                     line number: 6 delimiter field number: 2       \n\
         #     Item:x                         line number: 6 delimiter field number: 3       \n\
         #     Item:y                         line number: 6 delimiter field number: 4       \n\
         #     Item:z                         line number: 6 delimiter field number: 5       \n\
         #     Item:surveyType                 constant:3D Survey\n\
         # \n\
         SURVEY_A\n\
         TOP+RESERVOIR+T\n\
         TIME\n\
         {rows}"
    )
}

const ROWS: &str = "100.0000000,20.0000000,431964.0500000,6348566.0300000,2380.5666504\n\
                    100.0000000,21.0000000,431951.9225000,6348569.0600000,2379.9582520\n";

#[test]
fn the_header_says_what_each_field_is() {
    let text = export(ROWS);
    assert!(recognises(&text));
    let read = read("horizon.dat", &text).unwrap();
    assert_eq!(read.header.section.as_deref(), Some("3DHorizon"));
    assert_eq!(read.header.delimiter, Some(','));
    assert_eq!(read.header.source_system.as_deref(), Some("ED50_UTM31N_P23031"));
    assert_eq!(read.header.measurement_system.as_deref(), Some("Metric Standard"));
    assert!(read.preamble.is_empty());
    assert_eq!(read.records.len(), 1);
    let record = &read.records[0];
    assert_eq!(record.table.headers, ["line", "trace", "x", "y", "z"]);
    assert_eq!(record.value("surveyName"), Some("SURVEY_A"));
    assert_eq!(record.value("horizonName"), Some("TOP+RESERVOIR+T"));
    assert_eq!(record.value("dataDomain"), Some("TIME"));
    assert_eq!(record.value("surveyType"), Some("3D Survey"));
    assert_eq!(record.table.rows.len(), 2);
    assert_eq!(record.table.rows[1][2], "431951.9225000");
    // 26 comment lines, 3 single values: the first row is line 30.
    assert_eq!(record.lines, [30, 31]);
    assert_eq!(record.start, 27);
}

#[test]
fn blanks_around_fields_and_line_ends_are_not_part_of_the_data() {
    let rows = "  100 , 20 ,431964.05, 6348566.03 ,2380.5 \r\n\r\n100,21,431951.9225,6348569.06,2379.9,\r\n";
    let read = read("horizon.dat", &export(rows)).unwrap();
    let table = &read.records[0].table;
    assert_eq!(table.rows[0], ["100", "20", "431964.05", "6348566.03", "2380.5"]);
    // One empty field after a trailing delimiter is accepted.
    assert_eq!(table.rows[1].len(), 5);
}

#[test]
fn a_short_row_is_refused_with_its_line() {
    let rows = "100,20,431964.05,6348566.03,2380.5\n100,21,431951.9225,6348569.06\n";
    let why = read("horizon.dat", &export(rows)).unwrap_err().why;
    assert!(why.contains("line 31"), "{why}");
    assert!(why.contains("4 field(s)"), "{why}");
}

#[test]
fn a_long_row_is_refused_with_its_line() {
    let rows = "100,20,431964.05,6348566.03,2380.5,7\n";
    let why = read("horizon.dat", &export(rows)).unwrap_err().why;
    assert!(why.contains("line 30") && why.contains("6 field(s)"), "{why}");
}

#[test]
fn an_empty_field_is_not_an_absent_value() {
    let rows = "100,20,,6348566.03,2380.5\n";
    let why = read("horizon.dat", &export(rows)).unwrap_err().why;
    assert!(why.contains("line 30") && why.contains("`x`"), "{why}");
}

#[test]
fn a_comment_among_the_rows_is_refused() {
    let rows = "100,20,431964.05,6348566.03,2380.5\n# late\n";
    let why = read("horizon.dat", &export(rows)).unwrap_err().why;
    assert!(why.contains("line 31") && why.contains("comment"), "{why}");
}

#[test]
fn a_file_cut_before_its_single_values_is_refused() {
    let text = export("");
    let cut: String = text.lines().take(28).map(|l| format!("{l}\n")).collect();
    let why = read("horizon.dat", &cut).unwrap_err().why;
    assert!(why.contains("`dataDomain`"), "{why}");
}

#[test]
fn a_table_without_items_is_not_an_openworks_export() {
    let text = "# a comment\n1,2,3\n";
    assert!(!recognises(text));
    let why = read("points.dat", text).unwrap_err().why;
    assert!(why.contains("no `Item:` declaration"), "{why}");
}

#[test]
fn two_items_in_one_field_are_refused() {
    // Only `y` is declared in field 4.
    let text = export(ROWS).replace("delimiter field number: 4", "delimiter field number: 3");
    let why = read("horizon.dat", &text).unwrap_err().why;
    assert!(why.contains("`x`") && why.contains("`y`"), "{why}");
}

#[test]
fn blank_separated_rows_are_read_when_the_header_says_so() {
    let text = export("100 20 431964.05 6348566.03 2380.5\n").replace("whitespace:false", "whitespace:true");
    let read = read("horizon.dat", &text).unwrap();
    assert_eq!(read.header.delimiter, None);
    assert_eq!(read.records[0].table.rows[0][4], "2380.5");
}

// -- what the published exports hold --------------------------------------------

#[test]
fn an_empty_value_line_is_that_value_and_the_first_row_stays_a_row() {
    // The domain line left empty: the value is empty, and the two rows are
    // still two rows at their lines - not the first row read as the domain.
    let text = export(ROWS).replace(
        "TOP+RESERVOIR+T
TIME
",
        "TOP+RESERVOIR+T

",
    );
    let read = read("horizon.dat", &text).unwrap();
    let record = &read.records[0];
    assert_eq!(record.value("dataDomain"), Some(""));
    assert_eq!(record.table.rows.len(), 2);
    assert_eq!(record.lines, [30, 31]);
}

#[test]
fn a_row_where_a_value_is_due_is_refused_naming_the_value() {
    // The domain line missing altogether: the first row stands where it is due.
    let text = export(ROWS).replace(
        "TOP+RESERVOIR+T
TIME
",
        "TOP+RESERVOIR+T
",
    );
    let why = read("horizon.dat", &text).unwrap_err().why;
    assert!(why.contains("line 29") && why.contains("`dataDomain`"), "{why}");
}

#[test]
fn a_stray_line_before_the_comment_block_is_set_aside_and_returned() {
    let text = format!(
        "=
{}",
        export(ROWS)
    );
    assert!(recognises(&text));
    let read = read("horizon.dat", &text).unwrap();
    assert_eq!(read.preamble, [(1, "=".to_string())]);
    let record = &read.records[0];
    assert_eq!(record.value("surveyName"), Some("SURVEY_A"));
    assert_eq!(record.lines, [31, 32]);
}

#[test]
fn a_row_before_the_comment_block_is_refused_and_four_lines_are_no_preamble() {
    let row = "100,20,431964.05,6348566.03,2380.5
";
    let why = read("horizon.dat", &format!("{row}{}", export(ROWS)))
        .unwrap_err()
        .why;
    assert!(why.contains("line 1") && why.contains("shape of a row"), "{why}");

    let four = format!(
        "a
b
c
d
{}",
        export(ROWS)
    );
    assert!(!recognises(&four));
    let three = format!(
        "a
b
c
{}",
        export(ROWS)
    );
    assert!(recognises(&three));
}

#[test]
fn a_second_record_after_the_rows_is_read_as_its_own() {
    let second = "SURVEY_A
BASE+RESERVOIR+T
TIME
101,20,431976.05,6348562.53,2390.5
";
    let text = format!("{}{second}", export(ROWS));
    let read = read("horizon.dat", &text).unwrap();
    assert_eq!(read.records.len(), 2);
    let (first, other) = (&read.records[0], &read.records[1]);
    assert_eq!(first.value("horizonName"), Some("TOP+RESERVOIR+T"));
    assert_eq!(first.table.rows.len(), 2);
    assert_eq!(other.value("horizonName"), Some("BASE+RESERVOIR+T"));
    assert_eq!(other.value("surveyType"), Some("3D Survey"));
    assert_eq!(other.start, 32);
    assert_eq!(other.lines, [35]);
    assert_eq!(other.table.rows[0][4], "2390.5");
}

#[test]
fn a_second_record_cut_short_is_refused_naming_where_it_starts() {
    let cut = format!(
        "{}SURVEY_A
BASE+RESERVOIR+T
",
        export(ROWS)
    );
    let why = read("horizon.dat", &cut).unwrap_err().why;
    assert!(why.contains("`dataDomain`") && why.contains("line 32"), "{why}");

    let rowless = format!(
        "{}SURVEY_A
BASE+RESERVOIR+T
TIME
",
        export(ROWS)
    );
    let why = read("horizon.dat", &rowless).unwrap_err().why;
    assert!(why.contains("line 32") && why.contains("no row"), "{why}");
}
