//! Which data file holds an array: the search, and what it remembers.
//!
//! The order of the places is [`Origin`]'s and the content decides; see
//! [`crate::backend`] for the reasons. This is the store's half: asking each
//! place, saying where it went, and **not asking twice what it already knows**.
//!
//! # What is remembered
//!
//! A package whose data file was renamed has every array to look for, and all of
//! them are in the same file. So the store keeps:
//!
//! - for each dataset, the file it was found in;
//! - for each name the package writes, the files its datasets were found in: they
//!   are asked first among the places nobody stated;
//! - the list of the folder, read again only when the folder has changed, and
//!   which of its files a backend can read.
//!
//! What a person or the document states is asked before any of it, every time.
//! All of it is forgotten when the caller says where a file is, when a file found
//! is not there any more, and on request ([`EpcStore::forget_data_files`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard};
use std::time::SystemTime;

use super::{EpcStore, missing_or_unsupported};
use crate::array::{ArrayLocation, Resolution};
use crate::backend::{ArrayBackend, Candidate, Origin, companion_of};
use crate::error::{Diagnostic, Error, ExternalDataReason, Result};

/// What the searches of a store have learnt of the disk.
#[derive(Default)]
pub(super) struct Found {
    /// The file each `(declared name, dataset)` pair was found in.
    arrays: HashMap<(String, String), PathBuf>,
    /// The files found for a declared name in places nobody stated, in the order
    /// they were found.
    by_name: HashMap<String, Vec<Candidate>>,
    folder: Option<Folder>,
    /// Per MIME type, the files of the folder a backend can read, and its rank.
    readable: HashMap<Option<String>, Arc<[(PathBuf, usize)]>>,
    /// How many times the folder was listed.
    listings: u64,
}

/// The folder of the package, as it was listed.
struct Folder {
    /// Its modification time: adding, renaming or removing a file moves it.
    stamp: Option<SystemTime>,
    files: Arc<[PathBuf]>,
}

/// How a search went, for the message when nothing holds the dataset.
#[derive(Default)]
struct Tried {
    /// The places looked at.
    places: usize,
    /// The files asked, that did not answer.
    asked: usize,
    /// Those of them that could not be opened, with the reason.
    unopened: Vec<String>,
    /// No backend reads this format. Kept because, when *no* place had a backend,
    /// the answer is that one and not "the file is missing".
    no_backend: Option<Error>,
    /// A file that has the path and leads to another file instead of holding the
    /// values: the search goes on, and this is the answer when nobody has them.
    elsewhere: Option<Error>,
}

/// Where the datasets asked for under one declared name are. The indices are
/// those of the list asked for.
pub(crate) struct Located {
    /// The file each one would be read from.
    pub(crate) found: Vec<Option<Candidate>>,
    /// The other files of the folder that hold some of the datasets the search had
    /// to find, and which ones.
    pub(crate) also: Vec<(PathBuf, Vec<usize>)>,
    /// The files that could not be opened, or that nothing here reads.
    pub(crate) unopened: Vec<(PathBuf, String)>,
}

impl Located {
    /// Ask one file for these datasets: found there when nothing held them before,
    /// held there too otherwise.
    fn ask(
        &mut self,
        backend: &dyn ArrayBackend,
        candidate: &Candidate,
        wanted: &[&ArrayLocation],
        todo: &[usize],
    ) {
        if let Err(why) = backend.opens(&candidate.path) {
            self.shut(&candidate.path, &why);
            return;
        }
        let mut also = Vec::new();
        for &index in todo {
            let dataset = &wanted[index].path_in_file;
            let held = !dataset.is_empty() && backend.metadata(&candidate.path, dataset).is_ok();
            if self.found[index].is_some() {
                if held {
                    also.push(index);
                }
            } else if held || dataset.is_empty() {
                // An empty path asks nothing of the file, as in a read.
                self.found[index] = Some(candidate.clone());
            }
        }
        if !also.is_empty() {
            self.also.push((candidate.path.clone(), also));
        }
    }

    fn shut(&mut self, path: &Path, why: &Error) {
        if !self.unopened.iter().any(|(known, _)| known == path) {
            self.unopened.push((path.to_path_buf(), reason_of(why)));
        }
    }
}

/// The reason alone, for a caller that shows the file beside it.
fn reason_of(why: &Error) -> String {
    match why {
        Error::ExternalData { reason, .. } => reason.to_string(),
        other => other.to_string(),
    }
}

impl EpcStore {
    /// Forget which data files the arrays were found in, and the list of the folder.
    ///
    /// A search made afterwards starts afresh: what "try again" means once a file
    /// was repaired, or a better one put in its place. Not needed for a file added
    /// to the folder or removed from it, which the store notices, nor after
    /// [`EpcStore::external_files_mut`], which does this.
    pub fn forget_data_files(&self) {
        let mut found = self.found();
        let listings = found.listings;
        *found = Found {
            listings,
            ..Found::default()
        };
    }

    /// How many times this store has listed the folder of its package.
    ///
    /// The scoreboard of the search: one listing serves every array, found or not,
    /// while the folder does not change. Zero for a package whose names are right.
    pub fn folder_listings(&self) -> u64 {
        self.found().listings
    }

    fn found(&self) -> MutexGuard<'_, Found> {
        self.found
            .lock()
            .expect("the found-files lock is never held across a panic")
    }

    /// What the search settled on for this pair last time.
    pub(super) fn remembered(&self, declared: &str, dataset: &str) -> Option<PathBuf> {
        self.found()
            .arrays
            .get(&(declared.to_string(), dataset.to_string()))
            .cloned()
    }

    /// Which file actually holds this array, by opening candidates and asking,
    /// and **why** that one.
    ///
    /// **The content decides, not the name.** The document's name is tried
    /// first because it is usually right, but a candidate that exists and does
    /// not hold the dataset steps aside for the next one rather than failing
    /// the read - see [`ExternalFiles::candidates`] for the order and
    /// [`Origin`] for why each place is in it. Between what is stated and the rest
    /// of the folder come the files this name was already found in.
    ///
    /// That is what makes a renamed pair readable. Someone who renames
    /// `model.epc` and `model.h5` to `model_final.*` has not lost a number;
    /// they have broken a string, and every array they own is still sitting
    /// next to the package. Refusing them over the string is refusing to read
    /// data that is present.
    ///
    /// Every departure from what the document named is recorded. Being
    /// permissive is a trade - the name is also what stops a package reading
    /// somebody else's file - and it is paid for by saying so, once per
    /// dataset, with what was asked for and what was used instead.
    ///
    /// [`ExternalFiles::candidates`]: crate::backend::ExternalFiles::candidates
    pub(super) fn search_array(&self, location: &ArrayLocation) -> Result<(&dyn ArrayBackend, Resolution)> {
        let declared = self.resolved_file(location).unwrap_or_default();
        let mut tried = Tried::default();

        let stated = self.external.stated_candidates(&declared, self.path.as_deref());
        for candidate in &stated {
            match self.backends.find(location, &candidate.path) {
                Ok(backend) => {
                    if self.holds(backend, location, &candidate.path, &mut tried) {
                        return Ok((backend, self.settle(location, &declared, candidate)));
                    }
                }
                Err(why) => {
                    tried.places += 1;
                    tried.no_backend.get_or_insert(why);
                }
            }
        }

        // The files this name was found in, before the folder is even looked at.
        let known = self.known_files(&declared);
        for candidate in &known {
            if let Ok(backend) = self.backends.find(location, &candidate.path)
                && self.holds(backend, location, &candidate.path, &mut tried)
            {
                return Ok((backend, self.settle(location, &declared, candidate)));
            }
        }

        let seen: HashSet<&Path> = stated
            .iter()
            .chain(&known)
            .map(|candidate| candidate.path.as_path())
            .collect();
        let readable = self.readable_files(location);
        for (path, rank) in self.companion_first(&readable) {
            if seen.contains(path.as_path()) {
                continue;
            }
            if let Some(backend) = self.backends.at(*rank)
                && self.holds(backend, location, path, &mut tried)
            {
                let candidate = self.unnamed(path);
                return Ok((backend, self.settle(location, &declared, &candidate)));
            }
        }
        // A folder that holds files, none of which any backend reads **because of
        // the format the pointer declares**: the capability is missing, not the file.
        if readable.is_empty() && location.mime.is_some() {
            let files = self.folder_files();
            if let Some(any) = files.first()
                && let Err(why) = self.backends.find(location, any)
            {
                tried.no_backend.get_or_insert(why);
            }
        }

        self.note_refused_name(&declared, None);
        if let Some(why) = tried.elsewhere.take() {
            return Err(why);
        }
        let detail = self.how_hard(location, &declared, &tried);
        self.record(Diagnostic::warning(&location.field_path, detail.clone()));
        Err(missing_or_unsupported(
            location,
            &declared,
            &self.backends,
            tried.no_backend.take(),
            Some(&detail),
        ))
    }

    /// Whether this file holds the dataset, noting what it answered when not.
    ///
    /// An empty dataset path asks nothing, and existence is a test the list of
    /// candidates has already applied.
    fn holds(
        &self,
        backend: &dyn ArrayBackend,
        location: &ArrayLocation,
        path: &Path,
        tried: &mut Tried,
    ) -> bool {
        tried.places += 1;
        if location.path_in_file.is_empty() {
            return true;
        }
        let Err(why) = backend.metadata(path, &location.path_in_file) else {
            return true;
        };
        tried.asked += 1;
        if matches!(
            why,
            Error::ExternalData {
                reason: ExternalDataReason::RefusedReference { .. },
                ..
            }
        ) {
            self.record(Diagnostic::warning(&location.field_path, why.to_string()));
            tried.elsewhere.get_or_insert(why);
        } else if let Err(shut) = backend.opens(path) {
            tried
                .unopened
                .push(format!("`{}` ({})", path.display(), reason_of(&shut)));
        }
        false
    }

    /// The message when nothing held a dataset: how hard the search looked, because
    /// "file missing" over a folder full of files is the least useful thing this
    /// could say.
    ///
    /// **Carried by the error, not just logged.** The diagnostic log is a separate
    /// channel a caller may never read; the detail rides on the error's `location`
    /// too, the way the wasm backend already keeps what the browser said. The
    /// *reason* stays [`ExternalDataReason::FileMissing`] (or `RefusedName`, for a
    /// name that was not followed), because that is what tells the caller to try
    /// another candidate or ask for the file.
    fn how_hard(&self, location: &ArrayLocation, declared: &str, tried: &Tried) -> String {
        let dataset = &location.path_in_file;
        // Zero questions *and* no backend anywhere: nothing to ask with.
        if tried.asked == 0 && tried.no_backend.is_some() {
            return format!(
                "`{dataset}` was not looked for: no backend in this build reads {}",
                location.mime.as_deref().unwrap_or("this format")
            );
        }
        let mut said = format!(
            "`{dataset}` is in none of the {} candidate file(s) for `{declared}`",
            tried.places
        );
        let opened = tried.asked - tried.unopened.len();
        if opened > 0 {
            said.push_str(&format!("; {opened} of them were opened and did not hold it"));
        }
        if !tried.unopened.is_empty() {
            said.push_str(&format!(
                "; {} could not be opened: {}",
                tried.unopened.len(),
                tried.unopened.join(", ")
            ));
        }
        // A path the caller offered that is not on disk never reached the
        // candidates, so "0 candidate file(s)" would hide the one thing they most
        // need to hear: that the file they pointed at is not there.
        let absent: Vec<String> = self
            .external
            .missing_offers()
            .iter()
            .map(|path| format!("`{}`", path.display()))
            .collect();
        if !absent.is_empty() {
            said.push_str(&format!(
                "; offered by the caller and not found on disk: {}",
                absent.join(", ")
            ));
        }
        said
    }

    /// Say where an array was found when it is not where the document says, and
    /// remember it.
    fn settle(&self, location: &ArrayLocation, declared: &str, candidate: &Candidate) -> Resolution {
        self.note_decoded_name(location, declared, candidate.origin, &candidate.path);
        self.note_refused_name(declared, Some(candidate.origin));
        let dataset = &location.path_in_file;
        if candidate.origin.is_a_departure() {
            let new = self
                .departures
                .lock()
                .expect("the departures lock is never held across a panic")
                .entry((declared.to_string(), candidate.path.clone()))
                .or_insert_with(|| (candidate.origin, BTreeSet::new()))
                .1
                .insert(dataset.clone());
            if new {
                let message = match declared.is_empty() {
                    true => format!(
                        "no part, relationship or declaration names the file holding this array; \
                         found `{}` - {} - which holds `{dataset}`",
                        candidate.path.display(),
                        candidate.origin.describe()
                    ),
                    false => format!(
                        "the array names `{declared}`, which does not hold `{dataset}`; read from \
                         `{}` instead - {}",
                        candidate.path.display(),
                        candidate.origin.describe()
                    ),
                };
                // Pushed as it is: the set above has just said that this dataset was
                // not reported, where looking the sentence up in the log would make
                // reading a renamed package quadratic.
                self.diagnostics
                    .lock()
                    .expect("the diagnostics lock is never held across a panic")
                    .push(Diagnostic::warning(&location.field_path, message));
            }
        }
        let mut found = self.found();
        found
            .arrays
            .insert((declared.to_string(), dataset.clone()), candidate.path.clone());
        if candidate.origin > Origin::Declared {
            let known = found.by_name.entry(declared.to_string()).or_default();
            if !known.iter().any(|one| one.path == candidate.path) {
                known.push(candidate.clone());
            }
        }
        Resolution {
            declared: declared.to_string(),
            path: candidate.path.clone(),
            origin: candidate.origin,
        }
    }

    /// The files this name was found in. When one of them is not there any more,
    /// everything remembered is dropped: the folder is not what it was.
    fn known_files(&self, declared: &str) -> Vec<Candidate> {
        let known = self.found().by_name.get(declared).cloned().unwrap_or_default();
        if known.iter().all(|candidate| candidate.path.exists()) {
            return known;
        }
        self.forget_data_files();
        Vec::new()
    }

    /// The other files of the folder, listed again only when it has changed.
    fn folder_files(&self) -> Arc<[PathBuf]> {
        let Some(root) = self.external.root() else {
            return Arc::from(Vec::new());
        };
        // Taken before the listing: a file added meanwhile makes the next look
        // list again.
        let stamp = std::fs::metadata(root).and_then(|folder| folder.modified()).ok();
        let known = self
            .found()
            .folder
            .as_ref()
            .filter(|folder| folder.stamp == stamp)
            .map(|folder| Arc::clone(&folder.files));
        if let Some(files) = known {
            return files;
        }
        let files: Arc<[PathBuf]> = self.external.neighbours().into();
        let mut found = self.found();
        found.listings += 1;
        found.readable.clear();
        found.folder = Some(Folder {
            stamp,
            files: Arc::clone(&files),
        });
        files
    }

    /// The files of the folder that a backend can read for this pointer. A backend
    /// is asked once per file, whatever the number of arrays.
    fn readable_files(&self, location: &ArrayLocation) -> Arc<[(PathBuf, usize)]> {
        let files = self.folder_files();
        let known = self.found().readable.get(&location.mime).map(Arc::clone);
        if let Some(readable) = known {
            return readable;
        }
        let readable: Arc<[(PathBuf, usize)]> = files
            .iter()
            .filter_map(|path| {
                let rank = self.backends.reader_of_unnamed(location.mime.as_deref(), path)?;
                Some((path.clone(), rank))
            })
            .collect();
        self.found()
            .readable
            .insert(location.mime.clone(), Arc::clone(&readable));
        readable
    }

    /// The files nobody named, in the order they are tried: the companion, then the
    /// neighbours. The companion is one of the listed files, so it is moved ahead
    /// rather than looked for.
    fn companion_first<'a>(&self, readable: &'a [(PathBuf, usize)]) -> Vec<&'a (PathBuf, usize)> {
        let companion = self.path.as_deref().and_then(companion_of);
        let (mut ahead, rest): (Vec<_>, Vec<_>) = readable
            .iter()
            .partition(|(path, _)| companion.as_ref() == Some(path));
        ahead.extend(rest);
        ahead
    }

    /// A file nobody named, with why it is tried.
    fn unnamed(&self, path: &Path) -> Candidate {
        let companion = self.path.as_deref().and_then(companion_of);
        Candidate {
            origin: match companion.as_deref() == Some(path) {
                true => Origin::Companion,
                false => Origin::Neighbour,
            },
            path: path.to_path_buf(),
        }
    }

    /// Where every one of these datasets is, all of them declared under one name.
    ///
    /// The same places in the same order as a read, but **file by file** rather than
    /// array by array: a file is opened once for all of them, however many are
    /// missing. A question, so nothing is recorded or remembered: the departures of
    /// the store go on saying what was *read*.
    pub(crate) fn locate_datasets(&self, declared: &str, wanted: &[&ArrayLocation]) -> Located {
        let mut out = Located {
            found: vec![None; wanted.len()],
            also: Vec::new(),
            unopened: Vec::new(),
        };
        // The format is part of the question: which backend is asked depends on it.
        let mut formats: BTreeMap<Option<&str>, Vec<usize>> = BTreeMap::new();
        for (index, location) in wanted.iter().enumerate() {
            formats.entry(location.mime.as_deref()).or_default().push(index);
        }
        for members in formats.values() {
            let sample = wanted[members[0]];
            let left = |out: &Located| -> Vec<usize> {
                members
                    .iter()
                    .copied()
                    .filter(|&index| out.found[index].is_none())
                    .collect()
            };
            let mut seen: HashSet<PathBuf> = HashSet::new();
            for candidate in self.external.stated_candidates(declared, self.path.as_deref()) {
                let todo = left(&out);
                if todo.is_empty() {
                    break;
                }
                match self.backends.find(sample, &candidate.path) {
                    Ok(backend) => out.ask(backend, &candidate, wanted, &todo),
                    Err(why) => out.shut(&candidate.path, &why),
                }
                seen.insert(candidate.path);
            }
            // Those the search has to find: asked of **every** file left, since two
            // files that hold the same dataset make the answer a guess.
            let todo = left(&out);
            if todo.is_empty() {
                continue;
            }
            for candidate in self.known_files(declared) {
                if let Ok(backend) = self.backends.find(sample, &candidate.path) {
                    out.ask(backend, &candidate, wanted, &todo);
                }
                seen.insert(candidate.path);
            }
            let readable = self.readable_files(sample);
            for (path, rank) in self.companion_first(&readable) {
                if seen.contains(path) {
                    continue;
                }
                if let Some(backend) = self.backends.at(*rank) {
                    out.ask(backend, &self.unnamed(path), wanted, &todo);
                }
            }
        }
        out
    }

    /// Whether this file, and no other, holds the dataset of a location; an error
    /// when it cannot be opened or nothing here reads it. Nothing is recorded.
    pub(crate) fn file_holds(&self, location: &ArrayLocation, file: &Path) -> Result<bool> {
        let backend = self.backends.find(location, file)?;
        backend.opens(file)?;
        let dataset = &location.path_in_file;
        Ok(!dataset.is_empty() && backend.metadata(file, dataset).is_ok())
    }

    /// The uuid a file carries at its root (EPC §3.2.3), when it says one.
    pub(crate) fn data_file_uuid(&self, location: &ArrayLocation, file: &Path) -> Option<String> {
        self.backends.find(location, file).ok()?.file_uuid(file).ok()?
    }
}
