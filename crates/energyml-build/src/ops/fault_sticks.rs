//! `fault-sticks` - the faults of a fixed-column export of fault sticks, each
//! written as `fault-from-sticks` writes one, with the colour the file gives it.
//!
//! # The format, and why the layout is a setting
//!
//! The file is the kind an interpretation project writes for its faults: no
//! header, no separator, one point per line, each field at fixed characters -
//! a position `x`, `y`, a time or depth `z`, a colour as three whole numbers, a
//! **flag** that says where the point stands on its stick (`1` begins it, `2`
//! continues it, `3` ends it) and the fault's name. Nothing in the file says so:
//! a README does. The operation therefore takes the layout as a setting,
//! `columns` (`x=3-12;y=14-24;...`, see [`crate::fixed_columns`]), and **proposes**
//! one only when it has measured that **every line** of the file follows it
//! (numbers where numbers belong, a flag among 1, 2 and 3): a proposal read
//! from the first lines would be a guess that the rest of the file is allowed to
//! contradict.
//!
//! Fields are cut by position, never by blanks: a time that fills its field
//! touches the colour that follows it, and a split on blanks reads them as one
//! number. Which column plays which role is said by the **name** the layout
//! gives it: `x`, `y`, `z`, `flag`, `name` (required), then `colour`,
//! `source` (or `interpreter`), `remark`, `marker`, `domain`, `survey`, `xyUnit`,
//! `zUnit` (optional). A column no role claims is set aside and listed in the
//! plan; the values of `remark` (other than `UNKNOWN`, which is "not stated") and
//! of `marker` are kept as written, in a note, because the schema has no field
//! for them. Every character of a line must lie in a declared column: text
//! outside them refuses the line.
//!
//! # What is built from the lines
//!
//! - **faults**: the lines are grouped by name, in order of appearance;
//! - **sticks**: from a flag `1` to the next flag `3`. A flag out of order - a
//!   `2` outside a stick, a `1` inside one, a stick left open at the end of the
//!   file - is refused with its line, because reading on would join the points
//!   of two sticks;
//! - the sticks of a fault need not be contiguous in the file, nor listed along
//!   the fault: they are **ordered by measure**, on their position projected onto
//!   the principal horizontal axis of the fault (the axis of greatest spread of
//!   the sticks' centres), and each stick is turned top to bottom (the lower
//!   end has the greater z, in time as in depth). Both are said in the plan. The
//!   projection is not a curvilinear abscissa: a fault that bends back on itself
//!   can be ordered wrongly, and `fault-from-sticks` then says the surface folds
//!   back;
//! - each fault is then written by **`fault-from-sticks`** itself - its
//!   `BoundaryFeature`, its `FaultInterpretation`, the surface lofted between
//!   the sticks and the sticks as a polyline set whose role is `interpretation
//!   line` - and the same frame is shared by all of them. A fault with a single
//!   stick cannot be lofted: its feature, its interpretation and its stick are
//!   written, and the plan says there is no surface;
//! - the **colour** of each fault is kept in one `GraphicalInformationSet`: a
//!   constant colour on each object written for it, the cascade the standard
//!   draws (`graphical-information`).
//!
//! # What is never assumed
//!
//! The domain and the unit of z are read from the file's columns when it has
//! them, and asked for otherwise (`domain`, `zUom`); the caller's word wins and
//! the plan says when it differs. The unit of x and y must be metres. The
//! projected system is `sourceEpsg` or a `crs` of the package: the file does
//! not say. A frame created here counts the vertical axis in time when the file
//! is in time, so that a time is never written in a frame of metres.
//!
//! TODO(verify): the lofting measures lengths in the three coordinates, so with
//! z in milliseconds beside x and y in metres its stitching weighs the time
//! axis by 1 m per ms. The surface is valid either way, but the triangles
//! chosen may differ from those a scaled time would give.

use std::sync::Arc;

use serde_json::{Value, json};

use energyml_core::any_xml::AnyXml;
use energyml_domain::color::{self, Decorated, Rgba, Scope};
use energyml_domain::crs::{VerticalDirection, VerticalQuantity};
use energyml_domain::provenance::Parameter;
use energyml_eml_2_3 as eml;
use energyml_geometry::geometry::{Geometry, Patch, Topology};

use crate::crs::{Axis, FrameKind, Local, Target, Vertical};
use crate::declare::{Choice, CrsRef, Inputs, Params, Suggestions, Title, TypeName};
use crate::fixed_columns::{self, Layout};
use crate::operation::{
    About, ActivityDraft, Category, Context, Dataset, Dropped, Identity, Made, Need, NewObject, Note,
    Operation, Plan, Refusal, Slot,
};
use crate::pieces::{Known, Pieces, Source};

use super::fault::{FaultFromSticks, FaultInputs, FaultParams, GeometryParams, SticksParams};
use super::media::Document;
use super::polylines::{self, PolylinesInputs};
use super::support::{self, Frame};
use super::written::{FrameParams, NamingParams, NewFeatureParams, RepresentedParams, Written};

/// The operation.
pub struct FaultSticks;

/// The domain z is counted in, as a closed list of words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choice)]
pub enum FaultDomain {
    /// A travel time.
    Time,
    /// A depth.
    Depth,
}

impl FaultDomain {
    /// The spelling of `resqml22.Domain`.
    pub(crate) fn label(self) -> &'static str {
        match self {
            FaultDomain::Time => "time",
            FaultDomain::Depth => "depth",
        }
    }
}

/// What `fault-sticks` is told.
#[derive(Debug, Params)]
pub struct FaultSticksParams {
    /// Where the coordinates are.
    #[param(flatten)]
    pub frame: FrameParams,
    /// The title and the file.
    #[param(flatten)]
    pub naming: NamingParams,
    /// where each field of the file sits, `name=first-last` separated by `;`, columns counted from 1 - x, y, z, flag and name are needed; colour, source (or interpreter), remark, marker, domain, survey, xyUnit and zUnit are read when given; text outside every declared column is refused
    #[param(least = 1)]
    pub columns: Option<String>,
    /// the unit z is written in - `ms`, `s` for a time, `m` for a depth; left out, the file's `zUnit` column, and never assumed
    pub z_uom: Option<String>,
    /// whether z is a travel time or a depth; left out, the file's `domain` column
    pub domain: Option<FaultDomain>,
    /// the name of the one fault to write; left out, every fault of the file
    pub fault: Option<String>,
}

/// What `fault-sticks` takes.
#[derive(Debug, Inputs)]
pub struct FaultSticksInputs {
    /// the fault sticks, carried as bytes and read as UTF-8 text in fixed columns
    pub file: Document,
}

/// The layout the README of the export this was written against describes, as
/// far as every line of such a file reaches.
///
/// Column 50 is declared (optional, `marker`) because the export fills it on every
/// line - a field its README calls unknown - and a character no column covers is
/// refused by [`fixed_columns::read`], never dropped.
const BASE_LAYOUT: &str = "x=3-12;y=14-24;z=26-36;colour=37-47;marker?=50;flag=52;name=53-100";
/// The same, with the trailing fields the export fills on every line: a remark
/// (`UNKNOWN` when nothing is stated, otherwise a free word such as a year), the
/// interpreter or data source in 123-127, then the domain, survey and units.
const FULL_LAYOUT: &str = "x=3-12;y=14-24;z=26-36;colour=37-47;marker?=50;flag=52;name=53-100;remark=103-122;interpreter=123-127;domain=128-139;survey=140-179;xyUnit=180-199;zUnit=200-205";

/// Units that count a time, and units that count a length. Exact codes: an
/// unknown one is refused, not classified by its look.
pub(crate) const TIME_UNITS: &[&str] = &["s", "ms", "us", "ns", "min", "h"];
/// See [`TIME_UNITS`].
pub(crate) const LENGTH_UNITS: &[&str] = &["m", "km", "cm", "mm", "ft", "ftUS", "in", "yd"];

/// What the exports spell a unit as, and the code it is. Only the unambiguous:
/// `feet` is `ft` or `ftUS`, and is not guessed.
const UNIT_WORDS: &[(&str, &str)] = &[
    ("m", "m"),
    ("meter", "m"),
    ("meters", "m"),
    ("metre", "m"),
    ("metres", "m"),
    ("ms", "ms"),
    ("millisecond", "ms"),
    ("milliseconds", "ms"),
    ("s", "s"),
    ("sec", "s"),
    ("second", "s"),
    ("seconds", "s"),
];

/// The code a unit word stands for, when it has exactly one.
pub(crate) fn unit_code(word: &str) -> Option<&'static str> {
    let word = word.trim().to_ascii_lowercase();
    UNIT_WORDS
        .iter()
        .find(|(known, _)| *known == word)
        .map(|(_, code)| *code)
}

/// A unit as the plan writes it: a code of the lists as it stands, or the code a
/// word stands for.
fn canonical(unit: &str) -> Option<String> {
    let unit = unit.trim();
    if TIME_UNITS.contains(&unit) || LENGTH_UNITS.contains(&unit) {
        return Some(unit.to_string());
    }
    unit_code(unit).map(str::to_string)
}

/// `TIME` / `DEPTH`, whatever the case.
pub(crate) fn domain_of(word: &str) -> Option<FaultDomain> {
    match word.trim().to_ascii_lowercase().as_str() {
        "time" => Some(FaultDomain::Time),
        "depth" => Some(FaultDomain::Depth),
        _ => None,
    }
}

/// A name, reduced to what compares: lower case, letters and digits.
fn normal(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// A document as UTF-8 text, or the refusal that names the slot.
pub(crate) fn text_of<'a>(slot: &str, document: &'a Document) -> Result<&'a str, Refusal> {
    std::str::from_utf8(&document.bytes).map_err(|why| {
        Refusal::on(
            slot,
            format!(
                "`{}` is not UTF-8 text (the first invalid byte is at offset {}): this operation reads text, and a decoding guessed here would change the numbers",
                document.file,
                why.valid_up_to()
            ),
        )
    })
}

// ---------------------------------------------------------------- reading

/// What a column of the layout is for: its role, whether the role is needed,
/// and the names it answers to (normalised).
const ROLES: &[(&str, bool, &[&str])] = &[
    ("x", true, &["x"]),
    ("y", true, &["y"]),
    ("z", true, &["z"]),
    ("flag", true, &["flag"]),
    ("name", true, &["name", "fault"]),
    ("colour", false, &["colour", "color"]),
    ("source", false, &["source", "interpreter"]),
    // Kept as the file says them, in a note: the schema has no field for either.
    ("remark", false, &["remark"]),
    ("marker", false, &["marker"]),
    ("domain", false, &["domain"]),
    ("survey", false, &["survey"]),
    ("xyUnit", false, &["xyunit"]),
    ("zUnit", false, &["zunit"]),
];

/// The rank in the layout of each role.
struct Bound {
    x: usize,
    y: usize,
    z: usize,
    flag: usize,
    name: usize,
    colour: Option<usize>,
    source: Option<usize>,
    remark: Option<usize>,
    marker: Option<usize>,
    domain: Option<usize>,
    survey: Option<usize>,
    xy_unit: Option<usize>,
    z_unit: Option<usize>,
}

/// Which column plays which role - and the columns no role claims.
fn bind(layout: &Layout) -> Result<(Bound, Vec<String>), Refusal> {
    let mut found: Vec<Option<usize>> = vec![None; ROLES.len()];
    let mut set_aside: Vec<String> = Vec::new();
    for (rank, column) in layout.columns.iter().enumerate() {
        let wanted = normal(&column.name);
        match ROLES
            .iter()
            .position(|(_, _, names)| names.contains(&wanted.as_str()))
        {
            Some(role) => {
                if let Some(first) = found[role] {
                    return Err(Refusal::on(
                        "columns",
                        format!(
                            "`{}` and `{}` both answer to the role `{}`: which one carries it is not for this reading to choose",
                            layout.columns[first].name, column.name, ROLES[role].0
                        ),
                    ));
                }
                found[role] = Some(rank);
            }
            None => set_aside.push(column.name.clone()),
        }
    }
    for (role, (name, needed, names)) in ROLES.iter().enumerate() {
        if *needed && found[role].is_none() {
            return Err(Refusal::on(
                "columns",
                format!(
                    "the layout declares no column for `{name}` (a column named {}): its columns are {}",
                    names.join(" or "),
                    layout
                        .columns
                        .iter()
                        .map(|c| format!("`{}`", c.name))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    }
    let at = |role: &str| {
        ROLES
            .iter()
            .position(|(name, _, _)| *name == role)
            .and_then(|r| found[r])
    };
    let need = |role: &str| at(role).unwrap_or(0);
    Ok((
        Bound {
            x: need("x"),
            y: need("y"),
            z: need("z"),
            flag: need("flag"),
            name: need("name"),
            colour: at("colour"),
            source: at("source"),
            remark: at("remark"),
            marker: at("marker"),
            domain: at("domain"),
            survey: at("survey"),
            xy_unit: at("xyUnit"),
            z_unit: at("zUnit"),
        },
        set_aside,
    ))
}

/// One line of the file, read.
struct PointRow {
    line: usize,
    position: [f64; 3],
    flag: u8,
    fault: String,
    colour: Option<[u8; 3]>,
    source: String,
    remark: String,
    marker: String,
    domain: String,
    survey: String,
    xy_unit: String,
    z_unit: String,
}

/// The lines of the file, each read once. A line that cannot be read is refused
/// with its number.
fn read_rows(file: &str, text: &str, layout: &Layout) -> Result<(Vec<PointRow>, Vec<String>), Refusal> {
    let (bound, set_aside) = bind(layout)?;
    let table = fixed_columns::read(file, text, layout).map_err(|why| Refusal::on("file", why))?;
    let mut rows: Vec<PointRow> = Vec::with_capacity(table.rows.len());
    for row in &table.rows {
        let number = |column: usize| table.number(row, column).map_err(|why| Refusal::on("file", why));
        let position = [number(bound.x)?, number(bound.y)?, number(bound.z)?];
        let flag_text = table.text(row, bound.flag);
        let flag = match flag_text.parse::<u8>() {
            Ok(flag @ 1..=3) => flag,
            _ => {
                return Err(Refusal::on(
                    "file",
                    format!(
                        "{file}: line {}: the stick flag `{flag_text}` is none of 1 (the stick begins), 2 (it goes on) or 3 (it ends)",
                        row.line
                    ),
                ));
            }
        };
        let fault = table.text(row, bound.name).to_string();
        if fault.is_empty() {
            return Err(Refusal::on(
                "file",
                format!(
                    "{file}: line {} carries no fault name: a point belongs to a fault",
                    row.line
                ),
            ));
        }
        let colour = match bound.colour {
            None => None,
            Some(column) => {
                let cell = table.text(row, column);
                let words: Vec<&str> = cell.split_whitespace().collect();
                let parsed: Vec<u8> = words.iter().filter_map(|w| w.parse::<u8>().ok()).collect();
                if words.len() == 3 && parsed.len() == 3 {
                    Some([parsed[0], parsed[1], parsed[2]])
                } else if cell.is_empty() {
                    None
                } else {
                    return Err(Refusal::on(
                        "file",
                        format!(
                            "{file}: line {}: the colour `{cell}` is not three whole numbers from 0 to 255 - a colour that does not read is refused, never replaced by another",
                            row.line
                        ),
                    ));
                }
            }
        };
        let optional =
            |column: Option<usize>| column.map(|c| table.text(row, c).to_string()).unwrap_or_default();
        rows.push(PointRow {
            line: row.line,
            position,
            flag,
            fault,
            colour,
            source: optional(bound.source),
            remark: optional(bound.remark),
            marker: optional(bound.marker),
            domain: optional(bound.domain),
            survey: optional(bound.survey),
            xy_unit: optional(bound.xy_unit),
            z_unit: optional(bound.z_unit),
        });
    }
    Ok((rows, set_aside))
}

/// One fault, read: its sticks - ordered along it, each top to bottom - and what
/// the file says of it.
#[derive(Debug, Clone, PartialEq)]
pub struct FaultRead {
    /// Its name, as written.
    pub name: String,
    /// Its sticks, ordered along the fault; each from its top to its bottom.
    pub sticks: Vec<Vec<[f64; 3]>>,
    /// Its colour, from its first line.
    pub colour: Option<[u8; 3]>,
    /// Whether its lines do not all carry that colour.
    pub colour_varies: bool,
    /// Where it comes from, when the file states it (not `UNKNOWN`).
    pub source: Option<String>,
    /// The survey it was picked on, when the file states it.
    pub survey: Option<String>,
    /// The line of its first point.
    pub first_line: usize,
    /// Whether ordering along the fault moved a stick from where the file had it.
    pub reordered: bool,
    /// How many sticks were turned to run top to bottom.
    pub reversed: usize,
    /// The file lines (first, last) and the number of points of each stick whose
    /// points all stand at one place: no line, so not a stick of the surface. The
    /// count is the stick's own: its lines need not be contiguous in the file.
    pub degenerate: Vec<(usize, usize, usize)>,
    /// The distinct remarks the file states for it (not `UNKNOWN`), as written.
    pub remarks: Vec<String>,
    /// The distinct values of its marker column, as written.
    pub markers: Vec<String>,
}

/// The faults of a file, and what it states about its z and its x and y.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    /// The faults, in order of appearance.
    pub faults: Vec<FaultRead>,
    /// The domain the file states, and the line it first does - one value for
    /// the whole file, or a refusal.
    pub domain: Option<(String, usize)>,
    /// The unit of z the file states, and its line.
    pub z_unit: Option<(String, usize)>,
    /// The unit of x and y the file states, and its line.
    pub xy_unit: Option<(String, usize)>,
    /// The layout's columns no role claims.
    pub set_aside: Vec<String>,
    /// How many points the file holds.
    pub points: usize,
}

/// The one value a column states over the whole file, with its first line - or
/// a refusal naming two lines that disagree.
fn single(
    file: &str,
    what: &str,
    rows: &[PointRow],
    get: impl Fn(&PointRow) -> &str,
) -> Result<Option<(String, usize)>, Refusal> {
    let mut first: Option<(String, usize)> = None;
    for row in rows {
        let word = get(row);
        if word.is_empty() {
            continue;
        }
        match &first {
            None => first = Some((word.to_string(), row.line)),
            Some((seen, line)) if !seen.eq_ignore_ascii_case(word) => {
                return Err(Refusal::on(
                    "file",
                    format!(
                        "{file}: the {what} is `{seen}` at line {line} and `{word}` at line {}: one run writes one - split the file, or choose the fault with `fault`",
                        row.line
                    ),
                ));
            }
            Some(_) => {}
        }
    }
    Ok(first)
}

/// The values a project writes where it does not know.
const NOT_STATED: &[&str] = &["unknown"];

/// Turn a stick top to bottom: the lower end has the greater z.
pub(crate) fn top_down(stick: &mut [[f64; 3]]) -> bool {
    let (Some(first), Some(last)) = (stick.first(), stick.last()) else {
        return false;
    };
    if first[2] > last[2] {
        stick.reverse();
        true
    } else {
        false
    }
}

/// Order sticks along the fault: by their centres projected onto the axis of
/// greatest spread, the axis pointing east (or north when it is exactly
/// vertical on the map) so that the same fault is always ordered the same way.
/// `true` when a stick moved. Ties keep the file's order.
fn order_along_fault(sticks: &mut Vec<Vec<[f64; 3]>>) -> bool {
    let order = along_fault(sticks);
    let moved = order.iter().enumerate().any(|(rank, k)| rank != *k);
    if moved {
        let before = sticks.clone();
        *sticks = order.iter().map(|k| before[*k].clone()).collect();
    }
    moved
}

/// The order [`order_along_fault`] puts sticks in: the rank each one has now, in
/// the order wanted.
pub(crate) fn along_fault(sticks: &[Vec<[f64; 3]>]) -> Vec<usize> {
    let as_given = || (0..sticks.len()).collect();
    if sticks.len() < 2 {
        return as_given();
    }
    let centres: Vec<[f64; 2]> = sticks
        .iter()
        .map(|stick| {
            let n = stick.len() as f64;
            [
                stick.iter().map(|p| p[0]).sum::<f64>() / n,
                stick.iter().map(|p| p[1]).sum::<f64>() / n,
            ]
        })
        .collect();
    let n = centres.len() as f64;
    let mean_x = centres.iter().map(|c| c[0]).sum::<f64>() / n;
    let mean_y = centres.iter().map(|c| c[1]).sum::<f64>() / n;
    let (mut sxx, mut syy, mut sxy) = (0.0f64, 0.0f64, 0.0f64);
    for c in &centres {
        let (dx, dy) = (c[0] - mean_x, c[1] - mean_y);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    if sxx + syy == 0.0 {
        // Every stick is centred on one place: nothing orders them.
        return as_given();
    }
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (mut ux, mut uy) = (theta.cos(), theta.sin());
    if ux < -1e-12 || (ux.abs() <= 1e-12 && uy < 0.0) {
        ux = -ux;
        uy = -uy;
    }
    let mut keyed: Vec<(f64, usize)> = centres
        .iter()
        .enumerate()
        .map(|(k, c)| ((c[0] - mean_x) * ux + (c[1] - mean_y) * uy, k))
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, k)| k).collect()
}

/// Read a file of fault sticks: its faults, their sticks, and what the file
/// states of its domain and units. `columns` is the layout, as
/// [`Layout::parse`] reads it.
pub fn read_sheet(file: &str, text: &str, columns: &str) -> Result<Sheet, Refusal> {
    let layout = Layout::parse(columns).map_err(|why| Refusal::on("columns", why))?;
    let (rows, set_aside) = read_rows(file, text, &layout)?;
    if rows.is_empty() {
        return Err(Refusal::on(
            "file",
            format!("`{file}` has no line that holds a point: nothing to write"),
        ));
    }
    let domain = single(file, "domain", &rows, |r| r.domain.as_str())?;
    let z_unit = single(file, "unit of z", &rows, |r| r.z_unit.as_str())?;
    let xy_unit = single(file, "unit of x and y", &rows, |r| r.xy_unit.as_str())?;

    struct Open {
        points: Vec<[f64; 3]>,
        line: usize,
    }
    struct Draft {
        name: String,
        sticks: Vec<Vec<[f64; 3]>>,
        degenerate: Vec<(usize, usize, usize)>,
        remarks: Vec<String>,
        markers: Vec<String>,
        open: Option<Open>,
        colour: Option<[u8; 3]>,
        colour_varies: bool,
        lines: usize,
        coloured: usize,
        source: Option<String>,
        survey: Option<String>,
        first_line: usize,
    }
    let mut drafts: Vec<Draft> = Vec::new();
    for row in &rows {
        let at = match drafts.iter().position(|d| d.name == row.fault) {
            Some(at) => at,
            None => {
                drafts.push(Draft {
                    name: row.fault.clone(),
                    sticks: Vec::new(),
                    degenerate: Vec::new(),
                    remarks: Vec::new(),
                    markers: Vec::new(),
                    open: None,
                    colour: None,
                    colour_varies: false,
                    lines: 0,
                    coloured: 0,
                    source: None,
                    survey: None,
                    first_line: row.line,
                });
                drafts.len() - 1
            }
        };
        let draft = &mut drafts[at];
        draft.lines += 1;
        if let Some(colour) = row.colour {
            draft.coloured += 1;
            match draft.colour {
                None => draft.colour = Some(colour),
                Some(first) if first != colour => draft.colour_varies = true,
                Some(_) => {}
            }
        }
        if draft.source.is_none()
            && !row.source.is_empty()
            && !NOT_STATED.iter().any(|w| row.source.eq_ignore_ascii_case(w))
        {
            draft.source = Some(row.source.clone());
        }
        if draft.survey.is_none() && !row.survey.is_empty() {
            draft.survey = Some(row.survey.clone());
        }
        if !row.remark.is_empty()
            && !NOT_STATED.iter().any(|w| row.remark.eq_ignore_ascii_case(w))
            && !draft.remarks.contains(&row.remark)
        {
            draft.remarks.push(row.remark.clone());
        }
        if !row.marker.is_empty() && !draft.markers.contains(&row.marker) {
            draft.markers.push(row.marker.clone());
        }
        match (row.flag, draft.open.take()) {
            (1, None) => {
                draft.open = Some(Open {
                    points: vec![row.position],
                    line: row.line,
                });
            }
            (1, Some(previous)) => {
                return Err(Refusal::on(
                    "file",
                    format!(
                        "{file}: line {}: the fault `{}` begins a stick (flag 1) while the one begun at line {} has not ended (flag 3) - reading on would join the points of two sticks",
                        row.line, row.fault, previous.line
                    ),
                ));
            }
            (2, Some(mut stick)) => {
                stick.points.push(row.position);
                draft.open = Some(stick);
            }
            (3, Some(mut stick)) => {
                stick.points.push(row.position);
                // Every point at one place is no line: set aside, said with its
                // lines, rather than refusing the whole fault for it.
                if stick.points.iter().all(|p| *p == stick.points[0]) {
                    draft.degenerate.push((stick.line, row.line, stick.points.len()));
                } else {
                    draft.sticks.push(stick.points);
                }
            }
            (flag, _) => {
                return Err(Refusal::on(
                    "file",
                    format!(
                        "{file}: line {}: the fault `{}` has a point with the flag {flag} outside a stick - a stick begins with a point flagged 1",
                        row.line, row.fault
                    ),
                ));
            }
        }
    }
    let mut faults: Vec<FaultRead> = Vec::with_capacity(drafts.len());
    for draft in drafts {
        if let Some(open) = &draft.open {
            return Err(Refusal::on(
                "file",
                format!(
                    "{file}: the file ends inside a stick of the fault `{}` begun at line {}: its last point (flag 3) is missing",
                    draft.name, open.line
                ),
            ));
        }
        let mut sticks = draft.sticks;
        let reordered = order_along_fault(&mut sticks);
        let reversed: usize = sticks.iter_mut().map(|s| usize::from(top_down(s))).sum();
        // Some lines coloured and some not is a colour that varies too.
        let varies = draft.colour_varies || (draft.coloured > 0 && draft.coloured < draft.lines);
        faults.push(FaultRead {
            name: draft.name,
            sticks,
            colour: draft.colour,
            colour_varies: varies,
            source: draft.source,
            survey: draft.survey,
            first_line: draft.first_line,
            degenerate: draft.degenerate,
            remarks: draft.remarks,
            markers: draft.markers,
            reordered,
            reversed,
        });
    }
    Ok(Sheet {
        faults,
        domain,
        z_unit,
        xy_unit,
        set_aside,
        points: rows.len(),
    })
}

/// The layout to propose for a text: the fullest one **every** line follows,
/// measured with the reading the plan uses.
fn proposed_layout(text: &str) -> Option<&'static str> {
    let full = Layout::parse(FULL_LAYOUT).ok()?;
    if let Ok((rows, _)) = read_rows("proposal", text, &full)
        && !rows.is_empty()
        && rows
            .iter()
            .all(|r| !r.domain.is_empty() && !r.z_unit.is_empty() && !r.xy_unit.is_empty())
    {
        return Some(FULL_LAYOUT);
    }
    let base = Layout::parse(BASE_LAYOUT).ok()?;
    match read_rows("proposal", text, &base) {
        Ok((rows, _)) if !rows.is_empty() => Some(BASE_LAYOUT),
        _ => None,
    }
}

// ----------------------------------------------------- domain, unit, frame

/// The domain of z: the caller's, else the file's - said when they differ.
pub(crate) fn resolve_domain(
    given: Option<FaultDomain>,
    stated: Option<(String, String)>,
    says: &mut Vec<Note>,
) -> Result<FaultDomain, Refusal> {
    match (given, stated) {
        (Some(choice), stated) => {
            if let Some((word, from)) = stated
                && let Some(other) = domain_of(&word)
                && other != choice
            {
                says.push(Note {
                    key: "domain-overridden",
                    detail: format!(
                        "`domain` says {} and {from} states {word}: `domain` is the caller's word and wins",
                        choice.label()
                    ),
                });
            }
            Ok(choice)
        }
        (None, Some((word, from))) => domain_of(&word).ok_or_else(|| {
            Refusal::on(
                "domain",
                format!("{from} states the domain `{word}`, which is neither TIME nor DEPTH: give `domain`"),
            )
        }),
        (None, None) => Err(Refusal::on(
            "domain",
            "nothing says whether z is a time or a depth: the file states no domain and `domain` is not given",
        )),
    }
}

/// The unit of z: the caller's, else the file's, never assumed - and a unit that
/// does not count what the domain counts is refused naming both.
pub(crate) fn resolve_unit(
    domain: FaultDomain,
    given: Option<&str>,
    stated: Option<(String, String)>,
    says: &mut Vec<Note>,
) -> Result<String, Refusal> {
    let given = given.map(str::trim).filter(|u| !u.is_empty());
    let from_file = |word: &str, from: &str| {
        canonical(word).ok_or_else(|| {
            Refusal::on(
                "zUom",
                format!(
                    "{from} states the unit `{word}`, which is not one this reading classes without doubt (`feet` may be `ft` or `ftUS`): give `zUom`"
                ),
            )
        })
    };
    let (unit, source) = match (given, stated) {
        (Some(unit), stated) => {
            let unit = canonical(unit).ok_or_else(|| {
                Refusal::on(
                    "zUom",
                    format!("`{unit}` is not a unit of time or of length this operation knows"),
                )
            })?;
            if let Some((word, from)) = stated
                && let Ok(other) = from_file(&word, &from)
                && other != unit
            {
                says.push(Note {
                    key: "z-unit-overridden",
                    detail: format!("`zUom` says z is in `{unit}` and {from} states `{word}`: `zUom` is the caller's word and wins"),
                });
            }
            (unit, "`zUom`".to_string())
        }
        (None, Some((word, from))) => (from_file(&word, &from)?, from),
        (None, None) => {
            return Err(Refusal::on(
                "zUom",
                "the unit of z is stated nowhere - no `zUom`, and none in the file - and it is never assumed: a time in seconds read as milliseconds is a thousand times too small",
            ));
        }
    };
    let expected = match domain {
        FaultDomain::Time => TIME_UNITS,
        FaultDomain::Depth => LENGTH_UNITS,
    };
    if !expected.contains(&unit.as_str()) {
        return Err(Refusal::on(
            "zUom",
            format!(
                "z is a {} and {source} gives it in `{unit}`, which does not count one: one of the two is wrong - say which with `domain` and `zUom`",
                domain.label()
            ),
        ));
    }
    Ok(unit)
}

/// The frame of the plan: a `crs` of the package, or a compound created here
/// whose vertical axis counts what z counts.
pub(crate) fn frame_for(
    params: &FrameParams,
    domain: FaultDomain,
    unit: &str,
    known: &[&Known],
    cx: &Context<'_>,
    rank: &mut usize,
    says: &mut Vec<Note>,
) -> Result<Frame, Refusal> {
    if params.crs.is_none()
        && let Some(epsg) = params.source_epsg
    {
        return created_frame(params, epsg.0, domain, unit, cx, rank);
    }
    // A named frame, or none at all - which `frame_in` carries as a blocked plan
    // rather than a refusal.
    let frame = support::frame_in(known, params, cx.identity, cx.when, rank)?;
    if params.crs.is_some() && frame.blocked.is_none() {
        check_named_axis(known, &frame.crs, domain, unit, says)?;
    }
    Ok(frame)
}

/// What a named frame says of its vertical axis, against what z counts - a time
/// written in a frame that counts metres would be read as metres.
fn check_named_axis(
    known: &[&Known],
    crs: &Value,
    domain: FaultDomain,
    unit: &str,
    says: &mut Vec<Note>,
) -> Result<(), Refusal> {
    let uuid = crs["Uuid"].as_str().unwrap_or_default();
    let placement = known
        .iter()
        .filter(|one| {
            one.crs
                .as_ref()
                .is_some_and(|c| c.uuid.eq_ignore_ascii_case(uuid))
                || one
                    .reference
                    .as_ref()
                    .is_some_and(|r| r.uuid.eq_ignore_ascii_case(uuid))
        })
        .find_map(|one| one.placement.as_ref());
    let Some(placement) = placement else {
        says.push(Note {
            key: "frame-axis-unchecked",
            detail: format!(
                "the vertical axis of the named frame could not be read: z is written as {} in `{unit}`, and the frame is taken on its word",
                domain.label()
            ),
        });
        return Ok(());
    };
    let axis_unit = placement.vertical_axis_uom().unwrap_or_default();
    let counts_down = placement.vertical_direction == VerticalDirection::Down;
    let fits = match domain {
        FaultDomain::Time => placement.vertical_quantity == VerticalQuantity::Time && axis_unit == unit,
        FaultDomain::Depth => {
            placement.vertical_quantity == VerticalQuantity::Length
                && counts_down
                && axis_unit.eq_ignore_ascii_case(unit)
        }
    };
    if fits {
        return Ok(());
    }
    Err(Refusal::on(
        "crs",
        format!(
            "the frame counts {} {} in `{axis_unit}`, and z is a {} in `{unit}`: a frame of the package must count the same way, or leave `crs` out and give `sourceEpsg` to create one",
            match placement.vertical_quantity {
                VerticalQuantity::Time => "a time",
                VerticalQuantity::Length => "a length",
            },
            if counts_down { "downwards" } else { "upwards" },
            domain.label(),
        ),
    ))
}

/// The compound over a projected system, with the vertical axis of the domain.
/// The same objects the `crs` operation writes for the same asks.
fn created_frame(
    params: &FrameParams,
    epsg: i64,
    domain: FaultDomain,
    unit: &str,
    cx: &Context<'_>,
    rank: &mut usize,
) -> Result<Frame, Refusal> {
    if crate::crs::is_geographic(epsg) == Some(true) {
        return Err(Refusal::on(
            "sourceEpsg",
            format!(
                "EPSG:{epsg} measures degrees: the positions are written as they are, and a fault is laid on a projected system - name its projected code"
            ),
        ));
    }
    if let Some(project) = params.project
        && project.0 != epsg
    {
        return Err(Refusal::on(
            "project",
            format!(
                "the positions are written as they are, in the system they were picked in: placing EPSG:{epsg} into EPSG:{} would move them - leave `project` out, or make it equal to `sourceEpsg`",
                project.0
            ),
        ));
    }
    let target = Target::Projected(epsg);
    let vertical = match params.vertical {
        Some(code) => Vertical::Epsg(code.0),
        None => Vertical::Unknown(format!(
            "the file does not state the datum its {} are counted from",
            match domain {
                FaultDomain::Time => "times",
                FaultDomain::Depth => "depths",
            }
        )),
    };
    let axis = match domain {
        FaultDomain::Time => Axis::Time(unit.to_string()),
        FaultDomain::Depth => {
            // The created compound counts depths in metres, and a number is
            // never converted on the way.
            if unit != "m" {
                return Err(Refusal::on(
                    "zUom",
                    format!(
                        "a frame created here counts depths in metres and z is in `{unit}`: name a `crs` of the package that counts in `{unit}`"
                    ),
                ));
            }
            Axis::Depth
        }
    };
    let local = Local {
        axis,
        ..Local::identity()
    };
    let vertical_key = vertical.key();
    let names = crate::crs::names(cx.identity, &target, &vertical, &local, rank)?;
    let built = crate::crs::build(&target, &vertical, &local, &names, |title| eml::Citation {
        title: title.to_string(),
        originator: cx.when.originator.clone(),
        creation: cx.when.creation.clone(),
        format: energyml_core::CITATION_FORMAT.to_string(),
        ..Default::default()
    })
    .map_err(|why| Refusal::on("zUom", why))?;
    let reference = built.reference();
    Ok(Frame {
        crs: energyml_core::json::write_value(&reference),
        objects: built.new_objects(),
        // Nothing is placed: the positions are in the system they were picked in.
        place: None,
        parameters: vec![
            Parameter::Double {
                title: "sourceEpsg".to_string(),
                value: epsg as f64,
                uom: None,
            },
            Parameter::Double {
                title: "crsEpsg".to_string(),
                value: epsg as f64,
                uom: None,
            },
            Parameter::Text {
                title: "verticalCrs".to_string(),
                value: vertical_key,
            },
        ],
        vertical: Some(energyml_core::json::write_value(&built.vertical_reference())),
        blocked: None,
        kind: Some(FrameKind::Compound),
        says: Vec::new(),
    })
}

/// The uuids a sub-plan may take: the caller's list, less what the plan has
/// already used - each writer counts from the start of the list it is given.
pub(crate) fn shifted(identity: &Identity, used: usize) -> Identity {
    match identity {
        Identity::Given(list) => Identity::Given(list.iter().skip(used).cloned().collect()),
        other => other.clone(),
    }
}

/// What several sub-plans said, once each: a note under a key already said is
/// counted, not repeated. The keys in `every` are kept as they come - they say a
/// different thing of each fault.
pub(crate) fn merged_notes(notes: Vec<(String, Note)>, every: &[&str]) -> Vec<Note> {
    let mut out: Vec<(Note, String, usize)> = Vec::new();
    for (owner, note) in notes {
        let kept = every.contains(&note.key);
        if !kept
            && let Some(seen) = out
                .iter_mut()
                .find(|(one, _, _)| one.key == note.key && !every.contains(&one.key))
        {
            seen.2 += 1;
            continue;
        }
        out.push((note, owner, 1));
    }
    out.into_iter()
        .map(|(note, owner, count)| {
            let detail = if every.contains(&note.key) {
                format!("`{owner}`: {}", note.detail)
            } else if count > 1 {
                format!("{} (said of `{owner}` and {} other(s))", note.detail, count - 1)
            } else {
                note.detail
            };
            Note {
                key: note.key,
                detail,
            }
        })
        .collect()
}

/// The documents the bag holds: each file's name and its bytes.
pub(crate) fn documents(bag: &Pieces) -> impl Iterator<Item = (&str, &[u8])> {
    bag.iter().filter_map(|(_, source)| match source {
        Source::Document { name, bytes, .. } => Some((name.as_str(), bytes.as_slice())),
        _ => None,
    })
}

// ----------------------------------------------------------------- writing

/// A fault of one stick: no surface can be lofted, so its feature, its
/// interpretation and its stick are written - the stick as an `interpretation
/// line` of the interpretation.
fn lone_stick(
    name: &str,
    stick: &[[f64; 3]],
    frame: &CrsRef,
    data_file: &str,
    cx: &Context<'_>,
) -> Result<Plan, Refusal> {
    let written = Written {
        frame: FrameParams {
            crs: Some(frame.clone()),
            source_epsg: None,
            project: None,
            vertical: None,
        },
        represented: RepresentedParams { interpretation: None },
        naming: NamingParams {
            title: Some(Title(name.to_string())),
            data_file: data_file.to_string(),
        },
        new_feature: NewFeatureParams {
            feature_type: Some(TypeName("resqml22.BoundaryFeature".to_string())),
            interpretation_type: TypeName("resqml22.FaultInterpretation".to_string()),
            feature_kind: None,
        },
    };
    let shape = crate::declare::Shape {
        name: name.to_string(),
        geometry: Arc::new(Geometry {
            kind: "sticks",
            patches: vec![Patch {
                index: 0,
                node_offset: 0,
                points: stick.to_vec(),
                topology: Topology::Polylines(vec![stick.len() as u32]),
                closed: vec![false],
            }],
        }),
        closed: None,
        known: None,
    };
    let mut plan = polylines::write(
        &PolylinesInputs {
            shape: vec![shape],
            features: None,
        },
        &written,
        Some(false),
        &format!("fault-sticks:{name}"),
        cx,
    )?;
    for object in plan.objects.iter_mut() {
        if object.role == "representation" {
            // *« Line corresponding to a digitalization along an earth model
            // section »* (RESQML 2.2 Structural.xsd l. 55-58).
            object.json["LineRole"] = json!("interpretation line");
            object.role = "sticks".to_string();
        }
    }
    Ok(plan)
}

/// The text of a stick as `fault-from-sticks` reads it: `{}` prints the shortest
/// form that reads back to the same bits, so nothing is rounded on the way.
fn stick_text(stick: &[[f64; 3]]) -> String {
    stick
        .iter()
        .map(|p| format!("{} {} {}", p[0], p[1], p[2]))
        .collect::<Vec<_>>()
        .join("; ")
}

/// A fault's refusal, with its name in front.
fn of_fault(name: &str, why: Refusal) -> Refusal {
    Refusal {
        message: format!("fault `{name}`: {}", why.message),
        ..why
    }
}

/// The one `GraphicalInformationSet` of the faults' colours: a constant colour
/// on each object written for a fault, one entry per object so that each stays
/// recolourable alone.
fn colour_set(
    title: &str,
    coloured: &[(Vec<Decorated>, [u8; 3])],
    cx: &Context<'_>,
    rank: &mut usize,
) -> Result<NewObject, Refusal> {
    let mut entries: Vec<AnyXml> = Vec::new();
    let mut content: Vec<String> = Vec::new();
    for (objects, [r, g, b]) in coloured {
        let hex = format!("#{r:02x}{g:02x}{b:02x}");
        let colour = Rgba::parse(&hex).map_err(|why| Refusal::new("refused", why))?;
        for object in objects {
            entries.push(color::constant_colour_entry(
                std::slice::from_ref(object),
                Scope::WholeObject,
                colour,
                None,
            ));
            content.push(format!("{}={hex}", object.uuid.to_ascii_lowercase()));
        }
    }
    let seed = format!("fault-sticks-colours:{title}:{}", content.join(";"));
    let uuid = support::next_uuid(cx.identity, &seed, rank)?;
    let set_title = format!("{title} - colours");
    let set = eml::GraphicalInformationSet {
        uuid: uuid.clone(),
        schema_version: "2.3".to_string(),
        citation: eml::Citation {
            title: set_title.clone(),
            originator: cx.when.originator.clone(),
            creation: cx.when.creation.clone(),
            format: energyml_core::CITATION_FORMAT.to_string(),
            ..Default::default()
        },
        graphical_information: entries,
        ..Default::default()
    };
    Ok(NewObject {
        uuid,
        qualified_type: "eml23.GraphicalInformationSet".to_string(),
        role: "colours".to_string(),
        title: set_title,
        json: energyml_core::json::write_value(&set),
    })
}

impl Operation for FaultSticks {
    type Params = FaultSticksParams;
    type Inputs = FaultSticksInputs;

    fn about(&self) -> About {
        About {
            name: "fault-sticks",
            describe: "the faults of a fixed-column export of fault sticks: each fault's feature, interpretation, lofted surface and sticks, in one frame, with the colour the file gives it",
            category: Category::Faults,
            makes: &[
                "resqml22.BoundaryFeature",
                "resqml22.FaultInterpretation",
                "resqml22.TriangulatedSetRepresentation",
                "resqml22.PolylineSetRepresentation",
                "eml23.GraphicalInformationSet",
            ],
            recipe: "fault-sticks",
            represents: None,
        }
    }

    /// Proposals read from the bag only: a title from the file's name, and the
    /// layout when **every** line of the file follows it.
    fn suggest(&self, bag: &Pieces, slots: &mut Suggestions<'_>) {
        super::written::suggest_written(bag, None, slots);
        let Some((name, bytes)) = documents(bag).next() else {
            return;
        };
        let stem = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let stem = stem.rsplit_once('.').map_or(stem, |(head, _)| head);
        if !stem.trim().is_empty() {
            slots.set("title", json!(stem.trim()));
        }
        if let Ok(text) = std::str::from_utf8(bytes)
            && let Some(spec) = proposed_layout(text)
            && let Some(slot) = slots.set("columns", json!(spec))
        {
            slot.about = "where each field of the file sits - proposed because every line of the file follows it (measured); x, y, z, flag and name are needed, the other columns are read when given";
        }
    }

    fn plan(
        &self,
        inputs: FaultSticksInputs,
        params: FaultSticksParams,
        cx: &Context<'_>,
    ) -> Result<Plan, Refusal> {
        let file = inputs.file.file.clone();
        let text = text_of("file", &inputs.file)?;
        let columns = params
            .columns
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .ok_or_else(|| {
                Refusal::on(
                    "columns",
                    format!(
                        "nothing says where the fields of `{file}` are: a fixed-column file has no header. Give the layout, for example `{BASE_LAYOUT}`"
                    ),
                )
            })?;
        let sheet = read_sheet(&file, text, columns)?;
        let Sheet {
            mut faults,
            domain: stated_domain,
            z_unit: stated_unit,
            xy_unit,
            set_aside,
            points: file_points,
        } = sheet;
        let mut says: Vec<Note> = Vec::new();

        if let Some(wanted) = params.fault.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
            if !faults.iter().any(|f| f.name == wanted) {
                let names: Vec<String> = faults.iter().take(20).map(|f| format!("`{}`", f.name)).collect();
                return Err(Refusal::on(
                    "fault",
                    format!(
                        "`{file}` holds no fault named `{wanted}`: it holds {} fault(s), among them {}",
                        faults.len(),
                        names.join(", ")
                    ),
                ));
            }
            faults.retain(|f| f.name == wanted);
        }
        if !set_aside.is_empty() {
            says.push(Note {
                key: "columns-set-aside",
                detail: format!(
                    "the layout declares {} column(s) that no role claims, set aside: {}",
                    set_aside.len(),
                    set_aside.join(", ")
                ),
            });
        }

        // -- domain, units ---------------------------------------------------------
        if let Some((word, line)) = &xy_unit
            && unit_code(word) != Some("m")
        {
            return Err(Refusal::on(
                "file",
                format!(
                    "{file}: line {line} states the unit of x and y as `{word}`: the positions are written as they are, in metres - convert them first"
                ),
            ));
        }
        let domain = resolve_domain(
            params.domain,
            stated_domain.map(|(word, line)| (word, format!("line {line} of `{file}`"))),
            &mut says,
        )?;
        let z_unit = resolve_unit(
            domain,
            params.z_uom.as_deref(),
            stated_unit.map(|(word, line)| (word, format!("line {line} of `{file}`"))),
            &mut says,
        )?;

        // -- the frame, once --------------------------------------------------------
        let title = params.naming.title();
        let known = cx.known();
        let mut rank = 0usize;
        let frame = frame_for(&params.frame, domain, &z_unit, &known, cx, &mut rank, &mut says)?;
        let frame_ref = CrsRef(frame.crs.clone());

        // -- what the file says of the faults ----------------------------------------
        let degenerate: Vec<String> = faults
            .iter()
            .flat_map(|f| {
                f.degenerate
                    .iter()
                    .map(move |(first, last, _)| format!("`{}` (lines {first}-{last})", f.name))
            })
            .collect();
        if !degenerate.is_empty() {
            says.push(Note {
                key: "stick-degenerate",
                detail: format!(
                    "{} stick(s) have every point at one place and are no line - set aside, not written: {}",
                    degenerate.len(),
                    degenerate.join(", ")
                ),
            });
        }
        // Values the schema has no field for are said, never dropped.
        for (key, what, markers) in [
            ("fault-remarks", "remark", false),
            ("fault-markers", "marker column value", true),
        ] {
            let said: Vec<String> = faults
                .iter()
                .filter_map(|f| {
                    let values = if markers { &f.markers } else { &f.remarks };
                    (!values.is_empty()).then(|| format!("`{}`: {}", f.name, values.join(", ")))
                })
                .collect();
            if !said.is_empty() {
                let shown: Vec<&str> = said.iter().take(20).map(String::as_str).collect();
                says.push(Note {
                    key,
                    detail: format!(
                        "the file states a {what} for {} fault(s), kept as written and not carried by the schema: {}{}",
                        said.len(),
                        shown.join("; "),
                        if said.len() > shown.len() { "; ..." } else { "" }
                    ),
                });
            }
        }
        let reordered = faults.iter().filter(|f| f.reordered).count();
        if reordered > 0 {
            says.push(Note {
                key: "sticks-reordered",
                detail: format!(
                    "{reordered} fault(s) have their sticks in another order than the file's: ordered by their position projected onto the fault's principal horizontal axis (not a curvilinear abscissa - a fault that bends back on itself can be ordered wrongly)"
                ),
            });
        }
        let reversed: usize = faults.iter().map(|f| f.reversed).sum();
        if reversed > 0 {
            says.push(Note {
                key: "sticks-turned",
                detail: format!(
                    "{reversed} stick(s) were listed from their bottom to their top and are written top to bottom (the lower end has the greater z)"
                ),
            });
        }
        let varying: Vec<&str> = faults
            .iter()
            .filter(|f| f.colour_varies)
            .map(|f| f.name.as_str())
            .collect();
        if !varying.is_empty() {
            says.push(Note {
                key: "colour-varies",
                detail: format!(
                    "the lines of {} fault(s) do not all carry one colour, and the first colour read is kept: {}",
                    varying.len(),
                    varying.join(", ")
                ),
            });
        }
        let no_colour = faults.iter().filter(|f| f.colour.is_none()).count();
        if no_colour > 0 {
            says.push(Note {
                key: "no-colour",
                detail: format!("{no_colour} fault(s) carry no colour in the file: none is written for them"),
            });
        }

        // -- each fault, written by the writer of a fault --------------------------------
        let mut objects: Vec<NewObject> = frame.objects.clone();
        let mut datasets: Vec<Dataset> = Vec::new();
        let mut shapes: Vec<Made> = Vec::new();
        let mut blocked = frame.blocked.clone();
        let mut sub_says: Vec<(String, Note)> = Vec::new();
        let mut coloured: Vec<(Vec<Decorated>, [u8; 3])> = Vec::new();
        let (mut sticks_total, mut points_total, mut lone) = (0usize, 0usize, 0usize);
        let mut unwritten: Vec<String> = Vec::new();
        for fault in &faults {
            cx.stop_if_cancelled()?;
            sticks_total += fault.sticks.len();
            points_total += fault.sticks.iter().map(Vec::len).sum::<usize>();
            let identity = shifted(cx.identity, objects.len());
            let sub_cx = Context {
                identity: &identity,
                when: cx.when,
                purpose: cx.purpose,
                feedback: cx.feedback,
                bag: cx.bag,
            };
            let sub = if fault.sticks.len() >= 2 {
                let source = [
                    fault.source.clone(),
                    fault.survey.as_ref().map(|s| format!("picked on the survey {s}")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("; ");
                FaultFromSticks
                    .plan(
                        FaultInputs {
                            lines: Vec::new(),
                            chrono_bottom: None,
                            chrono_top: None,
                        },
                        FaultParams {
                            geometry: GeometryParams::Sticks(SticksParams {
                                sticks: fault.sticks.iter().map(|s| stick_text(s)).collect(),
                                write_sticks: true,
                            }),
                            throw: Vec::new(),
                            listric: None,
                            sealed: None,
                            maximum_throw: None,
                            mean_dip: None,
                            mean_azimuth: None,
                            synthetic: false,
                            source: (!source.is_empty()).then_some(source),
                            frame: FrameParams {
                                crs: Some(frame_ref.clone()),
                                source_epsg: None,
                                project: None,
                                vertical: None,
                            },
                            naming: NamingParams {
                                title: Some(Title(fault.name.clone())),
                                data_file: params.naming.data_file.clone(),
                            },
                        },
                        &sub_cx,
                    )
                    .map_err(|why| of_fault(&fault.name, why))?
            } else if let Some(stick) = fault.sticks.first() {
                lone += 1;
                sub_says.push((
                    fault.name.clone(),
                    Note {
                        key: "single-stick",
                        detail: "the fault has one stick: a surface is lofted between two at least, so its feature, its interpretation and its stick are written, and no surface".to_string(),
                    },
                ));
                lone_stick(&fault.name, stick, &frame_ref, &params.naming.data_file, &sub_cx)
                    .map_err(|why| of_fault(&fault.name, why))?
            } else {
                // Every stick was set aside as degenerate: nothing to write, and
                // not a fault written either (it is neither counted nor silent).
                unwritten.push(fault.name.clone());
                continue;
            };
            let mut sub = sub;
            if blocked.is_none() {
                blocked = sub.blocked.take();
            }
            let mut decorated: Vec<Decorated> = Vec::new();
            for object in sub.objects.iter_mut() {
                if object.role == "interpretation" {
                    // The domain the file's z is in - the frame the plan writes is
                    // created here, and the writer of a fault cannot read it back.
                    object.json["Domain"] = json!(domain.label());
                }
                if matches!(
                    object.role.as_str(),
                    "feature" | "interpretation" | "representation" | "sticks"
                ) {
                    decorated.push(Decorated {
                        uuid: object.uuid.clone(),
                        qualified_type: object.qualified_type.clone(),
                        title: object.title.clone(),
                    });
                }
            }
            if let Some(colour) = fault.colour {
                coloured.push((decorated, colour));
            }
            for note in sub.says {
                sub_says.push((fault.name.clone(), note));
            }
            objects.extend(sub.objects);
            datasets.extend(sub.datasets);
            for mut shape in sub.shapes {
                // Each writer numbers its roots from `0`, and an id is unique in a plan.
                shape.id = shapes.len().to_string();
                shapes.push(shape);
            }
        }
        if !unwritten.is_empty() {
            says.push(Note {
                key: "fault-not-written",
                detail: format!(
                    "{} fault(s) have no stick left once the degenerate ones are set aside, so nothing is written for them and they are not in `faultCount`: {}",
                    unwritten.len(),
                    unwritten.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
                ),
            });
        }
        if lone > 0 {
            says.push(Note {
                key: "single-stick-faults",
                detail: format!("{lone} fault(s) hold a single stick and have no surface"),
            });
        }

        // -- the colours ------------------------------------------------------------------
        if !coloured.is_empty() {
            let mut at = objects.len();
            objects.push(colour_set(&title, &coloured, cx, &mut at)?);
        }

        let mut all = says;
        all.extend(merged_notes(sub_says, &["orientation", "stick-order"]));
        all.extend(frame.says.iter().cloned());
        let mut parameters: Vec<Parameter> = frame.parameters.clone();
        parameters.push(Parameter::Text {
            title: "zUom".to_string(),
            value: z_unit,
        });
        parameters.push(Parameter::Text {
            title: "domain".to_string(),
            value: domain.label().to_string(),
        });
        for (name, value) in [
            ("faultCount", faults.len() - unwritten.len()),
            ("stickCount", sticks_total),
            ("pointCount", points_total),
        ] {
            parameters.push(Parameter::Double {
                title: name.to_string(),
                value: value as f64,
                uom: None,
            });
        }
        let mut dropped: Vec<Dropped> = Vec::new();
        // A set-aside stick's points are read and not written: counted apart,
        // so the count of an unchosen fault is never theirs.
        let degenerate_points: usize = faults
            .iter()
            .flat_map(|f| f.degenerate.iter())
            .map(|(_, _, points)| *points)
            .sum();
        if degenerate_points > 0 {
            dropped.push(Dropped {
                count: degenerate_points,
                why: "points of sticks with every point at one place".to_string(),
            });
        }
        let unused = file_points.saturating_sub(points_total + degenerate_points);
        if unused > 0 {
            dropped.push(Dropped {
                count: unused,
                why: "points of the faults `fault` did not choose".to_string(),
            });
        }
        Ok(Plan {
            media: Vec::new(),
            blocked,
            objects,
            datasets,
            shapes,
            activity: ActivityDraft {
                recipe: "fault-sticks",
                title: format!("fault-sticks → {title}"),
                seed: cx.seed(&title),
                parameters,
            },
            says: all,
            dropped,
        })
    }

    fn reports(&self) -> Vec<Slot> {
        let count = |name: &'static str, about: &'static str| {
            Slot::required(
                name,
                Need::Number {
                    uom: None,
                    least: None,
                    most: None,
                },
                about,
            )
        };
        support::frame_reports(vec![
            count("faultCount", "faults written"),
            count("stickCount", "sticks read, over all the faults"),
            count("pointCount", "points of those sticks"),
        ])
    }
}

/// The EPSG code a name of a projected system carries as `_P<digits>` (ended by
/// `_` or by the end of the name) - a convention seen in the exports this was
/// written against, TODO(verify) in every system name. Proposed, never applied
/// silently.
pub(crate) fn epsg_in(name: &str) -> Option<i64> {
    let mut rest = name;
    while let Some(at) = rest.find("_P") {
        let after = &rest[at + 2..];
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() && matches!(after[digits.len()..].chars().next(), None | Some('_')) {
            return digits.parse::<i64>().ok().filter(|code| *code > 0);
        }
        rest = after;
    }
    None
}
