//! The OpenWorks `MappingPolygon` export reader - a header that declares where
//! each field of each record sits, a set record, then polygons.
//!
//! Every text is fabricated here, in memory, in the shape of the format: the
//! `!` block (units, cartographic system, the format definition with a
//! `Location` for the marker and for each item), the set record, then
//! polygons, each with its marker line, its values line and its points. The
//! names and the numbers are invented; the expected values are the ones typed
//! below, never what the reader returned.
//!
//! # What would make them fail
//!
//! Columns counted in the reader instead of read from the header; a point count
//! that is not checked against the points read; a coordinate that does not
//! read taken as zero; a blank line inside a record's values taken for a
//! separator; a second set read as a polygon.

use energyml_build::openworks_polygons::{head, read, recognises};

/// Characters of `cells` placed at their first column (counted from 1) on a line
/// of `width` blanks.
fn line(width: usize, cells: &[(usize, &str)]) -> String {
    let mut buf = vec![' '; width];
    for (start, text) in cells {
        for (k, c) in text.chars().enumerate() {
            buf[start - 1 + k] = c;
        }
    }
    buf.into_iter().collect()
}

/// The `!` block. `shift` moves the declared columns of the three coordinates,
/// so that a reader that counted columns itself would read nothing.
pub(crate) fn header(shift: usize) -> String {
    let (x1, x2) = (1 + shift, 20 + shift);
    let (y1, y2) = (21 + shift, 40 + shift);
    let (z1, z2) = (41 + shift, 60 + shift);
    format!(
        "!\n\
         ! Export measurement system: Acme Standard\n\
         !   default depth measure unit: meters\n\
         !   default seismic time unit: ms\n\
         !   default slowness unit: us/m\n\
         !\n\
         ! Export cartographic reference system:\n\
         !\n\
         !  name            : ACME_UTM31_P23031_T9\n\
         !  epsg code       : 23031\n\
         !  coordinate units: meters\n\
         !\n\
         !    datum:\n\
         !      name     : Example Datum\n\
         !      epsg code: 6230\n\
         !\n\
         ! Source cartographic reference system:\n\
         !\n\
         !  name            : ACME_UTM31_P23031_T9\n\
         !  epsg code       : 23031\n\
         !  coordinate units: meters\n\
         !\n\
         ! Export Format Definition:\n\
         !\n\
         !   > Section name:MappingPolySet\n\
         !\n\
         !     Not fixed lines per record.\n\
         !\n\
         !     Marker:\n\
         !       value:New Mapping Polygon Set, version 1.1\n\
         !       trigger:false\n\
         !         Location: line number: 1, start column: 1, end column: 36\n\
         !\n\
         !     Item:surfaceName                location: line number: 2, start column: 1, end column: 41\n\
         !     Item:polygonSetName             location: line number: 2, start column: 43, end column: 84\n\
         !     Item:dataSource                 location: line number: 2, start column: 86, end column: 92\n\
         !     Item:workingDatum               location: line number: 2, start column: 94, end column: 104\n\
         !     Item:depthDomain                location: line number: 2, start column: 106, end column: 119\n\
         !     Item:minX                       location: line number: 3, start column: 1, end column: 20\n\
         !     Item:maxX                       location: line number: 3, start column: 21, end column: 40\n\
         !     Item:minY                       location: line number: 3, start column: 41, end column: 60\n\
         !     Item:maxY                       location: line number: 3, start column: 61, end column: 80\n\
         !     Item:remark                     location: line number: 4, start column: 1, end column: 120\n\
         !       > Section name:MappingPolygon\n\
         !\n\
         !         Marker:\n\
         !           value:Mapping Polygon\n\
         !           trigger:false\n\
         !             Location: line number: 6, start column: 1, end column: 15\n\
         !\n\
         !         Item:fault                      location: line number: 6, start column: 20, end column: 71\n\
         !         Item:polySeqNo                  location: line number: 6, start column: 73, end column: 83\n\
         !         Item:workingDatum               location: line number: 7, start column: 1, end column: 10\n\
         !         Item:depthDomain                location: line number: 7, start column: 11, end column: 24\n\
         !         Item:numPoints                  location: line number: 7, start column: 26, end column: 36\n\
         !         Item:noDataValue                location: line number: 7, start column: 38, end column: 48\n\
         !         Item:polygonType                location: line number: 7, start column: 50, end column: 60\n\
         !         Item:polygonSetDatatype         location: line number: 7, start column: 62, end column: 103\n\
         !         Item:xCoord                     location: line number: 8, start column: {x1}, end column: {x2}\n\
         !         Item:yCoord                     location: line number: 8, start column: {y1}, end column: {y2}\n\
         !         Item:zValue                     location: line number: 8, start column: {z1}, end column: {z2}\n\
         ! \n"
    )
}

/// The set record: its marker, its names, its bounds, and an empty remark.
pub(crate) fn set_record(surface: &str, name: &str, domain: &str) -> String {
    [
        line(120, &[(1, "New Mapping Polygon Set, version 1.1")]),
        line(
            120,
            &[(1, surface), (43, name), (86, "SRC"), (94, "0"), (106, domain)],
        ),
        line(120, &[(1, "100.0"), (21, "200.0"), (41, "300.0"), (61, "400.0")]),
        line(120, &[]),
    ]
    .join("\n")
        + "\n"
}

/// One polygon record, its points written as the format does: 20 characters
/// each, right-aligned, `shift` blanks before them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn polygon(
    fault: &str,
    seq: &str,
    declared: usize,
    no_data: &str,
    kind: &str,
    of: &str,
    shift: usize,
    points: &[[f64; 3]],
) -> String {
    let mut out = vec![
        line(110, &[(1, "Mapping Polygon"), (20, fault), (73, seq)]),
        line(
            110,
            &[
                (1, "0"),
                (11, "TIME"),
                (26, declared.to_string().as_str()),
                (38, no_data),
                (50, kind),
                (62, of),
            ],
        ),
    ];
    for p in points {
        out.push(format!(
            "{}{:>20.2}{:>20.2}{:>20.7}",
            " ".repeat(shift),
            p[0],
            p[1],
            p[2]
        ));
    }
    out.join("\n") + "\n"
}

pub(crate) const TRIANGLE: [[f64; 3]; 4] = [
    [10.0, 10.0, 100.0],
    [20.0, 10.0, 110.0],
    [20.0, 20.0, 120.0],
    [10.0, 10.0, 100.0],
];
pub(crate) const SQUARE: [[f64; 3]; 5] = [
    [0.0, 0.0, 1.0],
    [5.0, 0.0, 2.0],
    [5.0, 5.0, 3.0],
    [0.0, 5.0, 4.0],
    [0.0, 0.0, 1.0],
];

pub(crate) fn export(shift: usize) -> String {
    format!(
        "{}{}{}{}",
        header(shift),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "2", 4, "", "EXCLUSIVE", "FAULT", shift, &TRIANGLE),
        polygon("UNKNOWN", "1", 5, "", "EXCLUSIVE", "FAULT", shift, &SQUARE),
    )
}

/// The file line (from 1) of the first line that starts with `start`.
fn line_of(text: &str, start: &str, nth: usize) -> usize {
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.starts_with(start))
        .nth(nth)
        .map(|(rank, _)| rank + 1)
        .expect("the line is there")
}

/// **The export is read where its header says**: the units and the system it
/// states, the names of the set, the bounds, and each polygon with its points
/// and the file line of each.
///
/// Break it: read the header's EPSG code from the datum block (it would be
/// 6230); or take the polygon's values from the wrong line of its record.
#[test]
fn a_declared_export_is_read_where_its_header_says() {
    let text = export(0);
    assert!(recognises(&text));
    let read = read("polygons.dat", &text).expect("an export");
    let header = &read.header;
    assert_eq!(
        header.system_epsg,
        Some(23031),
        "the system's own code, not the datum's"
    );
    assert_eq!(header.system_name.as_deref(), Some("ACME_UTM31_P23031_T9"));
    assert_eq!(header.system_units.as_deref(), Some("meters"));
    assert_eq!(header.unit_of("seismic time"), Some("ms"));
    assert_eq!(header.unit_of("depth measure"), Some("meters"));
    assert_eq!(header.sections.len(), 2);

    assert_eq!(read.set.surface_name, "UNKNOWN");
    assert_eq!(read.set.polygon_set_name, "Set A");
    assert_eq!(read.set.depth_domain, "TIME");
    assert_eq!(read.set.data_source, "SRC");
    assert_eq!(read.set.bounds, Some([100.0, 200.0, 300.0, 400.0]));

    assert_eq!(read.polygons.len(), 2);
    let first = &read.polygons[0];
    assert_eq!(first.points, TRIANGLE.to_vec());
    assert_eq!(first.declared_points, 4);
    assert_eq!(first.polygon_type, "EXCLUSIVE");
    assert_eq!(first.set_datatype, "FAULT");
    assert_eq!(first.sequence, "2");
    assert_eq!(first.fault, "UNKNOWN");
    let marker = line_of(&text, "Mapping Polygon", 0);
    assert_eq!(first.line, marker);
    assert_eq!(first.lines, vec![marker + 2, marker + 3, marker + 4, marker + 5]);
    let second = &read.polygons[1];
    assert_eq!(second.points, SQUARE.to_vec());
    assert_eq!(second.line, line_of(&text, "Mapping Polygon", 1));
}

/// **The columns are the header's**: with the coordinates declared four
/// characters to the right, and written there, the same points are read.
///
/// Break it: hard-code the characters of the coordinates in the reader.
#[test]
fn the_columns_are_the_ones_the_header_declares() {
    let read = read("polygons.dat", &export(4)).expect("an export");
    assert_eq!(read.polygons[0].points, TRIANGLE.to_vec());
    assert_eq!(read.polygons[1].points, SQUARE.to_vec());
}

/// **A point count that is not the declared one is refused**, naming the
/// polygon's line - in both directions.
///
/// Break it: stop comparing `numPoints` with the points read.
#[test]
fn a_wrong_number_of_points_is_refused_with_its_line() {
    // Declares 5, holds 4.
    let text = format!(
        "{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "2", 5, "", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
    );
    let why = read("polygons.dat", &text)
        .expect_err("a count that does not add up")
        .why;
    let marker = line_of(&text, "Mapping Polygon", 0);
    assert!(why.contains(&format!("line {marker}")), "{why}");
    assert!(why.contains("declares 5 point(s) and 4 are read"), "{why}");

    // Declares 3, holds 4.
    let text = format!(
        "{}{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "2", 3, "", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
        polygon("UNKNOWN", "1", 5, "", "EXCLUSIVE", "FAULT", 0, &SQUARE),
    );
    let why = read("polygons.dat", &text).expect_err("too many points").why;
    assert!(why.contains("declares 3 point(s) and 4 are read"), "{why}");
    assert!(why.contains("the next marker at line"), "{why}");
}

/// A coordinate that is not a number is refused with its file line and the
/// characters it sits at - never read as zero.
///
/// Break it: `unwrap_or(0.0)` the coordinate.
#[test]
fn a_coordinate_that_is_not_a_number_is_refused_with_its_line() {
    let good = export(0);
    // The first value written with two decimals is the x of the first point.
    let bad = good.replacen(
        &format!("{:>20.2}", TRIANGLE[0][0]),
        &format!("{:>20}", "12,5"),
        1,
    );
    assert_ne!(bad, good, "the premise: a value was replaced");
    let why = read("polygons.dat", &bad)
        .expect_err("a coordinate that does not read")
        .why;
    let marker = line_of(&bad, "Mapping Polygon", 0);
    assert!(why.contains(&format!("line {}", marker + 2)), "{why}");
    assert!(why.contains("`12,5`"), "{why}");
    assert!(why.contains("characters 1-20"), "{why}");
}

/// A z equal to the no-data value the polygon states is refused: a point
/// without a z has no place in a ring.
///
/// Break it: skip the comparison with the no-data value.
#[test]
fn the_no_data_value_is_not_a_height() {
    let text = format!(
        "{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "2", 4, "100.0", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
    );
    let why = read("polygons.dat", &text).expect_err("z = no data").why;
    assert!(why.contains("no-data"), "{why}");
}

/// The text with `extra` appended to its `number`-th line (from 1).
fn with_text_on(text: &str, number: usize, extra: &str) -> String {
    text.lines()
        .enumerate()
        .map(|(rank, l)| {
            if rank + 1 == number {
                format!("{l}{extra}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// **Text outside every column the header declares is refused, with its line and
/// column**, in a point line, in a polygon's values and in the set record: it
/// used to be lost without a word.
///
/// Break it: remove the `covered` calls in the reader (the text is then
/// silently dropped).
#[test]
fn text_outside_the_declared_columns_is_refused() {
    let text = export(0);
    let marker = line_of(&text, "Mapping Polygon", 0);

    // Past the z of the first point (characters 41-60).
    let why = read("polygons.dat", &with_text_on(&text, marker + 2, "  QQ"))
        .expect_err("text after a point")
        .why;
    assert!(why.contains(&format!("line {}", marker + 2)), "{why}");
    assert!(why.contains("column 63"), "{why}");
    assert!(why.contains("outside"), "{why}");

    // On the values line of the polygon (110 characters), past its last item (62-103).
    let why = read("polygons.dat", &with_text_on(&text, marker + 1, "XY"))
        .expect_err("text after the polygon's values")
        .why;
    assert!(why.contains(&format!("line {}", marker + 1)), "{why}");
    assert!(why.contains("column 111"), "{why}");

    // In the set record: past the declared remark (1-120) of its last line.
    let set_last = line_of(&text, "New Mapping Polygon Set", 0) + 3;
    let why = read("polygons.dat", &with_text_on(&text, set_last, "ZZ"))
        .expect_err("text after the remark")
        .why;
    assert!(why.contains(&format!("line {set_last}")), "{why}");
    assert!(why.contains("column 121"), "{why}");
}

/// **A no-data value in x or y is refused as one in z is**: a point with a
/// missing coordinate has no place in a polygon.
///
/// Break it: compare the no-data value with z only.
#[test]
fn the_no_data_value_is_no_coordinate_at_all() {
    let text = format!(
        "{}{}{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "2", 4, "10.0", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
    );
    let why = read("polygons.dat", &text).expect_err("x = no data").why;
    assert!(why.contains("x equals the no-data"), "{why}");
}

/// A blank line between records is skipped; the set's blank remark line is a
/// value, not a separator; and a second polygon set is refused, not read as a
/// polygon.
///
/// Break it: skip blank lines inside a record's own lines (the remark would eat
/// the first polygon's marker), or let a set marker through.
#[test]
fn blank_lines_and_a_second_set_are_handled_by_what_they_are() {
    let text = format!(
        "{}{}\n{}\n{}",
        header(0),
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "2", 4, "", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
        polygon("UNKNOWN", "1", 5, "", "EXCLUSIVE", "FAULT", 0, &SQUARE),
    );
    let read_all = read("polygons.dat", &text).expect("blank lines between records");
    assert_eq!(read_all.polygons.len(), 2);

    let twice = format!(
        "{}{}{}",
        export(0),
        set_record("UNKNOWN", "Set B", "TIME"),
        polygon("UNKNOWN", "1", 5, "", "EXCLUSIVE", "FAULT", 0, &SQUARE),
    );
    let why = read("polygons.dat", &twice).expect_err("a second set").why;
    assert!(why.contains("second polygon set"), "{why}");
}

/// A file that does not declare itself is not recognised and is refused by what
/// is missing: no `!` block, one section only, an item the reading needs.
///
/// Break it: let `recognises` answer true for a `#` block, or default the
/// location of `numPoints`.
#[test]
fn a_file_that_does_not_declare_itself_is_refused_by_what_is_missing() {
    let sheet = "#\n# Item:x line number: 3 delimiter field number: 1\n1,2,3\n";
    assert!(!recognises(sheet));
    assert!(read("polygons.dat", sheet).is_err());

    let one_section = header(0).replace("Section name:MappingPolygon", "Section name:Other");
    assert!(!recognises(&one_section));

    let no_count = header(0)
        .lines()
        .filter(|l| !l.contains("Item:numPoints"))
        .collect::<Vec<_>>()
        .join("\n");
    let text = format!(
        "{no_count}\n{}{}",
        set_record("UNKNOWN", "Set A", "TIME"),
        polygon("UNKNOWN", "2", 4, "", "EXCLUSIVE", "FAULT", 0, &TRIANGLE),
    );
    let why = read("polygons.dat", &text).expect_err("no numPoints").why;
    assert!(why.contains("numPoints"), "{why}");
}

/// What a proposal needs - the names and the system - is read from the head of
/// the file, without its polygons.
///
/// Break it: have `head` read the polygons (a truncated last polygon would then
/// refuse).
#[test]
fn the_head_gives_the_set_and_the_system_without_the_polygons() {
    let text = export(0);
    let cut = text
        .lines()
        .take(text.lines().count() - 3)
        .collect::<Vec<_>>()
        .join("\n");
    let (header, set) = head("polygons.dat", &cut).expect("the head");
    assert_eq!(header.system_epsg, Some(23031));
    assert_eq!(set.polygon_set_name, "Set A");
}
