//! `fault-polygons` - the closed polygons of an OpenWorks `MappingPolygon`
//! export, as a `PolylineSetRepresentation` of closed lines that represents a
//! horizon interpretation.
//!
//! # What the file is
//!
//! A set of polygons an interpretation project draws on a horizon around its
//! faults - each a ring of `x y z` points, z a travel time or a depth - and
//! exports under a header that **describes itself**: where each field of each
//! record sits ([`crate::openworks_polygons`]). Nothing here counts columns; the
//! header says, and every departure from it is refused with its line - a point
//! count that is not the one the polygon declares first among them.
//!
//! # What is written
//!
//! - one **`PolylineSetRepresentation`** holding the polygons as **closed**
//!   polylines, in **one patch**. A patch is what a reader addresses as one
//!   piece of a surface; polygons are separate rings of one set, and a patch
//!   each would add a dataset per ring and no meaning. The ring a polygon
//!   repeats at its end is dropped (RESQML does not repeat the first node); a
//!   polygon whose ends do not coincide is still written as a ring, its closing
//!   segment implied, and the plan counts and says it;
//! - polygons of **different types** (`polygonType`, `polygonSetDatatype`) are
//!   written as one set each, under one interpretation: the type is a property
//!   of the set, and mixing two meanings in one would lose which is which;
//! - the interpretation: a `HorizonInterpretation` of the package when
//!   `interpretation` names one, else a `BoundaryFeature` and a
//!   `HorizonInterpretation` made here, titled from the export (the surface
//!   name, else the polygon set's), with the `Domain` the export states;
//! - what the file says that no field of the schema carries goes into
//!   `ExtensionNameValue`s of the set - the type, the data source, the working
//!   datum, the project's polygon sequence numbers and the fault each polygon is
//!   said to belong to when it says one - so that nothing the export recognises
//!   is lost. A value the project writes where it does not know (`UNKNOWN`) is
//!   not written, and the plan says how many were left out.
//!
//! # `LineRole`: a choice, and its reason
//!
//! RESQML 2.2 has no `LineRole` for a fault polygon. The list it has is: fault
//! center line, pick, inner ring, outer ring, trajectory, interpretation line,
//! contact, depositional line, erosion line and contouring. An `EXCLUSIVE`
//! polygon around a fault is the area where the horizon is **not** defined - a
//! hole in the surface - and *inner ring* is *« Closed polyline that delineates
//! a hole in a surface patch »* (Structural.xsd), so it is the role written.
//! TODO(verify): that `EXCLUSIVE` means the horizon is absent inside the
//! polygon, which no document of the format available here says; the type is
//! kept in the extension so that a reader is not bound to this choice.
//!
//! # What is never assumed
//!
//! The domain is `domain`, else the one the export states (refused when its
//! records state two). The unit of z is `zUom`, else the export's default unit
//! for that domain, never assumed. The unit of the coordinates must be metres.
//! The projected system is `sourceEpsg` or a `crs` of the package; the EPSG
//! code the export states - or, failing that, the `_P<code>` of its system's
//! name - is only **proposed**, and a different code given is the caller's word
//! and said.

use serde_json::{Value, json};

use energyml_domain::provenance::Parameter;
use energyml_eml_2_3 as eml;
use energyml_geometry::geometry::{Geometry, Patch, Topology};

use crate::crs::Axis;
use crate::declare::{CrsRef, Inputs, InterpretationRef, Params, Suggestions, Title, TypeName};
use crate::openworks_polygons::{self, Export, Polygon};
use crate::operation::{
    About, ActivityDraft, Category, Context, Need, NewObject, Note, Operation, Plan, Refusal, Slot,
};
use crate::pieces::{Known, Pieces};

use super::fault_sticks::{
    FaultDomain, documents, domain_of, epsg_in, frame_for, merged_notes, resolve_domain, resolve_unit,
    shifted, text_of, unit_code,
};
use super::media::Document;
use super::polylines::{self, PolylinesInputs};
use super::support;
use super::written::{FrameParams, NamingParams, NewFeatureParams, RepresentedParams, Written};

/// The operation.
pub struct FaultPolygons;

/// What `fault-polygons` is told.
#[derive(Debug, Params)]
pub struct FaultPolygonsParams {
    /// Where the coordinates are.
    #[param(flatten)]
    pub frame: FrameParams,
    /// What the polygons represent, when named.
    #[param(flatten)]
    pub represented: RepresentedParams,
    /// The title and the file.
    #[param(flatten)]
    pub naming: NamingParams,
    /// the unit z is written in - `ms`, `s` for a time, `m` for a depth; left out, the export's default unit for its domain, and never assumed
    pub z_uom: Option<String>,
    /// whether z is a travel time or a depth; left out, the domain the export states
    pub domain: Option<FaultDomain>,
}

/// What `fault-polygons` takes.
#[derive(Debug, Inputs)]
pub struct FaultPolygonsInputs {
    /// the polygon export, carried as bytes and read as UTF-8 text - an OpenWorks `MappingPolygon` export, whose header says where each field is
    pub file: Document,
}

/// The values a project writes where it does not know.
const NOT_STATED: &[&str] = &["unknown"];

/// Whether a value says something: not empty, not the project's way of saying it
/// does not know.
fn stated(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && !NOT_STATED.iter().any(|word| value.eq_ignore_ascii_case(word))
}

/// An `ExtensionNameValue`, as the writers of this crate write one.
fn extension(name: &str, value: &str, description: &str) -> Value {
    energyml_core::json::write_value(&eml::ExtensionNameValue {
        name: name.to_string(),
        value: eml::StringMeasure {
            value: value.to_string(),
            ..Default::default()
        },
        description: Some(description.to_string()),
        ..Default::default()
    })
}

/// The one domain the records state, or the refusal naming two that differ.
fn stated_domain(file: &str, export: &Export) -> Result<Option<(String, String)>, Refusal> {
    let mut found: Option<(String, String)> = None;
    let mut every: Vec<(String, String)> = Vec::new();
    if !export.set.depth_domain.is_empty() {
        every.push((export.set.depth_domain.clone(), "the set record".to_string()));
    }
    for polygon in &export.polygons {
        if !polygon.depth_domain.is_empty() {
            every.push((
                polygon.depth_domain.clone(),
                format!("the polygon at line {}", polygon.line),
            ));
        }
    }
    for (word, from) in every {
        match &found {
            None => found = Some((word, from)),
            Some((first, first_from)) if !first.eq_ignore_ascii_case(&word) => {
                return Err(Refusal::on(
                    "file",
                    format!(
                        "{file}: {first_from} states the domain `{first}` and {from} states `{word}`: one run writes one - split the export"
                    ),
                ));
            }
            Some(_) => {}
        }
    }
    Ok(found)
}

/// One polygon, ready to write.
struct Ring<'a> {
    polygon: &'a Polygon,
    /// Whether it repeats its first point as its last.
    repeats: bool,
}

impl Ring<'_> {
    /// The points a ring has, once the repeat is dropped.
    fn distinct(&self) -> usize {
        self.polygon.points.len() - usize::from(self.repeats)
    }
}

impl Operation for FaultPolygons {
    type Params = FaultPolygonsParams;
    type Inputs = FaultPolygonsInputs;

    fn about(&self) -> About {
        About {
            name: "fault-polygons",
            describe: "the polygons of an OpenWorks polygon export as closed polylines representing a horizon interpretation, with their type kept",
            category: Category::Faults,
            makes: &[
                "resqml22.PolylineSetRepresentation",
                "resqml22.BoundaryFeature",
                "resqml22.HorizonInterpretation",
            ],
            recipe: "fault-polygons",
            represents: Some(("resqml22.BoundaryFeature", "resqml22.HorizonInterpretation")),
        }
    }

    /// Proposals read from the bag only: the names and the projection the export
    /// states about itself, and a frame of the package that fits.
    fn suggest(&self, bag: &Pieces, slots: &mut Suggestions<'_>) {
        super::written::suggest_written(
            bag,
            Some(("resqml22.BoundaryFeature", "resqml22.HorizonInterpretation")),
            slots,
        );
        let Some((name, bytes)) = documents(bag).next() else {
            return;
        };
        let sample = String::from_utf8_lossy(&bytes[..bytes.len().min(256 * 1024)]);
        if !openworks_polygons::recognises(&sample) {
            return;
        }
        let Ok((header, set)) = openworks_polygons::head(name, &sample) else {
            return;
        };
        let title = [&set.surface_name, &set.polygon_set_name]
            .into_iter()
            .find(|candidate| stated(candidate));
        if let Some(title) = title {
            slots.set("title", json!(title.trim()));
        }
        // The code the export states for its system, else the one its name
        // carries as `_P<code>` - a convention to verify, proposed and never
        // applied silently.
        let epsg = header
            .system_epsg
            .or_else(|| header.system_name.as_deref().and_then(epsg_in))
            .filter(|code| crate::crs::is_geographic(*code) != Some(true));
        let Some(epsg) = epsg else {
            return;
        };
        let depth = domain_of(&set.depth_domain) == Some(FaultDomain::Depth);
        let unit = header
            .unit_of("seismic time")
            .and_then(unit_code)
            .unwrap_or("ms")
            .to_string();
        let axis = if depth { Axis::Depth } else { Axis::Time(unit) };
        let known: Vec<Known> = bag.objects().map(|(_, known)| known.clone()).collect();
        let fitting = crate::crs::compatible_frames_on(&known, epsg, &axis)
            .into_iter()
            .find_map(|one| one.reference.clone());
        match fitting {
            // A frame of the package, when one counts the way the polygons do:
            // the two ways to give a frame exclude each other, so only one is
            // proposed.
            Some(reference) => slots.inferred("crs", reference.dor(), reference),
            None => {
                if let Some(slot) = slots.set("sourceEpsg", json!(epsg)) {
                    slot.about = "the EPSG code the coordinates are in, when no `crs` of the package is named - proposed from the code the export states for its cartographic system (or the `_P<code>` of its name, a convention to verify); the frame is then created here, with a vertical axis counting the domain of z";
                }
            }
        }
    }

    fn plan(
        &self,
        inputs: FaultPolygonsInputs,
        params: FaultPolygonsParams,
        cx: &Context<'_>,
    ) -> Result<Plan, Refusal> {
        let file = inputs.file.file.clone();
        let text = text_of("file", &inputs.file)?;
        if !openworks_polygons::recognises(text) {
            return Err(Refusal::on(
                "file",
                format!(
                    "`{file}` is not an OpenWorks polygon export: its leading `!` block defines no `MappingPolySet` and `MappingPolygon` section, so nothing says where its fields are"
                ),
            ));
        }
        let export = openworks_polygons::read(&file, text).map_err(|why| Refusal::on("file", why))?;
        if export.polygons.is_empty() {
            return Err(Refusal::on(
                "file",
                format!("`{file}` holds no polygon: nothing to write"),
            ));
        }
        let mut says: Vec<Note> = Vec::new();
        let header = &export.header;

        // -- the rings --------------------------------------------------------------
        let mut rings: Vec<Ring<'_>> = Vec::with_capacity(export.polygons.len());
        let mut open = 0usize;
        for polygon in &export.polygons {
            let first = polygon.points.first();
            let repeats = polygon.points.len() >= 2 && first == polygon.points.last();
            if !repeats {
                open += 1;
            }
            let ring = Ring { polygon, repeats };
            if ring.distinct() < 3 {
                return Err(Refusal::on(
                    "file",
                    format!(
                        "{file}: the polygon at line {} has {} distinct point(s): a ring needs three at least",
                        polygon.line,
                        ring.distinct()
                    ),
                ));
            }
            rings.push(ring);
        }
        if open > 0 {
            says.push(Note {
                key: "ring-not-repeated",
                detail: format!(
                    "{open} polygon(s) do not repeat their first point as their last: they are written as closed rings all the same, the closing segment implied"
                ),
            });
        }

        // -- what a polygon states of its own, that the set does not carry -----------------
        // A datum or a no-data value written on a polygon and not equal to the set's
        // would be read and then lost: refused, naming the polygon.
        let set_datum = export.set.working_datum.trim();
        let mut no_data: Option<(f64, usize)> = None;
        for polygon in &export.polygons {
            let datum = polygon.working_datum.trim();
            if !datum.is_empty() && !datum.eq_ignore_ascii_case(set_datum) {
                return Err(Refusal::on(
                    "file",
                    format!(
                        "{file}: the polygon at line {} states the working datum `{datum}` and the set states `{set_datum}`: the plan writes one datum for the set, so split the export",
                        polygon.line
                    ),
                ));
            }
            if let Some(value) = polygon.no_data {
                match no_data {
                    None => no_data = Some((value, polygon.line)),
                    Some((first, first_line)) if first != value => {
                        return Err(Refusal::on(
                            "file",
                            format!(
                                "{file}: the polygon at line {} states the no-data value {value} and the polygon at line {first_line} states {first}: the value is used to check the points of the whole export, and one run takes one",
                                polygon.line
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }
        }

        // -- domain, units ---------------------------------------------------------------
        if let Some(word) = header.system_units.as_deref()
            && unit_code(word) != Some("m")
        {
            return Err(Refusal::on(
                "file",
                format!(
                    "{file}: the header states the coordinate unit `{word}`: the positions are written as they are, in metres - convert them first"
                ),
            ));
        }
        // Records that state two domains are refused, `domain` or not: a word
        // cannot be right for both, and `fault-sticks` refuses the same way.
        let said_domain = stated_domain(&file, &export)?;
        let domain = resolve_domain(
            params.domain,
            said_domain.map(|(word, from)| (word, format!("{from} of `{file}`"))),
            &mut says,
        )?;
        let header_unit = header
            .unit_of(match domain {
                FaultDomain::Time => "seismic time",
                FaultDomain::Depth => "depth measure",
            })
            .map(|word| (word.to_string(), format!("the header of `{file}`")));
        let z_unit = resolve_unit(domain, params.z_uom.as_deref(), header_unit, &mut says)?;
        if let (Some(given), Some(said)) = (params.frame.source_epsg, header.system_epsg)
            && given.0 != said
        {
            says.push(Note {
                key: "epsg-differs",
                detail: format!(
                    "`sourceEpsg` is {} and the export states {said} for its cartographic system: `sourceEpsg` is the caller's word and wins",
                    given.0
                ),
            });
        }
        if let (Some(source), Some(export_system)) = (&header.source_system_name, &header.system_name)
            && source != export_system
        {
            says.push(Note {
                key: "source-system-differs",
                detail: format!(
                    "the export was written in `{export_system}` from data picked in `{source}`: the positions are those of the export"
                ),
            });
        }

        // -- the frame, once; then what the polygons represent ----------------------------
        let title = params.naming.title();
        let known = cx.known();
        let mut rank = 0usize;
        let frame = frame_for(&params.frame, domain, &z_unit, &known, cx, &mut rank, &mut says)?;
        let frame_ref = CrsRef(frame.crs.clone());
        let seed = format!("fault-polygons:{title}");
        let represented = support::represented_in(
            &params.represented,
            None,
            Some(("resqml22.BoundaryFeature", "resqml22.HorizonInterpretation")),
            cx.identity,
            cx.when,
            &seed,
            &title,
            &mut rank,
        )?;
        let mut objects: Vec<NewObject> = frame.objects.clone();
        for mut object in represented.objects {
            if object.role == "interpretation" {
                // The domain the export's z is in, which a horizon must state.
                object.json["Domain"] = json!(domain.label());
            }
            objects.push(object);
        }
        let interpretation = represented.reference.clone();

        // -- one set per type ----------------------------------------------------------------
        let mut groups: Vec<((String, String), Vec<usize>)> = Vec::new();
        for (at, ring) in rings.iter().enumerate() {
            let key = (
                ring.polygon.polygon_type.trim().to_string(),
                ring.polygon.set_datatype.trim().to_string(),
            );
            match groups.iter_mut().find(|(known, _)| *known == key) {
                Some((_, members)) => members.push(at),
                None => groups.push((key, vec![at])),
            }
        }
        let many = groups.len() > 1;
        let mut datasets = Vec::new();
        let mut shapes = Vec::new();
        let mut blocked = frame.blocked.clone();
        let mut sub_says: Vec<(String, Note)> = Vec::new();
        let (mut polygons_total, mut points_total) = (0usize, 0usize);
        let mut left_out = 0usize;
        for ((polygon_type, set_datatype), members) in &groups {
            cx.stop_if_cancelled()?;
            let group_title = if many {
                let words: Vec<&str> = [polygon_type.as_str(), set_datatype.as_str()]
                    .into_iter()
                    .filter(|w| !w.is_empty())
                    .collect();
                format!("{title} - {}", words.join(" "))
            } else {
                title.clone()
            };
            let mut points: Vec<[f64; 3]> = Vec::new();
            let mut runs: Vec<u32> = Vec::new();
            for &member in members {
                let ring = &rings[member];
                runs.push(ring.polygon.points.len() as u32);
                points.extend(ring.polygon.points.iter().copied());
            }
            let shape = crate::declare::Shape {
                name: group_title.clone(),
                geometry: std::sync::Arc::new(Geometry {
                    kind: "polygons",
                    patches: vec![Patch {
                        index: 0,
                        node_offset: 0,
                        points,
                        topology: Topology::Polylines(runs.clone()),
                        closed: vec![true; runs.len()],
                    }],
                }),
                closed: None,
                known: None,
            };
            let written = Written {
                frame: FrameParams {
                    crs: Some(frame_ref.clone()),
                    source_epsg: None,
                    project: None,
                    vertical: None,
                },
                represented: RepresentedParams {
                    interpretation: interpretation.clone().map(InterpretationRef),
                },
                naming: NamingParams {
                    title: Some(Title(group_title.clone())),
                    data_file: params.naming.data_file.clone(),
                },
                new_feature: NewFeatureParams {
                    feature_type: None,
                    interpretation_type: TypeName("resqml22.HorizonInterpretation".to_string()),
                    feature_kind: None,
                },
            };
            let identity = shifted(cx.identity, objects.len());
            let sub_cx = Context {
                identity: &identity,
                when: cx.when,
                purpose: cx.purpose,
                feedback: cx.feedback,
                bag: cx.bag,
            };
            let mut sub = polylines::write(
                &PolylinesInputs {
                    shape: vec![shape],
                    features: None,
                },
                &written,
                Some(true),
                &format!("{seed}:{polygon_type}:{set_datatype}"),
                &sub_cx,
            )?;
            if blocked.is_none() {
                blocked = sub.blocked.take();
            }

            // What the file says that the schema has no field for.
            let mut kept: Vec<Value> = Vec::new();
            let mut say = |name: &str, value: &str, why: &str, kept: &mut Vec<Value>| {
                if stated(value) {
                    kept.push(extension(name, value, why));
                } else if !value.trim().is_empty() {
                    left_out += 1;
                }
            };
            say(
                "polygonType",
                polygon_type,
                "the type the export gives these polygons",
                &mut kept,
            );
            say(
                "polygonSetDatatype",
                set_datatype,
                "what the export says these polygons are of",
                &mut kept,
            );
            say(
                "surfaceName",
                &export.set.surface_name,
                "the surface the export says the polygons belong to",
                &mut kept,
            );
            say(
                "polygonSetName",
                &export.set.polygon_set_name,
                "the name the export gives the set of polygons",
                &mut kept,
            );
            say(
                "dataSource",
                &export.set.data_source,
                "where the export says the polygons come from",
                &mut kept,
            );
            say(
                "workingDatum",
                &export.set.working_datum,
                "the working datum the export states for the set",
                &mut kept,
            );
            say(
                "remark",
                &export.set.remark,
                "the remark the export carries for the set",
                &mut kept,
            );
            let sequence: Vec<String> = members
                .iter()
                .enumerate()
                .filter(|(_, member)| stated(&rings[**member].polygon.sequence))
                .map(|(rank, member)| format!("{}={}", rank + 1, rings[*member].polygon.sequence.trim()))
                .collect();
            // Counted polygon by polygon, a mixture included: a polygon whose number
            // the file does not know is not in the extension below.
            left_out += members
                .iter()
                .filter(|member| {
                    let value = rings[**member].polygon.sequence.trim();
                    !value.is_empty() && !stated(value)
                })
                .count();
            if !sequence.is_empty() {
                kept.push(extension(
                    "polygonSequence",
                    &sequence.join("; "),
                    "the project's sequence number of each polygon, by its rank in the set (1 is the first polyline)",
                ));
            }
            let faults: Vec<String> = members
                .iter()
                .enumerate()
                .filter(|(_, member)| stated(&rings[**member].polygon.fault))
                .map(|(rank, member)| format!("{}={}", rank + 1, rings[*member].polygon.fault.trim()))
                .collect();
            left_out += members.len() - faults.len();
            if !faults.is_empty() {
                kept.push(extension(
                    "polygonFaults",
                    &faults.join("; "),
                    "the fault each polygon is said to belong to, by its rank in the set",
                ));
            }
            for object in sub.objects.iter_mut() {
                if object.role == "representation" {
                    // *« Closed polyline that delineates a hole in a surface
                    // patch »* (RESQML 2.2 Structural.xsd) - see the module for
                    // why, and what is to verify.
                    object.json["LineRole"] = json!("inner ring");
                    object.json["ExtensionNameValue"] = Value::Array(kept.clone());
                }
            }
            polygons_total += members.len();
            points_total += members.iter().map(|m| rings[*m].distinct()).sum::<usize>();
            for note in sub.says {
                sub_says.push((group_title.clone(), note));
            }
            objects.extend(sub.objects);
            datasets.extend(sub.datasets);
            for mut shape in sub.shapes {
                shape.id = shapes.len().to_string();
                shapes.push(shape);
            }
        }
        if left_out > 0 {
            says.push(Note {
                key: "not-stated",
                detail: format!(
                    "{left_out} value(s) the export writes as `UNKNOWN` (or leaves empty) where it does not know - the fault or the sequence number of a polygon, the surface - are not written"
                ),
            });
        }
        if many {
            says.push(Note {
                key: "sets",
                detail: format!(
                    "{} sets, one per type of polygon, under one interpretation",
                    groups.len()
                ),
            });
        }
        says.push(Note {
            key: "line-role",
            detail: "the polygons are written with the role `inner ring` (a hole in a surface patch): the export calls them exclusive polygons, and no RESQML role says `fault polygon` - TODO(verify) the meaning of `EXCLUSIVE`; the type is kept in the set's extension".to_string(),
        });
        says.extend(merged_notes(sub_says, &[]));
        says.extend(frame.says.iter().cloned());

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
            ("polygonCount", polygons_total),
            ("pointCount", points_total),
            ("closedCount", polygons_total),
        ] {
            parameters.push(Parameter::Double {
                title: name.to_string(),
                value: value as f64,
                uom: None,
            });
        }
        Ok(Plan {
            media: Vec::new(),
            blocked,
            objects,
            datasets,
            shapes,
            activity: ActivityDraft {
                recipe: "fault-polygons",
                title: format!("fault-polygons → {title}"),
                seed: cx.seed(&title),
                parameters,
            },
            says,
            dropped: Vec::new(),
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
            count("polygonCount", "polygons written, as closed polylines"),
            count(
                "pointCount",
                "nodes written, the repeated first point of a ring dropped",
            ),
            count("closedCount", "of which closed"),
        ])
    }
}
