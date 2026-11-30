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
    assert_eq!(read.table.headers, ["line", "trace", "x", "y", "z"]);
    assert_eq!(read.value("surveyName"), Some("SURVEY_A"));
    assert_eq!(read.value("horizonName"), Some("TOP+RESERVOIR+T"));
    assert_eq!(read.value("dataDomain"), Some("TIME"));
    assert_eq!(read.value("surveyType"), Some("3D Survey"));
    assert_eq!(read.table.rows.len(), 2);
    assert_eq!(read.table.rows[1][2], "431951.9225000");
    // 26 comment lines, 3 single values: the first row is line 30.
    assert_eq!(read.lines, [30, 31]);
}

#[test]
fn blanks_around_fields_and_line_ends_are_not_part_of_the_data() {
    let rows = "  100 , 20 ,431964.05, 6348566.03 ,2380.5 \r\n\r\n100,21,431951.9225,6348569.06,2379.9,\r\n";
    let read = read("horizon.dat", &export(rows)).unwrap();
    assert_eq!(
        read.table.rows[0],
        ["100", "20", "431964.05", "6348566.03", "2380.5"]
    );
    // One empty field after a trailing delimiter is accepted.
    assert_eq!(read.table.rows[1].len(), 5);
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
    assert_eq!(read.table.rows[0][4], "2380.5");
}
