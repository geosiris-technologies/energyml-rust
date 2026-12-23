//! `sketch-commit` - what was picked on the sections of a 3D seismic survey,
//! written as RESQML 2.2 objects: horizons as grids on the lattice of the
//! survey, faults and free lines as polylines, and for every pick how it was
//! made and by whom.
//!
//! The input is an interpretation sketch ([`crate::sketch`]), a neutral JSON
//! description. This module decides what may be written of it, and reports.
//!
//! # A fact nobody read nor declared is not written
//!
//! The domain and the unit of the values, the positions of the lattice: the
//! sketch says how each is known, and `sampled`, `assumed` or `unknown` refuse
//! the whole run by name ([`ASSUMED_FIELD`], [`SAMPLED_FIELD`]), whatever else
//! is right: a time written as a depth reads like a depth. The coordinate
//! system is `crs`, a system of the package, or `sourceEpsg`; the code of the
//! sketch is proposed only when it was read or declared, and a run with neither
//! is refused ([`UNDECLARED_FRAME`]).
//!
//! # A horizon
//!
//! - **A grid on the lattice of the survey**: a `Grid2dRepresentation` whose
//!   `Point3dZValueArray` states its quadrillage and stores the values
//!   (RESQML TRG 2.2 §3.20 p. 44), its surface role `pick` (*"Representation
//!   support for 3D points picked in 2D or 3D"*, §11.20 p. 289). Its nodes are
//!   the smallest part of the survey that holds every pick: the least box, at
//!   the greatest step of lines that passes by all of them. Sections picked
//!   every tenth line are a grid of every tenth line.
//! - **A node nobody picked has no value** (NaN), never zero and never a value
//!   between two picks: nothing is interpolated here.
//! - **One pick per trace.** A trace is on an inline and on a crossline, and may
//!   have been picked on both. Two values further apart than
//!   `crossingTolerance` are refused, each named with its sections; closer, the
//!   pick placed by hand wins over the one interpolated, and the plan counts
//!   them (`crossings-reconciled`).
//! - **The numbers of the lines are kept, and no survey is invented**: a grid
//!   has no field for them, and a `SeismicLatticeFeature` would be an object
//!   nobody asked for. They are extensions of the grid ([`NUMBERING`];
//!   `ExtensionNameValue`, common TRG 2.3 §2.21 p. 34, on any object, p. 54) and
//!   parameters of the activity. `surveyGrid` lays the horizons on the grid of a
//!   survey the package holds instead, as `seismic-horizon` does.
//! - **Its unit and its side are its name**: `<unit> TOP`, `<unit> BOTTOM`, the
//!   names `earth-model-from-stratigraphy` writes and looks for. A unit has no
//!   field for its limits (RESQML TRG 2.2 §6.47 p. 215). A limit picked once for
//!   two units is written as **two** horizons of one geometry: the day an
//!   erosion parts them, neither changes its identity.
//! - An erosion surface is not conformable below
//!   (`IsConformableBelow = false`, §6.32 p. 200).
//!
//! # A fault, a free line
//!
//! One `PolylineSetRepresentation`, one patch, a polyline per stick; its line
//! role is `interpretation line` (§11.8 p. 277). The sticks are turned top to
//! bottom and ordered along the fault, the order `fault-from-sticks` wants its
//! `lines` in. Isolated points are a `PointSetRepresentation` of the same
//! interpretation. A free line interprets its feature generically: nobody said
//! what it is.
//!
//! # How each pick was made
//!
//! A `DiscreteProperty` on the nodes of each representation, its values read in
//! one table (`Pick provenance`): by a person or by an assistant, clicked,
//! snapped, interpolated, carried, imported. The null value of a node without a
//! pick is stated (common TRG 2.3 §6.41 p. 127).
//!
//! # The same sketch is the same objects
//!
//! Every uuid is derived from the uuid of the sketch and the key of the thing
//! picked, so a second run **replaces** what the first one wrote. `asNew` names
//! another writing: the features and the interpretations stay the same, the
//! representations are new ones whose titles end with it.
//!
//! - An interpretation of the package this operation wrote before is kept, with
//!   whatever was added to it since: only its title, its domain and its
//!   conformity follow the sketch.
//! - A `<unit> TOP` somebody else wrote is taken, whatever its case; two of one
//!   title are refused.
//! - **An array is never written over another one**: its path carries a digest
//!   of its content. What a former run wrote stays in the data file, where
//!   nothing names it any more.
//! - What the sketch no longer holds is left in the package.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::Arc;

use serde_json::{Value, json};
use uuid::Uuid;

use energyml_analysis::seismic_lattice::{Axis, Lattice};
use energyml_domain::provenance::Parameter;
use energyml_eml_2_3 as eml;
use energyml_geometry::geometry::{Geometry, Patch, Topology};

use crate::declare::{
    CrsRef, Inputs, InterpretationRef, ObjectIn, Params, Shape, Suggestions, Title, TypeName,
};
use crate::operation::{
    About, ActivityDraft, Category, Context, Dataset, Dropped, Identity, Made, Need, NewObject, Note,
    Numbers, Operation, Output, Plan, Refusal, Slot,
};
use crate::pieces::{Known, Pieces, Source};
use crate::sketch::{self, By, Drawn, Horizon, How, Section, Sketch, Told};
use crate::table::{CODE, DESCRIPTION, Kind};

use super::fault_sticks::{along_fault, shifted, top_down};
use super::media::Document;
use super::pointset;
use super::polylines::{self, PolylinesInputs};
use super::seismic_horizon::{DomainChoice, check_named_axis, domain_word, frame_for, resolve_z};
use super::seismic_writer::{self, Designated, Domain, OnSurvey, Support};
use super::support::{self, Frame};
use super::wells_from_table::frame_outputs;
use super::written::{FrameParams, NamingParams, NewFeatureParams, RepresentedParams, Written};

/// The operation.
pub struct SketchCommit;

/// The key of the refusal of a fact that was assumed, or is not known.
pub const ASSUMED_FIELD: &str = "assumed-field";
/// The key of the refusal of a fact read on a sample of the file only.
pub const SAMPLED_FIELD: &str = "sampled-field";
/// The key of the refusal of a run that names no coordinate system.
pub const UNDECLARED_FRAME: &str = "undeclared-frame";
/// The key of the refusal of two values on one trace.
pub const TWO_VALUES: &str = "two-values-on-a-trace";

/// The names of the extensions that keep the numbers of the lines of a grid:
/// its node `(j, i)`, slowest axis first, is the trace of inline
/// `inlineFirst + j * inlineStep` and crossline
/// `crosslineFirst + i * crosslineStep`.
pub const NUMBERING: [&str; 4] = ["inlineFirst", "inlineStep", "crosslineFirst", "crosslineStep"];

/// The most nodes a horizon may have: 512 MiB of values.
const NODE_CEILING: usize = 64 << 20;

/// What a node nobody picked holds in the property of the provenance.
const NO_PICK: i64 = 0;

/// What `sketch-commit` is told.
#[derive(Debug, Params)]
pub struct SketchCommitParams {
    /// Where the coordinates are.
    #[param(flatten)]
    pub frame: FrameParams,
    /// the external file the arrays go into
    #[param(default = String::from("data.h5"))]
    pub data_file: String,
    /// how far apart two values picked on one trace may be, one on an inline and one on a crossline, in the unit of the vertical axis; further apart, the run is refused
    #[param(default = 0.0, optional, min = 0.0)]
    pub crossing_tolerance: f64,
    /// only with `surveyGrid`: the worst distance allowed between a node of a horizon and the node of the grid it is laid on, in the unit of the plane of the frame
    #[param(default = 0.001, optional, min = 0.0)]
    pub position_tolerance: f64,
    /// a word that names another writing of the same sketch: the representations are new ones, titled with it, beside those written before; left out, those are replaced
    pub as_new: Option<String>,
}

/// What `sketch-commit` takes.
#[derive(Debug, Inputs)]
pub struct SketchCommitInputs {
    /// the interpretation sketch, as JSON (`"format": "interpretation-sketch"`): the survey, how its facts are known, and what was picked, section by section
    pub sketch: Document,
    /// an existing survey, designated as an object: its 2D grid (a Grid2dRepresentation laid out as a point lattice). The horizons are laid on it, nothing of it is created. Refused when their nodes do not fall on its nodes
    #[input(types = "resqml22.Grid2dRepresentation")]
    pub survey_grid: Option<ObjectIn>,
    /// the features and the interpretations of the package: those a former run wrote are kept, and a horizon titled « `<unit>` TOP » or « `<unit>` BOTTOM », whatever its case, is taken
    #[input(
        types = "resqml22.BoundaryFeature, resqml22.HorizonInterpretation, resqml22.FaultInterpretation, resqml22.GenericFeatureInterpretation",
        every
    )]
    pub existing: Vec<ObjectIn>,
}

impl Operation for SketchCommit {
    type Params = SketchCommitParams;
    type Inputs = SketchCommitInputs;

    fn about(&self) -> About {
        About {
            name: "sketch-commit",
            describe: "the horizons, the faults and the free lines picked on the sections of a 3D seismic survey, from an interpretation sketch: a grid on the lattice of the survey per horizon, polylines per fault, and how each pick was made",
            category: Category::Create,
            makes: &[
                "resqml22.Grid2dRepresentation",
                "resqml22.PolylineSetRepresentation",
                "resqml22.PointSetRepresentation",
                "resqml22.BoundaryFeature",
                "resqml22.HorizonInterpretation",
                "resqml22.FaultInterpretation",
                "resqml22.GenericFeatureInterpretation",
                "resqml22.DiscreteProperty",
                "eml23.ColumnBasedTable",
            ],
            recipe: "sketch-commit",
            represents: None,
        }
    }

    /// The code the sketch states, when it was read or declared.
    fn suggest(&self, bag: &Pieces, slots: &mut Suggestions<'_>) {
        let found = bag.iter().find_map(|(_, source)| match source {
            Source::Document { bytes, .. } => sketch::read(bytes).ok(),
            _ => None,
        });
        if let Some(epsg) = found
            .and_then(|sketch| sketch.epsg)
            .filter(|epsg| epsg.source.is_settled())
        {
            slots.set("sourceEpsg", json!(epsg.code));
        }
    }

    fn plan(
        &self,
        inputs: SketchCommitInputs,
        params: SketchCommitParams,
        cx: &Context<'_>,
    ) -> Result<Plan, Refusal> {
        let file = &inputs.sketch.file;
        let sketch = sketch::read(&inputs.sketch.bytes)
            .map_err(|why| Refusal::on("sketch", format!("`{file}` is no interpretation sketch: {why}")))?;
        settled(
            "the domain and the unit of the vertical axis",
            sketch.vertical.source,
        )?;
        settled("the positions of the lattice", sketch.lattice.source)?;
        if !params.crossing_tolerance.is_finite() {
            return Err(Refusal::on("crossingTolerance", "the tolerance must be a number"));
        }
        if !(params.position_tolerance.is_finite() && params.position_tolerance > 0.0) {
            return Err(Refusal::on(
                "positionTolerance",
                "the tolerance must be above zero",
            ));
        }
        if sketch.horizons.is_empty() && sketch.faults.is_empty() && sketch.lines.is_empty() {
            return Err(Refusal::on("sketch", format!("`{file}` holds nothing picked")));
        }

        let mut says: Vec<Note> = Vec::new();
        let choice = match sketch.vertical.domain {
            sketch::Domain::Time => DomainChoice::Time,
            sketch::Domain::Depth => DomainChoice::Depth,
        };
        let (domain, unit) = resolve_z(
            Some(choice),
            Some(&sketch.vertical.uom),
            None,
            None,
            None,
            &mut says,
        )?;

        // The frame, once: every representation shares it.
        let known = cx.known();
        let mut rank = 0usize;
        let designated: Option<Designated> = inputs
            .survey_grid
            .as_ref()
            .map(|one| seismic_writer::designated_grid(one, params.position_tolerance))
            .transpose()?;
        let frame = match &designated {
            Some(target) => {
                let frame = seismic_writer::reused_frame(
                    &target.grid.title,
                    &target.crs,
                    &params.frame,
                    &known,
                    &mut says,
                )?;
                check_named_axis(&known, &frame.crs, domain, &unit, &mut says)?;
                frame
            }
            None if params.frame.crs.is_none() && params.frame.source_epsg.is_none() => {
                return Err(Refusal::about(
                    UNDECLARED_FRAME,
                    "sourceEpsg",
                    "nothing says which system the positions are in: the sketch states no code that was read or declared - give `sourceEpsg`, or name a `crs` of the package",
                ));
            }
            None => frame_for(&params.frame, domain, &unit, &known, cx, &mut rank, &mut says)?,
        };
        same_system(&sketch, &params.frame, &frame, &known)?;

        let mut write = Writing {
            sketch: &sketch,
            params: &params,
            as_new: params
                .as_new
                .as_deref()
                .map(str::trim)
                .filter(|word| !word.is_empty()),
            frame: &frame,
            domain,
            existing: &inputs.existing,
            designated: designated.as_ref(),
            objects: frame.objects.clone(),
            datasets: Vec::new(),
            shapes: Vec::new(),
            says,
            dropped: Vec::new(),
            rank,
            table: None,
            tally: Tally::default(),
        };
        for horizon in &sketch.horizons {
            cx.stop_if_cancelled()?;
            write.horizon(horizon, cx)?;
        }
        for fault in &sketch.faults {
            cx.stop_if_cancelled()?;
            write.drawn(fault, Drawing::Fault, cx)?;
        }
        for line in &sketch.lines {
            cx.stop_if_cancelled()?;
            write.drawn(line, Drawing::Line, cx)?;
        }

        let seed = format!("sketch:{}{}", sketch.uuid, write.suffix());
        let Writing {
            objects,
            datasets,
            shapes,
            mut says,
            dropped,
            tally,
            ..
        } = write;
        says.extend(frame.says.iter().cloned());
        let mut parameters = frame.parameters.clone();
        if let Some(target) = &designated {
            parameters.push(Parameter::Object {
                title: "input".to_string(),
                reference: target.grid.dor(),
            });
        }
        parameters.extend(tally.parameters(&sketch, &unit, domain));
        Ok(Plan {
            media: Vec::new(),
            blocked: frame.blocked.clone(),
            objects,
            datasets,
            shapes,
            activity: ActivityDraft {
                recipe: "sketch-commit",
                title: format!(
                    "sketch-commit → {} horizon(s), {} fault(s)",
                    tally.horizons, tally.faults
                ),
                seed,
                parameters,
            },
            says,
            dropped,
        })
    }

    fn reports(&self) -> Vec<Slot> {
        let count = |name: &'static str, about: &'static str| {
            Slot::optional(
                name,
                Need::Integer {
                    least: None,
                    most: None,
                },
                about,
            )
        };
        let text = |name: &'static str, about: &'static str| Slot::optional(name, Need::Text, about);
        support::frame_reports(vec![
            text(
                "sketchUuid",
                "the identity of the sketch, which the uuids are derived from",
            ),
            text("dataset", "the file the sketch was picked on"),
            text("zUom", "the unit of the values"),
            text("domain", "time or depth"),
            count("inlineFirst", "the first inline of the survey"),
            count("inlineStep", "from one inline of the survey to the next"),
            count("inlineCount", "the inlines of the survey"),
            count("crosslineFirst", "the first crossline of the survey"),
            count("crosslineStep", "from one crossline of the survey to the next"),
            count("crosslineCount", "the crosslines of the survey"),
            count(
                "horizonCount",
                "horizons written, two for a limit picked once for two units",
            ),
            count("faultCount", "faults written"),
            count("lineCount", "free lines written"),
            count(
                "stickCount",
                "polylines written, of the faults and of the free lines",
            ),
            count(
                "nodeCount",
                "nodes of the horizons, those without a value included",
            ),
            count("holes", "nodes of the horizons nobody picked, written as NaN"),
            count("clickedCount", "picks placed by hand"),
            count(
                "snappedCount",
                "picks placed by hand, then brought to an event of the amplitudes",
            ),
            count("interpolatedCount", "picks between two others"),
            count("carriedCount", "picks carried from another section"),
            count("importedCount", "picks read from another program's file"),
            count("otherCount", "picks made in a way the sketch could not say"),
            count(
                "assistantCount",
                "of all of them, picks an assistant made and a person accepted",
            ),
            count(
                "reconciledCount",
                "traces picked twice with two values, within `crossingTolerance`",
            ),
        ])
    }

    fn gives(&self) -> Vec<Output> {
        let several = |role: &'static str, types: &'static [&'static str], describe: &'static str| Output {
            role,
            types,
            least: 0,
            most: None,
            describe,
        };
        let mut out = vec![
            several(
                "feature",
                &["resqml22.BoundaryFeature"],
                "the feature of a horizon, a fault or a free line - none when the package holds it as it is",
            ),
            several(
                "interpretation",
                &[
                    "resqml22.HorizonInterpretation",
                    "resqml22.FaultInterpretation",
                    "resqml22.GenericFeatureInterpretation",
                ],
                "its interpretation, with its domain - none when the package holds it as it is",
            ),
            several(
                "representation",
                &["resqml22.Grid2dRepresentation"],
                "a horizon: a grid on the lattice of the survey, without a value where nobody picked",
            ),
            several(
                "sticks",
                &["resqml22.PolylineSetRepresentation"],
                "the lines of a fault or of a free line, top to bottom, ordered along it",
            ),
            several(
                "points",
                &["resqml22.PointSetRepresentation"],
                "the isolated points of a fault or of a free line",
            ),
            several(
                "provenance",
                &["resqml22.DiscreteProperty"],
                "how each pick of a representation was made, and by whom",
            ),
            Output {
                role: "category-lookup",
                types: &["eml23.ColumnBasedTable"],
                least: 0,
                most: Some(1),
                describe: "the table the values of `provenance` are read in, the same for every sketch",
            },
        ];
        out.extend(frame_outputs(false));
        out
    }
}

/// Refuses a fact that is neither read nor declared.
fn settled(what: &str, told: Told) -> Result<(), Refusal> {
    if told.is_settled() {
        return Ok(());
    }
    let (key, how) = match told {
        Told::Sampled => (
            SAMPLED_FIELD,
            "were read on a sample of the file only: read the whole file, or declare them",
        ),
        _ => (
            ASSUMED_FIELD,
            "were neither read in the file nor declared by a person: declare them",
        ),
    };
    Err(Refusal::about(
        key,
        "sketch",
        format!(
            "{what} ({}) {how} - nothing is written on a fact nobody stated",
            told.word()
        ),
    ))
}

/// Refuses a system that is not the one the sketch states.
fn same_system(sketch: &Sketch, given: &FrameParams, frame: &Frame, known: &[&Known]) -> Result<(), Refusal> {
    let Some(stated) = sketch.epsg.filter(|epsg| epsg.source.is_settled()) else {
        return Ok(());
    };
    let uuid = frame.crs["Uuid"].as_str().unwrap_or_default();
    let (slot, code) = match given.source_epsg {
        Some(code) => ("sourceEpsg", Some(code.0)),
        None => (
            "crs",
            known
                .iter()
                .filter(|one| {
                    [&one.crs, &one.reference]
                        .into_iter()
                        .flatten()
                        .any(|r| r.uuid.eq_ignore_ascii_case(uuid))
                })
                .find_map(|one| {
                    one.placement
                        .as_ref()
                        .and_then(|placement| placement.projected.epsg())
                        .and_then(|code| i64::try_from(code).ok())
                        .or(one.crs_epsg)
                }),
        ),
    };
    match code {
        Some(code) if code != stated.code => Err(Refusal::on(
            slot,
            format!(
                "the sketch says its positions are in EPSG:{} ({}), and `{slot}` is over EPSG:{code}: a lattice is not reprojected, and one of the two is wrong",
                stated.code,
                stated.source.word()
            ),
        )),
        _ => Ok(()),
    }
}

/// What a drawing is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drawing {
    Fault,
    Line,
}

/// What was written, counted for the activity.
#[derive(Default)]
struct Tally {
    horizons: usize,
    faults: usize,
    lines: usize,
    sticks: usize,
    nodes: usize,
    holes: usize,
    ways: [usize; How::ALL.len()],
    assistant: usize,
    reconciled: usize,
}

/// The place of a way of picking in [`How::ALL`].
fn place_of(how: How) -> usize {
    How::ALL.iter().position(|one| *one == how).unwrap_or(0)
}

impl Tally {
    fn pick(&mut self, how: How, by: By) {
        self.ways[place_of(how)] += 1;
        self.assistant += usize::from(by == By::Assistant);
    }

    fn parameters(&self, sketch: &Sketch, unit: &str, domain: Domain) -> Vec<Parameter> {
        let text = |title: &str, value: String| Parameter::Text {
            title: title.to_string(),
            value,
        };
        let whole = |title: &str, value: i64| Parameter::Integer {
            title: title.to_string(),
            value,
        };
        let (inline, crossline) = (sketch.lattice.inline, sketch.lattice.crossline);
        let mut out = vec![
            text("sketchUuid", sketch.uuid.clone()),
            text("zUom", unit.to_string()),
            text("domain", domain_word(domain).to_string()),
            whole("inlineFirst", inline.first),
            whole("inlineStep", inline.step),
            whole("inlineCount", i64::from(inline.count)),
            whole("crosslineFirst", crossline.first),
            whole("crosslineStep", crossline.step),
            whole("crosslineCount", i64::from(crossline.count)),
        ];
        if let Some(dataset) = &sketch.dataset {
            let length = dataset
                .bytes
                .map(|bytes| format!(" ({bytes} bytes)"))
                .unwrap_or_default();
            out.push(text("dataset", format!("{}{length}", dataset.name)));
        }
        let counts = [
            ("horizonCount", self.horizons),
            ("faultCount", self.faults),
            ("lineCount", self.lines),
            ("stickCount", self.sticks),
            ("nodeCount", self.nodes),
            ("holes", self.holes),
            ("clickedCount", self.ways[place_of(How::Clicked)]),
            ("snappedCount", self.ways[place_of(How::Snapped)]),
            ("interpolatedCount", self.ways[place_of(How::Interpolated)]),
            ("carriedCount", self.ways[place_of(How::Carried)]),
            ("importedCount", self.ways[place_of(How::Imported)]),
            ("otherCount", self.ways[place_of(How::Other)]),
            ("assistantCount", self.assistant),
            ("reconciledCount", self.reconciled),
        ];
        out.extend(counts.map(|(title, value)| whole(title, value as i64)));
        out
    }
}

/// The key a way of picking and a hand have in the table. Never [`NO_PICK`].
fn code_of(how: How, by: By) -> i64 {
    let way = place_of(how) as i64 + 1;
    match by {
        By::Person => way,
        By::Assistant => 10 + way,
    }
}

/// One value on one trace.
#[derive(Clone, Copy)]
struct Node {
    z: f64,
    how: How,
    by: By,
    section: Section,
}

impl Node {
    /// Which of two picks of one trace is kept: the one a hand placed, then the
    /// one brought from elsewhere, then the one between two others; of two
    /// alike, the inline's.
    fn order(&self) -> (u8, Section) {
        let rank = match self.how {
            How::Clicked | How::Snapped => 0,
            How::Carried | How::Imported => 1,
            How::Interpolated | How::Other => 2,
        };
        (rank, self.section)
    }
}

/// The least part of an axis that passes by every rank: its first rank, its
/// step in lines of the survey, its count. One rank alone gets the line beside
/// it: a grid has two lines at least. `None` on an axis of one line.
fn least_axis(ranks: &[i64], count: u32) -> Option<(i64, i64, usize)> {
    fn gcd(a: i64, b: i64) -> i64 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let (first, last) = (*ranks.iter().min()?, *ranks.iter().max()?);
    if first < last {
        let step = ranks.iter().fold(0, |step, rank| gcd(rank - first, step));
        return Some((first, step, ((last - first) / step) as usize + 1));
    }
    match count {
        0 | 1 => None,
        _ if first + 1 < i64::from(count) => Some((first, 1, 2)),
        _ => Some((first - 1, 1, 2)),
    }
}

/// The picks of a horizon, by the ranks of their traces: inline, crossline.
type Nodes = BTreeMap<[i64; 2], Node>;

/// A plan being written.
struct Writing<'a> {
    sketch: &'a Sketch,
    params: &'a SketchCommitParams,
    as_new: Option<&'a str>,
    frame: &'a Frame,
    domain: Domain,
    existing: &'a [ObjectIn],
    designated: Option<&'a Designated>,
    objects: Vec<NewObject>,
    datasets: Vec<Dataset>,
    shapes: Vec<Made>,
    says: Vec<Note>,
    dropped: Vec<Dropped>,
    rank: usize,
    /// The reference to the table of the provenance, once written.
    table: Option<Value>,
    tally: Tally,
}

impl Writing<'_> {
    fn note(&mut self, key: &'static str, detail: String) {
        self.says.push(Note { key, detail });
    }

    /// The seed of the identity of a thing picked.
    fn base(&self, key: &str) -> String {
        format!("sketch:{}:{key}", self.sketch.uuid)
    }

    /// The end of the seeds of another writing of the same sketch.
    fn suffix(&self) -> String {
        self.as_new.map(|word| format!(":{word}")).unwrap_or_default()
    }

    /// The title of a representation.
    fn titled(&self, title: &str) -> String {
        match self.as_new {
            Some(word) => format!("{title} ({word})"),
            None => title.to_string(),
        }
    }

    // -- horizons ----------------------------------------------------------

    fn horizon(&mut self, horizon: &Horizon, cx: &Context<'_>) -> Result<(), Refusal> {
        let nodes = self.nodes(horizon)?;
        if nodes.is_empty() {
            self.dropped.push(Dropped {
                count: 1,
                why: format!("horizon without a pick (`{}`)", horizon.title),
            });
            return Ok(());
        }
        let (lattice, codes) = self.lattice(horizon, &nodes)?;
        let written = horizon.written();
        if written.len() > 1 {
            let titles: Vec<String> = written.iter().map(|(_, title)| format!("`{title}`")).collect();
            self.note(
                "limit-written-twice",
                format!(
                    "`{}` is one limit picked for {} units: it is written as {}, of the same geometry",
                    horizon.title,
                    written.len(),
                    titles.join(" and ")
                ),
            );
        }
        if !lattice.is_orthogonal() && !self.says.iter().any(|note| note.key == "lattice-not-orthogonal") {
            self.note(
                "lattice-not-orthogonal",
                format!(
                    "the inline and crossline axes are not orthogonal (cosine {:.6}): `AllDimensionsAreOrthogonal` is not written",
                    lattice.cosine
                ),
            );
        }
        for (key, title) in written {
            let base = self.base(&key);
            let interpretation = self.interpretation(
                &Interpreted {
                    title: &title,
                    base: &base,
                    kind: "resqml22.HorizonInterpretation",
                    by_title: !horizon.roles.is_empty(),
                    erosion: horizon.erosion,
                },
                cx,
            )?;
            let title = self.titled(&title);
            let seed = format!("{base}{}", self.suffix());
            // On the grid of a survey of the package, when one is designated.
            let designated = self.designated;
            let on = match designated {
                Some(target) => Some(OnSurvey {
                    survey: &target.lattice,
                    at: seismic_writer::laid_on_grid(
                        target,
                        &lattice,
                        &format!("the horizon `{title}`"),
                        self.params.position_tolerance,
                    )?,
                }),
                None => None,
            };
            let grid = designated.map(|target| target.grid.dor());
            let placed = match &grid {
                Some(grid) => Support::Laid {
                    grid,
                    on: on.as_ref(),
                },
                None => Support::Own,
            };
            let made = seismic_writer::horizon_on(
                &title,
                &lattice,
                placed,
                &self.frame.crs,
                Some(&interpretation),
                self.domain,
                &self.params.data_file,
                &seed,
                cx,
                &mut self.rank,
            )?;
            for note in made.says.into_iter().filter(|note| note.key == "holes") {
                self.note("holes", format!("`{title}`: {}", note.detail));
            }
            // The interpretation is named, so the grid is the one object made.
            for (mut object, mut dataset) in made.objects.into_iter().zip(made.datasets) {
                object.json["ExtensionNameValue"] = numbering(&lattice);
                by_content(&mut object, &mut dataset);
                self.keep(object, dataset, &seed, &codes, cx)?;
            }
            self.shape(made.shape);
            self.tally.horizons += 1;
            self.tally.nodes += codes.len();
            self.tally.holes += lattice.holes;
        }
        for node in nodes.values() {
            self.tally.pick(node.how, node.by);
        }
        Ok(())
    }

    /// One pick per trace.
    fn nodes(&mut self, horizon: &Horizon) -> Result<Nodes, Refusal> {
        let sketch = self.sketch;
        let tolerance = self.params.crossing_tolerance;
        let mut nodes = Nodes::new();
        let mut apart: Vec<String> = Vec::new();
        let (mut twice, mut worst) = (0usize, 0.0_f64);
        for run in &horizon.runs {
            for ((along, z), letter) in run.along.iter().zip(&run.z).zip(run.how.chars()) {
                let at = sketch.node(run.section, *along).ok_or_else(|| {
                    Refusal::on(
                        "sketch",
                        format!(
                            "`{}` is picked on {} at {along}, which is no trace of the survey",
                            horizon.title, run.section
                        ),
                    )
                })?;
                let node = Node {
                    z: *z,
                    how: How::of(letter).unwrap_or(How::Other),
                    by: run.by,
                    section: run.section,
                };
                let mut held = match nodes.entry(at) {
                    Entry::Vacant(place) => {
                        place.insert(node);
                        continue;
                    }
                    Entry::Occupied(held) => held,
                };
                let before = *held.get();
                let gap = (before.z - node.z).abs();
                if gap > tolerance || (gap > 0.0 && before.section == node.section) {
                    apart.push(format!(
                        "{} at {along}: {} there, {} on {} ({gap:.3} apart)",
                        run.section, node.z, before.z, before.section
                    ));
                    continue;
                }
                if gap > 0.0 {
                    twice += 1;
                    worst = worst.max(gap);
                }
                if node.order() < before.order() {
                    held.insert(node);
                }
            }
        }
        if !apart.is_empty() {
            let shown = apart.iter().take(5).cloned().collect::<Vec<_>>().join("; ");
            return Err(Refusal::about(
                TWO_VALUES,
                "sketch",
                format!(
                    "`{}` has two values on {} trace(s), further apart than `crossingTolerance` ({tolerance}): {shown}{} - which one is right is not for this operation to choose",
                    horizon.title,
                    apart.len(),
                    if apart.len() > 5 { "; ..." } else { "" }
                ),
            ));
        }
        if twice > 0 {
            self.tally.reconciled += twice;
            self.note(
                "crossings-reconciled",
                format!(
                    "`{}` has two values on {twice} trace(s), picked on an inline and on a crossline, {worst:.3} apart at worst: the pick placed by hand is kept over the one interpolated, and the inline's of two alike",
                    horizon.title
                ),
            );
        }
        Ok(nodes)
    }

    /// The grid that holds every pick of a horizon, and the provenance of each
    /// of its nodes.
    fn lattice(&mut self, horizon: &Horizon, nodes: &Nodes) -> Result<(Lattice, Vec<i64>), Refusal> {
        let survey = &self.sketch.lattice;
        let axis = |which: usize, of: &sketch::Axis, name: &str| {
            let mut ranks: Vec<i64> = nodes.keys().map(|at| at[which]).collect();
            ranks.sort_unstable();
            ranks.dedup();
            let alone = ranks.len() == 1;
            least_axis(&ranks, of.count)
                .map(|found| (found, alone))
                .ok_or_else(|| {
                    Refusal::on(
                        "sketch",
                        format!("the survey has one {name}: a horizon is a grid of two at least"),
                    )
                })
        };
        let ((j0, jstep, nj), one_inline) = axis(0, &survey.inline, "inline")?;
        let ((i0, istep, ni), one_crossline) = axis(1, &survey.crossline, "crossline")?;
        let count = nj.saturating_mul(ni);
        if count > NODE_CEILING {
            return Err(Refusal::on(
                "sketch",
                format!(
                    "`{}` spans {nj} inlines by {ni} crosslines: {count} nodes, and at most {NODE_CEILING} are written",
                    horizon.title
                ),
            ));
        }
        if one_inline || one_crossline {
            self.note(
                "one-section",
                format!(
                    "`{}` is picked on one section: a grid has two lines at least, so its grid has the line beside it too, without a value",
                    horizon.title
                ),
            );
        }
        let mut z = vec![f64::NAN; count];
        let mut codes = vec![NO_PICK; count];
        for ([j, i], node) in nodes {
            let at = ((j - j0) / jstep) as usize * ni + ((i - i0) / istep) as usize;
            z[at] = node.z;
            codes[at] = code_of(node.how, node.by);
        }
        let times = |v: [f64; 2], by: i64| [v[0] * by as f64, v[1] * by as f64];
        let (a, b) = (
            times(survey.inline_step, jstep),
            times(survey.crossline_step, istep),
        );
        let part = |of: &sketch::Axis, first: i64, by: i64, count: usize| Axis {
            first: of.first + first * of.step,
            increment: of.step * by,
            count,
        };
        Ok((
            Lattice {
                inline: part(&survey.inline, j0, jstep, nj),
                crossline: part(&survey.crossline, i0, istep, ni),
                origin: survey.position(j0 as f64, i0 as f64),
                inline_step: a,
                crossline_step: b,
                cosine: (a[0] * b[0] + a[1] * b[1]) / (a[0].hypot(a[1]) * b[0].hypot(b[1])),
                max_residual: 0.0,
                holes: count - nodes.len(),
                valueless: 0,
                z,
            },
            codes,
        ))
    }

    // -- faults and free lines ---------------------------------------------

    fn drawn(&mut self, drawn: &Drawn, kind: Drawing, cx: &Context<'_>) -> Result<(), Refusal> {
        let sketch = self.sketch;
        let place = |stick: &sketch::Stick| {
            sketch
                .placed(stick)
                .map_err(|why| Refusal::on("sketch", format!("`{}`: {why}", drawn.title)))
        };
        // The points of each line, how they were placed and by whom.
        let mut lines: Vec<(Vec<[f64; 3]>, How, By)> = Vec::new();
        for stick in &drawn.sticks {
            lines.push((place(stick)?, How::Clicked, stick.by));
        }
        for stick in &drawn.world_sticks {
            lines.push((stick.points.clone(), How::Imported, stick.by));
        }
        let mut points: Vec<[f64; 3]> = Vec::new();
        let mut point_codes: Vec<i64> = Vec::new();
        for cloud in &drawn.points {
            for point in place(cloud)? {
                points.push(point);
                point_codes.push(code_of(How::Clicked, cloud.by));
                self.tally.pick(How::Clicked, cloud.by);
            }
        }
        let read = lines.len();
        lines.retain(|(line, _, _)| line.iter().any(|point| *point != line[0]));
        if lines.len() < read {
            self.dropped.push(Dropped {
                count: read - lines.len(),
                why: format!(
                    "lines of one point, or whose points are at one place (`{}`)",
                    drawn.title
                ),
            });
        }
        if lines.is_empty() && points.is_empty() {
            self.dropped.push(Dropped {
                count: 1,
                why: format!("nothing left to write of it (`{}`)", drawn.title),
            });
            return Ok(());
        }

        let title = drawn.title.trim().to_string();
        let base = self.base(&drawn.key);
        let interpretation = self.interpretation(
            &Interpreted {
                title: &title,
                base: &base,
                kind: match kind {
                    Drawing::Fault => "resqml22.FaultInterpretation",
                    Drawing::Line => "resqml22.GenericFeatureInterpretation",
                },
                by_title: false,
                erosion: false,
            },
            cx,
        )?;
        let seed = format!("{base}{}", self.suffix());
        if !lines.is_empty() {
            for (line, _, _) in &mut lines {
                top_down(line);
            }
            let shapes: Vec<Vec<[f64; 3]>> = lines.iter().map(|(line, _, _)| line.clone()).collect();
            let order = along_fault(&shapes);
            let mut points = Vec::new();
            let mut runs: Vec<u32> = Vec::new();
            let mut codes = Vec::new();
            for (line, how, by) in order.into_iter().map(|at| &lines[at]) {
                runs.push(line.len() as u32);
                for point in line {
                    points.push(*point);
                    codes.push(code_of(*how, *by));
                    self.tally.pick(*how, *by);
                }
            }
            self.tally.sticks += runs.len();
            let shape = Shape {
                name: title.clone(),
                geometry: Arc::new(Geometry {
                    kind: "sticks",
                    patches: vec![Patch {
                        index: 0,
                        node_offset: 0,
                        points,
                        closed: vec![false; runs.len()],
                        topology: Topology::Polylines(runs),
                    }],
                }),
                closed: None,
                known: None,
            };
            // The shared writer counts its uuids from zero.
            let identity = shifted(cx.identity, self.rank);
            let sub = polylines::write(
                &PolylinesInputs {
                    shape: vec![shape],
                    features: None,
                },
                &self.written(&format!("{title} - sticks"), &interpretation),
                Some(false),
                &format!("{seed}:sticks"),
                &under(cx, &identity),
            )?;
            self.take(sub, "sticks", &seed, &codes, cx)?;
        }
        if !points.is_empty() {
            let identity = shifted(cx.identity, self.rank);
            let sub = pointset::write(
                &title,
                points,
                &self.written(&format!("{title} - points"), &interpretation),
                &format!("{seed}:points"),
                &under(cx, &identity),
            )?;
            self.take(sub, "points", &seed, &point_codes, cx)?;
        }
        match kind {
            Drawing::Fault => self.tally.faults += 1,
            Drawing::Line => self.tally.lines += 1,
        }
        Ok(())
    }

    /// What a shared writer is told: the frame of the plan, and what is represented.
    fn written(&self, title: &str, interpretation: &Value) -> Written {
        Written {
            frame: FrameParams {
                crs: Some(CrsRef(self.frame.crs.clone())),
                source_epsg: None,
                project: None,
                vertical: None,
            },
            represented: RepresentedParams {
                interpretation: Some(InterpretationRef(interpretation.clone())),
            },
            naming: NamingParams {
                title: Some(Title(self.titled(title))),
                data_file: self.params.data_file.clone(),
            },
            new_feature: NewFeatureParams {
                feature_type: None,
                interpretation_type: TypeName("resqml22.GenericFeatureInterpretation".to_string()),
                feature_kind: None,
            },
        }
    }

    /// Takes the one representation a shared writer made, under `role`.
    fn take(
        &mut self,
        sub: Plan,
        role: &str,
        seed: &str,
        codes: &[i64],
        cx: &Context<'_>,
    ) -> Result<(), Refusal> {
        for (mut object, mut dataset) in sub.objects.into_iter().zip(sub.datasets) {
            self.rank += 1;
            if role == "sticks" {
                object.json["LineRole"] = json!("interpretation line");
            }
            object.role = role.to_string();
            by_content(&mut object, &mut dataset);
            self.keep(object, dataset, &format!("{seed}:{role}"), codes, cx)?;
        }
        for shape in sub.shapes {
            self.shape(shape);
        }
        Ok(())
    }

    /// Adds a representation, its array, and the provenance of its nodes.
    fn keep(
        &mut self,
        object: NewObject,
        dataset: Dataset,
        seed: &str,
        codes: &[i64],
        cx: &Context<'_>,
    ) -> Result<(), Refusal> {
        let supporting = reference(&object);
        self.objects.push(object);
        self.datasets.push(dataset);
        self.provenance(&supporting, seed, codes, cx)
    }

    fn shape(&mut self, mut shape: Made) {
        // Each writer calls its root `0`, and an id is unique in a plan.
        shape.id = self.shapes.len().to_string();
        self.shapes.push(shape);
    }

    // -- features and interpretations --------------------------------------

    /// The interpretation of a thing picked: the one a former run wrote, the
    /// one of the package that has its title, or a new one with its feature.
    fn interpretation(&mut self, wanted: &Interpreted<'_>, cx: &Context<'_>) -> Result<Value, Refusal> {
        let Interpreted {
            title,
            base,
            kind,
            by_title,
            erosion,
        } = *wanted;
        const FEATURE: &str = "resqml22.BoundaryFeature";
        let feature_uuid = support::next_uuid(cx.identity, &format!("{base}:feature"), &mut self.rank)?;
        let uuid = support::next_uuid(cx.identity, &format!("{base}:interpretation"), &mut self.rank)?;
        let held = self.held(kind, &uuid);
        let mut feature = None;
        if held.is_none() && by_title {
            if let Some(taken) = self.of_title(kind, title)? {
                self.note(
                    "interpretation-taken",
                    format!("the package holds an interpretation titled `{title}`: the horizon represents it, and it is not modified"),
                );
                return Ok(taken);
            }
            feature = self.of_title(FEATURE, title)?;
        }
        let citation = support::citation(cx.when, title);
        let feature = match feature {
            Some(taken) => taken,
            None => {
                let held = self.held(FEATURE, &feature_uuid);
                let fresh = json!({
                    "$type": FEATURE,
                    "uuid": feature_uuid,
                    "schemaVersion": "2.2",
                    "Citation": citation,
                    "IsWellKnown": false,
                });
                self.put(held, fresh, &[], "feature", title)
            }
        };
        let mut fields = vec![("Domain", json!(domain_word(self.domain)))];
        if erosion {
            fields.push(("IsConformableBelow", json!(false)));
        }
        let fresh = json!({
            "$type": kind,
            "uuid": uuid,
            "schemaVersion": "2.2",
            "Citation": citation,
            "InterpretedFeature": feature,
        });
        Ok(self.put(held, fresh, &fields, "interpretation", title))
    }

    /// Writes an object of the sketch, or what changed of the one the package
    /// holds; nothing when that one says all of it already.
    fn put(
        &mut self,
        held: Option<Value>,
        fresh: Value,
        fields: &[(&str, Value)],
        role: &str,
        title: &str,
    ) -> Value {
        let word = |name: &str| fresh[name].as_str().unwrap_or_default().to_string();
        let (uuid, kind) = (word("uuid"), word("$type"));
        let mut json = held.clone().unwrap_or(fresh);
        json["Citation"]["Title"] = json!(title);
        for (name, value) in fields {
            json[*name] = value.clone();
        }
        let object = NewObject {
            uuid,
            qualified_type: kind,
            role: role.to_string(),
            title: title.to_string(),
            json,
        };
        let dor = reference(&object);
        if held.as_ref() != Some(&object.json) {
            self.objects.push(object);
        }
        dor
    }

    /// The object of the package under an identity, whole.
    fn held(&self, kind: &str, uuid: &str) -> Option<Value> {
        self.existing
            .iter()
            .filter(|one| {
                one.known
                    .reference
                    .as_ref()
                    .is_some_and(|r| r.qualified_type == kind && r.uuid.eq_ignore_ascii_case(uuid))
            })
            .find_map(|one| one.known.json.clone())
    }

    /// The one object of the package that has a title, whatever its case.
    fn of_title(&self, kind: &str, title: &str) -> Result<Option<Value>, Refusal> {
        let wanted = title.to_lowercase();
        let found: Vec<_> = self
            .existing
            .iter()
            .filter_map(|one| one.known.reference.as_ref())
            .filter(|r| r.qualified_type == kind && r.title.trim().to_lowercase() == wanted)
            .collect();
        match found.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(one.dor())),
            many => Err(Refusal::on(
                "existing",
                format!(
                    "{} objects of the package are titled `{title}` (compared without case): {} - which one this horizon is is not said; retitle one",
                    many.len(),
                    many.iter().map(|one| one.uri()).collect::<Vec<_>>().join(", ")
                ),
            )),
        }
    }

    // -- how each pick was made --------------------------------------------

    fn provenance(
        &mut self,
        supporting: &Value,
        seed: &str,
        codes: &[i64],
        cx: &Context<'_>,
    ) -> Result<(), Refusal> {
        let table = match &self.table {
            Some(table) => table.clone(),
            None => {
                let table = lookup(cx, &mut self.rank)?;
                let dor = reference(&table);
                self.objects.push(table);
                self.table = Some(dor.clone());
                dor
            }
        };
        let title = format!(
            "{} - provenance",
            supporting["Title"].as_str().unwrap_or_default()
        );
        let uuid = support::next_uuid(cx.identity, &format!("{seed}:provenance"), &mut self.rank)?;
        let path = format!("/resqml22/{uuid}/values");
        let dimensions = vec![codes.len() as i64];
        let json = json!({
            "$type": "resqml22.DiscreteProperty",
            "uuid": uuid,
            "schemaVersion": "2.2",
            "Citation": support::citation(cx.when, &title),
            "IndexableElement": "nodes",
            "ValueCountPerIndexableElement": [1],
            "PropertyKind": kind_reference(&CODE),
            "SupportingRepresentation": supporting,
            "CategoryLookup": table,
            "ValuesForPatch": [{
                "$type": "eml23.IntegerExternalArray",
                "ArrayIntegerType": "arrayOfInt64LE",
                "NullValue": NO_PICK,
                "CountPerValue": 1,
                "Values": support::external(&self.params.data_file, &path, &dimensions),
            }],
        });
        let mut object = NewObject {
            uuid,
            qualified_type: "resqml22.DiscreteProperty".to_string(),
            role: "provenance".to_string(),
            title,
            json,
        };
        let mut dataset = Dataset {
            file: self.params.data_file.clone(),
            path,
            dimensions,
            values: Numbers::I64(codes.to_vec()),
        };
        by_content(&mut object, &mut dataset);
        self.objects.push(object);
        self.datasets.push(dataset);
        Ok(())
    }
}

/// What an interpretation is wanted for.
struct Interpreted<'a> {
    title: &'a str,
    /// The seed of its identity.
    base: &'a str,
    /// Its qualified type.
    kind: &'a str,
    /// One of the package under this title is taken.
    by_title: bool,
    erosion: bool,
}

/// A context under another list of identities.
fn under<'c>(cx: &Context<'c>, identity: &'c Identity) -> Context<'c> {
    Context {
        identity,
        when: cx.when,
        purpose: cx.purpose,
        feedback: cx.feedback,
        bag: cx.bag,
    }
}

fn reference(object: &NewObject) -> Value {
    json!({
        "$type": "eml23.DataObjectReference",
        "Uuid": object.uuid,
        "QualifiedType": object.qualified_type,
        "Title": object.title,
    })
}

fn kind_reference(kind: &Kind) -> Value {
    json!({
        "$type": "eml23.DataObjectReference",
        "Uuid": kind.uuid,
        "QualifiedType": "eml23.PropertyKind",
        "Title": kind.title,
    })
}

/// The table the values of the provenance are read in: a key column, and a
/// word per hand and per way of picking. It depends on no sketch.
fn lookup(cx: &Context<'_>, rank: &mut usize) -> Result<NewObject, Refusal> {
    let mut keys: Vec<i64> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    for (by, who) in [
        (By::Person, "person"),
        (By::Assistant, "assistant, accepted by a person"),
    ] {
        for how in How::ALL {
            keys.push(code_of(how, by));
            words.push(format!("{} ({who})", how.word()));
        }
    }
    let uuid = support::next_uuid(cx.identity, "sketch-commit:provenance-table", rank)?;
    let title = "Pick provenance".to_string();
    let json = json!({
        "$type": "eml23.ColumnBasedTable",
        "uuid": uuid,
        "schemaVersion": "2.3",
        "Citation": support::citation(cx.when, &title),
        "KeyColumn": [{
            "Title": "code",
            "ValueCountPerRow": 1,
            "PropertyKind": kind_reference(&CODE),
            "Values": {
                "$type": "eml23.IntegerXmlArray",
                "CountPerValue": 1,
                "NullValue": -1,
                "Values": keys,
            },
        }],
        "Column": [{
            "Title": "provenance",
            "ValueCountPerRow": 1,
            "PropertyKind": kind_reference(&DESCRIPTION),
            "Values": {
                "$type": "eml23.StringXmlArray",
                "CountPerValue": 1,
                "Values": words,
            },
        }],
    });
    Ok(NewObject {
        uuid,
        qualified_type: "eml23.ColumnBasedTable".to_string(),
        role: "category-lookup".to_string(),
        title,
        json,
    })
}

/// The extensions of [`NUMBERING`], with the numbers of a grid.
fn numbering(lattice: &Lattice) -> Value {
    let values = [
        lattice.inline.first,
        lattice.inline.increment,
        lattice.crossline.first,
        lattice.crossline.increment,
    ];
    let extension = |(name, value): (&&str, i64)| {
        energyml_core::json::write_value(&eml::ExtensionNameValue {
            name: name.to_string(),
            value: eml::StringMeasure {
                value: value.to_string(),
                ..Default::default()
            },
            description: Some(
                "the numbers of the lines of the seismic survey the horizon was picked on: its slowest axis runs through the inlines"
                    .to_string(),
            ),
            ..Default::default()
        })
    };
    Value::Array(NUMBERING.iter().zip(values).map(extension).collect())
}

/// Puts an array at a path that carries a digest of its shape and its values:
/// the same array has the same path, and another one never takes its place.
fn by_content(object: &mut NewObject, dataset: &mut Dataset) {
    let mut bytes: Vec<u8> = dataset.dimensions.iter().flat_map(|n| n.to_le_bytes()).collect();
    match &dataset.values {
        Numbers::F64(values) => bytes.extend(values.iter().flat_map(|v| v.to_le_bytes())),
        Numbers::I64(values) => bytes.extend(values.iter().flat_map(|v| v.to_le_bytes())),
    }
    let digest = Uuid::new_v5(&crate::naming::NAMESPACE, &bytes)
        .simple()
        .to_string();
    let before = std::mem::take(&mut dataset.path);
    let (folder, name) = before.rsplit_once('/').unwrap_or(("", &before));
    dataset.path = format!("{folder}/{}/{name}", &digest[..16]);
    rename(&mut object.json, &before, &dataset.path);
}

/// Every text of a value that is `before`, become `after`.
fn rename(value: &mut Value, before: &str, after: &str) {
    match value {
        Value::String(text) if text == before => *text = after.to_string(),
        Value::Array(items) => items.iter_mut().for_each(|one| rename(one, before, after)),
        Value::Object(fields) => fields.values_mut().for_each(|one| rename(one, before, after)),
        _ => {}
    }
}
