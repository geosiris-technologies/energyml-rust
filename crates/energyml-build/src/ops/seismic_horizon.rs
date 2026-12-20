//! `seismic-horizon` - a horizon picked on a 3D seismic survey, from the rows an
//! interpretation system exports (inline, crossline, x, y, z), as a RESQML 2.2
//! package.
//!
//! # The representation is chosen from what was measured
//!
//! Rows of `inline, crossline, x, y, z` are a lattice only when the positions
//! really are a function of the two indices. That is **measured**
//! (`energyml_analysis::seismic_lattice::fit`), never assumed:
//!
//! - the samples lie on one regular lattice: the horizon is a
//!   `Grid2dRepresentation` whose `Point3dZValueArray` states the quadrillage
//!   itself (a `Point3dLatticeArray` as `SupportingGeometry`, RESQML 2.2
//!   `Geometry.xsd`) and stores the z values. **No survey is invented**: the
//!   survey is somebody else's object. Two options change where x, y come from:
//!   `surveyGrid` designates a survey grid of the package (the horizon is laid
//!   on it by a `Point3dFromRepresentationLatticeArray`, nothing is created and
//!   the grid is recorded as an input of the activity), and `survey = write`
//!   writes a survey (a `SeismicLatticeFeature`, its interpretation and a
//!   `Grid2dRepresentation` over its nodes) as this operation did by default;
//! - they do not (a survey that bends, an edited coordinate, two surveys in one
//!   file, a scatter): **no grid is written**. The samples become a
//!   `PointSetRepresentation` and the plan says why (`not-a-lattice`). A grid
//!   would place every node somewhere the file never said, and the loss is
//!   silent: it is never an upgrade without proof.
//!
//! # What a column is
//!
//! x, y and z are found by the **property kind** of the template's column when
//! there is a template (the key is the uuid, never the name - see
//! [`super::wells_from_table`]). Inline and crossline have no property kind in
//! the dictionary, so they are found by the **column name** against a declared
//! list of aliases, case ignored; two columns answering to one role are refused
//! by name rather than picked from. Without a template, an OpenWorks export names
//! its items itself (`line`, `trace`, `x`, `y`, `z`).
//!
//! # What is never assumed
//!
//! - **the unit of z**: `zUom`, else the template column's unit. A template that
//!   says metres for a TIME export is the real case this refuses: it names both
//!   sources and lets the caller say which is right;
//! - **the domain**: `domain`, else the export's `dataDomain` - or its
//!   `horizonAttribute` when it is `TIME` or `DEPTH`; any other attribute is a
//!   value carried on the horizon, refused as geometry;
//! - **which horizon** of an export holding several: `record`, by name;
//! - **the datum** the times are counted from: a created frame says unknown;
//! - **the projected system**: `sourceEpsg` or a `crs` of the package. The EPSG
//!   code read from the export's source system name is only a *suggestion*.
//!
//! A lattice is not reprojected (it would bend its axes), so a frame created here
//! is the lattice's own system and `project` may only repeat `sourceEpsg`.
//!
//! The objects themselves are written by the crate-private `seismic_writer`; this module
//! reads, measures, decides and reports.

use std::borrow::Cow;

use serde_json::{Value, json};

use energyml_analysis::seismic_lattice::{self, Sample, Tolerance};
use energyml_domain::crs::{VerticalDirection, VerticalQuantity};
use energyml_domain::provenance::Parameter;
use energyml_geometry::geometry::Topology;

use crate::crs::{Axis, FrameKind, Local, Target, Vertical};
use crate::declare::{Choice, Inputs, ObjectIn, Params, Suggestions};
use crate::openworks::{self, Header, Record};
use crate::operation::{
    About, ActivityDraft, Category, Context, Dataset, Dropped, Need, NewObject, Note, Numbers, Operation,
    Output, Plan, Refusal, Slot,
};
use crate::osdu::{self, Column, Template};
use crate::pieces::{Known, Pieces, Source};
use crate::tabular::{self, Dialect, Table};

use super::media::Document;
use super::seismic_writer::{self, Domain};
use super::support::{self, Frame};
use super::wells_from_table::frame_outputs;
use super::written::{FrameParams, NamingParams, RepresentedParams};

/// The operation.
pub struct SeismicHorizon;

/// The domain a horizon is picked in, as a closed list of words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choice)]
pub enum DomainChoice {
    /// Two-way travel time.
    Time,
    /// Depth.
    Depth,
}

impl From<DomainChoice> for Domain {
    fn from(choice: DomainChoice) -> Domain {
        match choice {
            DomainChoice::Time => Domain::Time,
            DomainChoice::Depth => Domain::Depth,
        }
    }
}

/// What a run does about a survey, as a closed list of words (`survey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choice)]
pub enum SurveyChoice {
    /// **The default**: no survey is written. A grid carries its own
    /// quadrillage, or is laid on the grid `surveyGrid` designates.
    #[choice(name = "none")]
    Absent,
    /// Write a survey (a `SeismicLatticeFeature`, its generic interpretation and
    /// a survey grid) and lay the horizon on that grid - the behaviour
    /// before the default changed.
    Write,
}

/// What `seismic-horizon` is told.
#[derive(Debug, Params)]
pub struct SeismicHorizonParams {
    /// Where the coordinates are.
    #[param(flatten)]
    pub frame: FrameParams,
    /// What the horizon represents, when named.
    #[param(flatten)]
    pub represented: RepresentedParams,
    /// The title and the file.
    #[param(flatten)]
    pub naming: NamingParams,
    /// the unit z is written in - `ms`, `s` for a time horizon, `m` for a depth one; left out, the template column's unit, and never assumed
    pub z_uom: Option<String>,
    /// whether z is a travel time or a depth; left out, the export's `dataDomain` (or its `horizonAttribute`, TIME or DEPTH)
    pub domain: Option<DomainChoice>,
    /// whether a survey is written: `none` (the default) writes none, and the horizon's grid carries its own quadrillage (or is laid on `surveyGrid`); `write` writes a survey (feature, interpretation, grid) and lays the horizon on it
    #[param(default = SurveyChoice::Absent, optional)]
    pub survey: SurveyChoice,
    /// only with `survey` = `write`: the title of the survey written, or looked for in the package; left out, the export's `surveyName`. It has no effect otherwise
    pub survey_title: Option<String>,
    /// with an export holding several horizons, the `horizonName` of the one to write; refused when the export holds one under another name
    pub record: Option<String>,
    /// the worst distance allowed between a sample and the node the lattice puts it at, in the unit of the plane of the frame
    #[param(default = 0.001, optional, min = 0.0)]
    pub position_tolerance: f64,
    /// the least share of the lattice's nodes the samples must reach, from 0 to 1, for it to be a grid and not a scatter
    #[param(default = 0.25, optional, min = 0.0, max = 1.0)]
    pub minimum_fill: f64,
}

/// What `seismic-horizon` takes.
#[derive(Debug, Inputs)]
pub struct SeismicHorizonInputs {
    /// the horizon export, carried as bytes and read as UTF-8 text - an OpenWorks ASCII export, or a table when a template is given
    pub file: Document,
    /// the OSDU column template of the file (a ColumnBasedTableTemplate or a File.TabularData, as JSON) - it says which column is x, y and z, in which unit, and how the table is read; name it `template=`
    pub template: Option<Document>,
    /// an existing survey, designated as an object: its 2D grid (a Grid2dRepresentation laid out as a point lattice). The horizon is laid on it by a Point3dFromRepresentationLatticeArray, nothing is created, and the object is recorded as an input of the activity. Refused when the object is not a grid with a lattice, or when the horizon's nodes do not fall on its nodes (to `positionTolerance`). Not with `survey` = `write`
    #[input(types = "resqml22.Grid2dRepresentation")]
    pub survey_grid: Option<ObjectIn>,
    /// only with `survey` = `write`: the seismic lattice features, their generic interpretations and the grids of the package; a survey of the survey's title found here, whose grid maps the indices to x, y as the samples do, is reused - the horizon is laid on its grid and no survey is written; a horizon that runs outside that grid is refused
    #[input(
        types = "resqml22.SeismicLatticeFeature, resqml22.GenericFeatureInterpretation, resqml22.Grid2dRepresentation",
        every
    )]
    pub existing: Vec<ObjectIn>,
}

/// The property kind of an x coordinate.
const X_KIND: &str = "620cec71-5ce3-4ea5-9120-833756b427d7";
/// The property kind of a y coordinate.
const Y_KIND: &str = "cfcfdb04-02c1-4262-b66b-459b0aab3e8e";
/// The property kind of a z coordinate - a height or a depth, the domain unsaid.
const Z_KIND: &str = "0bb1762f-e8d7-42e7-afb1-d24297bf4171";
/// The property kind of a two way time.
const TWT_KIND: &str = "4e6ed722-eb26-4175-b743-c15b80e92b46";

/// What an inline is called, normalised (lower case, letters and digits only).
///
/// A list and not a rule: no property kind exists for either index, so the name
/// is the only evidence there is, and a name outside the list is refused rather
/// than guessed at.
const INLINE_ALIASES: &[&str] = &[
    "inline",
    "inlinenumber",
    "inlinenum",
    "inlineno",
    "iline",
    "il",
    "line",
    "linenumber",
    "lineno",
];

/// What a crossline is called, normalised the same way. OpenWorks calls it a
/// `trace`.
const CROSSLINE_ALIASES: &[&str] = &[
    "crossline",
    "crosslinenumber",
    "crosslinenum",
    "crosslineno",
    "xline",
    "xlinenumber",
    "xl",
    "trace",
    "tracenumber",
    "traceno",
];

/// Units that count a time, and units that count a length. Exact codes: an
/// unknown one is refused, not classified by its look.
const TIME_UNITS: &[&str] = &["s", "ms", "us", "ns", "min", "h"];
const LENGTH_UNITS: &[&str] = &["m", "km", "cm", "mm", "ft", "ftUS", "in", "yd"];

/// How many data lines a suggestion reads: the single values sit right after
/// the comment block, and a form must not parse a whole export to render.
const SUGGESTION_LINES: usize = 64;

impl Operation for SeismicHorizon {
    type Params = SeismicHorizonParams;
    type Inputs = SeismicHorizonInputs;

    fn about(&self) -> About {
        About {
            name: "seismic-horizon",
            describe: "a seismic horizon from an export of inline, crossline, x, y, z rows: a grid carrying its own quadrillage when the rows are measured to be a lattice (no survey is written; `surveyGrid` lays it on an existing survey grid, `survey = write` writes a survey), a point set when they are not",
            category: Category::Create,
            makes: &[
                "resqml22.Grid2dRepresentation",
                "resqml22.PointSetRepresentation",
                "resqml22.SeismicLatticeFeature",
                "resqml22.GenericFeatureInterpretation",
                "resqml22.BoundaryFeature",
                "resqml22.HorizonInterpretation",
            ],
            recipe: "seismic-horizon",
            represents: None,
        }
    }

    /// Proposals read from the bag only: the names and the projection the
    /// export states about itself, and a frame of the package that fits.
    fn suggest(&self, bag: &Pieces, slots: &mut Suggestions<'_>) {
        let Some(read) = export_in(bag) else {
            return;
        };
        if let Some(name) = read.value("horizonName").map(str::trim).filter(|n| !n.is_empty()) {
            slots.set("title", json!(name));
        }
        // `surveyTitle` is not proposed: it has an effect only with `survey` =
        // `write`, and a form would otherwise always send a setting that is
        // then ignored.
        suggest_frame(bag, slots, &read);
    }

    fn plan(
        &self,
        inputs: SeismicHorizonInputs,
        params: SeismicHorizonParams,
        cx: &Context<'_>,
    ) -> Result<Plan, Refusal> {
        check_tolerances(params.position_tolerance, params.minimum_fill)?;

        // 1. Read.
        let text = text_of("file", &inputs.file)?;
        let template = match &inputs.template {
            Some(document) => Some(template_of(document)?),
            None => None,
        };
        let mut says: Vec<Note> = Vec::new();
        let read = read_rows(
            &inputs.file,
            text,
            template.as_ref(),
            params.record.as_deref(),
            &mut says,
        )?;
        let export = match &read {
            Read::Export(export) => Some(export.as_ref()),
            Read::Table(_) => None,
        };
        if let Some(section) = export.and_then(|e| e.header.section.as_deref())
            && section.trim_start().to_ascii_lowercase().starts_with("2d")
        {
            return Err(Refusal::on(
                "file",
                format!(
                    "`{}` is a `{section}` export: a 2D line has no inline and crossline numbering, so it is no lattice - this operation reads 3D horizon exports",
                    inputs.file.file
                ),
            ));
        }
        if let Some(picked) = export {
            borrowed_name(picked, &params)?;
        }
        let table = read.table();

        // 2. Bind and parse.
        let columns = bind(table, template.as_ref())?;
        let samples = parse(&inputs.file.file, &read, &columns)?;
        if samples.is_empty() {
            return Err(Refusal::on(
                "file",
                format!("`{}` has no data row: nothing to measure", inputs.file.file),
            ));
        }

        // 3. Unit and domain.
        let (domain, unit) = resolve_z(
            params.domain,
            params.z_uom.as_deref(),
            export,
            columns.z_column.as_ref(),
            columns.z_domain,
            &mut says,
        )?;

        // What a run does about a survey: none by default.
        let write = params.survey == SurveyChoice::Write;
        if write && inputs.survey_grid.is_some() {
            return Err(Refusal::on(
                seismic_writer::GRID_SLOT,
                "`surveyGrid` designates a survey that exists, and `survey` = `write` writes one: a horizon is laid on one or the other - leave `survey` out, or leave `surveyGrid` out",
            ));
        }
        if !write
            && params
                .survey_title
                .as_deref()
                .is_some_and(|stated| !stated.trim().is_empty())
        {
            says.push(Note {
                key: "survey-title-unused",
                detail: "`surveyTitle` is given and `survey` is `none`: no survey is written or looked for, so the title has no effect (it names the survey only with `survey` = `write`)".to_string(),
            });
        }

        // Naming. A survey is named by what it is, not by the horizon.
        let title = params.naming.title();
        let seed = cx.seed(&title);
        let survey_title = match (
            params
                .survey_title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty()),
            export
                .and_then(|e| e.value("surveyName"))
                .map(str::trim)
                .filter(|t| !t.is_empty()),
        ) {
            (Some(stated), _) => stated.to_string(),
            (None, Some(named)) => named.to_string(),
            (None, None) => {
                if write {
                    says.push(Note {
                        key: "survey-title-derived",
                        detail: format!(
                            "neither `surveyTitle` nor a `surveyName` in the export names the survey: it is titled `{title}`, like the horizon"
                        ),
                    });
                }
                title.clone()
            }
        };
        let represented = match params.represented.interpretation.as_ref().map(|one| &one.0) {
            Some(value) if !(value.is_object() && value["Uuid"].is_string()) => {
                return Err(Refusal::on(
                    "interpretation",
                    format!("expected a DataObjectReference (Uuid, QualifiedType, Title), got {value}"),
                ));
            }
            other => other,
        };

        // 4. Measure. The tolerance is the caller's; the index tolerance is the
        // measure's own.
        let tolerance = Tolerance {
            position: params.position_tolerance,
            fill: params.minimum_fill,
            ..Tolerance::default()
        };
        let measured = seismic_lattice::fit(&samples, tolerance);

        // 5. The frame, once - every object of the plan shares it.
        let mut rank = 0usize;
        let known = cx.known();
        // A survey of the same title already in the package is reused when the
        // samples agree with it: the horizon is laid on its grid, in its frame,
        // and nothing of the survey is written. Samples that are no lattice
        // have no survey to compare.
        // That reuse is looked for only with `survey` = `write`.
        // On a grid of the package the frame is the grid's, and it is decided
        // **before** the horizon is measured against the grid: samples given
        // in another system are refused naming both systems, not by a distance
        // measured between numbers of two frames.
        let mut grid_frame = None;
        let reuse = match &measured {
            Ok(lattice) if write => match seismic_writer::existing_survey(
                &survey_title,
                &inputs.existing,
                params.position_tolerance,
            )? {
                Some(existing) => {
                    grid_frame = Some(seismic_writer::reused_frame(
                        &existing.feature.title,
                        &existing.crs,
                        &params.frame,
                        &known,
                        &mut says,
                    )?);
                    let placement = seismic_writer::laid_on(
                        &existing,
                        lattice,
                        &format!("the horizon `{title}`"),
                        params.position_tolerance,
                    )?;
                    Some((existing, placement))
                }
                None => None,
            },
            _ => None,
        };
        // A survey grid designated by the caller: the horizon is laid on it
        // when the samples are a lattice that falls on its nodes. Samples that
        // are no lattice have no grid to be matched, and a note says the
        // designation was not used.
        let designated = match (&measured, inputs.survey_grid.as_ref()) {
            (Ok(lattice), Some(one)) => {
                let target = seismic_writer::designated_grid(one, params.position_tolerance)?;
                grid_frame = Some(seismic_writer::reused_frame(
                    &target.grid.title,
                    &target.crs,
                    &params.frame,
                    &known,
                    &mut says,
                )?);
                let placement = seismic_writer::laid_on_grid(
                    &target,
                    lattice,
                    &format!("the horizon `{title}`"),
                    params.position_tolerance,
                )?;
                Some((target, placement))
            }
            (Err(_), Some(_)) => {
                says.push(Note {
                    key: "survey-grid-unused",
                    detail: "`surveyGrid` is designated, but the samples are no lattice: they are written as a point set, which is laid on no grid".to_string(),
                });
                None
            }
            _ => None,
        };
        // The grid's frame (a designated grid's, else a survey's of the
        // package), or one of the run's own.
        let frame = match grid_frame {
            Some(frame) => {
                check_named_axis(&known, &frame.crs, domain, &unit, &mut says)?;
                frame
            }
            None => frame_for(&params.frame, domain, &unit, &known, cx, &mut rank, &mut says)?,
        };

        let mut objects: Vec<NewObject> = Vec::new();
        let mut datasets: Vec<Dataset> = Vec::new();
        let mut parameters: Vec<Parameter> = frame.parameters.clone();
        parameters.push(Parameter::Text {
            title: "zUom".to_string(),
            value: unit.clone(),
        });
        parameters.push(Parameter::Text {
            title: "domain".to_string(),
            value: domain_word(domain).to_string(),
        });
        let mut dropped: Vec<Dropped> = Vec::new();
        objects.extend(frame.objects.iter().cloned());
        let shape;
        let mut written_says: Vec<Note> = Vec::new();

        match measured {
            Ok(lattice) => {
                // What the horizon's x, y come from. By default its own
                // quadrillage: no survey object, no other object referenced.
                // A grid designated by the caller, or a survey of the package
                // (`survey` = `write`), is named; a survey is written only
                // with `survey` = `write`.
                let mut survey_objects = Vec::new();
                let mut survey_says = Vec::new();
                let mut laid: Option<Value> = None;
                let mut on: Option<seismic_writer::OnSurvey<'_>> = None;
                if let Some((target, placement)) = &designated {
                    says.push(Note {
                        key: "survey-designated",
                        detail: format!(
                            "the horizon is laid on the grid `{}` the caller designated: nothing of a survey is written",
                            target.grid.title
                        ),
                    });
                    parameters.push(Parameter::Object {
                        title: "input".to_string(),
                        reference: target.grid.dor(),
                    });
                    laid = Some(target.grid.dor());
                    on = Some(seismic_writer::OnSurvey {
                        survey: &target.lattice,
                        at: *placement,
                    });
                } else if let Some((existing, placement)) = &reuse {
                    says.push(Note {
                        key: "survey-reused",
                        detail: format!(
                            "the survey `{}` of the package is reused: the horizon is laid on its grid `{}` and no survey object is written",
                            existing.feature.title, existing.grid.title
                        ),
                    });
                    laid = Some(existing.grid.dor());
                    on = Some(seismic_writer::OnSurvey {
                        survey: &existing.lattice,
                        at: *placement,
                    });
                } else if write {
                    let survey_seed = survey_seed(&survey_title, &frame.crs, &lattice);
                    let survey = seismic_writer::survey(
                        &survey_title,
                        &lattice,
                        &frame.crs,
                        &survey_seed,
                        cx,
                        &mut rank,
                    )?;
                    laid = Some(survey.grid);
                    survey_objects = survey.objects;
                    survey_says = survey.says;
                }
                let base = match &laid {
                    Some(grid) => seismic_writer::Support::Laid {
                        grid,
                        on: on.as_ref(),
                    },
                    None => seismic_writer::Support::Own,
                };
                let horizon = seismic_writer::horizon_on(
                    &title,
                    &lattice,
                    base,
                    &frame.crs,
                    represented,
                    domain,
                    &params.naming.data_file,
                    &seed,
                    cx,
                    &mut rank,
                )?;
                objects.extend(survey_objects);
                objects.extend(horizon.objects);
                datasets.extend(horizon.datasets);
                shape = horizon.shape;
                written_says.extend(survey_says);
                written_says.extend(horizon.says);

                let nodes = lattice.inline.count * lattice.crossline.count;
                let count = |title: &str, value: f64| Parameter::Double {
                    title: title.to_string(),
                    value,
                    uom: None,
                };
                parameters.push(count("nodeCount", nodes as f64));
                parameters.push(count("inlineCount", lattice.inline.count as f64));
                parameters.push(count("crosslineCount", lattice.crossline.count as f64));
                parameters.push(count("holes", lattice.holes as f64));
                parameters.push(count("maxResidual", lattice.max_residual));
                if lattice.holes > 0 {
                    says.push(Note {
                        key: "holes",
                        detail: format!(
                            "{} of {nodes} node(s) of the lattice have no height and are written as NaN ({} of them from a sample that carried none)",
                            lattice.holes, lattice.valueless
                        ),
                    });
                }
            }
            Err(why) => {
                // **No grid without proof.** The samples are written as they
                // are: positions the file gave, not positions a lattice implies.
                let finite: Vec<[f64; 3]> = samples
                    .iter()
                    .filter(|s| s.z.is_finite())
                    .map(|s| [s.x, s.y, s.z])
                    .collect();
                let valueless = samples.len() - finite.len();
                if valueless > 0 {
                    dropped.push(Dropped {
                        count: valueless,
                        why: "samples without a z value, which a point has no way to carry".to_string(),
                    });
                }
                if finite.is_empty() {
                    return Err(Refusal::on(
                        "file",
                        format!(
                            "`{}`: the samples are not a lattice ({why}) and none carries a z value, so there is no point to write",
                            inputs.file.file
                        ),
                    ));
                }
                says.push(Note {
                    key: "not-a-lattice",
                    detail: format!(
                        "{why}; the {} sample(s) are written as a point set, at the positions the file gives - no grid, and no feature or interpretation unless `interpretation` names one",
                        finite.len()
                    ),
                });
                let count = finite.len();
                let (object, dataset, made) = point_set(
                    &title,
                    finite,
                    &frame,
                    represented,
                    &params.naming.data_file,
                    &seed,
                    cx,
                    &mut rank,
                )?;
                objects.push(object);
                datasets.push(dataset);
                shape = made;
                parameters.push(Parameter::Double {
                    title: "pointCount".to_string(),
                    value: count as f64,
                    uom: None,
                });
            }
        }

        // What the writer said first, then what was read, then the frame.
        let mut all: Vec<Note> = Vec::new();
        for note in written_says
            .into_iter()
            .chain(says)
            .chain(frame.says.iter().cloned())
        {
            // One word, said once: the writer and this module both see holes.
            if !all.iter().any(|seen| seen.key == note.key) {
                all.push(note);
            }
        }

        Ok(Plan {
            media: Vec::new(),
            blocked: frame.blocked.clone(),
            objects,
            datasets,
            shapes: vec![shape],
            activity: ActivityDraft {
                recipe: "seismic-horizon",
                title: format!("seismic-horizon → {title}"),
                seed,
                parameters,
            },
            says: all,
            dropped,
        })
    }

    fn reports(&self) -> Vec<Slot> {
        let count = |name: &'static str, about: &'static str| {
            Slot::optional(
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
            count("nodeCount", "a grid: nodes of the lattice"),
            count("inlineCount", "a grid: inline numbers of the lattice"),
            count("crosslineCount", "a grid: crossline numbers of the lattice"),
            count("holes", "a grid: nodes no sample reached, written as NaN"),
            count(
                "maxResidual",
                "a grid: the worst distance between a sample and its node, in the unit of the plane of the frame",
            ),
            count(
                "pointCount",
                "a point set: points written, when the samples are no lattice",
            ),
        ])
    }

    fn gives(&self) -> Vec<Output> {
        let mut out = vec![
            Output {
                role: "survey",
                types: &["resqml22.SeismicLatticeFeature"],
                least: 0,
                most: Some(1),
                describe: "only with `survey` = `write`: the seismic survey the horizon is picked on, with its inline and crossline numbers - none by default, and none when the samples are no lattice",
            },
            Output {
                role: "survey-interpretation",
                types: &["resqml22.GenericFeatureInterpretation"],
                least: 0,
                most: Some(1),
                describe: "only with `survey` = `write`: the interpretation of the survey",
            },
            Output {
                role: "survey-grid",
                types: &["resqml22.Grid2dRepresentation"],
                least: 0,
                most: Some(1),
                describe: "only with `survey` = `write`: the survey's nodes as a grid, which the horizon borrows its x and y from",
            },
            Output {
                role: "feature",
                types: &["resqml22.BoundaryFeature"],
                least: 0,
                most: Some(1),
                describe: "the horizon's feature - none when an interpretation is named, and none for a point set",
            },
            Output {
                role: "interpretation",
                types: &["resqml22.HorizonInterpretation"],
                least: 0,
                most: Some(1),
                describe: "the horizon's interpretation, with its domain - none when one is named, and none for a point set",
            },
            Output {
                role: "representation",
                types: &["resqml22.Grid2dRepresentation", "resqml22.PointSetRepresentation"],
                least: 1,
                most: Some(1),
                describe: "the horizon: a grid carrying its own quadrillage (or laid on the survey grid designated or written) when the samples are measured to be a lattice, a point set when they are not",
            },
        ];
        out.extend(frame_outputs(false));
        out
    }
}

/// The frame a form proposes: the EPSG code the export's source system names, or
/// a frame of the package that counts the way the horizon does. Shared with
/// `seismic-horizons`, whose files are proposed a frame from the first of them.
pub(super) fn suggest_frame(bag: &Pieces, slots: &mut Suggestions<'_>, read: &Picked) {
    // The code the export names its source system by. A convention seen in
    // the exports this was written against, not a documented one:
    // TODO(verify) that `_P<code>` (ended by `_` or by the end of the name) is the EPSG code in every OpenWorks
    // system name. It is proposed, never applied silently.
    let epsg = read
        .header
        .source_system
        .as_deref()
        .and_then(epsg_in)
        .filter(|code| crate::crs::is_geographic(*code) != Some(true));
    let Some(epsg) = epsg else {
        return;
    };
    let depth = read
        .stated_domain()
        .is_some_and(|(_, word)| word.eq_ignore_ascii_case("depth"));
    let unit = unit_hint(bag).unwrap_or_else(|| "ms".to_string());
    let axis = if depth { Axis::Depth } else { Axis::Time(unit) };
    let known: Vec<Known> = bag.objects().map(|(_, known)| known.clone()).collect();
    let fitting = crate::crs::compatible_frames_on(&known, epsg, &axis)
        .into_iter()
        .find_map(|one| one.reference.clone());
    match fitting {
        // A frame of the package, when one counts the way the horizon does:
        // the two ways to give a frame exclude each other, so only one is
        // proposed.
        Some(reference) => slots.inferred("crs", reference.dor(), reference),
        None => {
            if let Some(slot) = slots.set("sourceEpsg", json!(epsg)) {
                slot.about = "the EPSG code the coordinates are in, when no `crs` of the package is named - proposed from the code `_P<code>` (ended by `_` or by the end of the name) in the export's source cartographic system name (a convention to verify); the frame is then created here, with a vertical axis counting the horizon's domain";
            }
        }
    }
}

// ---------------------------------------------------------------- reading

/// What the file was read as.
pub(super) enum Read {
    /// One record of an OpenWorks export, with the export's header.
    Export(Box<Picked>),
    /// A table, read with the template's dialect.
    Table(Table),
}

/// The record of an export this run writes, with what the export says around it.
pub(super) struct Picked {
    pub(super) header: Header,
    pub(super) record: Record,
    /// The `horizonName` and the `surveyName` of every other record of the
    /// file, in file order.
    pub(super) others: Vec<(String, String)>,
}

/// The item an OpenWorks horizon export states its domain by, in the exports
/// that name it `dataDomain`.
const DATA_DOMAIN: &str = "dataDomain";
/// The other spelling: the attribute the export's z is. `TIME` and `DEPTH` are a
/// domain; any other attribute (an amplitude) is a value, not a geometry.
const HORIZON_ATTRIBUTE: &str = "horizonAttribute";

impl Picked {
    fn value(&self, name: &str) -> Option<&str> {
        self.record.value(name)
    }

    /// The item the domain is stated by, and its word, trimmed.
    fn stated_domain(&self) -> Option<(&'static str, &str)> {
        [DATA_DOMAIN, HORIZON_ATTRIBUTE].into_iter().find_map(|item| {
            self.value(item)
                .map(str::trim)
                .filter(|word| !word.is_empty())
                .map(|word| (item, word))
        })
    }
}

/// The name of a record, as written, for a listing.
fn horizon_name(record: &Record) -> String {
    record
        .value("horizonName")
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

/// The record to write: the only one, or the one `record` names - and what
/// the reading set aside, said.
fn pick(
    file: &str,
    export: openworks::Export,
    wanted: Option<&str>,
    says: &mut Vec<Note>,
) -> Result<Picked, Refusal> {
    for (line, text) in &export.preamble {
        says.push(Note {
            key: "preamble-set-aside",
            detail: format!(
                "line {line} of `{file}` (`{text}`) stands before the comment block: it is no part of the export and was set aside"
            ),
        });
    }
    let listing = |records: &[Record]| -> String {
        records
            .iter()
            .map(|r| {
                format!(
                    "`{}` (line {}, {} row(s))",
                    horizon_name(r),
                    r.start,
                    r.table.rows.len()
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let wanted = wanted.map(str::trim).filter(|w| !w.is_empty());
    let mut records = export.records;
    let chosen = match (records.len(), wanted) {
        (1, None) => 0,
        (_, None) => {
            return Err(Refusal::on(
                "record",
                format!(
                    "`{file}` holds {} horizons: {} - name the one to write with `record`",
                    records.len(),
                    listing(&records)
                ),
            ));
        }
        (_, Some(name)) => {
            let found: Vec<usize> = (0..records.len())
                .filter(|&at| horizon_name(&records[at]) == name)
                .collect();
            match found.as_slice() {
                [] => {
                    return Err(Refusal::on(
                        "record",
                        format!(
                            "`{file}` holds no horizon named `{name}`: it holds {}",
                            listing(&records)
                        ),
                    ));
                }
                [one] => *one,
                [first, rest @ ..] => {
                    if rest
                        .iter()
                        .any(|&at| records[at].table.rows != records[*first].table.rows)
                    {
                        return Err(Refusal::on(
                            "record",
                            format!(
                                "`{file}` holds {} different horizons named `{name}`: {} - a name that picks two is no choice",
                                found.len(),
                                listing(&found.iter().map(|&at| records[at].clone()).collect::<Vec<_>>())
                            ),
                        ));
                    }
                    says.push(Note {
                        key: "record-repeated",
                        detail: format!(
                            "`{file}` holds the horizon `{name}` {} times, row for row the same: the first (line {}) is written",
                            found.len(),
                            records[*first].start
                        ),
                    });
                    *first
                }
            }
        }
    };
    let record = records.remove(chosen);
    let others: Vec<(String, String)> = records
        .iter()
        .map(|r| {
            (
                horizon_name(r),
                r.value("surveyName").map(str::trim).unwrap_or("").to_string(),
            )
        })
        .collect();
    if !others.is_empty() {
        says.push(Note {
            key: "records-set-aside",
            detail: format!(
                "`{file}` holds {} other horizon(s), not written by this run: {}",
                others.len(),
                listing(&records)
            ),
        });
    }
    Ok(Picked {
        header: export.header,
        record,
        others,
    })
}

impl Read {
    pub(super) fn table(&self) -> &Table {
        match self {
            Read::Export(export) => &export.record.table,
            Read::Table(table) => table,
        }
    }

    /// Where a row is, for a refusal: its file line when the format says it.
    pub(super) fn place(&self, row: usize) -> String {
        match self {
            Read::Export(export) => match export.record.lines.get(row) {
                Some(line) => format!("line {line}"),
                None => format!("data row {}", row + 1),
            },
            Read::Table(_) => format!("data row {}", row + 1),
        }
    }
}

/// A document as UTF-8 text, or the refusal that names the slot.
pub(super) fn text_of<'a>(slot: &str, document: &'a Document) -> Result<&'a str, Refusal> {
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

/// The template a document carries.
pub(super) fn template_of(document: &Document) -> Result<Template, Refusal> {
    let text = text_of("template", document)?;
    osdu::read(text.trim_start_matches('\u{feff}'))
        .map_err(|why| Refusal::on("template", format!("`{}`: {why}", document.file)))
}

/// The file, read as an export when it declares itself one, else as a table
/// under the template's dialect.
fn read_rows(
    file: &Document,
    text: &str,
    template: Option<&Template>,
    wanted: Option<&str>,
    says: &mut Vec<Note>,
) -> Result<Read, Refusal> {
    if openworks::recognises(text) {
        let export = openworks::read(&file.file, text).map_err(|why| Refusal::on("file", why))?;
        return pick(&file.file, export, wanted, says).map(|picked| Read::Export(Box::new(picked)));
    }
    if let Some(name) = wanted.map(str::trim).filter(|w| !w.is_empty()) {
        return Err(Refusal::on(
            "record",
            format!(
                "`record` names the horizon `{name}`, and `{}` is read as a table, which holds one: records are an export's",
                file.file
            ),
        ));
    }
    let Some(template) = template else {
        return Err(Refusal::on(
            "file",
            format!(
                "`{}` is not an OpenWorks ASCII export (no `Item:` declaration in its leading comment block), and no `template` was given to read it as a table: nothing says which column is which",
                file.file
            ),
        ));
    };
    let text = text.trim_start_matches('\u{feff}');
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
    tabular::read(&file.file, text, dialect)
        .map(Read::Table)
        .map_err(|why| Refusal::on("file", why))
}

/// The six columns of the horizon, by rank in the table.
pub(super) struct Columns {
    inline: usize,
    crossline: usize,
    x: usize,
    y: usize,
    z: usize,
    /// The template's description of z, when there is a template.
    pub(super) z_column: Option<Column>,
    /// The domain the template's kind for z implies: a two way time is a time;
    /// a z coordinate says nothing.
    pub(super) z_domain: Option<Domain>,
}

/// A name, reduced to what compares: lower case, letters and digits.
fn normal(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The one column of a table answering to one of these names.
fn named_role(table: &Table, aliases: &[&str], role: &str) -> Result<usize, Refusal> {
    let found: Vec<usize> = table
        .headers
        .iter()
        .enumerate()
        .filter(|(_, header)| aliases.contains(&normal(header).as_str()))
        .map(|(at, _)| at)
        .collect();
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(Refusal::on(
            "file",
            format!(
                "no column of `{}` is called like the {role} (one of: {}); its columns are: {}",
                table.name,
                aliases.join(", "),
                table.headers.join(", ")
            ),
        )),
        many => Err(Refusal::on(
            "file",
            format!(
                "{} columns of `{}` answer to the {role} ({}): which one is the {role} is not for this reading to choose",
                many.len(),
                table.name,
                many.iter()
                    .map(|at| format!("`{}`", table.headers[*at]))
                    .collect::<Vec<_>>()
                    .join(" and ")
            ),
        )),
    }
}

/// A column the template declares for a property kind, and its rank in the table.
fn declared<'t>(
    template: &'t Template,
    table: &Table,
    kind: &str,
    role: &str,
) -> Result<(usize, &'t Column), Refusal> {
    let column = template
        .for_kind(kind)
        .map_err(|why| Refusal::on("template", format!("{role}: {why}")))?
        .ok_or_else(|| {
            Refusal::on(
                "template",
                format!("the template declares no column for the {role} (property kind {kind})"),
            )
        })?;
    column_of(table, column, role).map(|at| (at, column))
}

/// The rank in the table of a column the template names.
fn column_of(table: &Table, column: &Column, role: &str) -> Result<usize, Refusal> {
    table.column(&column.name).ok_or_else(|| {
        Refusal::on(
            "template",
            format!(
                "the template declares `{}` for the {role} and `{}` has no such column; its columns are: {}",
                column.name,
                table.name,
                table.headers.join(", ")
            ),
        )
    })
}

/// Which column is what.
pub(super) fn bind(table: &Table, template: Option<&Template>) -> Result<Columns, Refusal> {
    let (x, y, z, z_column, z_domain);
    match template {
        Some(template) => {
            x = declared(template, table, X_KIND, "x coordinate")?.0;
            y = declared(template, table, Y_KIND, "y coordinate")?.0;
            let plain = template
                .for_kind(Z_KIND)
                .map_err(|why| Refusal::on("template", format!("z coordinate: {why}")))?;
            let time = template
                .for_kind(TWT_KIND)
                .map_err(|why| Refusal::on("template", format!("two way time: {why}")))?;
            let (column, domain) = match (plain, time) {
                (Some(a), Some(b)) => {
                    return Err(Refusal::on(
                        "template",
                        format!(
                            "the template declares both `{}` (z coordinate) and `{}` (two way time): which one is the horizon's z is not for this reading to choose",
                            a.name, b.name
                        ),
                    ));
                }
                (Some(column), None) => (column, None),
                (None, Some(column)) => (column, Some(Domain::Time)),
                (None, None) => {
                    return Err(Refusal::on(
                        "template",
                        format!(
                            "the template declares no column for z: a z coordinate ({Z_KIND}) or a two way time ({TWT_KIND}) is needed"
                        ),
                    ));
                }
            };
            z = column_of(table, column, "z")?;
            z_column = Some(column.clone());
            z_domain = domain;
        }
        None => {
            let by_name = |name: &str| {
                table.column(name).ok_or_else(|| {
                    Refusal::on(
                        "file",
                        format!(
                            "`{}` has no item `{name}`, and without a template the items name themselves; its columns are: {}",
                            table.name,
                            table.headers.join(", ")
                        ),
                    )
                })
            };
            x = by_name("x")?;
            y = by_name("y")?;
            z = by_name("z")?;
            z_column = None;
            z_domain = None;
        }
    }
    let inline = named_role(table, INLINE_ALIASES, "inline number")?;
    let crossline = named_role(table, CROSSLINE_ALIASES, "crossline number")?;
    let roles = [
        ("inline number", inline),
        ("crossline number", crossline),
        ("x", x),
        ("y", y),
        ("z", z),
    ];
    for (a, (first, at)) in roles.iter().enumerate() {
        if let Some((second, _)) = roles[a + 1..].iter().find(|(_, other)| other == at) {
            return Err(Refusal::on(
                "file",
                format!(
                    "the column `{}` of `{}` would be both the {first} and the {second}",
                    table.headers[*at], table.name
                ),
            ));
        }
    }
    Ok(Columns {
        inline,
        crossline,
        x,
        y,
        z,
        z_column,
        z_domain,
    })
}

/// The samples, every number read with the dialect and every failure named by
/// its file line.
pub(super) fn parse(file: &str, read: &Read, columns: &Columns) -> Result<Vec<Sample>, Refusal> {
    let table = read.table();
    let dialect = table.dialect;
    // What the template says an absent z is written as - a sentinel, read
    // as a value it would be a depth of -999.25 in a valid package.
    let absent = columns
        .z_column
        .as_ref()
        .and_then(|column| column.absent.as_deref())
        .map(str::trim)
        .filter(|word| !word.is_empty());
    let absent_number = absent.and_then(|word| dialect.number(word));
    let mut samples = Vec::with_capacity(table.rows.len());
    for (row, cells) in table.rows.iter().enumerate() {
        let number = |column: usize, role: &str, finite: bool| -> Result<f64, Refusal> {
            let cell = cells[column].trim();
            let value = dialect.number(cell).ok_or_else(|| {
                Refusal::on(
                    "file",
                    format!(
                        "{file}: {}: `{cell}` in the column `{}` ({role}) is not a number",
                        read.place(row),
                        table.headers[column]
                    ),
                )
            })?;
            if finite && !value.is_finite() {
                return Err(Refusal::on(
                    "file",
                    format!(
                        "{file}: {}: `{cell}` in the column `{}` ({role}) is not a finite number",
                        read.place(row),
                        table.headers[column]
                    ),
                ));
            }
            Ok(value)
        };
        let z_cell = cells[columns.z].trim();
        let z = if absent.is_some_and(|word| word == z_cell)
            || absent_number.is_some_and(|sentinel| dialect.number(z_cell) == Some(sentinel))
        {
            f64::NAN
        } else {
            number(columns.z, "z", false)?
        };
        samples.push(Sample {
            inline: number(columns.inline, "inline number", true)?,
            crossline: number(columns.crossline, "crossline number", true)?,
            x: number(columns.x, "x", true)?,
            y: number(columns.y, "y", true)?,
            z,
        });
    }
    Ok(samples)
}

// ------------------------------------------------------- unit and domain

pub(super) fn domain_word(domain: Domain) -> &'static str {
    match domain {
        Domain::Time => "time",
        Domain::Depth => "depth",
    }
}

/// `TIME` / `DEPTH`, whatever the case.
fn domain_of(word: &str) -> Option<Domain> {
    match word.trim().to_ascii_lowercase().as_str() {
        "time" => Some(Domain::Time),
        "depth" => Some(Domain::Depth),
        _ => None,
    }
}

/// The domain and the unit of z, from what was said, each with its source -
/// and a refusal naming both sources when they contradict.
pub(super) fn resolve_z(
    domain_choice: Option<DomainChoice>,
    z_uom: Option<&str>,
    export: Option<&Picked>,
    z_column: Option<&Column>,
    z_domain: Option<Domain>,
    says: &mut Vec<Note>,
) -> Result<(Domain, String), Refusal> {
    let stated = export.and_then(Picked::stated_domain);
    if let Some((item, word)) = stated
        && item == HORIZON_ATTRIBUTE
        && domain_of(word).is_none()
    {
        return Err(Refusal::on(
            "file",
            format!(
                "the export's z is its {item} `{word}`: a value carried on the horizon, not its time or depth - this operation writes geometry, and `domain` cannot make it one"
            ),
        ));
    }
    let stated = stated.map(|(_, word)| word);

    let (domain, domain_source) = if let Some(choice) = domain_choice {
        let domain: Domain = choice.into();
        if let Some(word) = stated
            && let Some(other) = domain_of(word)
            && other != domain
        {
            says.push(Note {
                key: "domain-overridden",
                detail: format!(
                    "`domain` says {} and the export states {word}: `domain` is the caller's word and wins",
                    domain_word(domain)
                ),
            });
        }
        (domain, "`domain`".to_string())
    } else if let Some(word) = stated {
        let domain = domain_of(word).ok_or_else(|| {
            Refusal::on(
                "domain",
                format!(
                    "the export states the domain `{word}`, which is neither TIME nor DEPTH: give `domain`"
                ),
            )
        })?;
        (domain, format!("the export's stated domain ({word})"))
    } else if let Some(domain) = z_domain {
        (
            domain,
            "the template's property kind for z (two way time)".to_string(),
        )
    } else {
        return Err(Refusal::on(
            "domain",
            "nothing says whether z is a time or a depth: the export states no dataDomain (nor horizonAttribute) and the template's kind for z does not say - give `domain`",
        ));
    };
    if z_domain == Some(Domain::Time) && domain == Domain::Depth {
        return Err(Refusal::on(
            "domain",
            format!(
                "{domain_source} says depth, and the template declares z as a two way time (column `{}`)",
                z_column.map(|c| c.name.as_str()).unwrap_or("z")
            ),
        ));
    }

    let template_unit = z_column.and_then(|c| c.uom.as_deref().map(|u| (c.name.as_str(), u)));
    let (unit, unit_source) = match (z_uom.map(str::trim).filter(|u| !u.is_empty()), template_unit) {
        (Some(unit), template) => {
            if let Some((name, other)) = template
                && other != unit
            {
                says.push(Note {
                    key: "z-unit-overridden",
                    detail: format!(
                        "`zUom` says z is in `{unit}` and the template gives the column `{name}` in `{other}`: `zUom` is the caller's word and wins"
                    ),
                });
            }
            (unit.to_string(), "`zUom`".to_string())
        }
        (None, Some((name, unit))) => (
            unit.to_string(),
            format!("the unit of the template's column `{name}`"),
        ),
        (None, None) => {
            return Err(Refusal::on(
                "zUom",
                "the unit of z is stated nowhere - no `zUom`, and no unit on the template's column - and it is never assumed: a time in seconds read as milliseconds is a thousand times too small",
            ));
        }
    };

    let expected = match domain {
        Domain::Time => TIME_UNITS,
        Domain::Depth => LENGTH_UNITS,
    };
    if !expected.contains(&unit.as_str()) {
        let other = match domain {
            Domain::Time => LENGTH_UNITS,
            Domain::Depth => TIME_UNITS,
        };
        let why = if other.contains(&unit.as_str()) {
            format!(
                "which counts a {}",
                if domain == Domain::Time { "length" } else { "time" }
            )
        } else {
            "which is not a unit this operation knows".to_string()
        };
        return Err(Refusal::on(
            "zUom",
            format!(
                "{domain_source} says z is a {}, and {unit_source} gives it in `{unit}`, {why}: one of the two is wrong - say which with `domain` and `zUom`",
                domain_word(domain)
            ),
        ));
    }
    Ok((domain, unit))
}

/// The time unit a suggestion may look for a frame in: the template's, when it
/// is one.
fn unit_hint(bag: &Pieces) -> Option<String> {
    let (_, document) = documents(bag).find(|(name, _)| is_template(name))?;
    let text = String::from_utf8_lossy(document);
    let template = osdu::read(text.trim_start_matches('\u{feff}')).ok()?;
    let column = template
        .for_kind(TWT_KIND)
        .ok()
        .flatten()
        .or_else(|| template.for_kind(Z_KIND).ok().flatten())?;
    column
        .uom
        .clone()
        .filter(|unit| TIME_UNITS.contains(&unit.as_str()))
}

// ---------------------------------------------------------------- frame

/// The frame of the plan: a `crs` of the package, or a compound created here
/// whose vertical axis counts what the horizon counts.
pub(super) fn frame_for(
    params: &FrameParams,
    domain: Domain,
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
    // A named frame, or none at all - which `frame_in` carries as a blocked
    // plan rather than a refusal.
    let frame = support::frame_in(known, params, cx.identity, cx.when, rank)?;
    if params.crs.is_some() && frame.blocked.is_none() {
        check_named_axis(known, &frame.crs, domain, unit, says)?;
    }
    Ok(frame)
}

/// What a named frame says of its vertical axis, against what the horizon
/// counts - a time written in a frame that counts metres would be read as
/// metres.
pub(super) fn check_named_axis(
    known: &[&Known],
    crs: &Value,
    domain: Domain,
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
                domain_word(domain)
            ),
        });
        return Ok(());
    };
    let axis_unit = placement.vertical_axis_uom().unwrap_or_default();
    let counts_down = placement.vertical_direction == VerticalDirection::Down;
    let fits = match domain {
        Domain::Time => placement.vertical_quantity == VerticalQuantity::Time && axis_unit == unit,
        Domain::Depth => {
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
            "the frame counts {} {} in `{axis_unit}`, and the horizon's z is a {} in `{unit}`: a frame of the package must count the same way, or leave `crs` out and give `sourceEpsg` to create one",
            match placement.vertical_quantity {
                VerticalQuantity::Time => "a time",
                VerticalQuantity::Length => "a length",
            },
            if counts_down { "downwards" } else { "upwards" },
            domain_word(domain),
        ),
    ))
}

/// The compound over a projected system, with the vertical axis of the domain.
/// The same objects the `crs` operation writes for the same asks.
fn created_frame(
    params: &FrameParams,
    epsg: i64,
    domain: Domain,
    unit: &str,
    cx: &Context<'_>,
    rank: &mut usize,
) -> Result<Frame, Refusal> {
    if crate::crs::is_geographic(epsg) == Some(true) {
        return Err(Refusal::on(
            "sourceEpsg",
            format!(
                "EPSG:{epsg} measures degrees: a lattice is not reprojected, and a seismic survey is laid on a projected system - name its projected code"
            ),
        ));
    }
    if let Some(project) = params.project
        && project.0 != epsg
    {
        return Err(Refusal::on(
            "project",
            format!(
                "a lattice is written as it is, in the system it was picked in: placing EPSG:{epsg} into EPSG:{} would bend its axes - leave `project` out, or make it equal to `sourceEpsg`",
                project.0
            ),
        ));
    }
    let target = Target::Projected(epsg);
    let vertical = match params.vertical {
        Some(code) => Vertical::Epsg(code.0),
        None => Vertical::Unknown(format!(
            "the export does not state the datum its {} are counted from",
            match domain {
                Domain::Time => "times",
                Domain::Depth => "depths",
            }
        )),
    };
    let axis = match domain {
        Domain::Time => Axis::Time(unit.to_string()),
        Domain::Depth => {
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
    let built = crate::crs::build(&target, &vertical, &local, &names, |title| {
        energyml_eml_2_3::Citation {
            title: title.to_string(),
            originator: cx.when.originator.clone(),
            creation: cx.when.creation.clone(),
            format: energyml_core::CITATION_FORMAT.to_string(),
            ..Default::default()
        }
    })
    .map_err(|why| Refusal::on("zUom", why))?;
    let reference = built.reference();
    Ok(Frame {
        crs: energyml_core::json::write_value(&reference),
        objects: built.new_objects(),
        // Nothing is placed: the lattice is in the system it was picked in.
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

// -------------------------------------------------------------- writing

/// What names the survey: the title, the system and the lattice itself, so two
/// horizons picked on the same survey write the same survey objects.
pub(super) fn survey_seed(title: &str, crs: &Value, lattice: &seismic_lattice::Lattice) -> String {
    let mm = support::seed_mm;
    format!(
        "survey:{title}:{}:il{}/{}/{}:xl{}/{}/{}:{}:{}:{}:{}:{}:{}",
        crs["Uuid"].as_str().unwrap_or_default(),
        lattice.inline.first,
        lattice.inline.increment,
        lattice.inline.count,
        lattice.crossline.first,
        lattice.crossline.increment,
        lattice.crossline.count,
        mm(lattice.origin[0]),
        mm(lattice.origin[1]),
        mm(lattice.inline_step[0]),
        mm(lattice.inline_step[1]),
        mm(lattice.crossline_step[0]),
        mm(lattice.crossline_step[1]),
    )
}

/// The samples that are no lattice, as a `PointSetRepresentation`.
///
/// Written here and not through `pointset::write`: that writer numbers its
/// objects from rank 0 and makes its own frame, and a plan that already made
/// its time-axis compound would give two objects of one plan the same given
/// uuid.
#[allow(clippy::too_many_arguments)]
fn point_set(
    title: &str,
    points: Vec<[f64; 3]>,
    frame: &Frame,
    interpretation: Option<&Value>,
    file: &str,
    seed: &str,
    cx: &Context<'_>,
    rank: &mut usize,
) -> Result<(NewObject, Dataset, crate::operation::Made), Refusal> {
    let uuid = support::next_uuid(cx.identity, &format!("pointset:{seed}"), rank)?;
    let path = format!("/resqml22/{uuid}/points");
    let mut object = json!({
        "$type": "resqml22.PointSetRepresentation",
        "uuid": uuid,
        "schemaVersion": "2.2",
        "Citation": support::citation(cx.when, title),
        "NodePatchGeometry": [support::point_geometry(&frame.crs, file, &path, points.len())],
    });
    if let Some(reference) = interpretation {
        object["RepresentedObject"] = reference.clone();
    }
    let count = points.len();
    let shape = support::made_root(
        title,
        &uuid,
        support::one_patch("pointset", points, Topology::Points),
    );
    let values = support::flat_points(&shape.geometry);
    Ok((
        NewObject {
            uuid,
            qualified_type: "resqml22.PointSetRepresentation".to_string(),
            role: "representation".to_string(),
            title: title.to_string(),
            json: object,
        },
        Dataset {
            file: file.to_string(),
            path,
            dimensions: vec![count as i64, 3],
            values: Numbers::F64(values),
        },
        shape,
    ))
}

/// The two numbers that decide what a lattice is, checked before anything is
/// read: a tolerance of zero or less admits nothing, and one that is not a
/// number admits everything.
pub(super) fn check_tolerances(position_tolerance: f64, minimum_fill: f64) -> Result<(), Refusal> {
    if !(position_tolerance.is_finite() && position_tolerance > 0.0) {
        return Err(Refusal::on(
            "positionTolerance",
            format!("the tolerance must be a positive number - {position_tolerance} given"),
        ));
    }
    if !(minimum_fill.is_finite() && minimum_fill > 0.0 && minimum_fill <= 1.0) {
        return Err(Refusal::on(
            "minimumFill",
            format!("the least share of nodes reached must be above 0 and at most 1 - {minimum_fill} given"),
        ));
    }
    Ok(())
}

// ----------------------------------------------------------- suggestions

/// The bytes of the documents of the bag, with the name of their piece.
fn documents(bag: &Pieces) -> impl Iterator<Item = (&str, &[u8])> {
    bag.iter().filter_map(|(name, source)| match source {
        Source::Document { bytes, .. } => Some((name, bytes.as_slice())),
        _ => None,
    })
}

/// Whether a piece is the template's: named after the slot, as the binder
/// names them.
fn is_template(name: &str) -> bool {
    name == "template" || name.starts_with("template ")
}

/// The export in the bag, read as far as its header and its single values - the
/// head of the file, not its rows.
///
/// The first record only: the head of a file holding several says nothing of
/// the others, which is why the plan refuses a proposed name that belongs to
/// another record than the one `record` picks.
pub(super) fn export_in(bag: &Pieces) -> Option<Picked> {
    let (name, bytes) = documents(bag).find(|(name, _)| !is_template(name))?;
    let sample: Cow<'_, str> = String::from_utf8_lossy(&bytes[..bytes.len().min(64 * 1024)]);
    let head = head_of(&sample);
    if !openworks::recognises(head) {
        return None;
    }
    let mut export = openworks::read(name, head).ok()?;
    let record = export.records.swap_remove(0);
    Some(Picked {
        header: export.header,
        record,
        others: Vec::new(),
    })
}

/// A name proposed from the first record, kept while `record` picks another:
/// the title of one horizon written on another.
fn borrowed_name(picked: &Picked, params: &SeismicHorizonParams) -> Result<(), Refusal> {
    let chosen = horizon_name(&picked.record);
    let survey = picked.value("surveyName").map(str::trim).unwrap_or("");
    let title = params.naming.title();
    let title = title.trim();
    if title != chosen && picked.others.iter().any(|(horizon, _)| horizon == title) {
        return Err(Refusal::on(
            "title",
            format!(
                "`title` is `{title}`, the name of another horizon of the file than `{chosen}`, which is the one written - give `title` (the one proposed is read from the first horizon of the file)"
            ),
        ));
    }
    if params.survey == SurveyChoice::Write
        && let Some(given) = params.survey_title.as_deref().map(str::trim)
        && given != survey
        && picked.others.iter().any(|(_, other)| other == given)
    {
        return Err(Refusal::on(
            "surveyTitle",
            format!(
                "`surveyTitle` is `{given}`, the survey of another horizon of the file, while `{chosen}` is picked on `{survey}` - give `surveyTitle`"
            ),
        ));
    }
    Ok(())
}

/// The text up to the first `SUGGESTION_LINES` data lines, cut at a line end.
fn head_of(text: &str) -> &str {
    let mut data = 0usize;
    let mut end = 0usize;
    for line in text.split_inclusive('\n') {
        let line_start = line.trim_start().trim_start_matches('\u{feff}');
        if !line_start.is_empty() && !line_start.starts_with('#') {
            data += 1;
            if data > SUGGESTION_LINES {
                break;
            }
        }
        end += line.len();
    }
    &text[..end]
}

/// The code of `_P<digits>` in a system name, when it has one: the digits end at
/// a `_` or at the end of the name, and nothing else may follow them.
fn epsg_in(name: &str) -> Option<i64> {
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
