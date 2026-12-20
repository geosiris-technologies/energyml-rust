//! `seismic-horizons` - every horizon of one or several OpenWorks exports, as a
//! RESQML 2.2 package.
//!
//! By default **no survey is written**: each horizon is a `Grid2dRepresentation`
//! carrying its own quadrillage (a `Point3dLatticeArray` in the
//! `SupportingGeometry` of its `Point3dZValueArray`), like `seismic-horizon`.
//! Two options change that:
//!
//! - `surveyGrid` designates a survey grid of the package (an object, by its
//!   identity): every horizon is laid on it by a
//!   `Point3dFromRepresentationLatticeArray`, nothing is created and the grid is
//!   recorded as an input of the activity;
//! - `survey = write` writes **one survey per survey** the files name, shared by
//!   its horizons (twenty horizons of one survey then store the survey's
//!   coordinates once), as this operation did by default.
//!
//! # What is shared with `survey = write`, and on what proof
//!
//! - **The survey is named, never inferred**: by the `surveyName` of each
//!   record (or `surveyTitle`, which then names the one survey of the files).
//!   Two surveys that number their lines alike but are two surveys (the same
//!   inlines and crosslines on two other nodes) are never merged: they are
//!   two names. `surveyTitle` has no effect without `survey = write`.
//! - **The horizons of a survey must agree on what the indices mean.** Each
//!   horizon is measured on its own samples (`seismic_lattice::fit`); two of
//!   them share a survey only when they put every index at the same x, y, to
//!   `positionTolerance`, over the box they cover together. Otherwise the run
//!   is refused, naming the two horizons and the distance measured: a survey
//!   written from two different applications would put one of them somewhere
//!   its file never said.
//! - **The survey grid is the union of the horizons' index boxes**, on the
//!   finest numbering that has all their nodes. Each horizon is a
//!   `Grid2dRepresentation` laid on it: a start offset and a node count in the
//!   selection of the survey's nodes, and the heights it measured - nothing
//!   else. A node no horizon reached is a hole of that horizon, written as NaN.
//! - **A survey of the package is reused** when it is titled like the survey
//!   and maps the indices as the horizons do: no survey object is written and
//!   the horizons are laid on its grid. A horizon that runs outside that grid is
//!   refused - an object of the package is never modified silently.
//!
//! # What is the same as `seismic-horizon`
//!
//! The frame (`crs`, or `sourceEpsg`), the unit of z (`zUom`) and the domain
//! (`domain`), the tolerances, the data file, the template: one reading, shared
//! by both. What is different is stated below.
//!
//! # What this operation refuses, and why
//!
//! - **A horizon that is no lattice.** `seismic-horizon` falls back to a point
//!   set for it and says so. Here it is refused by name: a run that writes
//!   twenty grids and one cloud is a package nobody asked for, and the one
//!   file can still be written with `seismic-horizon` and `record`.
//! - **Two domains, or two units, in one run.** The frame counts one vertical
//!   quantity in one unit, and a horizon in time cannot be laid in a frame that
//!   counts metres. Two domains need two runs (provisional: a frame per domain
//!   could be created).
//! - **Two source systems.** Exports that name different cartographic systems
//!   cannot share a frame.
//! - **The same horizon twice with different rows.** Twice, row for row the
//!   same, is written once and said (`record-repeated`).
//! - **A horizon with no name**, or (with `survey = write`) no survey name when `surveyTitle` is not
//!   given: a horizon is titled by its `horizonName`, and a title chosen for it
//!   would be an invention.

use serde_json::Value;

use energyml_analysis::seismic_lattice::{self, Lattice, Tolerance};
use energyml_domain::provenance::Parameter;

use crate::declare::{Inputs, ObjectIn, Params, Suggestions};
use crate::openworks;
use crate::operation::{
    About, ActivityDraft, Category, Context, Dataset, Made, Need, NewObject, Note, Operation, Output, Plan,
    Refusal, Slot,
};
use crate::pieces::Pieces;

use super::media::Document;
use super::seismic_horizon::{
    DomainChoice, Picked, Read, SurveyChoice, bind, check_named_axis, check_tolerances, domain_word,
    export_in, frame_for, parse, resolve_z, suggest_frame, survey_seed, template_of, text_of,
};
use super::seismic_writer::{self, Designated, Domain, OnSurvey, Placement, Support};
use super::support;
use super::wells_from_table::frame_outputs;
use super::written::FrameParams;

/// The operation.
pub struct SeismicHorizons;

/// What `seismic-horizons` is told.
#[derive(Debug, Params)]
pub struct SeismicHorizonsParams {
    /// Where the coordinates are.
    #[param(flatten)]
    pub frame: FrameParams,
    /// the external file the arrays go into
    #[param(default = String::from("data.h5"))]
    pub data_file: String,
    /// the unit z is written in - `ms`, `s` for a time horizon, `m` for a depth one; left out, the template column's unit, and never assumed
    pub z_uom: Option<String>,
    /// whether z is a travel time or a depth, for every horizon; left out, each record's `dataDomain` (or its `horizonAttribute`, TIME or DEPTH) - and the records must then agree
    pub domain: Option<DomainChoice>,
    /// whether surveys are written: `none` (the default) writes none, and each horizon's grid carries its own quadrillage (or is laid on `surveyGrid`); `write` writes one survey per survey the files name, shared by its horizons, and lays them on it
    #[param(default = SurveyChoice::Absent, optional)]
    pub survey: SurveyChoice,
    /// only with `survey` = `write`: the title of the one survey the files are picked on; left out, each record's `surveyName`. Given, it names the survey of every record, and the records may not name two different ones. It has no effect otherwise
    pub survey_title: Option<String>,
    /// the worst distance allowed between a sample and the node its horizon's lattice puts it at, and between two horizons' positions of one index, in the unit of the plane of the frame
    #[param(default = 0.001, optional, min = 0.0)]
    pub position_tolerance: f64,
    /// the least share of a horizon's lattice nodes its samples must reach, from 0 to 1, for it to be a grid and not a scatter
    #[param(default = 0.25, optional, min = 0.0, max = 1.0)]
    pub minimum_fill: f64,
}

/// What `seismic-horizons` takes.
#[derive(Debug, Inputs)]
pub struct SeismicHorizonsInputs {
    /// the horizon exports, each carried as bytes and read as UTF-8 text - OpenWorks ASCII exports, each holding one or several horizons; every horizon of every file is written
    #[input(least = 1)]
    pub files: Vec<Document>,
    /// the OSDU column template of the files (a ColumnBasedTableTemplate or a File.TabularData, as JSON) - it says which column is x, y and z, in which unit; name it `template=`
    pub template: Option<Document>,
    /// an existing survey, designated as an object: its 2D grid (a Grid2dRepresentation laid out as a point lattice). Every horizon is laid on it by a Point3dFromRepresentationLatticeArray, nothing is created, and the object is recorded as an input of the activity. Refused when the object is not a grid with a lattice, or when a horizon's nodes do not fall on its nodes (to `positionTolerance`). Not with `survey` = `write`
    #[input(types = "resqml22.Grid2dRepresentation")]
    pub survey_grid: Option<ObjectIn>,
    /// only with `survey` = `write`: the seismic lattice features, their generic interpretations and the grids of the package; a survey of a survey's title found here, whose grid maps the indices to x, y as the horizons do, is reused - the horizons are laid on its grid and no survey is written; a horizon that runs outside that grid is refused
    #[input(
        types = "resqml22.SeismicLatticeFeature, resqml22.GenericFeatureInterpretation, resqml22.Grid2dRepresentation",
        every
    )]
    pub existing: Vec<ObjectIn>,
}

/// One horizon read: what names it, where it came from, and the lattice its
/// samples were measured to lie on.
struct Horizon {
    name: String,
    survey: String,
    file: String,
    line: usize,
    /// What was read, kept to tell a repeated record from a different one.
    read: Read,
    /// The domain and the unit of z it was resolved to, to compare a repeat's.
    domain: Domain,
    unit: String,
    lattice: Lattice,
}

impl Horizon {
    /// Where it is in the files, for a refusal.
    fn place(&self) -> String {
        format!("`{}` line {}", self.file, self.line)
    }
}

/// A refusal that names the horizon it is about.
fn located(mut refusal: Refusal, place: &str, name: &str) -> Refusal {
    refusal.message = format!("{place}, horizon `{name}`: {}", refusal.message);
    refusal
}

/// What a survey is laid out as, once decided.
struct Laid {
    /// The survey's lattice (its geometry, no height) and the reference to its
    /// grid; `None` when the horizons carry their own quadrillage.
    survey: Option<(Lattice, Value)>,
    /// The reference to the frame.
    crs: Value,
    /// Where each horizon sits on the survey, in the order of the survey's
    /// members; empty when there is no survey.
    placements: Vec<Placement>,
}

impl Operation for SeismicHorizons {
    type Params = SeismicHorizonsParams;
    type Inputs = SeismicHorizonsInputs;

    fn about(&self) -> About {
        About {
            name: "seismic-horizons",
            describe: "every horizon of one or several seismic horizon exports, each a grid carrying its own quadrillage (no survey is written); `surveyGrid` lays them on an existing survey grid, `survey = write` writes one survey per survey, shared by its horizons",
            category: Category::Create,
            makes: &[
                "resqml22.Grid2dRepresentation",
                "resqml22.SeismicLatticeFeature",
                "resqml22.GenericFeatureInterpretation",
                "resqml22.BoundaryFeature",
                "resqml22.HorizonInterpretation",
            ],
            recipe: "seismic-horizons",
            represents: None,
        }
    }

    /// The frame, proposed from the first file; no name is, since every horizon
    /// is named by its own record.
    fn suggest(&self, bag: &Pieces, slots: &mut Suggestions<'_>) {
        if let Some(read) = export_in(bag) {
            suggest_frame(bag, slots, &read);
        }
    }

    fn plan(
        &self,
        inputs: SeismicHorizonsInputs,
        params: SeismicHorizonsParams,
        cx: &Context<'_>,
    ) -> Result<Plan, Refusal> {
        check_tolerances(params.position_tolerance, params.minimum_fill)?;
        if inputs.files.is_empty() {
            return Err(Refusal::on(
                "files",
                "no file is given: at least one export is needed",
            ));
        }
        let template = match &inputs.template {
            Some(document) => Some(template_of(document)?),
            None => None,
        };
        let mut says: Vec<Note> = Vec::new();
        let tolerance = Tolerance {
            position: params.position_tolerance,
            fill: params.minimum_fill,
            ..Tolerance::default()
        };
        let survey_override = params
            .survey_title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty());
        // What a run does about a survey: none by default.
        let write = params.survey == SurveyChoice::Write;
        if write && inputs.survey_grid.is_some() {
            return Err(Refusal::on(
                seismic_writer::GRID_SLOT,
                "`surveyGrid` designates a survey that exists, and `survey` = `write` writes one: the horizons are laid on one or the other - leave `survey` out, or leave `surveyGrid` out",
            ));
        }
        if !write && survey_override.is_some() {
            says.push(Note {
                key: "survey-title-unused",
                detail: "`surveyTitle` is given and `survey` is `none`: no survey is written or looked for, so the title has no effect (it names the survey only with `survey` = `write`)".to_string(),
            });
        }

        // 1. Read every record of every file, each measured on its own.
        let mut horizons: Vec<Horizon> = Vec::new();
        let mut resolved: Option<(Domain, String, String)> = None;
        let mut system: Option<(String, String)> = None;
        let mut stated_surveys: Vec<String> = Vec::new();
        for file in &inputs.files {
            let text = text_of("files", file)?;
            if !openworks::recognises(text) {
                return Err(Refusal::on(
                    "files",
                    format!(
                        "`{}` is not an OpenWorks ASCII export (no `Item:` declaration in its leading comment block): this operation reads exports, which name their horizons - a table holds one horizon with no name, and `seismic-horizon` reads it",
                        file.file
                    ),
                ));
            }
            let export = openworks::read(&file.file, text).map_err(|why| Refusal::on("files", why))?;
            let openworks::Export {
                header,
                preamble,
                records,
            } = export;
            for (line, stray) in &preamble {
                says.push(Note {
                    key: "preamble-set-aside",
                    detail: format!(
                        "line {line} of `{}` (`{stray}`) stands before the comment block: it is no part of the export and was set aside",
                        file.file
                    ),
                });
            }
            if let Some(section) = header.section.as_deref()
                && section.trim_start().to_ascii_lowercase().starts_with("2d")
            {
                return Err(Refusal::on(
                    "files",
                    format!(
                        "`{}` is a `{section}` export: a 2D line has no inline and crossline numbering, so it is no lattice - this operation reads 3D horizon exports",
                        file.file
                    ),
                ));
            }
            let stated_system = header
                .source_system
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty());
            if let Some(found) = stated_system {
                match &system {
                    Some((first_file, first)) if first != found => {
                        return Err(Refusal::on(
                            "files",
                            format!(
                                "`{first_file}` is in the system `{first}` and `{}` in `{found}`: horizons of two systems cannot share a frame - translate them apart",
                                file.file
                            ),
                        ));
                    }
                    Some(_) => {}
                    None => system = Some((file.file.clone(), found.to_string())),
                }
            }

            for record in records {
                let line = record.start;
                let place = format!("`{}` line {line}", file.file);
                let Some(name) = record
                    .value("horizonName")
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                else {
                    return Err(Refusal::on(
                        "files",
                        format!(
                            "{place}: the record has no `horizonName`: a horizon is titled by its name, and a title chosen for it would be an invention"
                        ),
                    ));
                };
                let stated = record
                    .value("surveyName")
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string);
                if let Some(named) = &stated
                    && !stated_surveys.contains(named)
                {
                    stated_surveys.push(named.clone());
                }
                // Without `survey` = `write` no survey is written, so no name
                // is needed: the survey stated (or none) only tells two
                // records of one name apart.
                let survey = match (write, survey_override, stated) {
                    (false, _, stated) => stated.unwrap_or_default(),
                    (true, Some(title), _) => title.to_string(),
                    (true, None, Some(named)) => named,
                    (true, None, None) => {
                        return Err(Refusal::on(
                            "surveyTitle",
                            format!(
                                "{place}: the horizon `{name}` has no `surveyName`, and `surveyTitle` is not given: a horizon is laid on a named survey, and one chosen for it would merge what may be two surveys"
                            ),
                        ));
                    }
                };

                // The same horizon of the same survey, seen again.
                if let Some(first) = horizons
                    .iter()
                    .find(|one| one.name == name && one.survey == survey)
                {
                    if first.read.table().rows == record.table.rows {
                        // Same rows, but not necessarily the same domain and unit: the
                        // header or the record around them may state another, and
                        // dropping the repeat would then drop that statement unsaid.
                        let again = Read::Export(Box::new(Picked {
                            header: header.clone(),
                            record,
                            others: Vec::new(),
                        }));
                        let again_columns = bind(again.table(), template.as_ref())
                            .map_err(|why| located(why, &place, &name))?;
                        let again_picked = match &again {
                            Read::Export(picked) => Some(picked.as_ref()),
                            Read::Table(_) => None,
                        };
                        let (again_domain, again_unit) = resolve_z(
                            params.domain,
                            params.z_uom.as_deref(),
                            again_picked,
                            again_columns.z_column.as_ref(),
                            again_columns.z_domain,
                            &mut Vec::new(),
                        )
                        .map_err(|why| located(why, &place, &name))?;
                        if again_domain != first.domain || again_unit != first.unit {
                            return Err(Refusal::on(
                                "domain",
                                format!(
                                    "the horizon `{name}` of the survey `{survey}` is read twice with the same rows, but {} states a {} in `{}` and {place} a {} in `{again_unit}`: which one is meant is not for this operation to choose",
                                    first.place(),
                                    domain_word(first.domain),
                                    first.unit,
                                    domain_word(again_domain)
                                ),
                            ));
                        }
                        says.push(Note {
                            key: "record-repeated",
                            detail: format!(
                                "the horizon `{name}` of the survey `{survey}` is read twice, at {} and {place}, row for row the same: it is written once",
                                first.place()
                            ),
                        });
                        continue;
                    }
                    return Err(Refusal::on(
                        "files",
                        format!(
                            "the horizon `{name}` of the survey `{survey}` is read twice with different rows, at {} and {place}: which one is the horizon is not for this operation to choose",
                            first.place()
                        ),
                    ));
                }

                let read = Read::Export(Box::new(Picked {
                    header: header.clone(),
                    record,
                    others: Vec::new(),
                }));
                let columns =
                    bind(read.table(), template.as_ref()).map_err(|why| located(why, &place, &name))?;
                let samples = parse(&file.file, &read, &columns)?;
                if samples.is_empty() {
                    return Err(Refusal::on(
                        "files",
                        format!("{place}: the horizon `{name}` has no data row: nothing to measure"),
                    ));
                }
                let picked = match &read {
                    Read::Export(picked) => Some(picked.as_ref()),
                    Read::Table(_) => None,
                };
                let (domain, unit) = resolve_z(
                    params.domain,
                    params.z_uom.as_deref(),
                    picked,
                    columns.z_column.as_ref(),
                    columns.z_domain,
                    &mut says,
                )
                .map_err(|why| located(why, &place, &name))?;
                if let Some((first_domain, first_unit, first)) = resolved.as_ref()
                    && (*first_domain != domain || *first_unit != unit)
                {
                    return Err(Refusal::on(
                        "domain",
                        format!(
                            "{first} is a {} in `{first_unit}` and the horizon `{name}` ({place}) is a {} in `{unit}`: one frame counts one vertical quantity in one unit, so a run holds one - translate them apart",
                            domain_word(*first_domain),
                            domain_word(domain)
                        ),
                    ));
                }
                if resolved.is_none() {
                    resolved = Some((domain, unit.clone(), format!("the horizon `{name}` ({place})")));
                }
                let lattice = seismic_lattice::fit(&samples, tolerance).map_err(|why| {
                    Refusal::on(
                        "files",
                        format!(
                            "{place}: the horizon `{name}` is not a lattice ({why}): this operation writes grids only - `seismic-horizon` with `record` writes such a horizon as a point set"
                        ),
                    )
                })?;
                horizons.push(Horizon {
                    name,
                    survey,
                    file: file.file.clone(),
                    line,
                    read,
                    domain,
                    unit,
                    lattice,
                });
            }
        }
        if write
            && let Some(title) = survey_override
            && stated_surveys.len() > 1
        {
            return Err(Refusal::on(
                "surveyTitle",
                format!(
                    "`surveyTitle` is `{title}`, and the records name {} different surveys ({}): one title cannot name them all - leave it out",
                    stated_surveys.len(),
                    stated_surveys
                        .iter()
                        .map(|name| format!("`{name}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
        let Some((domain, unit, _)) = resolved else {
            return Err(Refusal::on("files", "no horizon was read"));
        };

        // 2. Group by survey, in the order the files name them.
        let mut surveys: Vec<(String, Vec<usize>)> = Vec::new();
        for (at, horizon) in horizons.iter().enumerate() {
            match surveys.iter_mut().find(|(title, _)| *title == horizon.survey) {
                Some((_, members)) => members.push(at),
                None => surveys.push((horizon.survey.clone(), vec![at])),
            }
        }
        // A survey of the package is looked for by title only with `survey` =
        // `write`; a grid the caller designated is laid on by every horizon.
        let reused: Vec<Option<seismic_writer::Existing>> = surveys
            .iter()
            .map(|(title, _)| {
                if write {
                    seismic_writer::existing_survey(title, &inputs.existing, params.position_tolerance)
                } else {
                    Ok(None)
                }
            })
            .collect::<Result<_, _>>()?;
        let designated: Option<Designated> = inputs
            .survey_grid
            .as_ref()
            .map(|one| seismic_writer::designated_grid(one, params.position_tolerance))
            .transpose()?;

        // 3. The frame, once, when a horizon is to be written in a frame of its own
        // making (no grid designated, no survey of the package to take it from).
        let mut rank = 0usize;
        let known = cx.known();
        let mut objects: Vec<NewObject> = Vec::new();
        let mut datasets: Vec<Dataset> = Vec::new();
        let mut shapes: Vec<Made> = Vec::new();
        let frame = if designated.is_none() && reused.iter().any(Option::is_none) {
            let frame = frame_for(&params.frame, domain, &unit, &known, cx, &mut rank, &mut says)?;
            objects.extend(frame.objects.iter().cloned());
            Some(frame)
        } else {
            None
        };
        let mut parameters: Vec<Parameter> = frame
            .as_ref()
            .map(|frame| frame.parameters.clone())
            .unwrap_or_default();
        parameters.push(Parameter::Text {
            title: "zUom".to_string(),
            value: unit.clone(),
        });
        parameters.push(Parameter::Text {
            title: "domain".to_string(),
            value: domain_word(domain).to_string(),
        });

        // The frame of a designated grid is the grid's, taken once and
        // recorded as `crs`; the grid is an input of the activity.
        let designated_frame = match &designated {
            Some(target) => {
                let frame = seismic_writer::reused_frame(
                    &target.grid.title,
                    &target.crs,
                    &params.frame,
                    &known,
                    &mut says,
                )?;
                check_named_axis(&known, &frame.crs, domain, &unit, &mut says)?;
                parameters.extend(frame.parameters.iter().cloned());
                parameters.push(Parameter::Object {
                    title: "input".to_string(),
                    reference: target.grid.dor(),
                });
                says.push(Note {
                    key: "survey-designated",
                    detail: format!(
                        "the horizons are laid on the grid `{}` the caller designated: nothing of a survey is written",
                        target.grid.title
                    ),
                });
                Some(frame)
            }
            None => None,
        };

        // 4. One survey at a time: decided, written or reused, then its horizons.
        // `reusedSurveyCount` counts the surveys of the package found by title;
        // a designated grid is recorded as the `input`, not counted there.
        let (mut written_surveys, mut reused_surveys, mut node_total, mut hole_total) =
            (0usize, 0usize, 0usize, 0usize);
        // A survey of the package may be the frame of several groups: its
        // `crs` is recorded once.
        let mut crs_recorded = designated_frame.is_some() || parameters.iter().any(|p| p.title() == "crs");
        let mut residual = 0.0_f64;
        for ((title, members), existing) in surveys.iter().zip(&reused) {
            let laid = if let (Some(target), Some(frame)) = (&designated, &designated_frame) {
                let placements = members
                    .iter()
                    .map(|&at| {
                        let horizon = &horizons[at];
                        seismic_writer::laid_on_grid(
                            target,
                            &horizon.lattice,
                            &format!("the horizon `{}` ({})", horizon.name, horizon.place()),
                            params.position_tolerance,
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Laid {
                    survey: Some((target.lattice.clone(), target.grid.dor())),
                    crs: frame.crs.clone(),
                    placements,
                }
            } else {
                match existing {
                    Some(existing) => {
                        reused_surveys += 1;
                        let reused_frame = seismic_writer::reused_frame(
                            &existing.feature.title,
                            &existing.crs,
                            &params.frame,
                            &known,
                            &mut says,
                        )?;
                        check_named_axis(&known, &reused_frame.crs, domain, &unit, &mut says)?;
                        if !crs_recorded {
                            parameters.extend(reused_frame.parameters.iter().cloned());
                            crs_recorded = true;
                        }
                        let placements = members
                            .iter()
                            .map(|&at| {
                                let horizon = &horizons[at];
                                seismic_writer::laid_on(
                                    existing,
                                    &horizon.lattice,
                                    &format!("the horizon `{}` ({})", horizon.name, horizon.place()),
                                    params.position_tolerance,
                                )
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        says.push(Note {
                        key: "survey-reused",
                        detail: format!(
                            "the survey `{}` of the package is reused: its {} horizon(s) are laid on its grid `{}` and no survey object is written",
                            existing.feature.title,
                            members.len(),
                            existing.grid.title
                        ),
                    });
                        Laid {
                            survey: Some((existing.lattice.clone(), existing.grid.dor())),
                            crs: reused_frame.crs,
                            placements,
                        }
                    }
                    None if !write => {
                        // The default: no survey. Each horizon states its own
                        // quadrillage, in the one frame of the run.
                        let frame = frame
                            .as_ref()
                            .expect("a frame is made when no survey is to be taken from the package");
                        Laid {
                            survey: None,
                            crs: frame.crs.clone(),
                            placements: Vec::new(),
                        }
                    }
                    None => {
                        written_surveys += 1;
                        let frame = frame
                            .as_ref()
                            .expect("a frame is made when a survey is to be written");
                        let reference = &horizons[members[0]];
                        for &at in &members[1..] {
                            let horizon = &horizons[at];
                            let measured = seismic_writer::gap(&reference.lattice, &horizon.lattice);
                            if measured.distance > params.position_tolerance {
                                return Err(Refusal::on(
                                    "files",
                                    format!(
                                        "the horizons `{}` ({}) and `{}` ({}) are both on the survey `{title}` and do not put the indices where the other does: at inline {}, crossline {} their nodes are {:.3} apart, and the tolerance is {} - two numberings are two surveys: give one of them its own `surveyName`",
                                        reference.name,
                                        reference.place(),
                                        horizon.name,
                                        horizon.place(),
                                        measured.inline,
                                        measured.crossline,
                                        measured.distance,
                                        params.position_tolerance
                                    ),
                                ));
                            }
                        }
                        let lattices: Vec<&Lattice> =
                            members.iter().map(|&at| &horizons[at].lattice).collect();
                        let lattice = seismic_writer::union(&lattices);
                        let seed = survey_seed(title, &frame.crs, &lattice);
                        let survey =
                            seismic_writer::survey(title, &lattice, &frame.crs, &seed, cx, &mut rank)?;
                        let placements = members
                        .iter()
                        .map(|&at| {
                            let horizon = &horizons[at];
                            seismic_writer::place(&lattice, &horizon.lattice).map_err(|why| {
                                Refusal::on(
                                    "files",
                                    format!(
                                        "the horizon `{}` ({}) does not fit the survey `{title}` written for it: {why}",
                                        horizon.name,
                                        horizon.place()
                                    ),
                                )
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                        objects.extend(survey.objects);
                        for note in survey.says {
                            says.push(Note {
                                key: note.key,
                                detail: format!("survey `{title}`: {}", note.detail),
                            });
                        }
                        Laid {
                            survey: Some((lattice, survey.grid)),
                            crs: frame.crs.clone(),
                            placements,
                        }
                    }
                }
            };

            for (n, &at) in members.iter().enumerate() {
                let horizon = &horizons[at];
                let seed = cx.seed(&format!("{title}/{}", horizon.name));
                // On a survey: the grid named and the horizon's place on it.
                // Without one: the horizon's own quadrillage.
                let on = laid.survey.as_ref().map(|(lattice, _)| OnSurvey {
                    survey: lattice,
                    at: laid.placements[n],
                });
                let base = match &laid.survey {
                    Some((_, grid)) => Support::Laid {
                        grid,
                        on: on.as_ref(),
                    },
                    None => Support::Own,
                };
                let written = seismic_writer::horizon_on(
                    &horizon.name,
                    &horizon.lattice,
                    base,
                    &laid.crs,
                    None,
                    domain,
                    &params.data_file,
                    &seed,
                    cx,
                    &mut rank,
                )?;
                objects.extend(written.objects);
                datasets.extend(written.datasets);
                // Several roots in one plan: each its own rank.
                let mut shape = written.shape;
                shape.id = shapes.len().to_string();
                shapes.push(shape);
                // The survey's own notes say the orthogonality once; a horizon
                // adds its holes, under its name.
                // Without a survey there is no note of its own: a horizon says
                // its orthogonality itself.
                let own = laid.survey.is_none();
                for note in written
                    .says
                    .into_iter()
                    .filter(|note| note.key == "holes" || (own && note.key == "lattice-not-orthogonal"))
                {
                    says.push(Note {
                        key: note.key,
                        detail: format!("`{}`: {}", horizon.name, note.detail),
                    });
                }
                node_total += horizon.lattice.inline.count * horizon.lattice.crossline.count;
                hole_total += horizon.lattice.holes;
                residual = residual.max(horizon.lattice.max_residual);
            }
        }

        let count = |title: &str, value: usize| Parameter::Double {
            title: title.to_string(),
            value: value as f64,
            uom: None,
        };
        parameters.push(count("horizonCount", horizons.len()));
        parameters.push(count("surveyCount", written_surveys));
        parameters.push(count("reusedSurveyCount", reused_surveys));
        parameters.push(count("nodeCount", node_total));
        parameters.push(count("holes", hole_total));
        parameters.push(Parameter::Double {
            title: "maxResidual".to_string(),
            value: residual,
            uom: None,
        });

        // What was read, then what the frame said - each note once.
        let mut all: Vec<Note> = Vec::new();
        let frame_says = frame.iter().flat_map(|frame| frame.says.iter().cloned());
        for note in says.into_iter().chain(frame_says) {
            if !all
                .iter()
                .any(|seen| seen.key == note.key && seen.detail == note.detail)
            {
                all.push(note);
            }
        }

        Ok(Plan {
            media: Vec::new(),
            blocked: frame.as_ref().and_then(|frame| frame.blocked.clone()),
            objects,
            datasets,
            shapes,
            activity: ActivityDraft {
                recipe: "seismic-horizons",
                title: format!(
                    "seismic-horizons → {} horizon(s) on {} survey(s)",
                    horizons.len(),
                    surveys.len()
                ),
                seed: cx.seed("seismic-horizons"),
                parameters,
            },
            says: all,
            dropped: Vec::new(),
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
            count("horizonCount", "horizons written, each a grid on its survey"),
            count(
                "surveyCount",
                "surveys written - one per survey the files name and the package does not hold",
            ),
            count(
                "reusedSurveyCount",
                "surveys of the package, found by title (`survey` = `write`), the horizons were laid on - a designated `surveyGrid` is the `input`, not counted here",
            ),
            count("nodeCount", "nodes of the horizons written, holes included"),
            count("holes", "nodes of the horizons no sample reached, written as NaN"),
            count(
                "maxResidual",
                "the worst distance between a sample and its node, over the horizons, in the unit of the plane of the frame",
            ),
        ])
    }

    fn gives(&self) -> Vec<Output> {
        let mut out = vec![
            Output {
                role: "survey",
                types: &["resqml22.SeismicLatticeFeature"],
                least: 0,
                most: None,
                describe: "only with `survey` = `write`: a seismic survey written for the horizons, with its inline and crossline numbers - one per survey the package does not hold",
            },
            Output {
                role: "survey-interpretation",
                types: &["resqml22.GenericFeatureInterpretation"],
                least: 0,
                most: None,
                describe: "only with `survey` = `write`: the interpretation of a survey written",
            },
            Output {
                role: "survey-grid",
                types: &["resqml22.Grid2dRepresentation"],
                least: 0,
                most: None,
                describe: "only with `survey` = `write`: the nodes of a survey written, as a grid over the union of its horizons' index boxes, which the horizons borrow their x and y from",
            },
            Output {
                role: "feature",
                types: &["resqml22.BoundaryFeature"],
                least: 1,
                most: None,
                describe: "the feature of each horizon",
            },
            Output {
                role: "interpretation",
                types: &["resqml22.HorizonInterpretation"],
                least: 1,
                most: None,
                describe: "the interpretation of each horizon, with its domain",
            },
            Output {
                role: "representation",
                types: &["resqml22.Grid2dRepresentation"],
                least: 1,
                most: None,
                describe: "each horizon: a grid carrying its own quadrillage, or laid on the nodes of its survey (designated or written) and holding only its heights",
            },
        ];
        out.extend(frame_outputs(false));
        out
    }
}
