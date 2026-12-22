//! Writing down where a package's arrays really are.
//!
//! The reading side is permissive on purpose: a renamed package still reads,
//! because the search opens the files beside it and asks which one holds the
//! dataset. That has a cost - every reader pays for the search, and every
//! reader that is not this one fails. This module is the answer: [`survey`]
//! says which files each declared name resolves to, [`plan`] says what writing
//! the answer down would change, and [`apply`] changes it.
//!
//! It lives here, beside [`crate::rename`], so that every face (the command
//! line, the Python bridge, a server) calls the same repair and reads the same
//! verdict; a face prints, it does not repair.
//!
//! # One pass, then questions
//!
//! Reading every object is what takes time, and every question here needs it. So
//! each has a form that takes the pointers already read
//! ([`EpcStore::array_pointers`], which says how far it is and can be cancelled):
//! [`survey_of`], [`plan_of`], [`probe`]. The short forms make the pass themselves.
//!
//! # Every array, not one per name
//!
//! Two data files may each hold a part of what the package declares under one
//! name. Each array is given **its** file. An `EpcExternalPartReference` stands
//! for one file (EPC §3.2.3), so arrays that go through one of them and are in two
//! files are a refusal, by name: there is nothing right to write.
//!
//! # The name written
//!
//! Relative to the folder of the package, `/` between its segments, as the file is
//! called on the disk (ADR-0059): `model.h5`, `data/model.h5`. A file outside that
//! folder is named only when the caller asks ([`PlanOptions::outside`]).
//!
//! # All or nothing
//!
//! A plan with a refusal is not applied. One that is applied is first played on
//! copies of the objects, so that a plan gone stale changes nothing, and
//! [`revert`] puts back what it replaced. No data file is ever written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use energyml_core::identifiers;
use energyml_core::path;
use energyml_core::reflect::fields::text;
use energyml_core::value::{FieldValue, OwnedValue, Reflect};

use crate::array::{ArrayLocation, ArrayPointer, ArrayPointers, dataset_key};
use crate::backend::bare_name;
use crate::data_name::{Seen, absolute, seen_from};
use crate::epc::{EpcStore, Located, SaveOptions};
use crate::error::{Diagnostic, Error, ExternalDataReason, Result};
use crate::external_name::{NameRefusal, refusal};
use crate::{ExternalFiles, Resolution};

// ---------------------------------------------------------------------------
// Where the arrays are
// ---------------------------------------------------------------------------

/// One declared file name, as the package's array pointers use it.
///
/// One row per *declared name*, not per array pointer: a package has thousands
/// of pointers and two or three files, and a person wants the files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    /// How many array pointers name it.
    pub pointers: usize,
    /// The first of [`Row::files`]: where the first array found is.
    pub found: Option<Resolution>,
    /// The `EpcExternalPartReference` proxies (lower case uuids) that use it.
    pub proxies: BTreeSet<String>,
    /// A dataset path inside the file, to say what was looked for: one that was
    /// not found when there is one.
    pub example: String,
    /// How many distinct datasets are declared under this name.
    pub datasets: usize,
    /// **Every** file the datasets of this name were found in, with how many.
    pub files: Vec<FoundFile>,
    /// How many datasets are in no file.
    pub missing: usize,
    /// How many array pointers point at those.
    pub missing_pointers: usize,
    /// The files that were tried and could not be opened, or that nothing in this
    /// build reads: what they hold is unknown, which is not "nothing".
    pub unopened: Vec<UnopenedFile>,
    /// The other files of the folder that hold some of the same datasets, looked
    /// for when no file somebody named holds them and the search had to choose. Not
    /// empty: which file is meant is a guess.
    pub also_in: Vec<RivalFile>,
}

/// A file some arrays were found in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
    /// Which file, under which declared name, and what put it in the search.
    pub resolution: Resolution,
    /// How many distinct datasets are read from it.
    pub datasets: usize,
    /// How many array pointers point at those.
    pub pointers: usize,
}

/// A file that was tried and could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnopenedFile {
    /// Which file.
    pub path: PathBuf,
    /// Why, in the words of what tried.
    pub reason: String,
}

/// Another file that holds the same datasets as the one that would be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RivalFile {
    /// Which file.
    pub path: PathBuf,
    /// How many of the datasets it holds too.
    pub datasets: usize,
}

/// The pointers that declare one name, and the distinct datasets they mean.
struct Group<'a> {
    declared: &'a str,
    /// Which pointers, by their place in the list.
    members: Vec<usize>,
    /// For each of them, its dataset in `wanted`.
    dataset_of: Vec<usize>,
    /// One location per distinct dataset.
    wanted: Vec<&'a ArrayLocation>,
}

/// The datasets already met under one name, by key and format.
type Known<'a> = HashMap<(String, Option<&'a str>), usize>;

/// The pointers, by declared name.
fn groups(pointers: &[ArrayPointer]) -> Vec<Group<'_>> {
    let mut by_name: BTreeMap<&str, (Group<'_>, Known<'_>)> = BTreeMap::new();
    for (at, pointer) in pointers.iter().enumerate() {
        let location = &pointer.location;
        let (group, known) = by_name.entry(location.file.as_str()).or_insert_with(|| {
            let group = Group {
                declared: &location.file,
                members: Vec::new(),
                dataset_of: Vec::new(),
                wanted: Vec::new(),
            };
            (group, Known::new())
        });
        let key = (dataset_key(&location.path_in_file), location.mime.as_deref());
        let dataset = *known.entry(key).or_insert_with(|| {
            group.wanted.push(location);
            group.wanted.len() - 1
        });
        group.members.push(at);
        group.dataset_of.push(dataset);
    }
    by_name.into_values().map(|(group, _)| group).collect()
}

/// Every array pointer, for a caller that neither shows progress nor cancels.
fn all_pointers(store: &EpcStore) -> ArrayPointers {
    store
        .array_pointers(&mut |_, _| {}, &|| false)
        .unwrap_or_default()
}

/// Every declared file name of the package and where it resolves.
pub fn survey(store: &EpcStore) -> BTreeMap<String, Row> {
    survey_of(store, &all_pointers(store))
}

/// [`survey`], over pointers already read.
///
/// The files are asked as a read asks them, and nothing is recorded: the
/// departures of the store ([`EpcStore::array_departures`]) go on saying what was
/// read.
pub fn survey_of(store: &EpcStore, pointers: &ArrayPointers) -> BTreeMap<String, Row> {
    groups(&pointers.pointers)
        .iter()
        .map(|group| (group.declared.to_string(), row(store, pointers, group)))
        .collect()
}

fn row(store: &EpcStore, pointers: &ArrayPointers, group: &Group<'_>) -> Row {
    let located = store.locate_datasets(group.declared, &group.wanted);
    let mut pointing = vec![0usize; group.wanted.len()];
    for &dataset in &group.dataset_of {
        pointing[dataset] += 1;
    }
    let mut row = Row {
        pointers: group.members.len(),
        datasets: group.wanted.len(),
        example: group.wanted[0].path_in_file.clone(),
        proxies: group
            .members
            .iter()
            .filter_map(|&at| pointers.pointers[at].location.proxy_uuid.as_ref())
            .map(|proxy| proxy.to_ascii_lowercase())
            .collect(),
        unopened: unopened(located.unopened),
        ..Default::default()
    };
    for (index, found) in located.found.iter().enumerate() {
        let Some(found) = found else {
            if row.missing == 0 {
                row.example = group.wanted[index].path_in_file.clone();
            }
            row.missing += 1;
            row.missing_pointers += pointing[index];
            continue;
        };
        let at = match row.files.iter().position(|one| one.resolution.path == found.path) {
            Some(at) => at,
            None => {
                row.files.push(FoundFile {
                    resolution: Resolution {
                        declared: group.declared.to_string(),
                        path: found.path.clone(),
                        origin: found.origin,
                    },
                    datasets: 0,
                    pointers: 0,
                });
                row.files.len() - 1
            }
        };
        row.files[at].datasets += 1;
        row.files[at].pointers += pointing[index];
    }
    let mut rivals: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for (path, held) in located.also {
        *rivals.entry(path).or_default() += held.len();
    }
    row.also_in = rivals
        .into_iter()
        .map(|(path, datasets)| RivalFile { path, datasets })
        .collect();
    row.found = row.files.first().map(|one| one.resolution.clone());
    row
}

fn unopened(files: Vec<(PathBuf, String)>) -> Vec<UnopenedFile> {
    files
        .into_iter()
        .map(|(path, reason)| UnopenedFile { path, reason })
        .collect()
}

/// Ask again for the rows that miss something, after the caller said where files are.
pub fn resolve_again(store: &EpcStore, rows: &mut BTreeMap<String, Row>) {
    let mut now = survey(store);
    for (declared, row) in rows.iter_mut().filter(|(_, row)| row.missing > 0) {
        if let Some(fresh) = now.remove(declared) {
            *row = fresh;
        }
    }
}

/// How many array pointers name no file at all.
pub fn unresolved_pointers(store: &EpcStore) -> usize {
    unnamed(&all_pointers(store))
}

fn unnamed(pointers: &ArrayPointers) -> usize {
    pointers
        .pointers
        .iter()
        .filter(|pointer| !pointer.location.is_resolved())
        .count()
}

// ---------------------------------------------------------------------------
// Designating a file
// ---------------------------------------------------------------------------

/// What a file a person proposes holds of the arrays declared under one name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Probe {
    /// How many distinct datasets the package declares under this name.
    pub datasets: usize,
    /// How many of them the proposed file holds. Zero: it is not the file.
    pub held: usize,
    /// How many are in no file today, the proposed one left aside.
    pub missing: usize,
    /// How many would still be in no file once the proposed one is designated.
    pub still_missing: usize,
}

/// How many of the arrays declared under a name a file holds, **without
/// designating it**: the question to ask before
/// `store.external_files_mut().set(declared, file)`, which takes the caller at
/// their word.
///
/// An error when the file is not there, does not open, or is of a format nothing
/// here reads: that is not the same answer as "it holds none of them". The file is
/// the caller's choice, on a share or not, and is not judged.
pub fn probe(store: &EpcStore, pointers: &ArrayPointers, declared: &str, file: &Path) -> Result<Probe> {
    if !store.external_files_ref().is_virtual() && !file.exists() {
        return Err(Error::ExternalData {
            location: file.display().to_string(),
            reason: ExternalDataReason::FileMissing,
        });
    }
    let named: Vec<ArrayPointer> = pointers
        .pointers
        .iter()
        .filter(|pointer| pointer.location.file == declared)
        .cloned()
        .collect();
    let mut out = Probe::default();
    for group in groups(&named) {
        let located = store.locate_datasets(declared, &group.wanted);
        for (location, found) in group.wanted.iter().zip(&located.found) {
            let held = store.file_holds(location, file)?;
            out.datasets += 1;
            out.held += usize::from(held);
            out.missing += usize::from(found.is_none());
            out.still_missing += usize::from(found.is_none() && !held);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The plan
// ---------------------------------------------------------------------------

/// What the caller allows a plan to write.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanOptions {
    /// Name a file that is **outside the folder of the package** too: by a path
    /// that climbs (`../data/x.h5`) on the same volume, by an absolute one
    /// otherwise.
    ///
    /// Off by default, because such a name holds on this computer only, or as long
    /// as the two folders keep their places: a person has to have agreed. Off, the
    /// name is left as it is and the plan says so ([`Repair::left`]).
    pub outside: bool,
}

/// What writing the answer down would change in the package, and what it would not.
///
/// Made by [`plan`], carried out by [`apply`], undone by [`revert`] with the same
/// value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Repair {
    /// The names replaced. One declared name is there several times when its arrays
    /// are in several files.
    pub names: Vec<NameChange>,
    /// The objects that write a file name themselves, and the fields that would
    /// change.
    pub objects: Vec<ObjectChange>,
    /// The `.rels` entries that would change: those of the proxies, and those some
    /// producers write on ordinary objects.
    pub relationships: Vec<RelationshipChange>,
    /// The names that are wrong and would stay so, with the reason. The rest of the
    /// plan holds.
    pub left: Vec<LeftName>,
    /// The names some arrays of which are in no file. Those arrays would go on
    /// naming it.
    pub missing: Vec<MissingName>,
    /// Why this repair cannot be carried out at all. Empty, or [`apply`] refuses.
    pub refusals: Vec<Refusal>,
    /// The objects that could not be read, `(uri, why)`: if they name a data file,
    /// it is not corrected.
    pub unread: Vec<(String, String)>,
    /// How many array pointers name no file at all today.
    pub unnamed: usize,
}

/// A declared name, and the one that would replace it for the arrays of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameChange {
    /// The name the package writes (empty when it writes none).
    pub declared: String,
    /// The name it would write.
    pub name: String,
    /// The file that name leads to.
    pub path: PathBuf,
    /// How many distinct datasets are in it.
    pub datasets: usize,
    /// How many array pointers point at those.
    pub pointers: usize,
}

/// An object whose own fields name a data file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectChange {
    /// Its uri.
    pub uri: String,
    /// The fields that would change.
    pub fields: Vec<FieldChange>,
}

/// One field that names a data file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    /// The path of the array inside the object ([`ArrayLocation::field_path`]).
    pub field_path: String,
    /// Which of [`Repair::names`] applies.
    pub change: usize,
}

/// One `.rels` entry that names a data file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationshipChange {
    /// The uuid of the proxy, or of the ordinary object, whose entry it is.
    pub uuid: String,
    /// The name it gives.
    pub declared: String,
    /// The name it would give.
    pub name: String,
    /// What this session had declared for that uuid before
    /// ([`EpcStore::declared_external_files`]), for [`revert`].
    pub before: Option<String>,
}

/// A name that is wrong and would stay so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftName {
    /// The name the package writes.
    pub declared: String,
    /// The file its arrays are in.
    pub path: PathBuf,
    /// Why it is left.
    pub why: LeftWhy,
    /// How many distinct datasets are in that file.
    pub datasets: usize,
    /// How many array pointers point at those.
    pub pointers: usize,
}

/// Why a name is left as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LeftWhy {
    /// The file is outside the folder of the package, and the caller did not ask
    /// for such names ([`PlanOptions::outside`]).
    Outside,
    /// The file is on another machine. A name that leads there is not followed when
    /// the package is read again ([`crate::external_name`]), so writing it would
    /// repair nothing, whatever the caller asks.
    OtherMachine,
    /// No name leads to this file from the package: it is not text, or it would be
    /// read as something else.
    Unwritable,
}

impl fmt::Display for LeftWhy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Outside => "the file is outside the folder of the package",
            Self::OtherMachine => {
                "the file is on another machine, and a name that leads there is not followed when the \
                 package is read"
            }
            Self::Unwritable => "no name written in the package would lead to this file",
        })
    }
}

/// A declared name some arrays of which are in no file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingName {
    /// The name the package writes.
    pub declared: String,
    /// How many distinct datasets are in no file.
    pub datasets: usize,
    /// How many array pointers point at those.
    pub pointers: usize,
    /// The files that were tried and could not be opened.
    pub unopened: Vec<UnopenedFile>,
}

/// Why a repair is refused as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// Several files hold the same arrays, and nothing says which one is meant.
    /// Designating one ([`ExternalFiles::set`]) settles it.
    Ambiguous {
        /// The name the package writes.
        declared: String,
        /// The files.
        files: Vec<PathBuf>,
        /// How many datasets are in more than one.
        datasets: usize,
    },
    /// One `EpcExternalPartReference` leads to arrays that are in several files,
    /// where it can name only one (EPC §3.2.3).
    SharedProxy {
        /// The uuid of the proxy.
        proxy: String,
        /// The files.
        files: Vec<PathBuf>,
    },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |files: &[PathBuf]| {
            files
                .iter()
                .map(|path| format!("`{}`", path.display()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match self {
            Self::Ambiguous {
                declared,
                files,
                datasets,
            } => write!(
                f,
                "{datasets} dataset(s) declared in `{declared}` are in several files, and nothing says \
                 which one is meant: {}; designate one (`--h5 NAME=PATH`, or `ExternalFiles::set`)",
                list(files)
            ),
            Self::SharedProxy { proxy, files } => write!(
                f,
                "the external part reference {proxy} stands for one file, and its arrays are in several: {}",
                list(files)
            ),
        }
    }
}

impl Repair {
    /// Whether the repair can be carried out at all.
    pub fn is_allowed(&self) -> bool {
        self.refusals.is_empty()
    }

    /// Whether carrying it out would change nothing.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty() && self.relationships.is_empty()
    }

    /// Whether every array names the file it is in: nothing to change, nothing
    /// left, missing or refused.
    pub fn is_right(&self) -> bool {
        self.is_empty() && self.is_allowed() && self.left.is_empty() && self.missing.is_empty()
    }

    /// How many objects and `.rels` entries would be rewritten.
    pub fn declarations(&self) -> usize {
        self.objects.len() + self.relationships.len()
    }

    /// How many fields of objects would be rewritten.
    pub fn fields(&self) -> usize {
        self.objects.iter().map(|object| object.fields.len()).sum()
    }

    /// The refusals in one sentence, for an error.
    fn refused(&self) -> Error {
        let why: Vec<String> = self.refusals.iter().map(ToString::to_string).collect();
        Error::Package(format!("this repair was refused: {}", why.join("; ")))
    }
}

/// What correcting the declared file names would change. Changes nothing.
///
/// With the default [`PlanOptions`]; [`plan_of`] takes others, and pointers already
/// read.
pub fn plan(store: &EpcStore) -> Repair {
    plan_of(store, &all_pointers(store), &PlanOptions::default())
}

/// Where the array of a pointer is, and the name the package will give for it.
struct End {
    file: PathBuf,
    name: String,
    /// Which of [`Repair::names`] says so; `None` when the name was right.
    change: Option<usize>,
}

/// What becomes of one declared name for the arrays of one file.
#[derive(Clone, Copy)]
enum Outcome {
    Right,
    Changed(usize),
    Left(usize),
}

/// [`plan`], over pointers already read.
///
/// A name is right when it leads **by itself** to the file its arrays are in: as
/// written or percent-decoded, from the folder of the package. A name the search
/// had to help - another file, the last segment of a path that is not there, a path
/// that is not followed - is replaced, and so is the absolute path of a file that
/// is in the folder, since it dies when the folder moves.
pub fn plan_of(store: &EpcStore, pointers: &ArrayPointers, options: &PlanOptions) -> Repair {
    let list = &pointers.pointers;
    let mut out = Repair {
        unread: pointers.unread.clone(),
        unnamed: unnamed(pointers),
        ..Default::default()
    };
    let mut ends: Vec<Option<End>> = Vec::new();
    ends.resize_with(list.len(), || None);

    for group in groups(list) {
        let located = store.locate_datasets(group.declared, &group.wanted);
        let files = choose(store, list, &group, &located, &mut out.refusals);
        let mut outcomes: HashMap<&Path, Outcome> = HashMap::new();
        for file in files.iter().flatten() {
            let outcome = match outcomes.get(file.as_path()) {
                Some(known) => *known,
                None => {
                    let judged = judge(
                        store.external_files_ref(),
                        group.declared,
                        file,
                        options,
                        &mut out,
                    );
                    outcomes.insert(file, judged);
                    judged
                }
            };
            match outcome {
                Outcome::Right => {}
                Outcome::Changed(at) => out.names[at].datasets += 1,
                Outcome::Left(at) => out.left[at].datasets += 1,
            }
        }

        let mut missing_pointers = 0usize;
        let mut behind: BTreeMap<String, BTreeSet<&Path>> = BTreeMap::new();
        for (&member, &dataset) in group.members.iter().zip(&group.dataset_of) {
            missing_pointers += usize::from(located.found[dataset].is_none());
            let Some(file) = &files[dataset] else {
                continue;
            };
            if let Some(proxy) = proxy_of(&list[member].location) {
                behind.entry(proxy).or_default().insert(file.as_path());
            }
            let (name, change) = match outcomes[file.as_path()] {
                Outcome::Right => (group.declared.to_string(), None),
                Outcome::Changed(at) => {
                    out.names[at].pointers += 1;
                    (out.names[at].name.clone(), Some(at))
                }
                Outcome::Left(at) => {
                    out.left[at].pointers += 1;
                    continue;
                }
            };
            ends[member] = Some(End {
                file: file.clone(),
                name,
                change,
            });
        }
        for (proxy, files) in behind.into_iter().filter(|(_, files)| files.len() > 1) {
            out.refusals.push(Refusal::SharedProxy {
                proxy,
                files: files.into_iter().map(Path::to_path_buf).collect(),
            });
        }
        let missing = located.found.iter().filter(|found| found.is_none()).count();
        if missing > 0 {
            out.missing.push(MissingName {
                declared: group.declared.to_string(),
                datasets: missing,
                pointers: missing_pointers,
                unopened: unopened(located.unopened),
            });
        }
    }

    write_fields(store, list, &ends, &mut out);
    write_relationships(store, list, &ends, &mut out);
    out
}

/// The proxy an array goes through, in lower case, when it is one: the "uuid" of
/// the reference may be the name of the file itself, which
/// [`EpcStore::external_file_for`] reads and which is then a field to correct.
fn proxy_of(location: &ArrayLocation) -> Option<String> {
    location
        .proxy_uuid
        .as_deref()
        .filter(|uuid| identifiers::is_uuid(uuid))
        .map(str::to_ascii_lowercase)
}

/// The file each dataset of a group is in; `None` when it is in none, or when
/// several hold it and nothing says which one is meant.
///
/// What may say it is the uuid a data file carries at its root, which is that of
/// its `EpcExternalPartReference` (EPC §3.2.3): when one file alone has it, that is
/// the one.
fn choose(
    store: &EpcStore,
    pointers: &[ArrayPointer],
    group: &Group<'_>,
    located: &Located,
    refusals: &mut Vec<Refusal>,
) -> Vec<Option<PathBuf>> {
    let mut rivals: Vec<Vec<&PathBuf>> = vec![Vec::new(); group.wanted.len()];
    for (path, held) in &located.also {
        for &dataset in held {
            rivals[dataset].push(path);
        }
    }
    let mut proxies: Vec<Option<String>> = vec![None; group.wanted.len()];
    for (&member, &dataset) in group.members.iter().zip(&group.dataset_of) {
        if proxies[dataset].is_none() {
            proxies[dataset] = proxy_of(&pointers[member].location);
        }
    }

    let mut uuids: HashMap<&PathBuf, Option<String>> = HashMap::new();
    let mut doubtful: BTreeSet<PathBuf> = BTreeSet::new();
    let mut datasets = 0usize;
    let mut out = Vec::with_capacity(group.wanted.len());
    for (dataset, found) in located.found.iter().enumerate() {
        let Some(found) = found else {
            out.push(None);
            continue;
        };
        if rivals[dataset].is_empty() {
            out.push(Some(found.path.clone()));
            continue;
        }
        let mut among: Vec<&PathBuf> = vec![&found.path];
        among.extend(&rivals[dataset]);
        let mut marked: Vec<&PathBuf> = Vec::new();
        if let Some(proxy) = &proxies[dataset] {
            for &file in &among {
                let uuid = uuids
                    .entry(file)
                    .or_insert_with(|| store.data_file_uuid(group.wanted[dataset], file));
                if uuid
                    .as_deref()
                    .is_some_and(|uuid| uuid.eq_ignore_ascii_case(proxy))
                {
                    marked.push(file);
                }
            }
        }
        if let [only] = marked[..] {
            out.push(Some(only.clone()));
            continue;
        }
        datasets += 1;
        doubtful.extend(among.into_iter().cloned());
        out.push(None);
    }
    if datasets > 0 {
        refusals.push(Refusal::Ambiguous {
            declared: group.declared.to_string(),
            files: doubtful.into_iter().collect(),
            datasets,
        });
    }
    out
}

/// Judge one declared name against the file its arrays are in, and enter it in the
/// plan when it is wrong.
fn judge(
    files: &ExternalFiles,
    declared: &str,
    file: &Path,
    options: &PlanOptions,
    out: &mut Repair,
) -> Outcome {
    match name_for(files, declared, file, options) {
        Ok(None) => Outcome::Right,
        Ok(Some(name)) => {
            out.names.push(NameChange {
                declared: declared.to_string(),
                name,
                path: file.to_path_buf(),
                datasets: 0,
                pointers: 0,
            });
            Outcome::Changed(out.names.len() - 1)
        }
        Err(why) => {
            out.left.push(LeftName {
                declared: declared.to_string(),
                path: file.to_path_buf(),
                why,
                datasets: 0,
                pointers: 0,
            });
            Outcome::Left(out.left.len() - 1)
        }
    }
}

/// The name a package should give a file: `None` when the declared one is right,
/// an error when none is to be written.
fn name_for(
    files: &ExternalFiles,
    declared: &str,
    file: &Path,
    options: &PlanOptions,
) -> std::result::Result<Option<String>, LeftWhy> {
    if files.is_virtual() {
        // A store with no disk knows names, not places.
        if files.leads_to(declared, file) {
            return Ok(None);
        }
        return match file.to_str() {
            Some(name) if refusal(name).is_none() => Ok(Some(name.to_string())),
            _ => Err(LeftWhy::Unwritable),
        };
    }

    let seen = files.root().and_then(|root| seen_from(root, file));
    let inside = matches!(seen, Some(Seen::Inside(_)));
    let climbs = matches!(seen, Some(Seen::Above(_)));
    if files.leads_to(declared, file) && !(inside && Path::new(declared).is_absolute()) {
        return Ok(None);
    }
    if !inside {
        // On another machine, unless the package is there too: `../data/x.h5` is
        // then read again without naming that machine.
        let with_it = climbs && files.root().is_some_and(on_another_machine);
        if on_another_machine(file) && !with_it {
            return Err(LeftWhy::OtherMachine);
        }
        if !options.outside {
            return Err(LeftWhy::Outside);
        }
    }
    let names: Vec<String> = match seen {
        Some(Seen::Inside(name) | Seen::Apart(name)) => vec![name],
        // The path that climbs is worked out on the text, and a link on the way may
        // lead it elsewhere: the absolute one is there for that.
        Some(Seen::Above(name)) => std::iter::once(name).chain(absolute(file)).collect(),
        None => absolute(file).into_iter().collect(),
    };
    // Never a name that the reader would not follow, or would follow elsewhere.
    names
        .into_iter()
        .find(|name| files.leads_to(name, file))
        .map(Some)
        .ok_or(LeftWhy::Unwritable)
}

fn on_another_machine(path: &Path) -> bool {
    refusal(&path.to_string_lossy()) == Some(NameRefusal::OtherMachine)
}

/// The fields to rewrite, object by object, and the entries of the proxies, in the
/// order of the pointers.
fn write_fields(store: &EpcStore, pointers: &[ArrayPointer], ends: &[Option<End>], out: &mut Repair) {
    let mut proxies: HashSet<String> = HashSet::new();
    for (pointer, end) in pointers.iter().zip(ends) {
        let Some(change) = end.as_ref().and_then(|end| end.change) else {
            continue;
        };
        if let Some(proxy) = proxy_of(&pointer.location) {
            if proxies.insert(proxy.clone()) {
                let named = &out.names[change];
                let entry = relationship(store, proxy, &named.declared, &named.name);
                out.relationships.push(entry);
            }
            continue;
        }
        let field = FieldChange {
            field_path: pointer.location.field_path.clone(),
            change,
        };
        match out.objects.last_mut() {
            Some(object) if object.uri == pointer.object => object.fields.push(field),
            _ => out.objects.push(ObjectChange {
                uri: pointer.object.clone(),
                fields: vec![field],
            }),
        }
    }
}

fn relationship(store: &EpcStore, uuid: String, declared: &str, name: &str) -> RelationshipChange {
    RelationshipChange {
        before: store.declared_external_files().get(&uuid).cloned(),
        uuid,
        declared: declared.to_string(),
        name: name.to_string(),
    }
}

/// The `.rels` entries that name a data file and that no array goes through: those
/// of ordinary objects (EPC v1.1 §3.2.3.1, p. 13, asks for one on "each data object
/// that references an HDF5 file"), and those of proxies nothing uses.
///
/// Such an entry follows the arrays: those of its own object under that name, else
/// all those of the package under it when they are in one file, else, when it leads
/// nowhere, those of its own object under any name.
fn write_relationships(store: &EpcStore, pointers: &[ArrayPointer], ends: &[Option<End>], out: &mut Repair) {
    let files = store.external_files_ref();
    let mut through: HashSet<String> = HashSet::new();
    let mut own: HashMap<&str, Vec<(&str, &End)>> = HashMap::new();
    let mut under: HashMap<&str, Option<&End>> = HashMap::new();
    for (pointer, end) in pointers.iter().zip(ends) {
        through.extend(proxy_of(&pointer.location));
        let Some(end) = end else {
            continue;
        };
        let declared = pointer.location.file.as_str();
        own.entry(pointer.uuid.as_str())
            .or_default()
            .push((declared, end));
        let one = under.entry(declared).or_insert(Some(end));
        if one.is_some_and(|known| known.file != end.file) {
            *one = None;
        }
    }

    let mut cited = store.external_file_map();
    cited.extend(store.object_external_file_map());
    for (uuid, declared) in cited {
        if through.contains(&uuid) {
            continue;
        }
        let mine = own.get(uuid.as_str()).map(Vec::as_slice).unwrap_or_default();
        let of_that_name = mine
            .iter()
            .find(|(name, _)| *name == declared || bare_name(name) == bare_name(&declared))
            .map(|(_, end)| *end);
        let end = of_that_name
            .or_else(|| under.get(declared.as_str()).copied().flatten())
            .or_else(|| match files.resolve(&declared) {
                Ok(_) => None,
                Err(_) => mine.first().map(|(_, end)| *end),
            });
        if let Some(end) = end
            && end.name != declared
            && !files.leads_to(&declared, &end.file)
        {
            let entry = relationship(store, uuid, &declared, &end.name);
            out.relationships.push(entry);
        }
    }
}

// ---------------------------------------------------------------------------
// Carrying it out
// ---------------------------------------------------------------------------

/// Carry out a repair in memory, or refuse the whole of it. The disk is not
/// touched: saving the package writes it, and no data file is ever changed.
///
/// Refused when the plan is ([`Repair::is_allowed`]), and when the package has
/// changed since: a field or a `.rels` entry that no longer says what the plan
/// replaces. Everything is checked before anything is written.
pub fn apply(store: &mut EpcStore, repair: &Repair) -> Result<()> {
    if !repair.is_allowed() {
        return Err(repair.refused());
    }
    play(store, repair, Way::Forward)
}

/// Undo [`apply`]: every name as it was. Refused as a whole, too, when the package
/// no longer says what the repair wrote.
pub fn revert(store: &mut EpcStore, repair: &Repair) -> Result<()> {
    play(store, repair, Way::Back)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Forward,
    Back,
}

/// The one body of [`apply`] and [`revert`], so that the two cannot differ.
fn play(store: &mut EpcStore, repair: &Repair, way: Way) -> Result<()> {
    // Everything first on copies: a plan that has gone stale changes nothing.
    for entry in &repair.relationships {
        let said = store.declared_external_files().get(&entry.uuid);
        let expected = match way {
            Way::Forward => entry.before.as_ref(),
            Way::Back => Some(&entry.name),
        };
        if said != expected {
            let or_none = |name: Option<&String>| name.cloned().unwrap_or_default();
            return Err(stale(
                &format!("the file declared for {}", entry.uuid),
                &or_none(said),
                &or_none(expected),
            ));
        }
    }
    for change in &repair.objects {
        let mut copy = store.get_object(&change.uri)?;
        rewrite(copy.as_reflect_mut(), change, repair, way)?;
    }

    for change in &repair.objects {
        rewrite(store.edit(&change.uri)?, change, repair, way)?;
    }
    for entry in &repair.relationships {
        let file = match way {
            Way::Forward => Some(entry.name.clone()),
            Way::Back => entry.before.clone(),
        };
        store.set_declared_file(&entry.uuid, file);
    }
    Ok(())
}

fn stale(what: &str, said: &str, expected: &str) -> Error {
    Error::Package(format!(
        "{what} says `{said}` and not `{expected}`: the package has changed since this repair was planned, \
         and nothing was rewritten"
    ))
}

/// Write the names of one object, each checked before it is replaced.
fn rewrite(object: &mut dyn Reflect, change: &ObjectChange, repair: &Repair, way: Way) -> Result<()> {
    for field in &change.fields {
        let named = repair
            .names
            .get(field.change)
            .ok_or_else(|| Error::Package("this repair cites a change it does not hold".to_string()))?;
        let (from, to) = match way {
            Way::Forward => (&named.declared, &named.name),
            Way::Back => (&named.name, &named.declared),
        };
        let (holder, name) = name_field(&mut *object, &field.field_path)?;
        let said = text(&*holder, name).unwrap_or_default();
        if said != *from {
            let what = format!("`{}` of {}", field.field_path, change.uri);
            return Err(stale(&what, &said, from));
        }
        holder.set_field(name, OwnedValue::Str(to.clone()))?;
    }
    Ok(())
}

/// The object and the field that hold the file name of the array at this path.
///
/// The part itself for the forms that name their file; its proxy reference for the
/// others, whose `UUID` some producers use to hold the file name
/// ([`EpcStore::external_file_for`]).
fn name_field<'a>(
    object: &'a mut dyn Reflect,
    field_path: &str,
) -> Result<(&'a mut dyn Reflect, &'static str)> {
    let part = path::object_mut(object, field_path)?;
    let part_type = part.type_info().name;
    let Some(reference) = crate::array::proxy_field(part_type) else {
        return Ok((part, crate::array::file_field(part_type)));
    };
    part.field_object_mut(reference, None)
        .map(|holder| (holder, "uuid"))
        .ok_or_else(|| Error::Package(format!("`{field_path}` has no `{reference}` any more")))
}

/// What [`fix`] did.
#[derive(Debug)]
pub struct Fixed {
    /// `(declared, now)` for each name rewritten.
    pub renamed: Vec<(String, String)>,
    /// How many declarations were rewritten (`.rels` entries and objects).
    pub declarations: usize,
    /// What the writer had to say.
    pub diagnostics: Vec<Diagnostic>,
    /// Array pointers naming no file before the repair.
    pub before: usize,
}

impl Fixed {
    /// How many pointers named a file before and name none in `written`, the
    /// package as written **read back by the caller**.
    ///
    /// Reopening and counting is the only verdict that does not take the
    /// writer's word for it. Non-zero means the package used an
    /// `externalResource` relationship the writer does not reproduce: the
    /// repaired package still reads, because the search finds the file, but
    /// another tool may not. The repair did not repair.
    pub fn lost(&self, written: &EpcStore) -> usize {
        unresolved_pointers(written).saturating_sub(self.before)
    }
}

/// Write the answer down in `out`: [`plan`] for the names of `rows`, [`apply`],
/// then a save. `None`, and nothing written, when there is nothing to change.
///
/// The error of a plan that is refused names every refusal. What the plan leaves -
/// a file outside the folder, an array in no file - is not told here: a caller that
/// has a person in front of it plans first ([`plan_of`]), shows it, and calls
/// [`write`](fn@write).
///
/// The caller reopens `out` with its own reading switches and asks
/// [`Fixed::lost`] for the verdict.
pub fn fix(store: &mut EpcStore, rows: &BTreeMap<String, Row>, out: &Path) -> Result<Option<Fixed>> {
    let mut pointers = all_pointers(store);
    pointers
        .pointers
        .retain(|pointer| rows.contains_key(&pointer.location.file));
    let repair = plan_of(store, &pointers, &PlanOptions::default());
    write(store, &repair, out)
}

/// Carry out a plan and save the package at `out`. `None`, and nothing written, when
/// the plan changes nothing.
///
/// The names are relative to the folder of the package as it was **opened**: written
/// into another folder, it finds its data files once they are beside it in the same
/// way. When the save fails, the package in memory is put back as it was.
pub fn write(store: &mut EpcStore, repair: &Repair, out: &Path) -> Result<Option<Fixed>> {
    if !repair.is_allowed() {
        return Err(repair.refused());
    }
    if repair.is_empty() {
        return Ok(None);
    }
    apply(store, repair)?;
    let diagnostics = match store.save_as(out, &SaveOptions::default()) {
        Ok(diagnostics) => diagnostics,
        Err(why) => {
            revert(store, repair)?;
            return Err(why);
        }
    };
    let fields = repair.names.iter().map(|one| (&one.declared, &one.name));
    let entries = repair.relationships.iter().map(|one| (&one.declared, &one.name));
    let mut renamed: Vec<(String, String)> = Vec::new();
    for (declared, name) in fields.chain(entries) {
        if !renamed.iter().any(|(from, to)| from == declared && to == name) {
            renamed.push((declared.clone(), name.clone()));
        }
    }
    Ok(Some(Fixed {
        renamed,
        declarations: repair.declarations(),
        diagnostics,
        before: repair.unnamed,
    }))
}

/// Replace a file name wherever an object writes one, and say how many times.
///
/// Reflection rather than a typed walk: the field is `URI` on an eml 2.3
/// `ExternalDataArrayPart` and `PathInHdfFile` has no name at all in 2.0, and a
/// version this build learns tomorrow is handled by the same code.
pub fn rename_uris(object: &mut dyn Reflect, from: &str, to: &str) -> usize {
    let mut changed = 0usize;
    let fields: Vec<(&'static str, usize)> = object
        .type_info()
        .fields
        .iter()
        .map(|f| {
            let occurrences = object.field(f.name).map(|v| v.occurrences()).unwrap_or(0);
            (f.name, occurrences)
        })
        .collect();

    for (name, occurrences) in fields {
        // The scalar that carries a file name, whatever the release calls the
        // element around it.
        if name.eq_ignore_ascii_case("URI")
            && let Some(FieldValue::Scalar(scalar)) = object.field(name)
        {
            let text = scalar.to_string();
            let bare = text.rsplit(['/', '\\']).next().unwrap_or(&text);
            if text == from || bare == from {
                if object.set_field(name, OwnedValue::Str(to.to_string())).is_ok() {
                    changed += 1;
                }
                continue;
            }
        }
        // The fesapi trick, read by `EpcStore::external_file_for` (step 2): a proxy reference whose `UUID` holds the
        // file name itself. The reader takes it as the file's name, so the repair rewrites it where the reader reads
        // it; only when `from` is not a uuid and the field says exactly `from`, so a real uuid is never touched.
        if name.eq_ignore_ascii_case("UUID")
            && !identifiers::is_uuid(from)
            && let Some(FieldValue::Scalar(scalar)) = object.field(name)
            && scalar.to_string() == from
        {
            if object.set_field(name, OwnedValue::Str(to.to_string())).is_ok() {
                changed += 1;
            }
            continue;
        }
        // Descend. `field_object_mut` is the only mutable way in, so a list is
        // walked by index rather than by iterator.
        match occurrences {
            0 => {
                if let Some(child) = object.field_object_mut(name, None) {
                    changed += rename_uris(child, from, to);
                }
            }
            n => {
                for index in 0..n {
                    if let Some(child) = object.field_object_mut(name, Some(index)) {
                        changed += rename_uris(child, from, to);
                    }
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_on_another_machine_is_never_named() {
        // Paths only: the folder does not exist, so nothing is asked of the disk
        // beyond it, and the share (RFC 6761 section 6.4) of nobody.
        let files = ExternalFiles::with_root("no-such-folder-of-this-test");
        let share = Path::new("//server.invalid/share/x.h5");
        for outside in [false, true] {
            assert_eq!(
                name_for(&files, "x.h5", share, &PlanOptions { outside }),
                Err(LeftWhy::OtherMachine),
                "outside: {outside}"
            );
        }
        // Break it: look at the option before the machine in `name_for`, or drop the
        // machine.
    }

    #[test]
    fn a_store_without_a_disk_is_corrected_by_name() {
        let mut files = ExternalFiles::default();
        files.declare_present("final.h5");
        let held = Path::new("final.h5");
        let options = PlanOptions::default();
        assert_eq!(
            name_for(&files, "model.h5", held, &options),
            Ok(Some("final.h5".to_string()))
        );
        assert_eq!(name_for(&files, "data/final.h5", held, &options), Ok(None));
        // Break it: look for the folder of a store that has none.
    }
}
