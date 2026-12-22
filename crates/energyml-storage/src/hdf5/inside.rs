//! A data file is read **in itself**: nothing it holds leads to another file.
//!
//! An HDF5 file can point at others in three ways: an *external link* stands for
//! an object of another file, a dataset can keep its values in *external raw
//! files*, and a *virtual dataset* is assembled from datasets of other files. The
//! HDF5 library follows all three by itself, to whatever place the file names. The
//! name was written by whoever made the file, so it is a name from a document like
//! the others (ADR-0057), and no EnergyML pointer needs it: the pointer says which
//! file and which path. It is refused, by name, for that array alone (ADR-0058).
//!
//! [`Opened`] is the one door: every dataset the backend opens, and every path it
//! writes under, is judged here **before** the library is asked for it.
//!
//! # What judging touches
//!
//! Only the file already open. Listing the links of a group (`H5Literate`) and
//! asking whether one exists (`H5Lexists`) read the group and follow no link.
//! `H5Dopen` reads the header of the dataset; the raw files are opened by a read or
//! a write (`H5Defl.c`, `H5D__efl_read`), and the sources of a virtual dataset by
//! the first question about its **extent** or its values (`H5Dint.c`,
//! `H5D__get_space`). `H5Dget_create_plist`, which names both, copies what the
//! header said. So the property list is read before the shape, never after.
//!
//! # What it costs
//!
//! The binding tells the kind of a link only while listing its group. A group is
//! therefore listed **once per opening of the file**, the first time a path goes
//! through it, and only its links that are not ordinary ones are kept - none, in
//! nearly every file. However many datasets are read, no link is read twice; see
//! [`links_read`]. A dataset already accepted is not judged again.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hdf5::dataset::Layout;
use hdf5::{LinkType, LocationType};

use super::external;
use crate::error::{Error, ExternalDataReason, FileReference, Result};

/// How many links have been listed in this process.
static LINKS_READ: AtomicU64 = AtomicU64::new(0);

/// How many links of HDF5 groups have been read in this process to tell whether
/// they lead out of their file.
///
/// The scoreboard of the check, as [`real_opens`][super::real_opens] is that of the
/// cache: at most the number of links of a file per opening of it, whatever the
/// number of reads.
pub fn links_read() -> u64 {
    LINKS_READ.load(Ordering::Relaxed)
}

/// What is known of one open file. Valid as long as the handle is: the cache drops
/// both together when the file changes on the disk.
#[derive(Default)]
struct Judged {
    /// For each group listed, by its path (`""` for the root), the links that are
    /// not hard links.
    groups: HashMap<String, HashMap<String, LinkType>>,
    /// Whether no group of the file holds a link to another one; unknown until a
    /// symbolic link makes it matter.
    inside: Option<bool>,
    /// The datasets accepted, by the path they were asked with.
    datasets: HashSet<String>,
}

/// A data file open in this process, and what has been judged of it.
#[derive(Clone)]
pub(super) struct Opened {
    file: hdf5::File,
    judged: Arc<Mutex<Judged>>,
}

impl Opened {
    pub(super) fn new(file: hdf5::File) -> Self {
        Self {
            file,
            judged: Arc::default(),
        }
    }

    /// The file itself, for what concerns its root or a path already checked. A
    /// dataset is opened by [`Opened::dataset`], not from here.
    pub(super) fn file(&self) -> &hdf5::File {
        &self.file
    }

    /// The dataset at this path, when its values are in this file.
    pub(super) fn dataset(&self, file: &Path, path_in_file: &str) -> Result<hdf5::Dataset> {
        let mut judged = self.judged();
        let dataset = if judged.datasets.contains(path_in_file) {
            self.file.dataset(path_in_file).ok()
        } else {
            self.judge_dataset(&mut judged, file, path_in_file)?
        };
        dataset.ok_or_else(|| Error::ExternalData {
            location: file.display().to_string(),
            reason: ExternalDataReason::PathMissing(path_in_file.to_string()),
        })
    }

    /// Whether this path stays in the file, for a **write**: a group on the way
    /// that is a link to another file would put the values there.
    pub(super) fn check_path(&self, file: &Path, path_in_file: &str) -> Result<()> {
        self.judge_links(&mut self.judged(), file, path_in_file, path_in_file)
    }

    fn judged(&self) -> MutexGuard<'_, Judged> {
        // What a panic left behind is still true of the file.
        self.judged.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Judge a dataset and, when it is virtual, the datasets of this same file it
    /// is made of. `None` when nothing is there.
    ///
    /// A list rather than a recursion: the sources come from the file, and may go
    /// round in circles. All are accepted together, or none.
    fn judge_dataset(
        &self,
        judged: &mut Judged,
        file: &Path,
        path_in_file: &str,
    ) -> Result<Option<hdf5::Dataset>> {
        self.judge_links(judged, file, path_in_file, path_in_file)?;
        let Ok(dataset) = self.file.dataset(path_in_file) else {
            return Ok(None);
        };
        let mut todo = sources(&dataset, file, path_in_file)?;
        let mut fresh = HashSet::from([path_in_file.to_string()]);
        while let Some(source) = todo.pop() {
            if judged.datasets.contains(&source) || !fresh.insert(source.clone()) {
                continue;
            }
            self.judge_links(judged, file, path_in_file, &source)?;
            // A source that is not there reads as the fill value: nothing to judge.
            if let Ok(source) = self.file.dataset(&source) {
                todo.extend(sources(&source, file, path_in_file)?);
            }
        }
        judged.datasets.extend(fresh);
        Ok(Some(dataset))
    }

    /// Follow `path` through the groups of the file, by hard links only.
    ///
    /// `asked` is the path the caller gave, for the message: `path` is that one, or
    /// a source of the virtual dataset it names.
    fn judge_links(&self, judged: &mut Judged, file: &Path, asked: &str, path: &str) -> Result<()> {
        let unknown = |why: hdf5::Error| cannot_tell(file, asked, &why);
        let mut group = String::new();
        // `.` is the group itself, and repeated separators count for one.
        for name in path.split('/').filter(|name| !name.is_empty() && *name != ".") {
            if !judged.groups.contains_key(&group) {
                // Not a group, or nothing of that name in it: the path ends here,
                // and there is no link to follow.
                let Ok(here) = self.group(&group) else {
                    return Ok(());
                };
                if !here.link_exists(name) {
                    return Ok(());
                }
                judged
                    .groups
                    .insert(group.clone(), links_not_hard(&here).map_err(unknown)?);
            }
            match judged.groups[&group].get(name).copied() {
                None | Some(LinkType::Hard) => {
                    group.push('/');
                    group.push_str(name);
                }
                // The binding does not give the target of a symbolic link, so the
                // rest of the path is unknown. It is in this file for certain when
                // no group of the file leads to another one.
                Some(LinkType::Soft) if self.stays_inside(judged).map_err(unknown)? => return Ok(()),
                Some(LinkType::Soft) => {
                    return Err(refused(file, asked, FileReference::SymbolicLink, None));
                }
                Some(LinkType::External) => {
                    return Err(refused(file, asked, FileReference::ExternalLink, None));
                }
            }
        }
        Ok(())
    }

    /// Whether no group of the file holds a link to another file.
    ///
    /// Reads every link of the file, once per opening, and only for a file whose
    /// pointers go through a symbolic link.
    fn stays_inside(&self, judged: &mut Judged) -> hdf5::Result<bool> {
        if let Some(known) = judged.inside {
            return Ok(known);
        }
        let inside = self.no_link_leaves()?;
        judged.inside = Some(inside);
        Ok(inside)
    }

    fn no_link_leaves(&self) -> hdf5::Result<bool> {
        // By what they are rather than by path: hard links may go round in circles.
        let mut seen = HashSet::new();
        let mut todo = vec![String::new()];
        while let Some(path) = todo.pop() {
            let group = self.group(&path)?;
            let links = group.iter_visit_default(Vec::new(), |_, name, link, links| {
                links.push((name.to_string(), link.link_type));
                true
            })?;
            LINKS_READ.fetch_add(links.len() as u64, Ordering::Relaxed);
            if links.iter().any(|(_, kind)| *kind == LinkType::External) {
                return Ok(false);
            }
            for (name, _) in links.iter().filter(|(_, kind)| *kind == LinkType::Hard) {
                let object = group.loc_info_by_name(name)?;
                if object.loc_type == LocationType::Group && seen.insert(format!("{:?}", object.token)) {
                    todo.push(format!("{path}/{name}"));
                }
            }
        }
        Ok(true)
    }

    fn group(&self, path: &str) -> hdf5::Result<hdf5::Group> {
        self.file.group(if path.is_empty() { "/" } else { path })
    }
}

/// The links of a group that are not hard links, by name.
fn links_not_hard(group: &hdf5::Group) -> hdf5::Result<HashMap<String, LinkType>> {
    let (found, read) = group.iter_visit_default((HashMap::new(), 0), |_, name, link, state| {
        if link.link_type != LinkType::Hard {
            state.0.insert(name.to_string(), link.link_type);
        }
        state.1 += 1;
        true
    })?;
    LINKS_READ.fetch_add(read, Ordering::Relaxed);
    Ok(found)
}

/// The datasets **of this file** a virtual dataset is made of, empty for an
/// ordinary one; the refusal when the values are, or may be, in another file.
fn sources(dataset: &hdf5::Dataset, file: &Path, asked: &str) -> Result<Vec<String>> {
    let unknown = |why: hdf5::Error| cannot_tell(file, asked, &why);
    let plist = dataset.create_plist().map_err(unknown)?;
    if let Some(raw) = plist.get_external().map_err(unknown)?.into_iter().next() {
        return Err(refused(
            file,
            asked,
            FileReference::ExternalStorage,
            Some(raw.name),
        ));
    }
    if plist.get_layout().map_err(unknown)? != Layout::Virtual {
        return Ok(Vec::new());
    }
    let mut sources = Vec::new();
    for mapping in plist.get_virtual_map().map_err(unknown)? {
        // `.` is the file that holds the virtual dataset (`H5Pset_virtual`).
        let here = mapping.src_filename == ".";
        // A `%` makes the name a pattern for as many datasets as there are blocks:
        // which ones is only known by looking for them.
        if !here || mapping.src_dataset.contains('%') {
            let target = (!here).then_some(mapping.src_filename);
            return Err(refused(file, asked, FileReference::VirtualDataset, target));
        }
        sources.push(mapping.src_dataset);
    }
    Ok(sources)
}

fn refused(file: &Path, path_in_file: &str, reference: FileReference, target: Option<String>) -> Error {
    external(
        file,
        path_in_file,
        ExternalDataReason::RefusedReference { reference, target },
    )
}

/// The file does not say clearly where the values are: not read, and said.
fn cannot_tell(file: &Path, path_in_file: &str, why: &hdf5::Error) -> Error {
    external(
        file,
        path_in_file,
        ExternalDataReason::Backend(format!("cannot tell whether these values are in the file: {why}")),
    )
}
