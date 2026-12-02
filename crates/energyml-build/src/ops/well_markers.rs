//! `well-markers` - formation picks from a table, written as WITSML 2.1
//! `WellboreMarker`s on their wells.
//!
//! A pick is a surface met by a well at a measured depth. The file says it in a
//! ruled text table (blocks, see [`crate::ruled`]) or a delimited one, and its
//! **template** says what each column means; this operation reads both and
//! writes one marker per row - the shape [`super::computed_tops`] writes for a
//! computed crossing, so a picked and a computed top are the same object.
//!
//! # Roles are bound by the property kind, never by the name
//!
//! Each column is tied to its role by the uuid of the `PropertyType` the
//! template gives it (the key is the uuid; titles are displayed, never
//! compared). Where OSDU has no property kind - the surface's name, the
//! observation number, the interpreter - a **declared list of names** is the
//! only evidence there is, compared with case and punctuation ignored, and only
//! among the columns the template declares *without* a property kind.
//!
//! | role | required | bound by |
//! |---|---|---|
//! | the well | one of the three | `RelationshipTargetKind` of a `Wellbore`, `well name`, `uwi` |
//! | the surface | yes | `formation name`, else a name of `SURFACE_ALIASES` |
//! | measured depth | yes | `measured depth` |
//! | true vertical depth, subsea vertical depth, two way time, x, y | no | their kind |
//! | dip, dip azimuth | no | `dip angle`, `dip azimuth` |
//! | pick quality | no | `pick quality` |
//! | observation number, interpreter | no | `OBSERVATION_ALIASES`, `INTERPRETER_ALIASES` |
//!
//! A missing required role is a refusal that names the role and the property
//! kinds accepted. A column no role claims is **set aside and listed**. A
//! missing optional role, or an empty cell, is an absent value - said, never
//! filled.
//!
//! # Where each value lands
//!
//! A value goes into the schema's field when there is one (`Md`, `Tvd`,
//! `DipAngle`, `DipDirection`, `ObservationNumber`, `MarkerQualifier`). A value a
//! role recognises and **no field carries** - the subsea depth, the time, x, y,
//! the interpreter, the legend's label of a qualifier - goes into an
//! `ExtensionNameValue` named after the role, with its unit, exactly as the file
//! wrote it. Nothing recognised is dropped silently.
//!
//! **The unit of every value is the template's**, per column. A column with no
//! unit is refused; one is never assumed from the kind or the magnitude.
//!
//! # A qualified pick is still a marker
//!
//! `NR` (not reached), `NL`, `FP`, `FO`, `ER` and the like are kept, as the
//! marker's `MarkerQualifier`, with the label the file's legend gives them in an
//! extension. Dropping them would lose what the file says about the well. The
//! one thing a row needs and may not have is its **measured depth** (the
//! schema's `Md` is mandatory): a row without it is set aside, counted and named
//! with its qualifier. TODO(verify): whether the file's `NR` rows state one.
//!
//! # The wells
//!
//! In this order, for each well the file names:
//!
//! 1. the `wells` choice (`name=uuid;...`), the exception - the one place a
//!    person overrides the matching (provisional: the design lists it last);
//! 2. a column the template declares a link to `Wellbore` records
//!    (`RelationshipTargetKind`): its last uuid segment, when the package holds
//!    that wellbore;
//! 3. the well name or the uwi, against the package's WITSML `Wellbore`s (title
//!    and aliases) and then its RESQML wellbore interpretations, **case and
//!    spaces ignored**. Two answers refuse that well and name both;
//! 4. none: a **minimal** WITSML `Well` and `Wellbore` are made, named by the
//!    file, with nothing else - no head, no datum - and said (`well-created`).
//!    A well found only as a RESQML interpretation is looked for once more: when
//!    the package already holds the WITSML `Wellbore` that `witsml-wells` writes
//!    for it (same uuid, derived from the interpretation), that one is used and
//!    nothing is made; otherwise a minimal `Wellbore` is made under that uuid.
//!    The `Well` above it is **not** the one `witsml-wells` writes (it derives
//!    its uuid from another seed), so a package that later gains the output of
//!    `witsml-wells` can hold two `Well`s for that wellbore - said, not hidden.
//!
//! # How the rows are grouped into wells
//!
//! By the record id when the row has one, else the well name, else the uwi. Two
//! different ids with one name are **two** wells, and a well made for a group is
//! keyed by its id (the name when it has none), so two groups never end in one
//! made well. A well whose rows do not all carry the id (same name, some rows
//! with an id and some without) is refused as a whole, naming the lines. An id
//! the package does not hold falls back on the name only when no other well of
//! the file bears that name; otherwise those wells are refused, naming the ids.
//!
//! # What is not written
//!
//! - the RESQML `WellboreIntervalSet` that would gather the markers: its
//!   boundaries need a `GeologicBoundaryKind` (horizon or fault) the file does
//!   not state, and an invented one is worse than none;
//! - `WellboreMarkerKind` and a datum for `Md`: the file states neither, and the
//!   package's datum is not read here;
//! - the reference north of the dip azimuth, and any reading of the subsea depth's sign.
//!
//! Each is said in the plan.

use std::collections::{BTreeMap, BTreeSet};

use energyml_domain::provenance::Parameter;
use energyml_domain::wellbore_table::stem;
use energyml_eml_2_3 as eml;
use energyml_witsml_2_1 as witsml;

use crate::declare::{Inputs, ObjectIn, Params};
use crate::operation::{
    About, ActivityDraft, Category, Context, Dropped, Identity, Need, NewObject, Note, Operation, Output,
    Plan, Refusal, Slot,
};
use crate::osdu::{self, Column, Template};
use crate::pieces::Ref;
use crate::ruled;
use crate::tabular::{self, Dialect, Table};

use super::media::Document;

/// The operation.
pub struct WellMarkers;

/// A property kind, as the template names it.
struct Kind {
    uuid: &'static str,
    title: &'static str,
}

/// What a column of links to wellbores declares as its target.
const WELLBORE_TARGET: &str = "osdu:wks:master-data--Wellbore:";

const WELL_NAME: Kind = Kind {
    uuid: "348c9a4d-e3e4-4beb-8456-f07a46660de1",
    title: "well name",
};
const UWI: Kind = Kind {
    uuid: "a77dfdb9-76be-4c06-b920-f25f07b54413",
    title: "uwi",
};
const FORMATION_NAME: Kind = Kind {
    uuid: "48a02f88-8cfe-44e5-acb3-45038443d8f7",
    title: "formation name",
};
const MEASURED_DEPTH: Kind = Kind {
    uuid: "c48c65d4-9680-4d10-903c-a1b2e30f66b5",
    title: "measured depth",
};
const PICK_QUALITY: Kind = Kind {
    uuid: "c4b1e46b-b00c-4e7c-83a1-507fcc156704",
    title: "pick quality",
};

/// What a surface is called where no property kind exists, normalised (lower
/// case, letters and digits only). A list and not a rule: a name outside it is
/// a column set aside, never a column guessed at.
const SURFACE_ALIASES: &[&str] = &[
    "surfacename",
    "surface",
    "markername",
    "marker",
    "pickname",
    "pick",
    "horizonname",
    "horizon",
    "formation",
    "formationname",
];

/// What the observation number is called, normalised the same way (`Obs#`).
const OBSERVATION_ALIASES: &[&str] = &[
    "obs",
    "observation",
    "observationnumber",
    "observationno",
    "obsno",
];

/// What the interpreter is called, normalised the same way (`Intrp`).
const INTERPRETER_ALIASES: &[&str] = &["intrp", "interpreter", "interpretedby", "pickedby", "picker"];

/// Where an optional numeric column lands in the marker.
#[derive(Clone, Copy)]
enum Lands {
    /// `Tvd`, a vertical depth in a length unit.
    Tvd,
    /// `DipAngle`, in an angle unit.
    Dip,
    /// `DipDirection`, in an angle unit.
    DipAzimuth,
    /// An `ExtensionNameValue` of this name: no field of the schema carries it.
    Extension(&'static str),
}

/// An optional numeric role: its property kind and where its value lands.
struct Optional {
    kind: Kind,
    lands: Lands,
}

/// The optional numeric roles - a registry, not a `match` per role.
const OPTIONAL: &[Optional] = &[
    Optional {
        kind: Kind {
            uuid: "c17d98b8-17f5-4a1b-9a1c-e95e06ea5628",
            title: "true vertical depth",
        },
        lands: Lands::Tvd,
    },
    Optional {
        kind: Kind {
            uuid: "8f4fbd79-87c9-4232-8934-f663e2fbf538",
            title: "subsea vertical depth",
        },
        lands: Lands::Extension("subseaVerticalDepth"),
    },
    Optional {
        kind: Kind {
            uuid: "4e6ed722-eb26-4175-b743-c15b80e92b46",
            title: "two way time",
        },
        lands: Lands::Extension("twoWayTime"),
    },
    Optional {
        kind: Kind {
            uuid: "620cec71-5ce3-4ea5-9120-833756b427d7",
            title: "x coordinate",
        },
        lands: Lands::Extension("xCoordinate"),
    },
    Optional {
        kind: Kind {
            uuid: "cfcfdb04-02c1-4262-b66b-459b0aab3e8e",
            title: "y coordinate",
        },
        lands: Lands::Extension("yCoordinate"),
    },
    Optional {
        kind: Kind {
            uuid: "df4dff81-6714-4bfc-b2d9-ef9ddb961ab1",
            title: "dip angle",
        },
        lands: Lands::Dip,
    },
    Optional {
        kind: Kind {
            uuid: "ace68d4c-7400-431d-9a33-0541b8bfc4b4",
            title: "dip azimuth",
        },
        lands: Lands::DipAzimuth,
    },
];

/// What `well-markers` is told.
#[derive(Debug, Params)]
pub struct WellMarkersParams {
    /// the wellbore to use for the wells the file names, as `name=uuid` pairs separated by `;` - the exception to the matching by name, taking precedence over it; each uuid must be a wellbore of the package
    pub wells: Option<String>,
}

/// What `well-markers` takes.
#[derive(Debug, Inputs)]
pub struct WellMarkersInputs {
    /// the picks, carried as bytes and read as UTF-8 text - a ruled table (titled blocks, a rule of dashes under the column titles) or a delimited one
    pub table: Document,
    /// the OSDU column template of the file (a ColumnBasedTableTemplate or a File.TabularData, as JSON, or a bare list of columns) - it says which column is the well, the surface and the measured depth, and in which unit; name it `template=`
    pub template: Document,
    /// the wellbores of the package, to recognise rather than duplicate
    ///
    /// Left empty, every WITSML Wellbore and every RESQML wellbore
    /// interpretation of the target package.
    #[input(
        types = "witsml21.Wellbore, resqml22.WellboreInterpretation, resqml20.obj_WellboreInterpretation",
        every
    )]
    pub known_wells: Vec<ObjectIn>,
}

/// A name, reduced to what compares: lower case, letters and digits.
fn normal(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// A well's name, reduced to what compares: case and spaces ignored, nothing
/// else - a slash or a dash tells two wells apart.
fn squash(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A document as UTF-8 text, or the refusal that names the slot.
fn text_of<'a>(slot: &str, document: &'a Document) -> Result<&'a str, Refusal> {
    std::str::from_utf8(&document.bytes).map_err(|why| {
        Refusal::on(
            slot,
            format!(
                "`{}` is not UTF-8 text (the first invalid byte is at offset {}): this operation reads text, and a decoding guessed here would change the values",
                document.file,
                why.valid_up_to()
            ),
        )
    })
}

/// The template a document carries.
fn template_of(document: &Document) -> Result<Template, Refusal> {
    let text = text_of("template", document)?;
    osdu::read(text.trim_start_matches('\u{feff}'))
        .map_err(|why| Refusal::on("template", format!("`{}`: {why}", document.file)))
}

/// A column bound to its rank in the table.
struct Bound<'a> {
    at: usize,
    column: &'a Column,
}

/// What a numeric column's unit is, parsed once.
enum Unit {
    Length(eml::LengthUomExt),
    Angle(eml::PlaneAngleUom),
    Text,
}

/// A numeric column and its unit - the template's, never assumed.
struct Measure<'a> {
    bound: Bound<'a>,
    uom: String,
    unit: Unit,
}

/// The measured depth: its column and its unit as a length.
struct Depth<'a> {
    bound: Bound<'a>,
    uom: String,
    length: eml::LengthUomExt,
}

/// The columns of the roles, bound.
struct Roles<'a> {
    id: Option<Bound<'a>>,
    name: Option<Bound<'a>>,
    uwi: Option<Bound<'a>>,
    surface: Bound<'a>,
    md: Depth<'a>,
    observation: Option<Bound<'a>>,
    qualifier: Option<Bound<'a>>,
    interpreter: Option<Bound<'a>>,
    numeric: Vec<(&'static Optional, Measure<'a>)>,
    /// The titles of the optional roles no column fills.
    unfilled: Vec<&'static str>,
    /// The file's columns no role claims.
    set_aside: Vec<String>,
}

fn bound<'a>(table: &Table, column: &'a Column, what: &str) -> Result<Bound<'a>, Refusal> {
    match table.column(&column.name) {
        Some(at) => Ok(Bound { at, column }),
        None => Err(Refusal::on(
            "template",
            format!(
                "the template declares `{}` for the {what} and the file has no such column; its columns are: {}",
                column.name,
                table.headers.join(", ")
            ),
        )),
    }
}

fn by_kind<'a>(table: &Table, template: &'a Template, kind: &Kind) -> Result<Option<Bound<'a>>, Refusal> {
    match template
        .for_kind(kind.uuid)
        .map_err(|why| Refusal::on("template", format!("{}: {why}", kind.title)))?
    {
        Some(column) => Ok(Some(bound(table, column, kind.title)?)),
        None => Ok(None),
    }
}

/// The one column declared **without** a property kind that answers to one of
/// these names.
fn by_alias<'a>(
    table: &Table,
    template: &'a Template,
    aliases: &[&str],
    what: &str,
) -> Result<Option<Bound<'a>>, Refusal> {
    let found: Vec<&'a Column> = template
        .columns
        .iter()
        .filter(|c| c.kind.is_none() && aliases.contains(&normal(&c.name).as_str()))
        .collect();
    match found.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(bound(table, one, what)?)),
        many => Err(Refusal::on(
            "template",
            format!(
                "{} columns could be the {what} ({}): which one is meant cannot be told - give the others a property kind, or drop them from the template",
                many.len(),
                many.iter()
                    .map(|c| format!("`{}`", c.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

fn unit_of(bound: &Bound<'_>, title: &str) -> Result<String, Refusal> {
    bound.column.uom.clone().ok_or_else(|| {
        Refusal::on(
            "template",
            format!(
                "the column `{}` ({title}) declares no unit of measure (`UnitOfMeasureID`) - a value carries the unit its template states, and one is never assumed",
                bound.column.name
            ),
        )
    })
}

fn length_unit(uom: &str, name: &str, title: &str) -> Result<eml::LengthUomExt, Refusal> {
    energyml_domain::units::metres(1.0, uom).map_err(|why| {
        Refusal::on(
            "template",
            format!("the column `{name}` ({title}) counts in `{uom}`, which is no length: {why}"),
        )
    })?;
    <eml::LengthUomExt as energyml_core::xml::XmlText>::from_xml_text(uom).map_err(|why| {
        Refusal::on(
            "template",
            format!("`{uom}` (column `{name}`, {title}) is no length unit a depth can be written in: {why}"),
        )
    })
}

fn angle_unit(uom: &str, name: &str, title: &str) -> Result<eml::PlaneAngleUom, Refusal> {
    <eml::PlaneAngleUom as energyml_core::xml::XmlText>::from_xml_text(uom).map_err(|why| {
        Refusal::on(
            "template",
            format!(
                "`{uom}` (column `{name}`, {title}) is no plane angle unit a dip can be written in: {why}"
            ),
        )
    })
}

/// The refusal for a required role the template does not fill.
fn missing(role: &str, accepted: &str) -> Refusal {
    Refusal::on(
        "template",
        format!(
            "the template declares no column for the {role}, so it does not describe a file of picks - {accepted}"
        ),
    )
}

fn missing_well() -> Refusal {
    missing(
        "well of a pick",
        &format!(
            "declare a column whose `RelationshipTargetKind` is `{WELLBORE_TARGET}`, or one of property kind `{}` ({}), or one of property kind `{}` ({})",
            WELL_NAME.uuid, WELL_NAME.title, UWI.uuid, UWI.title
        ),
    )
}

fn missing_surface() -> Refusal {
    missing(
        "surface of a pick",
        &format!(
            "declare a column of property kind `{}` ({}), or one without a property kind named one of: {}",
            FORMATION_NAME.uuid,
            FORMATION_NAME.title,
            SURFACE_ALIASES.join(", ")
        ),
    )
}

fn missing_depth() -> Refusal {
    missing(
        "measured depth of a pick",
        &format!(
            "declare a column of property kind `{}` ({})",
            MEASURED_DEPTH.uuid, MEASURED_DEPTH.title
        ),
    )
}

/// What the template alone can say is missing.
fn declared(template: &Template) -> Result<(), Refusal> {
    let by = |kind: &Kind| -> Result<bool, Refusal> {
        template
            .for_kind(kind.uuid)
            .map(|found| found.is_some())
            .map_err(|why| Refusal::on("template", format!("{}: {why}", kind.title)))
    };
    let link = template
        .for_target_kind(WELLBORE_TARGET)
        .map_err(|why| Refusal::on("template", why))?
        .is_some();
    if !(link || by(&WELL_NAME)? || by(&UWI)?) {
        return Err(missing_well());
    }
    let named = template
        .columns
        .iter()
        .any(|c| c.kind.is_none() && SURFACE_ALIASES.contains(&normal(&c.name).as_str()));
    if !(by(&FORMATION_NAME)? || named) {
        return Err(missing_surface());
    }
    if !by(&MEASURED_DEPTH)? {
        return Err(missing_depth());
    }
    Ok(())
}

fn bind<'a>(table: &Table, template: &'a Template) -> Result<Roles<'a>, Refusal> {
    let id = match template
        .for_target_kind(WELLBORE_TARGET)
        .map_err(|why| Refusal::on("template", why))?
    {
        Some(column) => Some(bound(table, column, "id of a wellbore record")?),
        None => None,
    };
    let name = by_kind(table, template, &WELL_NAME)?;
    let uwi = by_kind(table, template, &UWI)?;
    if id.is_none() && name.is_none() && uwi.is_none() {
        return Err(missing_well());
    }
    let surface = match by_kind(table, template, &FORMATION_NAME)? {
        Some(found) => found,
        None => {
            by_alias(table, template, SURFACE_ALIASES, "surface of a pick")?.ok_or_else(missing_surface)?
        }
    };
    let md_bound = by_kind(table, template, &MEASURED_DEPTH)?.ok_or_else(missing_depth)?;
    let md_uom = unit_of(&md_bound, MEASURED_DEPTH.title)?;
    let md = Depth {
        length: length_unit(&md_uom, &md_bound.column.name, MEASURED_DEPTH.title)?,
        uom: md_uom,
        bound: md_bound,
    };

    let mut unfilled: Vec<&'static str> = Vec::new();
    let mut numeric = Vec::new();
    for role in OPTIONAL {
        let Some(found) = by_kind(table, template, &role.kind)? else {
            unfilled.push(role.kind.title);
            continue;
        };
        let uom = unit_of(&found, role.kind.title)?;
        let unit = match role.lands {
            Lands::Tvd => Unit::Length(length_unit(&uom, &found.column.name, role.kind.title)?),
            Lands::Dip | Lands::DipAzimuth => {
                Unit::Angle(angle_unit(&uom, &found.column.name, role.kind.title)?)
            }
            Lands::Extension(_) => Unit::Text,
        };
        numeric.push((
            role,
            Measure {
                bound: found,
                uom,
                unit,
            },
        ));
    }
    let qualifier = by_kind(table, template, &PICK_QUALITY)?;
    if qualifier.is_none() {
        unfilled.push(PICK_QUALITY.title);
    }
    let observation = by_alias(table, template, OBSERVATION_ALIASES, "observation number")?;
    if observation.is_none() {
        unfilled.push("observation number");
    }
    let interpreter = by_alias(table, template, INTERPRETER_ALIASES, "interpreter")?;
    if interpreter.is_none() {
        unfilled.push("interpreter");
    }

    let mut claimed: BTreeSet<usize> = BTreeSet::new();
    for one in [&id, &name, &uwi, &observation, &qualifier, &interpreter]
        .into_iter()
        .flatten()
    {
        claimed.insert(one.at);
    }
    claimed.insert(surface.at);
    claimed.insert(md.bound.at);
    for (_, measure) in &numeric {
        claimed.insert(measure.bound.at);
    }
    let set_aside = table
        .headers
        .iter()
        .enumerate()
        .filter(|(at, header)| !claimed.contains(at) && !ruled::is_synthetic(header))
        .map(|(_, header)| header.clone())
        .collect();

    Ok(Roles {
        id,
        name,
        uwi,
        surface,
        md,
        observation,
        qualifier,
        interpreter,
        numeric,
        unfilled,
        set_aside,
    })
}

/// A cell, trimmed; `None` when empty or equal to the column's absent value.
fn cell<'t>(table: &'t Table, rank: usize, bound: &Bound<'_>) -> Option<&'t str> {
    let text = table.rows[rank].get(bound.at)?.trim();
    if text.is_empty() {
        return None;
    }
    if bound
        .column
        .absent
        .as_deref()
        .is_some_and(|absent| absent.trim() == text)
    {
        return None;
    }
    Some(text)
}

/// Where a row is, for a refusal: its file line when the format says it.
fn place(table: &Table, rank: usize) -> String {
    match table
        .column(ruled::LINE_COLUMN)
        .and_then(|at| table.rows[rank].get(at))
    {
        Some(line) => format!("line {}", line.trim()),
        None => format!("data row {}", rank + 1),
    }
}

/// A number from a cell. A cell that is not one is a refusal, never a gap:
/// reading it as absent would write a marker without the value it was given.
fn number(table: &Table, rank: usize, bound: &Bound<'_>, what: &str) -> Result<Option<f64>, Refusal> {
    let Some(text) = cell(table, rank, bound) else {
        return Ok(None);
    };
    match table.dialect.number(text) {
        Some(value) if value.is_finite() => Ok(Some(value)),
        _ => Err(Refusal::on(
            "table",
            format!(
                "{} has `{text}` in `{}` where the {what} is wanted, which is not a number",
                place(table, rank),
                bound.column.name
            ),
        )),
    }
}

/// One row, read.
struct Pick {
    place: String,
    surface: String,
    observation: Option<i64>,
    md: f64,
    qualifier: Option<String>,
    interpreter: Option<String>,
    /// For each numeric role, in order: the cell as written and its value.
    numbers: Vec<Option<(String, f64)>>,
}

/// The rows of one well, in the file's order.
struct Group {
    id: Option<String>,
    name: Option<String>,
    uwi: Option<String>,
    picks: Vec<Pick>,
}

/// A wellbore of the package, as a candidate for a well of the file.
struct Candidate {
    reference: Ref,
    names: BTreeSet<String>,
    witsml: bool,
}

fn candidates(wells: &[ObjectIn]) -> Vec<Candidate> {
    wells
        .iter()
        .filter_map(|well| {
            let reference = well.known.reference.clone()?;
            let witsml = reference.qualified_type.starts_with("witsml");
            let mut names = BTreeSet::new();
            names.insert(squash(&reference.title));
            if witsml {
                if let Some(json) = &well.known.json {
                    if let Some(title) = json["Citation"]["Title"].as_str() {
                        names.insert(squash(title));
                    }
                    if let Some(list) = json["Aliases"].as_array() {
                        for alias in list {
                            if let Some(identifier) = alias["Identifier"].as_str() {
                                names.insert(squash(identifier));
                            }
                        }
                    }
                }
            } else {
                names.insert(squash(stem(&reference.title)));
            }
            Some(Candidate {
                reference,
                names,
                witsml,
            })
        })
        .collect()
}

/// The candidate answering to one of these names: WITSML wellbores first, then
/// RESQML interpretations. Two answers in one family are a refusal naming both.
fn matching<'c>(candidates: &'c [Candidate], names: &[String]) -> Result<Option<&'c Candidate>, String> {
    for witsml in [true, false] {
        let mut found: Vec<&'c Candidate> = Vec::new();
        for one in candidates.iter().filter(|c| c.witsml == witsml) {
            let answers = names.iter().any(|name| one.names.contains(name));
            let twice = found
                .iter()
                .any(|held| held.reference.uuid.eq_ignore_ascii_case(&one.reference.uuid));
            if answers && !twice {
                found.push(one);
            }
        }
        match found.as_slice() {
            [] => {}
            [one] => return Ok(Some(*one)),
            many => {
                return Err(format!(
                    "{} wellbores of the package answer to this well - {} - so which one the picks belong to cannot be told: name it in `wells` (`name=uuid`)",
                    many.len(),
                    many.iter()
                        .map(|c| format!("`{}` ({})", c.reference.title, c.reference.uuid))
                        .collect::<Vec<_>>()
                        .join(" and ")
                ));
            }
        }
    }
    Ok(None)
}

/// The uuid in a record id: the last segment that is one.
fn uuid_of_record(id: &str) -> Option<String> {
    id.split(':')
        .map(str::trim)
        .rev()
        .find(|part| energyml_core::identifiers::is_uuid(part))
        .map(str::to_ascii_lowercase)
}

/// Where a well of the file is, in the end.
enum Home<'c> {
    /// A WITSML Wellbore of the package.
    Package(&'c Candidate),
    /// A RESQML wellbore interpretation of the package, with no WITSML wellbore.
    Resqml(&'c Candidate),
    /// Nothing answers to it: made, under this name, and keyed by what told the
    /// rows apart (the id when there is one, else the name) - two groups that
    /// the file tells apart never end in one made well.
    New { title: String, key: String },
}

/// A wellbore to make, for a well the package holds no WITSML wellbore of.
struct Making {
    /// What two wells of one name share: made once.
    key: String,
    /// What its uuid is derived from.
    seed: String,
    title: String,
    /// The RESQML wellbore it stands for, when there is one.
    from: Option<String>,
}

impl<'c> Home<'c> {
    fn of(candidate: &'c Candidate) -> Home<'c> {
        if candidate.witsml {
            Home::Package(candidate)
        } else {
            Home::Resqml(candidate)
        }
    }

    /// What is to be made, or the WITSML wellbore of the package that makes it
    /// needless.
    fn made(&self) -> Result<Making, &'c Candidate> {
        match self {
            Home::Package(candidate) => Err(*candidate),
            Home::Resqml(candidate) => {
                let title = match stem(&candidate.reference.title) {
                    "" => candidate.reference.title.clone(),
                    one => one.to_string(),
                };
                Ok(Making {
                    key: format!("resqml:{}", candidate.reference.uuid.to_ascii_lowercase()),
                    // The seed `witsml-wells` derives its Wellbore's uuid from,
                    // so a package that later holds both holds one.
                    seed: super::witsml_wells::wellbore_seed(&candidate.reference.uuid),
                    title,
                    from: Some(candidate.reference.title.clone()),
                })
            }
            Home::New { title, key } => Ok(Making {
                key: format!("new:{key}"),
                seed: format!("well-markers:wellbore:{key}"),
                title: title.clone(),
                from: None,
            }),
        }
    }
}

/// The wells of the package and the person's exceptions.
struct Wells<'c> {
    candidates: &'c [Candidate],
    /// `(squashed name, uuid)`, from the `wells` choice.
    choices: Vec<(String, String)>,
    /// For each well name (squashed, name or uwi) the ids of the file's wells
    /// that bear it - to tell a name that is one well's from one shared by
    /// several ids.
    shared: BTreeMap<String, Vec<String>>,
}

impl<'c> Wells<'c> {
    fn by_uuid(&self, uuid: &str) -> Option<&'c Candidate> {
        self.candidates
            .iter()
            .find(|c| c.reference.uuid.eq_ignore_ascii_case(uuid))
    }

    fn resolve(&self, group: &Group, says: &mut Vec<Note>) -> Result<Home<'c>, String> {
        let names: Vec<String> = [group.name.as_deref(), group.uwi.as_deref()]
            .into_iter()
            .flatten()
            .map(squash)
            .collect();
        // The person's exception.
        for (wanted, uuid) in &self.choices {
            if names.contains(wanted) {
                return self.by_uuid(uuid).map(Home::of).ok_or_else(|| {
                    format!(
                        "the choice `{wanted}={uuid}` names an object that is not a wellbore of the package"
                    )
                });
            }
        }
        // The record id the template declares a link for.
        if let Some(id) = &group.id {
            match uuid_of_record(id).and_then(|uuid| self.by_uuid(&uuid)) {
                Some(found) => return Ok(Home::of(found)),
                None => {
                    // The name is a way back only when it is this well's alone: two
                    // ids that share it would both land on the same wellbore.
                    for name in &names {
                        if let Some(ids) = self.shared.get(name).filter(|ids| ids.len() > 1) {
                            return Err(format!(
                                "`{id}` is no wellbore of the package, and its name is also borne by the wells with the ids {}: which wellbore of the package it is cannot be told by the name",
                                ids.iter()
                                    .map(|other| format!("`{other}`"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ));
                        }
                    }
                    says.push(Note {
                        key: "well-id-not-in-package",
                        detail: format!(
                            "`{id}` is no wellbore of the package (its last uuid segment names none), so the well is looked up by name"
                        ),
                    });
                }
            }
        }
        // The name, then the uwi.
        if !names.is_empty()
            && let Some(found) = matching(self.candidates, &names)?
        {
            return Ok(Home::of(found));
        }
        let title = group
            .name
            .clone()
            .or_else(|| group.uwi.clone())
            .or_else(|| group.id.clone())
            .unwrap_or_default();
        let key = if let Some(id) = &group.id {
            format!("id:{}", id.to_ascii_lowercase())
        } else if let Some(name) = &group.name {
            format!("name:{}", squash(name))
        } else if let Some(uwi) = &group.uwi {
            format!("uwi:{}", squash(uwi))
        } else {
            String::new()
        };
        Ok(Home::New { title, key })
    }
}

/// `name=uuid` pairs separated by `;`.
fn parse_choices(line: Option<&str>) -> Result<Vec<(String, String)>, Refusal> {
    let mut out = Vec::new();
    for piece in line.unwrap_or_default().split(';') {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        let Some((name, uuid)) = piece.rsplit_once('=') else {
            return Err(Refusal::on(
                "wells",
                format!(
                    "`{piece}` is not `name=uuid` - the well of the file, then the wellbore of the package"
                ),
            ));
        };
        let (name, uuid) = (name.trim(), uuid.trim());
        if name.is_empty() || !energyml_core::identifiers::is_uuid(uuid) {
            return Err(Refusal::on(
                "wells",
                format!("`{piece}` is not `name=uuid`: the name is empty, or `{uuid}` is no uuid"),
            ));
        }
        out.push((squash(name), uuid.to_ascii_lowercase()));
    }
    Ok(out)
}

/// A table, read: a ruled one when the text says it is, a delimited one else.
fn read_table(document: &Document, template: &Template, says: &mut Vec<Note>) -> Result<Table, Refusal> {
    let text = text_of("table", document)?.trim_start_matches('\u{feff}');
    if ruled::recognises(text) {
        let decimal = template.dialect.map(|d| d.decimal).unwrap_or('.');
        return ruled::read(&document.file, text)
            .and_then(|read| read.table(decimal))
            .map_err(|why| Refusal::on("table", why));
    }
    let dialect = match template.dialect {
        Some(dialect) => dialect,
        None => {
            let sniffed = Dialect::sniff(text);
            says.push(Note {
                key: "dialect-sniffed",
                detail: format!(
                    "the template does not say how the table is read: separator `{}` and decimal `{}` were recognised from the file's first row",
                    sniffed.separator, sniffed.decimal
                ),
            });
            sniffed
        }
    };
    tabular::read(&document.file, text, dialect).map_err(|why| Refusal::on("table", why))
}

/// An extension, carrying the value as the file wrote it and its unit.
fn extension(name: &str, value: &str, uom: Option<&str>, about: String) -> eml::ExtensionNameValue {
    let unit =
        uom.and_then(|text| <eml::UnitOfMeasureExt as energyml_core::xml::XmlText>::from_xml_text(text).ok());
    let mut description = about;
    if let (Some(text), None) = (uom, &unit) {
        description.push_str(&format!(" Its unit, as the template writes it: `{text}`."));
    }
    eml::ExtensionNameValue {
        name: name.to_string(),
        value: eml::StringMeasure {
            value: value.to_string(),
            uom: unit,
        },
        description: Some(description),
        ..Default::default()
    }
}

/// The rows set aside, by reason, each with where they are.
#[derive(Default)]
struct Aside(BTreeMap<String, Vec<String>>);

impl Aside {
    fn add(&mut self, why: impl Into<String>, place: String) {
        self.0.entry(why.into()).or_default().push(place);
    }

    fn into_dropped(self) -> Vec<Dropped> {
        self.0
            .into_iter()
            .map(|(why, places)| {
                let shown: Vec<&str> = places.iter().take(3).map(String::as_str).collect();
                let more = places.len().saturating_sub(shown.len());
                Dropped {
                    count: places.len(),
                    why: if more > 0 {
                        format!("{why} ({}, and {more} more)", shown.join(", "))
                    } else {
                        format!("{why} ({})", shown.join(", "))
                    },
                }
            })
            .collect()
    }
}

impl Operation for WellMarkers {
    type Params = WellMarkersParams;
    type Inputs = WellMarkersInputs;

    fn about(&self) -> About {
        About {
            name: "well-markers",
            describe: "formation picks from a table and its OSDU column template, written as WITSML wellbore markers on their wells - a well the package does not hold is made, minimal and said",
            category: Category::Import,
            makes: &["witsml21.WellboreMarker", "witsml21.Well", "witsml21.Wellbore"],
            recipe: "well-markers",
            represents: None,
        }
    }

    fn also(&self) -> &'static [Category] {
        &[Category::Wells]
    }

    fn gives(&self) -> Vec<Output> {
        vec![
            Output {
                role: "marker",
                types: &["witsml21.WellboreMarker"],
                least: 1,
                most: None,
                describe: "one marker per pick of the file that states a measured depth",
            },
            Output {
                role: "well",
                types: &["witsml21.Well"],
                least: 0,
                most: None,
                describe: "a minimal well for each well of the file the package does not hold - its name and nothing else",
            },
            Output {
                role: "wellbore",
                types: &["witsml21.Wellbore"],
                least: 0,
                most: None,
                describe: "a minimal wellbore for each well of the file the package does not hold, on that well",
            },
        ]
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
        vec![
            count(
                "markerCount",
                "markers written - one per pick with a measured depth",
            ),
            count(
                "createdWellCount",
                "wells made because the package held none by that name",
            ),
            count("qualifiedCount", "picks that carry a qualifier, kept as markers"),
        ]
    }

    fn plan(
        &self,
        inputs: WellMarkersInputs,
        params: WellMarkersParams,
        cx: &Context<'_>,
    ) -> Result<Plan, Refusal> {
        // The template is read here and not in a fitness check: whether a
        // document is a template is its content, and fitness looks at kinds.
        let template = template_of(&inputs.template)?;
        // What the template alone can say: a required role no column fills.
        declared(&template)?;
        let mut says: Vec<Note> = Vec::new();
        let table = read_table(&inputs.table, &template, &mut says)?;
        let roles = bind(&table, &template)?;
        let choices = parse_choices(params.wells.as_deref())?;

        // -- the rows -----------------------------------------------------------
        let mut aside = Aside::default();
        let mut groups: Vec<Group> = Vec::new();
        let mut at: BTreeMap<String, usize> = BTreeMap::new();
        // For each well name: the places of the rows that carry an id, and of
        // those that do not.
        let mut identified: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
        for rank in 0..table.rows.len() {
            let id = roles.id.as_ref().and_then(|b| cell(&table, rank, b));
            let name = roles.name.as_ref().and_then(|b| cell(&table, rank, b));
            let uwi = roles.uwi.as_ref().and_then(|b| cell(&table, rank, b));
            let qualifier = roles
                .qualifier
                .as_ref()
                .and_then(|b| cell(&table, rank, b))
                .map(str::to_string);
            let spot = place(&table, rank);
            let named = match &qualifier {
                Some(code) => format!("{spot}, {code}"),
                None => spot.clone(),
            };
            let Some(key) = id
                .map(|v| format!("id:{}", v.to_ascii_lowercase()))
                .or_else(|| name.map(|v| format!("name:{}", squash(v))))
                .or_else(|| uwi.map(|v| format!("uwi:{}", squash(v))))
            else {
                aside.add("rows that name no well", named);
                continue;
            };
            let Some(surface) = cell(&table, rank, &roles.surface) else {
                aside.add("rows that name no surface", named);
                continue;
            };
            let Some(md) = number(&table, rank, &roles.md.bound, "measured depth")? else {
                aside.add(
                    "rows with no measured depth - a WellboreMarker is placed by its Md, which the schema requires",
                    named,
                );
                continue;
            };
            let observation = match roles.observation.as_ref().and_then(|b| cell(&table, rank, b)) {
                Some(text) => Some(text.parse::<i64>().map_err(|_| {
                    Refusal::on(
                        "table",
                        format!("{spot} has `{text}` as the observation number, which is not a whole number"),
                    )
                })?),
                None => None,
            };
            let mut numbers = Vec::with_capacity(roles.numeric.len());
            for (role, measure) in &roles.numeric {
                let raw = cell(&table, rank, &measure.bound).map(str::to_string);
                let value = number(&table, rank, &measure.bound, role.kind.title)?;
                numbers.push(raw.zip(value));
            }
            // A well is told by its name (or uwi) too: a name some rows state with
            // an id and some without cannot be told to be one well or two.
            if let Some(told) = name.or(uwi) {
                let held = identified.entry(squash(told)).or_default();
                if id.is_some() {
                    held.0.push(spot.clone());
                } else {
                    held.1.push(spot.clone());
                }
            }
            let index = *at.entry(key).or_insert_with(|| {
                groups.push(Group {
                    id: None,
                    name: None,
                    uwi: None,
                    picks: Vec::new(),
                });
                groups.len() - 1
            });
            let group = &mut groups[index];
            group.id = group.id.take().or_else(|| id.map(str::to_string));
            group.name = group.name.take().or_else(|| name.map(str::to_string));
            group.uwi = group.uwi.take().or_else(|| uwi.map(str::to_string));
            group.picks.push(Pick {
                place: spot,
                surface: surface.to_string(),
                observation,
                md,
                qualifier,
                interpreter: roles
                    .interpreter
                    .as_ref()
                    .and_then(|b| cell(&table, rank, b))
                    .map(str::to_string),
                numbers,
            });
        }

        for (name, (with_id, without_id)) in &identified {
            if !with_id.is_empty() && !without_id.is_empty() {
                let some = |places: &[String]| {
                    let shown: Vec<&str> = places.iter().take(3).map(String::as_str).collect();
                    shown.join(", ")
                };
                return Err(Refusal::on(
                    "table",
                    format!(
                        "the well `{name}` is identified inconsistently: {} row(s) carry a record id ({}) and {} do not ({}) - one well is told by one kind of identification, so which rows belong together cannot be told",
                        with_id.len(),
                        some(with_id),
                        without_id.len(),
                        some(without_id)
                    ),
                ));
            }
        }

        // -- the wells ----------------------------------------------------------
        let known = candidates(&inputs.known_wells);
        let mut shared: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for group in &groups {
            if let Some(id) = &group.id {
                let mut told: Vec<String> = [group.name.as_deref(), group.uwi.as_deref()]
                    .into_iter()
                    .flatten()
                    .map(squash)
                    .collect();
                told.dedup();
                for name in told {
                    shared.entry(name).or_default().push(id.clone());
                }
            }
        }
        let wells = Wells {
            candidates: &known,
            choices,
            shared,
        };
        for (wanted, uuid) in &wells.choices {
            if wells.by_uuid(uuid).is_none() {
                return Err(Refusal::on(
                    "wells",
                    format!("`{wanted}={uuid}`: no wellbore of the package has this uuid"),
                ));
            }
        }

        let mut rank = 0usize;
        let mut objects: Vec<NewObject> = Vec::new();
        let mut made: BTreeMap<String, (String, String)> = BTreeMap::new();
        let mut created: Vec<String> = Vec::new();
        let mut found: Vec<String> = Vec::new();
        let mut refused_wells = 0usize;
        let mut unwritten: Vec<Dropped> = Vec::new();

        let citation = |title: &str, description: String| eml::Citation {
            title: title.to_string(),
            originator: cx.when.originator.clone(),
            creation: cx.when.creation.clone(),
            format: energyml_core::CITATION_FORMAT.to_string(),
            description: Some(description),
            ..Default::default()
        };

        let mut markers: Vec<NewObject> = Vec::new();
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let mut qualified: BTreeMap<String, usize> = BTreeMap::new();
        let mut absent: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut dips = 0usize;
        let legend = ruled::legend_of(&table);

        for group in &groups {
            let title_of = group
                .name
                .clone()
                .or_else(|| group.uwi.clone())
                .or_else(|| group.id.clone())
                .unwrap_or_default();
            let home = match wells.resolve(group, &mut says) {
                Ok(home) => home,
                Err(why) => {
                    refused_wells += 1;
                    unwritten.push(Dropped {
                        count: group.picks.len(),
                        why: format!("`{title_of}`: {why}"),
                    });
                    continue;
                }
            };
            // A RESQML wellbore whose WITSML wellbore the package already holds (the
            // one `witsml-wells` writes: its uuid is derived from the interpretation)
            // is not made again: that wellbore is the one the markers hang on.
            let mut by_witsml_wells = false;
            let home = match home {
                Home::Resqml(candidate) => {
                    let seed = super::witsml_wells::wellbore_seed(&candidate.reference.uuid);
                    let derived = Identity::derived().uuid(&seed, 0)?;
                    match known
                        .iter()
                        .find(|c| c.witsml && c.reference.uuid.eq_ignore_ascii_case(&derived))
                    {
                        Some(existing) => {
                            by_witsml_wells = true;
                            Home::Package(existing)
                        }
                        None => Home::Resqml(candidate),
                    }
                }
                other => other,
            };
            // The wellbore the markers hang on: found, or made - once per well.
            let (wellbore_ref, wellbore_title): (eml::DataObjectReference, String) = match home.made() {
                Err(candidate) => {
                    found.push(format!(
                        "`{title_of}` is `{}` ({}){}",
                        candidate.reference.title,
                        candidate.reference.uuid,
                        if by_witsml_wells {
                            ", the WITSML wellbore the package holds for the RESQML wellbore of that name"
                        } else {
                            ""
                        }
                    ));
                    (
                        crate::crs::reference_of(&candidate.reference),
                        candidate.reference.title.clone(),
                    )
                }
                Ok(Making {
                    key,
                    seed,
                    title,
                    from,
                }) => {
                    let (_well_uuid, wellbore_uuid) = match made.get(&key) {
                        Some(held) => held.clone(),
                        None => {
                            let wellbore_uuid = cx.identity.uuid(&seed, rank)?;
                            rank += 1;
                            let well_uuid = cx
                                .identity
                                .uuid(&format!("well-markers:well:{wellbore_uuid}"), rank)?;
                            rank += 1;
                            let description = format!(
                                "Made by energyml-rust (well-markers) because the package holds no well named `{title}`: a name and nothing else - no head, no datum, no trajectory."
                            );
                            let well = witsml::Well {
                                citation: citation(&title, description.clone()),
                                uuid: well_uuid.clone(),
                                schema_version: "2.1".to_string(),
                                active_status: eml::ActiveStatusKind::Inactive,
                                ..Default::default()
                            };
                            objects.push(NewObject {
                                uuid: well_uuid.clone(),
                                qualified_type: "witsml21.Well".to_string(),
                                role: "well".to_string(),
                                title: title.clone(),
                                json: energyml_core::json::write_value(&well),
                            });
                            let wellbore = witsml::Wellbore {
                                citation: citation(&title, description),
                                uuid: wellbore_uuid.clone(),
                                schema_version: "2.1".to_string(),
                                active_status: eml::ActiveStatusKind::Inactive,
                                well: crate::crs::reference_to(&well_uuid, "witsml21.Well", &title),
                                ..Default::default()
                            };
                            objects.push(NewObject {
                                uuid: wellbore_uuid.clone(),
                                qualified_type: "witsml21.Wellbore".to_string(),
                                role: "wellbore".to_string(),
                                title: title.clone(),
                                json: energyml_core::json::write_value(&wellbore),
                            });
                            created.push(match from {
                                Some(resqml) => format!(
                                    "`{title}` (the RESQML wellbore `{resqml}` has no WITSML wellbore in the package: the Wellbore has the uuid `witsml-wells` gives it, the Well above it is this operation's own and is not the one `witsml-wells` writes)"
                                ),
                                None => format!("`{title}`"),
                            });
                            made.insert(key, (well_uuid.clone(), wellbore_uuid.clone()));
                            (well_uuid, wellbore_uuid)
                        }
                    };
                    (
                        crate::crs::reference_to(&wellbore_uuid, "witsml21.Wellbore", &title),
                        title,
                    )
                }
            };

            // -- the markers of this well ------------------------------------
            for pick in &group.picks {
                let mut extensions: Vec<eml::ExtensionNameValue> = Vec::new();
                let mut tvd = None;
                let mut dip = None;
                let mut dip_direction = None;
                for ((role, measure), stated) in roles.numeric.iter().zip(&pick.numbers) {
                    let Some((raw, value)) = stated else {
                        *absent.entry(role.kind.title).or_default() += 1;
                        continue;
                    };
                    match (role.lands, &measure.unit) {
                        (Lands::Tvd, Unit::Length(unit)) => {
                            tvd = Some(eml::AbstractVerticalDepth::DatumVerticalDepth(
                                eml::DatumVerticalDepth {
                                    vertical_depth: eml::LengthMeasureExt {
                                        value: *value,
                                        uom: unit.clone(),
                                    },
                                    trajectory: None,
                                    datum: None,
                                },
                            ));
                        }
                        (Lands::Dip, Unit::Angle(unit)) => {
                            dip = Some(eml::PlaneAngleMeasure {
                                value: *value,
                                uom: unit.clone(),
                            });
                        }
                        (Lands::DipAzimuth, Unit::Angle(unit)) => {
                            dip_direction = Some(eml::PlaneAngleMeasure {
                                value: *value,
                                uom: unit.clone(),
                            });
                        }
                        (Lands::Extension(name), _) => extensions.push(extension(
                            name,
                            raw,
                            Some(&measure.uom),
                            format!("The {} of the pick, as the file wrote it, in the unit its template states; not interpreted.", role.kind.title),
                        )),
                        // The unit was chosen from the role, so this is closed -
                        // and a value is kept all the same.
                        _ => extensions.push(extension(
                            role.kind.title,
                            raw,
                            Some(&measure.uom),
                            format!("The {} of the pick, as the file wrote it.", role.kind.title),
                        )),
                    }
                }
                if dip.is_some() || dip_direction.is_some() {
                    dips += 1;
                }
                if let Some(name) = pick.interpreter.as_deref() {
                    extensions.push(extension(
                        "interpreter",
                        name,
                        None,
                        "Who interpreted the pick, as the file wrote it.".to_string(),
                    ));
                } else if roles.interpreter.is_some() {
                    *absent.entry("interpreter").or_default() += 1;
                }
                if roles.observation.is_some() && pick.observation.is_none() {
                    *absent.entry("observation number").or_default() += 1;
                }
                if let Some(code) = pick.qualifier.as_deref() {
                    *qualified.entry(code.to_string()).or_default() += 1;
                    if let Some(label) = legend.label(code) {
                        extensions.push(extension(
                            "pickQualifierLabel",
                            label,
                            None,
                            format!("What the file's legend says `{code}` means."),
                        ));
                    }
                } else if roles.qualifier.is_some() {
                    *absent.entry(PICK_QUALITY.title).or_default() += 1;
                }

                let mut title = format!("{} - {wellbore_title}", pick.surface);
                if let Some(n) = pick.observation.filter(|n| *n != 1) {
                    title.push_str(&format!(" (observation {n})"));
                }
                // What the marker is: the wellbore, the surface, the
                // observation, the depth. A second identical row is a second
                // marker, counted - never the first one rewritten.
                let seed = format!(
                    "well-markers:marker:{}:{}:{:?}:{:?}",
                    wellbore_ref.uuid.to_ascii_lowercase(),
                    squash(&pick.surface),
                    pick.observation,
                    super::support::seed_mm(pick.md)
                );
                let nth = {
                    let held = seen.entry(seed.clone()).or_default();
                    *held += 1;
                    *held
                };
                let seed = if nth > 1 { format!("{seed}:{nth}") } else { seed };
                let uuid = cx.identity.uuid(&seed, rank)?;
                rank += 1;
                let marker = witsml::WellboreMarker {
                    uuid: uuid.clone(),
                    schema_version: "2.1".to_string(),
                    citation: citation(
                        &title,
                        format!(
                            "Written by energyml-rust (well-markers) from `{}`, {}.",
                            inputs.table.file, pick.place
                        ),
                    ),
                    md: eml::MeasuredDepth {
                        measured_depth: eml::LengthMeasureExt {
                            value: pick.md,
                            uom: roles.md.length.clone(),
                        },
                        datum: None,
                    },
                    tvd,
                    dip_angle: dip,
                    dip_direction,
                    observation_number: pick.observation,
                    marker_qualifier: pick.qualifier.clone(),
                    wellbore: Some(wellbore_ref.clone()),
                    extension_name_value: extensions,
                    ..Default::default()
                };
                markers.push(NewObject {
                    uuid,
                    qualified_type: "witsml21.WellboreMarker".to_string(),
                    role: "marker".to_string(),
                    title,
                    json: energyml_core::json::write_value(&marker),
                });
            }
        }
        objects.extend(markers);

        let marker_count = objects.iter().filter(|o| o.role == "marker").count();
        if marker_count == 0 {
            let mut why: Vec<String> = aside
                .0
                .iter()
                .map(|(why, places)| format!("{} x {why}", places.len()))
                .collect();
            why.extend(unwritten.iter().map(|d| format!("{} x {}", d.count, d.why)));
            return Err(Refusal::on(
                "table",
                format!(
                    "no marker could be written from `{}`: {}",
                    inputs.table.file,
                    if why.is_empty() {
                        "the table holds no row".to_string()
                    } else {
                        why.join("; ")
                    }
                ),
            ));
        }

        // -- what is said ----------------------------------------------------------
        says.push(Note {
            key: "written",
            detail: format!(
                "{marker_count} marker(s) from {} row(s) of {} well(s)",
                table.len(),
                groups.len() - refused_wells
            ),
        });
        if !found.is_empty() {
            says.push(Note {
                key: "well-found",
                detail: format!(
                    "{} well(s) found in the package: {}",
                    found.len(),
                    found.join("; ")
                ),
            });
        }
        if !created.is_empty() {
            says.push(Note {
                key: "well-created",
                detail: format!(
                    "{} well(s) not found in the package, made minimal (a WITSML Well and Wellbore with their name, no head, no datum): {}",
                    created.len(),
                    created.join("; ")
                ),
            });
        }
        if !roles.set_aside.is_empty() {
            says.push(Note {
                key: "columns-set-aside",
                detail: format!(
                    "{} column(s) of the file no role claims, left out: {}",
                    roles.set_aside.len(),
                    roles
                        .set_aside
                        .iter()
                        .map(|c| format!("`{c}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            });
        }
        if !roles.unfilled.is_empty() {
            says.push(Note {
                key: "optional-role-absent",
                detail: format!(
                    "the template declares no column for: {} - those values are absent from every marker",
                    roles.unfilled.join(", ")
                ),
            });
        }
        for (role, count) in &absent {
            says.push(Note {
                key: "value-absent",
                // Counted over the markers written: the rows set aside or refused
                // never reach this count, so the table's row count would overstate it.
                detail: format!(
                    "{count} of {marker_count} pick(s) state no {role}: the value is absent from their marker"
                ),
            });
        }
        if !qualified.is_empty() {
            let listed = qualified
                .iter()
                .map(|(code, count)| match legend.label(code) {
                    Some(label) => format!("`{code}` ({label}) x {count}"),
                    None => format!("`{code}` x {count}"),
                })
                .collect::<Vec<_>>()
                .join(", ");
            says.push(Note {
                key: "qualified",
                detail: format!(
                    "{} pick(s) carry a qualifier and are kept as markers, the qualifier in `MarkerQualifier`: {listed}",
                    qualified.values().sum::<usize>()
                ),
            });
        }
        if roles
            .numeric
            .iter()
            .any(|(role, _)| role.kind.uuid == "8f4fbd79-87c9-4232-8934-f663e2fbf538")
        {
            says.push(Note {
                key: "tvdss-sign-unsaid",
                detail: "the subsea vertical depth is kept as written in the extension `subseaVerticalDepth`, with its unit: its sign convention is not interpreted".to_string(),
            });
        }
        if dips > 0 {
            says.push(Note {
                key: "dip-reference-unsaid",
                detail: "the dip azimuth is written as `DipDirection` with no `DipDirectionRef`: the file does not say which north it is measured from".to_string(),
            });
        }
        says.push(Note {
            key: "md-datum-unsaid",
            detail: format!(
                "the measured depths are written in `{}` with no datum: the file does not say what they are counted from, and the wellbore's own is not read here",
                roles.md.uom
            ),
        });
        says.push(Note {
            key: "marker-kind-unsaid",
            detail:
                "`WellboreMarkerKind` is left out: the file does not say whether a surface is stratigraphic"
                    .to_string(),
        });
        says.push(Note {
            key: "interval-set-not-written",
            detail: "no RESQML WellboreIntervalSet is written: its boundaries need a geologic boundary kind (horizon or fault) the file does not state".to_string(),
        });
        for note in &template.notes {
            says.push(Note {
                key: "template",
                detail: note.clone(),
            });
        }

        let mut dropped = aside.into_dropped();
        dropped.extend(unwritten);

        let count = |title: &str, value: usize| Parameter::Double {
            title: title.to_string(),
            value: value as f64,
            uom: None,
        };
        let seed = format!(
            "well-markers:{}:{}",
            inputs.table.file,
            objects
                .iter()
                .map(|o| o.uuid.as_str())
                .collect::<Vec<_>>()
                .join(",")
        );
        Ok(Plan {
            media: Vec::new(),
            blocked: None,
            objects,
            datasets: Vec::new(),
            activity: ActivityDraft {
                recipe: "well-markers",
                title: format!("well-markers → {}", inputs.table.file),
                seed,
                parameters: vec![
                    count("markerCount", marker_count),
                    count("createdWellCount", created.len()),
                    count("qualifiedCount", qualified.values().sum()),
                ],
            },
            says,
            dropped,
            shapes: Vec::new(),
        })
    }
}
