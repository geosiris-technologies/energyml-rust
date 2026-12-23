//! An interpretation sketch: what was picked on the sections of a 3D seismic
//! survey, as a program that holds no package can say it - the input of the
//! operation [`sketch-commit`](crate::ops::sketch_commit).
//!
//! The description is **neutral**: plain JSON, numbers of the survey and values
//! of its vertical axis, no type of a picking program. It carries what decides
//! whether objects may be written at all, which a list of points does not:
//!
//! - **where each fact comes from** ([`Told`]): the domain, the unit, the
//!   positions and the coordinate system are `read` in the file, `declared` by
//!   a person, or neither;
//! - **the numbering of the survey** ([`Lattice`]): a pick is stated by its
//!   inline and crossline **numbers**, never by a rank;
//! - **how each pick was made, and by whom** ([`How`], [`By`]);
//! - **an identity** for the sketch and for each thing picked, from which the
//!   uuids of the objects are derived: the same sketch written twice is the
//!   same objects.
//!
//! ```json
//! {
//!   "format": "interpretation-sketch", "version": 1,
//!   "uuid": "0d5b2c1e-7a43-4f0e-9b1d-3c8a6f2e5d10",
//!   "dataset": { "name": "survey-a.sgy", "bytes": 11904000 },
//!   "vertical": { "domain": "time", "uom": "ms", "source": "read" },
//!   "lattice": {
//!     "inline": { "first": 2000, "step": 2, "count": 160 },
//!     "crossline": { "first": 500, "step": 5, "count": 60 },
//!     "origin": [10000, 50000], "inlineStep": [20, 15], "crosslineStep": [-15, 20],
//!     "source": "read"
//!   },
//!   "epsg": { "code": 23031, "source": "declared" },
//!   "horizons": [ {
//!     "key": "1", "title": "H1",
//!     "roles": [ { "unit": "UNIT-A", "side": "top" } ],
//!     "runs": [ { "section": { "crossline": 500 }, "along": [2000, 2002, 2004],
//!                 "z": [440.1, 440.3, 440.2], "how": "cis", "by": "person" } ]
//!   } ],
//!   "faults": [ {
//!     "key": "2", "title": "F1",
//!     "sticks": [ { "section": { "crossline": 500 }, "along": [2240.5, 2248], "z": [300, 700], "by": "person" } ]
//!   } ]
//! }
//! ```
//!
//! `along` is the number that runs in a section: the crosslines of an inline,
//! the inlines of a crossline. A horizon has a value on traces, so its numbers
//! are whole; a stick passes between traces, so its numbers may be fractions.
//!
//! An unknown field is refused, not skipped: a field nobody reads would be
//! something the caller believes was written.

use serde::{Deserialize, Serialize};

/// The word every description carries.
pub const FORMAT: &str = "interpretation-sketch";
/// The version this crate reads and writes.
pub const VERSION: u32 = 1;

/// How a fact of the survey is known. Only `read` and `declared` may be written
/// in a package: the others are what a person has still to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Told {
    /// Read in the file, whole.
    Read,
    /// Stated by a person.
    Declared,
    /// Read on a sample of the file only.
    Sampled,
    /// Taken for want of better.
    Assumed,
    /// Not known.
    Unknown,
}

impl Told {
    /// The word of the description.
    pub fn word(self) -> &'static str {
        match self {
            Told::Read => "read",
            Told::Declared => "declared",
            Told::Sampled => "sampled",
            Told::Assumed => "assumed",
            Told::Unknown => "unknown",
        }
    }

    /// Whether the fact may be written in a package.
    pub fn is_settled(self) -> bool {
        matches!(self, Told::Read | Told::Declared)
    }
}

/// Who made a pick. A pick an assistant proposed and nobody accepted has no
/// place in a description: the caller leaves it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum By {
    /// A person.
    #[default]
    Person,
    /// An assistant, and a person accepted it.
    Assistant,
}

/// How a pick was made. In a run of picks, one letter each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum How {
    /// `c` - placed by hand.
    #[default]
    Clicked,
    /// `s` - placed by hand, then brought to an event of the amplitudes.
    Snapped,
    /// `i` - between two others.
    Interpolated,
    /// `r` - carried from another section.
    Carried,
    /// `m` - read from another program's file.
    Imported,
    /// `o` - in a way the description has no letter for.
    Other,
}

impl How {
    /// Every way, in the order of the letters `csirmo`.
    pub const ALL: [How; 6] = [
        How::Clicked,
        How::Snapped,
        How::Interpolated,
        How::Carried,
        How::Imported,
        How::Other,
    ];

    /// Its letter.
    pub fn letter(self) -> char {
        match self {
            How::Clicked => 'c',
            How::Snapped => 's',
            How::Interpolated => 'i',
            How::Carried => 'r',
            How::Imported => 'm',
            How::Other => 'o',
        }
    }

    /// The way of a letter.
    pub fn of(letter: char) -> Option<How> {
        How::ALL.into_iter().find(|one| one.letter() == letter)
    }

    /// The word a person reads.
    pub fn word(self) -> &'static str {
        match self {
            How::Clicked => "clicked",
            How::Snapped => "snapped",
            How::Interpolated => "interpolated",
            How::Carried => "carried",
            How::Imported => "imported",
            How::Other => "other",
        }
    }
}

/// The domain of the vertical axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Domain {
    /// Two-way travel time.
    Time,
    /// Depth, positive downwards.
    Depth,
}

/// The side of a unit a horizon is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    /// Its top.
    Top,
    /// Its base.
    Bottom,
}

impl Side {
    /// The word that ends the title of the horizon: `<unit> TOP`.
    pub fn word(self) -> &'static str {
        match self {
            Side::Top => "TOP",
            Side::Bottom => "BOTTOM",
        }
    }
}

/// The file the picking was made on, to record it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Dataset {
    /// Its name.
    pub name: String,
    /// Its length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

/// The vertical axis the values are counted on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Vertical {
    /// Time or depth.
    pub domain: Domain,
    /// The unit of the values.
    pub uom: String,
    /// How both are known.
    pub source: Told,
}

/// The numbers of an axis of the survey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Axis {
    /// The first number.
    pub first: i64,
    /// From one line to the next, above zero.
    pub step: i64,
    /// How many lines.
    pub count: u32,
}

impl Axis {
    /// The rank of a number, when it is one of the axis.
    pub fn rank(&self, number: i64) -> Option<i64> {
        let from = number.checked_sub(self.first)?;
        (self.step > 0 && from >= 0 && from % self.step == 0)
            .then(|| from / self.step)
            .filter(|rank| *rank < i64::from(self.count))
    }

    /// The rank of a fractional number, inside the axis.
    fn along(&self, number: f64) -> Option<f64> {
        let rank = (number - self.first as f64) / self.step as f64;
        (rank >= 0.0 && rank <= f64::from(self.count) - 1.0).then_some(rank)
    }
}

/// The lattice of the survey: its two numberings and where they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lattice {
    /// The inlines.
    pub inline: Axis,
    /// The crosslines.
    pub crossline: Axis,
    /// Where the first inline meets the first crossline.
    pub origin: [f64; 2],
    /// From one inline to the next.
    pub inline_step: [f64; 2],
    /// From one crossline to the next.
    pub crossline_step: [f64; 2],
    /// How the positions and the numbers are known.
    pub source: Told,
}

impl Lattice {
    /// Where fractional ranks are.
    pub fn position(&self, inline: f64, crossline: f64) -> [f64; 2] {
        [0, 1].map(|k| self.origin[k] + inline * self.inline_step[k] + crossline * self.crossline_step[k])
    }
}

/// The coordinate system of the positions, when the description knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Code {
    /// Its EPSG code.
    pub code: i64,
    /// How it is known.
    pub source: Told,
}

/// A section, by its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    /// An inline: the crosslines run along it.
    Inline(i64),
    /// A crossline: the inlines run along it.
    Crossline(i64),
}

impl std::fmt::Display for Section {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Section::Inline(n) => write!(f, "inline {n}"),
            Section::Crossline(n) => write!(f, "crossline {n}"),
        }
    }
}

/// A unit and a side a horizon is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Role {
    /// What names it in the sketch, for its identity; left out, the key of the
    /// horizon for the first role, the same with a `+` for the second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The name of the unit.
    pub unit: String,
    /// The side.
    pub side: Side,
}

/// What was picked of a horizon on one section: three lists of one length.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Run {
    /// The section.
    pub section: Section,
    /// The number of each trace, that runs along the section.
    pub along: Vec<i64>,
    /// The value picked on each.
    pub z: Vec<f64>,
    /// How each was picked: a letter of [`How`] per pick.
    pub how: String,
    /// Who picked them.
    #[serde(default)]
    pub by: By,
}

/// A horizon: at most one value per trace of a section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Horizon {
    /// What names it in the sketch, for its identity.
    pub key: String,
    /// Its name, when it has no unit.
    pub title: String,
    /// None, one, or two: one limit picked once that is the top of a unit and
    /// the base of another. Two roles are written as **two** horizons.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<Role>,
    /// It is an erosion surface.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erosion: bool,
    /// Its picks, section by section.
    pub runs: Vec<Run>,
}

/// A line drawn on a section, or points placed on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stick {
    /// The section.
    pub section: Section,
    /// Where each point is along it, possibly between two traces.
    pub along: Vec<f64>,
    /// The value of each point.
    pub z: Vec<f64>,
    /// Who drew it.
    #[serde(default)]
    pub by: By,
}

/// A line received with its positions and no section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorldStick {
    /// x, y in the system of the survey, z on its vertical axis.
    pub points: Vec<[f64; 3]>,
    /// Who brought it.
    #[serde(default)]
    pub by: By,
}

/// A fault, or a free line: sticks and isolated points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Drawn {
    /// What names it in the sketch, for its identity.
    pub key: String,
    /// Its name.
    pub title: String,
    /// The lines drawn on sections.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sticks: Vec<Stick>,
    /// The lines received with no section.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub world_sticks: Vec<WorldStick>,
    /// Isolated points: no line joins them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Stick>,
}

/// What was picked on a survey.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sketch {
    /// [`FORMAT`].
    pub format: String,
    /// [`VERSION`].
    pub version: u32,
    /// The identity of the sketch, given once when it was begun.
    pub uuid: String,
    /// The file picked on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset: Option<Dataset>,
    /// The vertical axis.
    pub vertical: Vertical,
    /// The lattice of the survey.
    pub lattice: Lattice,
    /// The coordinate system, when it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epsg: Option<Code>,
    /// The horizons.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub horizons: Vec<Horizon>,
    /// The faults.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<Drawn>,
    /// The free lines: a surface that comes back over itself, a limit nobody
    /// named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Drawn>,
}

/// The description a file holds, checked as far as it can be without the survey.
pub fn read(bytes: &[u8]) -> Result<Sketch, String> {
    /// The two fields read before the rest, so that another version is named
    /// as one and not by its first unknown field.
    #[derive(Deserialize)]
    struct Head {
        format: Option<String>,
        version: Option<u32>,
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let head: Head =
        serde_json::from_slice(bytes).map_err(|why| format!("it is not a JSON object ({why})"))?;
    if head.format.as_deref() != Some(FORMAT) {
        return Err(format!("it does not say `\"format\": \"{FORMAT}\"`"));
    }
    if head.version != Some(VERSION) {
        return Err(match head.version {
            Some(version) => format!("it is of version {version}, and this build reads version {VERSION}"),
            None => "it states no version".to_string(),
        });
    }
    let sketch: Sketch = serde_json::from_slice(bytes).map_err(|why| why.to_string())?;
    sketch.check()?;
    Ok(sketch)
}

impl Sketch {
    /// What no sketch may hold, in words.
    pub fn check(&self) -> Result<(), String> {
        if uuid::Uuid::parse_str(&self.uuid).is_err() {
            return Err(format!(
                "`uuid` is `{}`, which is no uuid: the identity of the objects is derived from it",
                self.uuid
            ));
        }
        for (name, axis) in [
            ("inline", self.lattice.inline),
            ("crossline", self.lattice.crossline),
        ] {
            if axis.step <= 0 || axis.count == 0 {
                return Err(format!(
                    "the {name} axis goes from {} by {} over {} line(s): its step and its count are above zero",
                    axis.first, axis.step, axis.count
                ));
            }
        }
        let l = &self.lattice;
        let numbers = [l.origin, l.inline_step, l.crossline_step];
        let turn = l.inline_step[0] * l.crossline_step[1] - l.inline_step[1] * l.crossline_step[0];
        if numbers.iter().flatten().any(|n| !n.is_finite()) || turn == 0.0 || !turn.is_finite() {
            return Err("the steps of the lattice do not span a plane".to_string());
        }
        let mut keys: Vec<String> = Vec::new();
        let mut take = |key: String, title: &str| -> Result<(), String> {
            if key.trim().is_empty() || title.trim().is_empty() {
                return Err("a thing picked has no key or no name".to_string());
            }
            if keys.contains(&key) {
                return Err(format!(
                    "two things picked have the key `{key}` (the second is `{title}`): they would be one object"
                ));
            }
            keys.push(key);
            Ok(())
        };
        for horizon in &self.horizons {
            for (key, title) in horizon.written() {
                take(key, &title)?;
            }
            for run in &horizon.runs {
                run.check()
                    .map_err(|why| format!("`{}`, {}: {why}", horizon.title, run.section))?;
            }
        }
        for one in self.faults.iter().chain(&self.lines) {
            take(one.key.clone(), &one.title)?;
            for stick in one.sticks.iter().chain(&one.points) {
                stick
                    .check()
                    .map_err(|why| format!("`{}`, {}: {why}", one.title, stick.section))?;
            }
            if one
                .world_sticks
                .iter()
                .flat_map(|s| &s.points)
                .flatten()
                .any(|n| !n.is_finite())
            {
                return Err(format!("`{}`: a coordinate is not a number", one.title));
            }
        }
        Ok(())
    }

    /// The points of a stick, in the plane of the survey; `Err` names the place
    /// that is outside of it.
    pub fn placed(&self, stick: &Stick) -> Result<Vec<[f64; 3]>, String> {
        let lattice = &self.lattice;
        let (own, across, number) = match stick.section {
            Section::Inline(n) => (&lattice.inline, &lattice.crossline, n),
            Section::Crossline(n) => (&lattice.crossline, &lattice.inline, n),
        };
        let rank =
            own.rank(number)
                .ok_or_else(|| format!("{} is not a line of the survey", stick.section))? as f64;
        stick
            .along
            .iter()
            .zip(&stick.z)
            .map(|(along, z)| {
                let run = across
                    .along(*along)
                    .ok_or_else(|| format!("{along} is outside of the survey on {}", stick.section))?;
                let [x, y] = match stick.section {
                    Section::Inline(_) => lattice.position(rank, run),
                    Section::Crossline(_) => lattice.position(run, rank),
                };
                Ok([x, y, *z])
            })
            .collect()
    }

    /// The ranks, inline then crossline, of a pick of a run.
    pub fn node(&self, section: Section, along: i64) -> Option<[i64; 2]> {
        let (inline, crossline) = match section {
            Section::Inline(n) => (n, along),
            Section::Crossline(n) => (along, n),
        };
        Some([
            self.lattice.inline.rank(inline)?,
            self.lattice.crossline.rank(crossline)?,
        ])
    }
}

impl Horizon {
    /// The horizons it is written as: the key and the title of each. One per
    /// role, always, even when one limit was picked for both; its own name
    /// without any.
    pub fn written(&self) -> Vec<(String, String)> {
        if self.roles.is_empty() {
            return vec![(self.key.clone(), self.title.trim().to_string())];
        }
        self.roles
            .iter()
            .enumerate()
            .map(|(at, role)| {
                let key = role
                    .key
                    .clone()
                    .unwrap_or_else(|| format!("{}{}", self.key, "+".repeat(at)));
                (key, format!("{} {}", role.unit.trim(), role.side.word()))
            })
            .collect()
    }
}

impl Run {
    fn check(&self) -> Result<(), String> {
        let count = self.along.len();
        if self.z.len() != count || self.how.chars().count() != count {
            return Err(format!(
                "{count} trace(s), {} value(s) and {} letter(s) of `how`: one of each per pick",
                self.z.len(),
                self.how.chars().count()
            ));
        }
        if self.z.iter().any(|z| !z.is_finite()) {
            return Err("a value is not a number: a trace without a pick is left out".to_string());
        }
        match self.how.chars().find(|c| How::of(*c).is_none()) {
            Some(letter) => Err(format!(
                "`{letter}` is no way of picking (one of: c, s, i, r, m, o)"
            )),
            None => Ok(()),
        }
    }
}

impl Stick {
    fn check(&self) -> Result<(), String> {
        if self.along.len() != self.z.len() {
            return Err(format!(
                "{} place(s) and {} value(s): one of each per point",
                self.along.len(),
                self.z.len()
            ));
        }
        if self.along.iter().chain(&self.z).any(|n| !n.is_finite()) {
            return Err("a place or a value is not a number".to_string());
        }
        Ok(())
    }
}
