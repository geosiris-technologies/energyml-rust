//! `fault-sticks` - the faults of a fixed-column file of sticks, each written as
//! a fault, with the colour the file gives it.
//!
//! Every file is fabricated here, in memory, with invented fault names, at the
//! characters the format puts its fields (x 3-12, y 14-24, z 26-36, colour
//! 37-47, flag 52, name 53-100, then the trailing fields from 103). The expected
//! values are the ones typed below - worked out by hand - never what the
//! operation computed.
//!
//! # The fabricated faults
//!
//! `FAULT_A` strikes along x: four sticks at x = 1000, 1100, 1200 and 1300 m,
//! each of three points going down the dip (y grows by 10 m, z by 100 ms each
//! point). The file lists them out of order (1200, 1000, 1300, 1100) and
//! interleaved with the sticks of `FAULT_B` (two sticks, at x = 3000 and 3100),
//! so that ordering along the fault is measured and grouping is by name.
//!
//! # What would make them fail
//!
//! Sticks kept in the file's order; a stick read from two sticks' points because
//! a flag was not checked; the colour read from a cut on blanks; a layout
//! proposed from the first lines and not the whole file; a time written in a
//! frame of metres; a fault with one stick dropped; a colour lost.

use serde_json::{Value, json};

use energyml_build::operation::{Choices, Identity, NewObject, Plan, Registry, When};
use energyml_build::ops::fault_sticks::read_sheet;
use energyml_build::pieces::{Pieces, Source};

/// The layout of the export's README, up to the flag and the name.
const BASE: &str = "x=3-12;y=14-24;z=26-36;colour=37-47;marker?=50;flag=52;name=53-100";
/// The same, with the trailing fields of every line.
const FULL: &str = "x=3-12;y=14-24;z=26-36;colour=37-47;marker?=50;flag=52;name=53-100;remark=103-122;interpreter=123-127;domain=128-139;survey=140-179;xyUnit=180-199;zUnit=200-205";

fn when() -> When {
    When {
        creation: "2026-12-02T00:00:00Z".to_string(),
        originator: "tests/fault_sticks.rs".to_string(),
    }
}

/// `text` written at its first column (from 1) of a line of blanks.
fn put(buf: &mut [char], start: usize, text: &str) {
    for (k, c) in text.chars().enumerate() {
        buf[start - 1 + k] = c;
    }
}

/// One line of the file: the fields where the format puts them.
fn row(x: f64, y: f64, z: f64, colour: [u8; 3], flag: u8, name: &str, tail: bool) -> String {
    let mut buf = vec![' '; 205];
    let right = |buf: &mut [char], end: usize, text: String| {
        put(buf, end + 1 - text.chars().count(), &text);
    };
    right(&mut buf, 12, format!("{x:.3}"));
    right(&mut buf, 24, format!("{y:.3}"));
    // The time fills its field and touches the colour that follows.
    right(&mut buf, 36, format!("{z:.3}"));
    put(
        &mut buf,
        37,
        &format!("{:>3} {:>3} {:>3}", colour[0], colour[1], colour[2]),
    );
    // The export fills column 50 on every line (its README calls it unknown).
    put(&mut buf, 50, "1");
    put(&mut buf, 52, &flag.to_string());
    put(&mut buf, 53, name);
    if tail {
        put(&mut buf, 103, "UNKNOWN");
        put(&mut buf, 123, "STAT");
        put(&mut buf, 128, "TIME");
        put(&mut buf, 140, "SURVEY_A");
        put(&mut buf, 180, "meters");
        put(&mut buf, 200, "ms");
        buf.into_iter().collect()
    } else {
        // A line whose trailing blanks were trimmed.
        buf.into_iter().collect::<String>().trim_end().to_string()
    }
}

/// A stick of three points at `x`, going down the dip from `y`, `z` growing by
/// 100 ms each point from 2000; `reversed` lists it from its bottom to its top.
fn stick(name: &str, colour: [u8; 3], x: f64, y: f64, reversed: bool, tail: bool) -> Vec<String> {
    let mut points: Vec<[f64; 3]> = (0..3)
        .map(|k| [x, y + 10.0 * k as f64, 2000.0 + 100.0 * k as f64])
        .collect();
    if reversed {
        points.reverse();
    }
    points
        .iter()
        .enumerate()
        .map(|(k, p)| row(p[0], p[1], p[2], colour, [1, 2, 3][k], name, tail))
        .collect()
}

const GREEN: [u8; 3] = [0, 153, 0];
const PURPLE: [u8; 3] = [163, 129, 237];

/// The file: `FAULT_A`'s sticks out of order, between those of `FAULT_B`.
fn file(tail: bool) -> String {
    let blocks = [
        stick("FAULT_A", PURPLE, 1200.0, 5000.0, false, tail),
        stick("FAULT_B", GREEN, 3000.0, 7000.0, false, tail),
        stick("FAULT_A", PURPLE, 1000.0, 5000.0, false, tail),
        stick("FAULT_B", GREEN, 3100.0, 7000.0, false, tail),
        stick("FAULT_A", PURPLE, 1300.0, 5000.0, false, tail),
        stick("FAULT_A", PURPLE, 1100.0, 5000.0, false, tail),
    ];
    blocks.iter().flatten().cloned().collect::<Vec<_>>().join("\n") + "\n"
}

fn bag(text: &str) -> Pieces {
    Pieces::empty().with(
        "file",
        Source::Document {
            name: "faults.dat".to_string(),
            content_type: None,
            bytes: text.as_bytes().to_vec(),
        },
    )
}

fn plan(pieces: &Pieces, choices: &Choices) -> Result<Plan, String> {
    Registry::new()
        .plan("fault-sticks", pieces, choices, &Identity::derived(), &when())
        .map_err(|error| error.message())
}

fn planned(pieces: &Pieces, choices: &Choices) -> Plan {
    plan(pieces, choices).unwrap_or_else(|why| panic!("{why}"))
}

/// What a user states: the layout, the frame, a title.
fn choices(columns: &str) -> Choices {
    Choices::new()
        .set("columns", columns)
        .set("sourceEpsg", 23031)
        .set("title", "Faults")
}

fn of_type<'a>(plan: &'a Plan, qualified: &str) -> Vec<&'a NewObject> {
    plan.objects
        .iter()
        .filter(|o| o.qualified_type == qualified)
        .collect()
}

fn titled<'a>(plan: &'a Plan, qualified: &str, title: &str) -> &'a NewObject {
    of_type(plan, qualified)
        .into_iter()
        .find(|o| o.title == title)
        .unwrap_or_else(|| panic!("no {qualified} titled `{title}`"))
}

fn number(plan: &Plan, title: &str) -> f64 {
    plan.activity
        .parameters
        .iter()
        .find(|p| p.title() == title)
        .and_then(|p| p.number())
        .unwrap_or_else(|| panic!("no number `{title}`"))
}

// -- reading ---------------------------------------------------------------------

/// **The sticks are grouped by name, ordered by measure, and the colour is cut by
/// position.** The file lists `FAULT_A`'s sticks at x = 1200, 1000, 1300, 1100
/// between those of `FAULT_B`; they come out at 1000, 1100, 1200, 1300. The
/// colour of `FAULT_A` is `163 129 237`, the time that precedes it ends where its
/// field does.
///
/// Break it: keep the file's order (skip `order_along_fault`); or split the
/// line on blanks.
#[test]
fn sticks_are_grouped_by_name_ordered_by_measure_and_coloured_by_position() {
    let sheet = read_sheet("faults.dat", &file(true), FULL).expect("a sheet");
    assert_eq!(sheet.faults.len(), 2);
    let a = &sheet.faults[0];
    assert_eq!(a.name, "FAULT_A", "faults come in order of appearance");
    let xs: Vec<f64> = a.sticks.iter().map(|s| s[0][0]).collect();
    assert_eq!(xs, vec![1000.0, 1100.0, 1200.0, 1300.0]);
    assert!(a.reordered);
    assert_eq!(a.reversed, 0);
    assert_eq!(a.colour, Some(PURPLE));
    assert!(!a.colour_varies);
    // The time is the one that was typed, not the time and three digits of the colour.
    assert_eq!(a.sticks[0][0][2], 2000.0);
    assert_eq!(a.sticks[0][2], [1000.0, 5020.0, 2200.0]);
    let b = &sheet.faults[1];
    assert_eq!(b.name, "FAULT_B");
    let xs: Vec<f64> = b.sticks.iter().map(|s| s[0][0]).collect();
    assert_eq!(xs, vec![3000.0, 3100.0]);
    assert!(!b.reordered);
    assert_eq!(b.colour, Some(GREEN));

    // What the file states, once for the whole file.
    assert_eq!(sheet.domain.as_ref().map(|d| d.0.as_str()), Some("TIME"));
    assert_eq!(sheet.z_unit.as_ref().map(|d| d.0.as_str()), Some("ms"));
    assert_eq!(sheet.xy_unit.as_ref().map(|d| d.0.as_str()), Some("meters"));
    assert_eq!(sheet.points, 18);
}

/// A stick listed from its bottom to its top is turned: sticks are written top to
/// bottom, the lower end having the greater z.
///
/// Break it: skip `top_down`.
#[test]
fn a_stick_listed_upside_down_is_turned_and_said() {
    let text = [
        stick("FAULT_A", PURPLE, 1000.0, 5000.0, true, true),
        stick("FAULT_A", PURPLE, 1100.0, 5000.0, false, true),
    ]
    .concat()
    .join("\n");
    let sheet = read_sheet("faults.dat", &text, FULL).expect("a sheet");
    let a = &sheet.faults[0];
    assert_eq!(a.reversed, 1);
    for one in &a.sticks {
        assert!(one[0][2] < one[2][2], "{one:?}");
    }
    assert_eq!(a.sticks[0][0], [1000.0, 5000.0, 2000.0]);
}

/// **A flag out of order is refused with its line**: a stick begun inside another,
/// a point flagged 2 or 3 outside a stick, a stick left open, a flag that is none
/// of 1, 2, 3.
///
/// Break it: stop checking the flags (a stick would join the points of two).
#[test]
fn flags_out_of_order_are_refused_with_their_line() {
    let flagged = |flags: &[u8]| -> String {
        flags
            .iter()
            .enumerate()
            .map(|(k, flag)| {
                row(
                    1000.0,
                    5000.0 + k as f64,
                    2000.0 + k as f64,
                    PURPLE,
                    *flag,
                    "FAULT_A",
                    true,
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let cases: [(&[u8], &str); 4] = [
        (&[1, 2, 1, 3], "line 3"),
        (&[2, 3], "line 1"),
        (&[1, 2], "begun at line 1"),
        (&[1, 3, 4], "line 3"),
    ];
    for (flags, word) in cases {
        let why = read_sheet("faults.dat", &flagged(flags), FULL)
            .expect_err(&format!("{flags:?}"))
            .message;
        assert!(why.contains(word), "{flags:?} -> {why}");
    }
    let why = read_sheet("faults.dat", &flagged(&[1, 2, 1, 3]), FULL)
        .expect_err("a stick inside a stick")
        .message;
    assert!(why.contains("begins a stick"), "{why}");
}

/// A number that does not read, and a colour that does not, are refused with the
/// line - never replaced by a zero or a default.
///
/// Break it: `unwrap_or(0.0)` the coordinate, or default the colour.
#[test]
fn a_value_that_does_not_read_is_refused_with_its_line() {
    let good = file(true);
    let bad = good.replacen("1200.000", "12o0.000", 1);
    assert_ne!(good, bad, "the premise");
    let why = read_sheet("faults.dat", &bad, FULL).expect_err("a bad x").message;
    assert!(why.contains("line 1"), "{why}");
    assert!(why.contains("12o0.000"), "{why}");

    let bad_colour = good.replacen("163 129 237", "163 129 abc", 1);
    let why = read_sheet("faults.dat", &bad_colour, FULL)
        .expect_err("a bad colour")
        .message;
    assert!(why.contains("line 1"), "{why}");
    assert!(why.contains("colour"), "{why}");
}

// -- proposing the layout ---------------------------------------------------------------

fn suggested(pieces: &Pieces) -> Option<Value> {
    let registry = Registry::new();
    let operation = registry.get("fault-sticks").expect("registered");
    operation
        .needs(pieces)
        .into_iter()
        .find(|slot| slot.name == "columns")
        .and_then(|slot| slot.suggested)
}

/// **The layout is proposed only when every line follows it - measured.** The
/// fullest one when each line carries the trailing fields, the README's when
/// they are not there, and none when a single line breaks: a proposal read from
/// the first lines would let the rest of the file contradict it.
///
/// Break it: propose from the first line only (a bad line in the middle then
/// leaves a proposal).
#[test]
fn the_layout_is_proposed_only_when_every_line_follows_it() {
    assert_eq!(suggested(&bag(&file(true))), Some(json!(FULL)));
    assert_eq!(suggested(&bag(&file(false))), Some(json!(BASE)));

    // The last line's x is no number: neither layout is true of the file.
    let text = file(true);
    let broken = {
        let at = text.rfind("1100.000").expect("the last stick's x");
        let mut broken = text.clone();
        broken.replace_range(at..at + 8, "11x0.000");
        broken
    };
    assert_ne!(broken, text, "the premise");
    assert_eq!(suggested(&bag(&broken)), None);

    // A flag outside 1, 2, 3 on a line in the middle.
    let lines: Vec<&str> = text.lines().collect();
    let mut middle: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let mut chars: Vec<char> = middle[7].chars().collect();
    chars[51] = '9';
    middle[7] = chars.into_iter().collect();
    assert_eq!(suggested(&bag(&middle.join("\n"))), None);
}

// -- the plan ---------------------------------------------------------------------------------

/// **Each fault is a fault**: its feature, its interpretation, the surface lofted
/// between its sticks and the sticks, all in one frame created here with a time
/// axis; the colours in one set.
///
/// Break it: write the sticks in the file's order (the surface of `FAULT_A` then
/// folds, and the polyline set lists 1200 first), skip the colour set, or create
/// one frame per fault.
#[test]
fn each_fault_is_a_fault_in_one_frame_with_its_colour() {
    let plan = planned(&bag(&file(true)), &choices(FULL));
    assert_eq!(plan.activity.recipe, "fault-sticks");
    assert_eq!(of_type(&plan, "resqml22.BoundaryFeature").len(), 2);
    assert_eq!(of_type(&plan, "resqml22.FaultInterpretation").len(), 2);
    assert_eq!(of_type(&plan, "resqml22.TriangulatedSetRepresentation").len(), 2);
    assert_eq!(of_type(&plan, "resqml22.PolylineSetRepresentation").len(), 2);
    let compounds = of_type(&plan, "eml23.LocalEngineeringCompoundCrs");
    assert_eq!(compounds.len(), 1, "one frame for every fault");
    assert_eq!(number(&plan, "faultCount"), 2.0);
    assert_eq!(number(&plan, "stickCount"), 6.0);
    assert_eq!(number(&plan, "pointCount"), 18.0);

    // The surface of FAULT_A is lofted between four sticks of three nodes.
    let surface = titled(&plan, "resqml22.TriangulatedSetRepresentation", "FAULT_A");
    assert_eq!(surface.json["TrianglePatch"][0]["NodeCount"], json!(12));
    assert_eq!(
        surface.json["TrianglePatch"][0]["Geometry"]["LocalCrs"]["Uuid"],
        json!(compounds[0].uuid)
    );
    let sticks = titled(&plan, "resqml22.PolylineSetRepresentation", "FAULT_A - sticks");
    assert_eq!(
        sticks.json["LinePatch"][0]["NodeCountPerPolyline"]["Values"],
        json!([3, 3, 3, 3])
    );
    assert_eq!(sticks.json["LineRole"], json!("interpretation line"));

    // The domain the file states, on each interpretation.
    for interpretation in of_type(&plan, "resqml22.FaultInterpretation") {
        assert_eq!(
            interpretation.json["Domain"],
            json!("time"),
            "{}",
            interpretation.title
        );
    }

    // The colours: one set, naming every object written for each fault.
    let sets = of_type(&plan, "eml23.GraphicalInformationSet");
    assert_eq!(sets.len(), 1);
    let text = sets[0].json.to_string();
    for fault in ["FAULT_A", "FAULT_B"] {
        for object in plan.objects.iter().filter(|o| {
            o.title == fault
                || o.title == format!("{fault} - sticks")
                || o.title == format!("{fault} - feature")
                || o.title == format!("{fault} - interpretation")
        }) {
            assert!(text.contains(&object.uuid), "`{}` is not coloured", object.title);
        }
    }
    assert!(
        plan.says.iter().any(|n| n.key == "sticks-reordered"),
        "{:?}",
        plan.says.iter().map(|n| n.key).collect::<Vec<_>>()
    );
}

/// A fault with a single stick is written without a surface - it cannot be
/// lofted - and the plan says so.
///
/// Break it: let the single stick refuse the whole file, or drop it unsaid.
#[test]
fn a_fault_with_one_stick_has_no_surface_and_is_not_dropped() {
    let text = [
        stick("FAULT_A", PURPLE, 1000.0, 5000.0, false, true),
        stick("FAULT_A", PURPLE, 1100.0, 5000.0, false, true),
        stick("FAULT_C", GREEN, 2000.0, 6000.0, false, true),
    ]
    .concat()
    .join("\n");
    let plan = planned(&bag(&text), &choices(FULL));
    assert_eq!(of_type(&plan, "resqml22.FaultInterpretation").len(), 2);
    assert_eq!(of_type(&plan, "resqml22.TriangulatedSetRepresentation").len(), 1);
    let lone = titled(&plan, "resqml22.PolylineSetRepresentation", "FAULT_C");
    assert_eq!(lone.json["LineRole"], json!("interpretation line"));
    assert_eq!(lone.role, "sticks");
    assert!(plan.says.iter().any(|n| n.key == "single-stick-faults"));
}

/// A stick whose points all stand at one place (seen in a published export:
/// its first and last point repeated) is no line: it is set aside and said
/// with its lines, and the fault keeps its surface from its other sticks.
///
/// Break it: push every stick, so the loft refuses the whole fault.
#[test]
fn a_stick_with_every_point_at_one_place_is_set_aside_and_said() {
    let point = |flag: u8| row(1050.0, 5000.0, 2000.0, PURPLE, flag, "FAULT_A", true);
    let text = [
        stick("FAULT_A", PURPLE, 1000.0, 5000.0, false, true),
        vec![point(1), point(3)],
        stick("FAULT_A", PURPLE, 1100.0, 5000.0, false, true),
    ]
    .concat()
    .join(
        "
",
    );
    let plan = planned(&bag(&text), &choices(FULL));
    assert_eq!(of_type(&plan, "resqml22.TriangulatedSetRepresentation").len(), 1);
    let note = plan
        .says
        .iter()
        .find(|n| n.key == "stick-degenerate")
        .expect("the stick is said");
    assert!(
        note.detail.contains("FAULT_A") && note.detail.contains("lines 4-5"),
        "{}",
        note.detail
    );
}

/// **Text no declared column covers is refused with its line and column**, on
/// the shape of the real format: the layout that leaves out the marker column (50)
/// or the interpreter column (123-127) is refused, where it used to lose their
/// content without a word.
///
/// Break it: drop the coverage scan in `fixed_columns::read`.
#[test]
fn a_layout_that_leaves_a_filled_column_out_is_refused() {
    let without_marker = FULL.replace("marker?=50;", "");
    let why = read_sheet("faults.dat", &file(true), &without_marker)
        .expect_err("column 50")
        .message;
    assert!(why.contains("line 1") && why.contains("column 50"), "{why}");
    let without_interpreter = FULL.replace("interpreter=123-127;", "");
    let why = read_sheet("faults.dat", &file(true), &without_interpreter)
        .expect_err("columns 123-127")
        .message;
    assert!(why.contains("column 123"), "{why}");
}

/// **A remark and a marker are kept as the file writes them**, in a note and on
/// the fault: `UNKNOWN` is "not stated" and is not a remark; the interpreter
/// column plays the role of the source.
///
/// Break it: stop reading the `remark` or `marker` roles (the values vanish), or
/// treat `UNKNOWN` as a remark.
#[test]
fn remarks_and_markers_are_kept_as_written() {
    let text = file(true).replacen("UNKNOWN", "1998   ", 1);
    let sheet = read_sheet("faults.dat", &text, FULL).expect("a sheet");
    let a = &sheet.faults[0];
    assert_eq!(a.remarks, vec!["1998".to_string()]);
    assert_eq!(a.markers, vec!["1".to_string()]);
    assert_eq!(a.source.as_deref(), Some("STAT"));
    assert!(sheet.faults[1].remarks.is_empty(), "UNKNOWN is not a remark");

    let plan = planned(&bag(&text), &choices(FULL));
    let remarks = plan
        .says
        .iter()
        .find(|n| n.key == "fault-remarks")
        .expect("remarks said");
    assert!(
        remarks.detail.contains("FAULT_A") && remarks.detail.contains("1998"),
        "{}",
        remarks.detail
    );
    assert!(!remarks.detail.contains("FAULT_B"), "{}", remarks.detail);
    assert!(plan.says.iter().any(|n| n.key == "fault-markers"));
}

/// **A fault whose every stick is degenerate is not written, not counted, and
/// named**; the points of a degenerate stick are counted by the points it has,
/// not by the lines between its first and last (its lines are not contiguous
/// when another fault is listed in between).
///
/// Break it: count the fault in `faultCount` again; or count `last + 1 - first`.
#[test]
fn a_fault_with_only_degenerate_sticks_is_named_and_not_counted() {
    let point = |flag: u8| row(1050.0, 5000.0, 2000.0, GREEN, flag, "FAULT_C", true);
    // FAULT_C opens at line 1, FAULT_A's two sticks follow, FAULT_C closes at line 8.
    let text = [
        vec![point(1)],
        stick("FAULT_A", PURPLE, 1000.0, 5000.0, false, true),
        stick("FAULT_A", PURPLE, 1100.0, 5000.0, false, true),
        vec![point(3)],
    ]
    .concat()
    .join("\n");
    let plan = planned(&bag(&text), &choices(FULL));
    assert_eq!(number(&plan, "faultCount"), 1.0, "FAULT_C writes nothing");
    assert_eq!(of_type(&plan, "resqml22.FaultInterpretation").len(), 1);
    let note = plan
        .says
        .iter()
        .find(|n| n.key == "fault-not-written")
        .expect("said");
    assert!(
        note.detail.contains("FAULT_C") && !note.detail.contains("FAULT_A"),
        "{}",
        note.detail
    );
    let set_aside = plan
        .dropped
        .iter()
        .find(|d| d.why.contains("one place"))
        .expect("the degenerate points are counted");
    assert_eq!(
        set_aside.count, 2,
        "two points, though lines 1 and 8 are seven lines apart"
    );
}

/// `fault` chooses one fault; a name the file does not hold is refused naming
/// those it holds.
///
/// Break it: ignore `fault`.
#[test]
fn one_fault_can_be_chosen() {
    let only = planned(&bag(&file(true)), &choices(FULL).set("fault", "FAULT_B"));
    assert_eq!(of_type(&only, "resqml22.BoundaryFeature").len(), 1);
    assert_eq!(number(&only, "faultCount"), 1.0);
    let why = plan(&bag(&file(true)), &choices(FULL).set("fault", "FAULT_Z")).expect_err("no such fault");
    assert!(why.contains("FAULT_A") && why.contains("FAULT_Z"), "{why}");
}

/// What is never assumed: no layout, no domain, no unit - each refused by name; a
/// unit that does not count the domain's quantity is refused naming both.
///
/// Break it: default the unit to milliseconds, or the domain to time.
#[test]
fn what_the_file_does_not_say_is_asked_for_and_never_assumed() {
    // No layout, and a file no layout is true of: nothing is proposed either.
    let why = plan(
        &bag("some words, and no fixed columns\n"),
        &Choices::new().set("sourceEpsg", 23031).set("title", "Faults"),
    )
    .expect_err("no layout");
    assert!(why.contains("columns"), "{why}");

    // The README's layout reaches no domain and no unit: they are asked for.
    let why = plan(&bag(&file(false)), &choices(BASE)).expect_err("no domain");
    assert!(why.contains("domain"), "{why}");
    let why = plan(&bag(&file(false)), &choices(BASE).set("domain", "time")).expect_err("no unit");
    assert!(why.contains("zUom"), "{why}");

    // Given, they plan - and the plan writes no colour for a file without one.
    let given = planned(
        &bag(&file(false)),
        &choices(BASE).set("domain", "time").set("zUom", "ms"),
    );
    assert_eq!(of_type(&given, "resqml22.FaultInterpretation").len(), 2);

    // A length for a time, whether the file states the domain or the caller does.
    let why = plan(&bag(&file(true)), &choices(FULL).set("zUom", "m")).expect_err("metres for a time");
    assert!(why.contains("zUom") && why.contains("time"), "{why}");
    let why = plan(
        &bag(&file(false)),
        &choices(BASE).set("domain", "time").set("zUom", "m"),
    )
    .expect_err("metres for a time");
    assert!(why.contains("zUom") && why.contains("time"), "{why}");

    // A unit of the right quantity that is not the file's: the caller's word
    // wins, and the plan says it.
    let seconds = planned(&bag(&file(true)), &choices(FULL).set("zUom", "s"));
    assert!(seconds.says.iter().any(|n| n.key == "z-unit-overridden"));
}

/// A file that states its x and y in another unit than metres is refused: the
/// positions are written as they are.
///
/// Break it: skip the unit check.
#[test]
fn positions_in_feet_are_refused() {
    let text = file(true).replace("meters", "feet  ");
    let why = plan(&bag(&text), &choices(FULL)).expect_err("feet");
    assert!(why.contains("metres"), "{why}");
}

/// A file without colours writes no colour set, and says so.
///
/// Break it: write an empty set.
#[test]
fn a_file_without_colours_writes_no_colour_set() {
    // The colour field and the other fields the layout does not use are declared
    // under names no role claims: a character outside every column is refused.
    let layout = "x=3-12;y=14-24;z=26-36;unusedColour?=37-47;marker?=50;flag=52;name=53-100;unusedRemark?=103-127;domain=128-139;unusedSurvey?=140-199;zUnit=200-205";
    let plan = planned(&bag(&file(true)), &choices(layout));
    assert!(of_type(&plan, "eml23.GraphicalInformationSet").is_empty());
    assert!(plan.says.iter().any(|n| n.key == "no-colour"));
}
