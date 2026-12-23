//! Where the numbers come from, behind one trait.
//!
//! An EnergyML object points at its arrays; it does not hold them. The pointer
//! says *which file* and *which path inside it*, and something has to turn that
//! into bytes. That something is a backend, and it is a **trait** rather than a
//! hard-wired HDF5 call, for a reason set out in ADR-0002:
//!
//! - **HDF5 must be optional.** An EPC has to be readable, editable and
//!   writable with no native library anywhere near the build - that is what
//!   keeps `energyml-core` and this crate compiling for `wasm32`. Without the
//!   feature, only *reading an array* fails, and it fails saying which
//!   capability is missing rather than pretending the data is absent.
//! - **HDF5 does run in a browser**, through `h5wasm`, which is what makes
//!   H5Web work in JupyterLab and Galaxy. What does not exist is a *Rust* path
//!   to it. A WebAssembly application therefore supplies its **own**
//!   implementation of this trait, backed by h5wasm on the JavaScript side, and
//!   nothing in this crate changes. That is the whole point of the indirection.
//! - **Other formats exist.** CSV and Parquet appear behind the same
//!   `MimeType`-driven choice; the trait does not know about HDF5 either.
//!
//! # Where a file is
//!
//! An array pointer names a file, usually as a bare name - `model.h5` - which
//! the specification says sits beside the package. But a caller may know
//! better: a cloud service has neither the right names nor a disk, and a
//! package moved after export names files that are no longer there. So the
//! resolution is a small policy, [`ExternalFiles`], that the caller can steer.
//!
//! # The question is not "where is the file"
//!
//! It is **"which file holds this dataset"**, and the difference is the whole
//! design. A name is a *hint* - a good one, usually right, and worth trying
//! first. But a person who renames `model.epc` to `model_final.epc`, or who
//! receives the `.h5` from a colleague under another name, has not broken their
//! data: every number is still there, in a file sitting right next to the
//! package. Refusing them because a string no longer matches is refusing to
//! read data that is present, over bookkeeping.
//!
//! So [`ExternalFiles::candidates`] returns an **ordered list of places to
//! look**, and the caller walks it asking each one whether it actually holds
//! the dataset. The first that does, wins. The name decides the *order*; the
//! content decides the *answer*.
//!
//! The order, most authoritative first, is in [`Origin`].
//!
//! # Never quietly
//!
//! Reading a file the document did not name is exactly the mistake the uuid
//! cross-check in `EPC §3.2.3` exists to catch, and being permissive here is a
//! deliberate trade. It is paid for by saying so: every resolution that departs
//! from what the document wrote becomes a diagnostic naming what was asked for,
//! what was used, and why.
//!
//! # Not every name is followed
//!
//! A name written in the document may point to another machine or to a device,
//! and testing such a path is already reaching it. Those names never touch the
//! file system ([`crate::external_name`], ADR-0057): only their last segment is
//! looked for, beside the package. What the caller pins or offers, and the
//! folder of the package, are the caller's word and are used as given.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::array::{ArrayBuffer, ArrayData, ArrayLocation, ArrayMetadata, ByteOrder};
use crate::browse::{ArrayBrowser, DataFile};
use crate::error::{Error, ExternalDataReason, Result};
use crate::external_name;

/// Reads arrays out of one kind of external file.
///
/// Aligned on ETP protocol 9: metadata without the data, then the data, whole
/// or sliced.
pub trait ArrayBackend: Send + Sync {
    /// What this backend is, for diagnostics.
    fn name(&self) -> &'static str;

    /// Whether this backend handles a file, judged on the MIME type the object
    /// declared and on the file name.
    fn handles(&self, mime: Option<&str>, file: &Path) -> bool;

    /// Shape and element type, without reading the values -
    /// `GetDataArrayMetadata`.
    fn metadata(&self, file: &Path, path_in_file: &str) -> Result<ArrayMetadata>;

    /// The values, or the slice `start`/`count` names - `GetDataArrays` and
    /// `GetDataSubarrays`. Empty bounds mean the whole dataset.
    ///
    /// One copy: out of the file, into the returned block. Use
    /// [`ArrayBackend::read_into`] when even that allocation is one too many.
    fn read(&self, file: &Path, path_in_file: &str, start: &[i64], count: &[i64]) -> Result<ArrayData>;

    /// Decode straight into a buffer the caller already owns.
    ///
    /// **The zero-allocation path**, and the one a 3D application wants: the
    /// vertex buffer exists, the numbers go into it, and nothing else is
    /// touched. Returns the shape that was read.
    ///
    /// The buffer must hold exactly the elements the selection asks for, in the
    /// element type the dataset holds - [`ArrayBackend::metadata`] says both
    /// without reading anything. A mismatch is an error, never a silent partial
    /// read.
    fn read_into(
        &self,
        file: &Path,
        path_in_file: &str,
        start: &[i64],
        count: &[i64],
        out: &mut ArrayBuffer<'_>,
    ) -> Result<ArrayMetadata>;

    /// Whether a file **nobody named** is worth asking: another file of the
    /// package's folder, met by the search.
    ///
    /// The MIME type of the pointer says nothing of such a file, so a backend
    /// judges it by what it is. The default is yes, so that no file a backend
    /// could read is left out; HDF5 answers by the extension, then by the
    /// signature. Asked once per file, not once per array.
    fn recognises(&self, _file: &Path) -> bool {
        true
    }

    /// Whether the file opens at all, whatever it holds; the reason when it does
    /// not.
    ///
    /// What tells "this file does not hold the dataset" from "this file could not
    /// be opened": damaged, or held by another program. The default says yes, for
    /// a backend that has nothing to open.
    fn opens(&self, _file: &Path) -> Result<()> {
        Ok(())
    }

    /// What lists the contents of a file of this format, when this backend can.
    ///
    /// `None` by default, and said by name to who asks: reading an array at a path
    /// one knows and listing what a file holds are two abilities.
    fn browser(&self) -> Option<&dyn ArrayBrowser> {
        None
    }

    /// Which end of a multi-byte number this dataset writes first, when the
    /// backend can say and the width makes the question meaningful.
    ///
    /// `Ok(None)` for a backend that does not know, and for a one-byte element
    /// where there is nothing to order. **Never a guess**: a caller that writes
    /// this down - an EML 2.3 external array declares the storage type, byte
    /// order included - would otherwise make every value read wrong while the
    /// document stayed valid. A backend that cannot answer says so, and the
    /// caller refuses or defers rather than assuming the usual one.
    ///
    /// Separate from [`ArrayBackend::metadata`] because it is a separate
    /// question: the shape and the type are what a viewer needs before deciding
    /// whether it can afford the data, and byte order tells it nothing.
    fn byte_order(&self, _file: &Path, _path_in_file: &str) -> Result<Option<ByteOrder>> {
        Ok(None)
    }

    /// The uuid the file claims for itself, when the format has a place for one.
    ///
    /// EPC §3.2.3 requires an HDF5 file to carry, at its root, a `uuid`
    /// attribute equal to that of its `EpcExternalPartReference` - a
    /// cross-validation that catches the one mistake nothing else does: reading
    /// somebody else's file because it happened to have the right name.
    fn file_uuid(&self, _file: &Path) -> Result<Option<String>> {
        Ok(None)
    }

    /// Whether this backend can write, not only read.
    ///
    /// Asked before anything is attempted, so a caller can offer or refuse the
    /// operation rather than discovering halfway through that half a file has
    /// been created.
    fn writes(&self) -> bool {
        false
    }

    /// Create or replace a dataset, and the groups leading to it.
    ///
    /// The file is created when it does not exist. Replacing an existing
    /// dataset is allowed - HDF5 cannot resize one in place, so the old one is
    /// unlinked first and the space it held is **not** reclaimed. Rewriting the
    /// same file many times grows it; that is HDF5's model, not a defect here,
    /// and a caller that cares repacks.
    ///
    /// The default refuses by name. A backend that cannot write must say so
    /// rather than appear to succeed.
    fn write(&self, file: &Path, path_in_file: &str, _data: &ArrayData) -> Result<()> {
        Err(Error::ExternalData {
            location: format!("{}:{}", file.display(), path_in_file),
            reason: ExternalDataReason::Backend(format!(
                "the `{}` backend reads but does not write",
                self.name()
            )),
        })
    }

    /// Write several datasets into **one** file - what a plan of many arrays
    /// asks. One result per item, in their order: a refusal of one is not the
    /// refusal of the others.
    ///
    /// The default writes each by [`ArrayBackend::write`]. A backend whose cost
    /// is opening the file overrides it to open once: HDF5 spent 5.8 ms a
    /// dataset reopening and flushing a growing file, 55.6 s of the 58 s it took
    /// to write 9 576 small arrays for 1 300 SIGEOL boreholes (measured 28/09).
    fn write_many(&self, file: &Path, items: &[(&str, &ArrayData)]) -> Vec<Result<()>> {
        items
            .iter()
            .map(|(path, data)| self.write(file, path, data))
            .collect()
    }

    /// Put the uuid of the owning `EpcExternalPartReference` at the file root.
    ///
    /// The other half of the cross-validation [`ArrayBackend::file_uuid`]
    /// reads. Writing the numbers without writing this produces a file that
    /// this very crate will later refuse - so it is part of writing, not a
    /// nicety.
    fn set_file_uuid(&self, file: &Path, _uuid: &str) -> Result<()> {
        Err(Error::ExternalData {
            location: file.display().to_string(),
            reason: ExternalDataReason::Backend(format!(
                "the `{}` backend cannot stamp a file uuid",
                self.name()
            )),
        })
    }
}

/// How a file name in an array pointer becomes a path on a disk.
#[derive(Debug, Clone, Default)]
pub struct ExternalFiles {
    /// Where relative names are looked up - the folder holding the package,
    /// which is what the specification recommends.
    root: Option<PathBuf>,
    /// Names the caller has pinned to a path, whatever the package says.
    overrides: BTreeMap<String, PathBuf>,
    /// Files the caller offered **without saying what they are called**, in the
    /// order offered. See [`ExternalFiles::offer`].
    offered: Vec<PathBuf>,
    /// Names the caller says exist, with no path behind them at all. See
    /// [`ExternalFiles::declare_present`].
    present: Vec<String>,
}

/// Why a path is worth trying, and - through the order of the variants - how
/// strongly.
///
/// The list is a chain of responsibility: each origin is asked in turn whether
/// it can produce a file holding the dataset, and the first that can, answers.
/// What makes it useful rather than decorative is that the acceptance test is
/// the *content*, so a candidate that exists but does not hold the dataset
/// steps aside for the next one instead of failing the read.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Origin {
    /// The caller pinned this path to the name the document uses.
    ///
    /// First, because it is the only case where someone has stated, about
    /// *this* name, where the file is. Nothing the document says outranks it.
    Pinned,
    /// The caller offered this path without naming it, and this is its position
    /// in the order they were offered.
    ///
    /// Before the document's own name, because offering a file is an
    /// instruction - a person who passes `--h5 somewhere/data.h5` is saying
    /// "use this", and they usually pass it precisely because the package's own
    /// name is wrong.
    Offered(usize),
    /// The name the document wrote, resolved against the package's folder.
    ///
    /// What the specification means, and right almost always. It is third only
    /// because the two above are explicit human instructions.
    Declared,
    /// The file beside the package carrying the package's own name:
    /// `model.epc` → `model.h5`.
    Companion,
    /// Another file in the package's folder.
    ///
    /// The permissive tail, and the one that rescues a renamed pair. Tried in a
    /// stable order so that two runs over the same folder agree: the `.h5` and
    /// `.hdf5` files first, then the others, each by name.
    Neighbour,
}

/// The candidates being listed, and the paths already in the list.
#[derive(Default)]
struct Chosen {
    list: Vec<Candidate>,
    seen: std::collections::HashSet<PathBuf>,
}

impl Chosen {
    /// Lists the path, unless it already is.
    fn add(&mut self, origin: Origin, path: PathBuf) {
        if self.seen.insert(path.clone()) {
            self.list.push(Candidate { origin, path });
        }
    }
}

/// Arrays that were read from a file the document did not name, counted per
/// pair of (the name the document wrote, the file actually read).
///
/// What a face tells the person: "736 datasets of `model.h5` were read
/// from `export.h5` instead - another file in the package's folder". One entry
/// per pair, not one per array, because the same fallback taken for three
/// hundred arrays is one fact. See `EpcStore::array_departures`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArrayDeparture {
    /// The file the document names for these arrays, or an empty string when
    /// nothing in the package names one.
    pub declared: String,
    /// The file that was read instead.
    pub path: PathBuf,
    /// Why that one: what put it in the search.
    pub origin: Origin,
    /// How many distinct datasets were read from it.
    pub arrays: usize,
}

impl Origin {
    /// Whether using this needs saying out loud.
    ///
    /// [`Origin::Declared`] is the document being right, which is not news.
    /// Everything else means the read went somewhere the document did not
    /// point, and a caller that saves the package afterwards needs to know.
    pub fn is_a_departure(self) -> bool {
        self != Origin::Declared
    }

    /// What to call it in a message.
    pub fn describe(self) -> &'static str {
        match self {
            Origin::Pinned => "a file pinned to that name by the caller",
            Origin::Offered(_) => "a file the caller offered",
            Origin::Declared => "the file the document names",
            Origin::Companion => "the file beside the package with the package's name",
            Origin::Neighbour => "another file in the package's folder",
        }
    }
}

/// One place worth looking, and why.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    /// Why this path is being tried.
    pub origin: Origin,
    /// Where it is.
    pub path: PathBuf,
}

impl ExternalFiles {
    /// Resolve relative names against this folder.
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self {
            root: Some(root.into()),
            overrides: BTreeMap::new(),
            offered: Vec::new(),
            present: Vec::new(),
        }
    }

    /// Pin one name to a path, overriding whatever the package says.
    ///
    /// For the packages whose HDF5 file was renamed, or moved, or never had the
    /// name the object claims - all of which happen.
    pub fn set(&mut self, name: impl Into<String>, path: impl Into<PathBuf>) -> &mut Self {
        self.overrides.insert(name.into(), path.into());
        self
    }

    /// Offer a file **without saying what it is called**.
    ///
    /// The difference from [`set`][Self::set] is the whole reason this exists.
    /// Pinning requires knowing the name the document uses, which is exactly
    /// what a person handed a renamed `.h5` does not know and should not have
    /// to find out by opening the `.rels` in a text editor. Offering says only
    /// "the numbers might be in here"; the search opens it and looks.
    ///
    /// Offers are tried in the order given, so a caller who knows which is
    /// likeliest can say so by putting it first.
    pub fn offer(&mut self, path: impl Into<PathBuf>) -> &mut Self {
        self.offered.push(path.into());
        self
    }

    /// The files offered without a name, in order.
    pub fn offered(&self) -> &[PathBuf] {
        &self.offered
    }

    /// The paths the caller pinned or offered that are not on disk: pinned ones
    /// first (in the order of their names), then the offered ones, in order.
    ///
    /// [`candidates`][Self::candidates] drops them without a word - existence is
    /// filtered there - so a mistyped path costs the caller nothing but a
    /// puzzle: the search runs, finds the package's own file or finds nothing,
    /// and the path that was meant to settle it never took part. A face asks
    /// this to say so, once, where the person can see it.
    pub fn missing_offers(&self) -> Vec<PathBuf> {
        self.overrides
            .values()
            .chain(self.offered.iter())
            .filter(|path| !path.exists())
            .cloned()
            .collect()
    }

    /// State that a file of this name is available, without saying where.
    ///
    /// **For a store that has no filesystem**, which in practice means a
    /// browser. Everything else here answers "which path", and every candidate
    /// is filtered on the path existing - which is false for all of them when
    /// there are no paths. Without this, the search yields nothing in a
    /// browser and no array is ever read, *whatever backend is plugged in*: the
    /// resolution would collapse silently one layer above the thing that was
    /// supposed to do the work.
    ///
    /// So a declared name is a candidate whose path is the name itself. It goes
    /// nowhere on disk, and it is not meant to: a backend that lives outside
    /// this process - h5wasm behind [`ArrayBackend`], holding the bytes in its
    /// own memory - receives that name and resolves it its own way.
    ///
    /// The bytes deliberately do **not** come through here. Whoever decodes the
    /// format is who should hold them, and for HDF5 in a browser that is the
    /// JavaScript side; copying nineteen megabytes into this process so that it
    /// can hand them straight back out would buy nothing.
    ///
    /// Named rather than offered, because a caller who has the file also knows
    /// what it is called - it is a file they picked or were given. A name that
    /// matches nothing in the package still gets its turn, under
    /// [`Origin::Offered`], in the order declared.
    pub fn declare_present(&mut self, name: impl Into<String>) -> &mut Self {
        let name = name.into();
        if !self.present.contains(&name) {
            self.present.push(name);
        }
        self
    }

    /// The names declared present, in order.
    pub fn present(&self) -> &[String] {
        &self.present
    }

    /// Whether any name was declared present - the shape a store takes when it
    /// has no filesystem to resolve against.
    pub fn is_virtual(&self) -> bool {
        !self.present.is_empty()
    }

    /// Every place worth looking for a dataset that the document says is in
    /// `declared`, most authoritative first.
    ///
    /// Existence is filtered here; **content is not**. Whether a candidate
    /// actually holds the dataset is a question only a backend can answer, and
    /// asking it is the caller's half of the job - see [`Origin`] for why the
    /// division matters.
    ///
    /// `package` is the `.epc` itself when there is one on disk, which is what
    /// [`Origin::Companion`] is derived from and what is excluded from
    /// [`Origin::Neighbour`].
    pub fn candidates(&self, declared: &str, package: Option<&Path>) -> Vec<Candidate> {
        self.gather(declared, package, true, &on_disk)
    }

    /// The places someone **stated** - what the caller declared present, pinned
    /// or offered, and what the document wrote - and no more: the first three
    /// [`Origin`]s of [`candidates`][Self::candidates], in the same order, with
    /// neither the companion nor the neighbours.
    ///
    /// What the optimistic first guess of a read needs. The recovery places cost
    /// a directory read and a `stat` per file of the folder, and a read that
    /// finds its file among the stated places throws them away; they are built
    /// only by the search ([`candidates`][Self::candidates]), which asks each one
    /// before it answers.
    pub fn stated_candidates(&self, declared: &str, package: Option<&Path>) -> Vec<Candidate> {
        self.gather(declared, package, false, &on_disk)
    }

    /// The list of [`candidates`][Self::candidates], its recovery part (companion
    /// and neighbours) included only when `recovery` is asked for.
    ///
    /// `exists` is [`on_disk`]; a parameter so that a test sees every path that
    /// would be asked of the disk.
    fn gather(
        &self,
        declared: &str,
        package: Option<&Path>,
        recovery: bool,
        exists: &dyn Fn(&Path) -> bool,
    ) -> Vec<Candidate> {
        // A path appears once: a set answers "already listed" in constant time,
        // where a scan of the list made a folder of thousands of files quadratic.
        let mut chosen = Chosen::default();
        let push = |origin: Origin, path: PathBuf, chosen: &mut Chosen| {
            if exists(&path) {
                chosen.add(origin, path);
            }
        };
        // A name someone declared present is a candidate as it stands: there is
        // no path to test, which is the whole point. Existence is asserted by
        // the caller and the *content* is still checked by the backend, so the
        // chain keeps the property that decides everything - the file that
        // holds the dataset wins, whether it lives on a disk or in another
        // process's memory.
        let declare = |origin: Origin, name: &str, chosen: &mut Chosen| {
            chosen.add(origin, PathBuf::from(name));
        };
        let bare_declared = bare_name(declared);
        for (rank, name) in self.present.iter().enumerate() {
            let bare = bare_name(name);
            // The one the document asks for comes first, then the rest in the
            // order declared - the same shape as pinned before offered.
            let origin = match name == declared || bare == bare_declared {
                true => Origin::Pinned,
                false => Origin::Offered(rank),
            };
            declare(origin, name, &mut chosen);
        }
        chosen.list.sort_by_key(|candidate| candidate.origin);

        // 1. Pinned by name, spelled either way: a package may write the whole
        //    URI or the bare file name for the same file.
        let bare = bare_declared;
        for key in [declared, bare] {
            if let Some(path) = self.overrides.get(key) {
                push(Origin::Pinned, path.clone(), &mut chosen);
            }
        }

        // 2. Offered, in the order offered.
        for (rank, path) in self.offered.iter().enumerate() {
            push(Origin::Offered(rank), path.clone(), &mut chosen);
        }

        // 3. What the document says, absolute or relative to the folder: the
        //    name as written first, so that a file whose name really holds a
        //    `%` wins, then the same name with its percent-escapes undone. Both
        //    spellings are `Declared`: the document did name this file, in the
        //    way a URI has to; the store says which one was used. A name that is
        //    not to be followed gives only its last segment (`spellings`).
        if !declared.is_empty() {
            for path in self.spellings(declared) {
                push(Origin::Declared, path, &mut chosen);
            }
            if let Some(decoded) = decoded_name(declared) {
                for path in self.spellings(&decoded) {
                    push(Origin::Declared, path, &mut chosen);
                }
            }
        }

        if !recovery {
            return chosen.list;
        }

        // 4. The package's own name with the other extension.
        if let Some(path) = package.and_then(companion_of) {
            push(Origin::Companion, path, &mut chosen);
        }

        // 5. Everything else in the folder.
        for path in self.neighbours() {
            // Listed, so already found on the disk.
            chosen.add(Origin::Neighbour, path);
        }

        chosen.list
    }

    /// The other files of the package's folder, in a stable order: the `.h5` and
    /// `.hdf5` files first, then the rest, each by name.
    ///
    /// **Reads the folder**, so a store keeps the answer. Not filtered by
    /// extension - whether a file can be read is a backend's to say
    /// ([`ArrayBackend::recognises`]) - except for the one kind that is never an
    /// array file: a **package**. A folder holding two `.epc` files is the
    /// ordinary case, and offering one as a place to look for the other's numbers
    /// can only waste an open and confuse a message.
    pub(crate) fn neighbours(&self) -> Vec<PathBuf> {
        let Some(entries) = self.root.as_ref().and_then(|root| std::fs::read_dir(root).ok()) else {
            return Vec::new();
        };
        let mut neighbours: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .filter(|path| !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("epc")))
            .collect();
        neighbours.sort_by(|a, b| (!has_hdf5_extension(a), a).cmp(&(!has_hdf5_extension(b), b)));
        neighbours
    }

    /// Whether a name written in the package leads **by itself** to this file:
    /// the name as written, or with its percent-escapes undone, from the folder of
    /// the package. Neither what the caller pinned nor the last segment alone
    /// counts: those are what a more helpful reader finds, not what the name says.
    pub(crate) fn leads_to(&self, name: &str, file: &Path) -> bool {
        if self.is_virtual() {
            // No path here, only names, and a name is looked up by its last segment.
            return bare_name(name) == bare_name(&file.to_string_lossy());
        }
        if name.is_empty() || external_name::refusal(name).is_some() {
            return false;
        }
        [Some(name.to_string()), decoded_name(name)]
            .into_iter()
            .flatten()
            .filter_map(|text| match Path::new(&text).is_absolute() {
                true => Some(PathBuf::from(text)),
                false => self.root.as_ref().map(|root| root.join(text)),
            })
            .find(|path| on_disk(path))
            .is_some_and(|path| path == file || crate::extract::same_file(&path, file))
    }

    /// The folder relative names resolve against.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Set the folder relative names resolve against.
    pub fn set_root(&mut self, root: impl Into<PathBuf>) -> &mut Self {
        self.root = Some(root.into());
        self
    }

    /// The path pinned for this name: by the whole name first, then by its bare
    /// file name, since a package may spell the same file either way.
    ///
    /// The one precedence of [`resolve`][Self::resolve] and
    /// [`destination_for`][Self::destination_for]: a file created by the
    /// second is found by the first because they ask this.
    fn pinned(&self, name: &str) -> Option<&PathBuf> {
        [name, bare_name(name)]
            .into_iter()
            .find_map(|key| self.overrides.get(key))
    }

    /// Apply one `--h5` argument: `NAME=PATH` pins `PATH` to the file name the
    /// package declares, and a bare `PATH` offers the file without naming it.
    ///
    /// **The one reading of the argument**, for the command line and the MCP
    /// server alike. The text is split on the first `=`, and the left side is a
    /// name only when it is a bare file name: a left side holding a path
    /// separator (`/data/run=1/x.h5`) is part of a path, so the whole text is a
    /// path to offer.
    pub fn apply_spec(&mut self, spec: &str) -> &mut Self {
        match spec.split_once('=') {
            Some((name, path)) if !name.is_empty() && !path.is_empty() && !name.contains(['/', '\\']) => {
                self.set(name, path)
            }
            _ => self.offer(spec.trim_start_matches('=')),
        }
    }

    /// Turn the name an array pointer carries into a path that exists.
    ///
    /// A name that is not to be followed ([`crate::external_name`]) is looked for
    /// by its last segment beside the package, and fails as
    /// [`ExternalDataReason::RefusedName`] when nothing is there.
    pub fn resolve(&self, name: &str) -> Result<PathBuf> {
        self.resolve_with(name, &on_disk)
    }

    /// [`resolve`][Self::resolve], `exists` answering for the disk.
    fn resolve_with(&self, name: &str, exists: &dyn Fn(&Path) -> bool) -> Result<PathBuf> {
        let missing = || Error::ExternalData {
            location: name.to_string(),
            reason: external_name::absence(name),
        };
        if name.is_empty() {
            return Err(missing());
        }
        // What the caller pinned wins, by whole name and by file name, since a
        // package may spell the same file either way.
        if let Some(path) = self.pinned(name) {
            return Ok(path.clone());
        }
        // The name as written first, so that a file whose name really holds a
        // `%` is still found; then the name with its escapes undone.
        if let Some(path) = self.spellings(name).into_iter().find(|path| exists(path)) {
            return Ok(path);
        }
        if let Some(decoded) = decoded_name(name)
            && let Some(path) = self.spellings(&decoded).into_iter().find(|path| exists(path))
        {
            return Ok(path);
        }
        Err(missing())
    }

    /// The places one spelling of a name can be, in order: the name itself when
    /// it is absolute, then the name and its last segment under the root.
    ///
    /// The schema suggests a URI and fesapi writes a bare file name, and both
    /// occur. Used for the name as written and for the name decoded, so the two
    /// are looked up the same way and nothing else decides it.
    ///
    /// **Where a name from the document becomes a path**, so where one that must
    /// not be followed stops: `root.join` of an absolute name *is* that name, and
    /// asking whether it exists already goes there. Such a name gives one place,
    /// its last segment beside the package.
    fn spellings(&self, name: &str) -> Vec<PathBuf> {
        if external_name::refusal(name).is_some() {
            return self
                .root
                .iter()
                .zip(external_name::bare_of_refused(name))
                .map(|(root, bare)| root.join(bare))
                .collect();
        }
        let mut paths = Vec::new();
        let written = Path::new(name);
        if written.is_absolute() {
            paths.push(written.to_path_buf());
        }
        if let Some(root) = &self.root {
            for relative in [name, bare_name(name)] {
                paths.push(root.join(relative));
            }
        }
        paths
    }

    /// Whether `path` is where `declared` points **only because its
    /// percent-escapes were decoded**: the path of the decoded name, and not
    /// also the path of the name as written.
    ///
    /// What a store asks to say so in a diagnostic. Used on a path that is
    /// already known to be a [`Origin::Declared`] candidate; a pinned or an
    /// offered path is the caller's own word and needs no such remark.
    pub fn is_decoded_form(&self, declared: &str, path: &Path) -> bool {
        decoded_name(declared).is_some_and(|decoded| {
            let decoded_paths = self.spellings(&decoded);
            decoded_paths.iter().any(|spelled| spelled == path)
                && !self.spellings(declared).iter().any(|spelled| spelled == path)
        })
    }

    /// Where a file of this name *would* go, whether or not it is there yet.
    ///
    /// [`ExternalFiles::resolve`] answers "where is it", and every branch of it
    /// requires the file to exist - which is right for reading and useless for
    /// writing. This answers "where should it be written", using the same
    /// precedence so that a file created here is found by `resolve` afterwards.
    ///
    /// Errors when there is nowhere to put it: no override, not absolute, and
    /// no root. Inventing the working directory would scatter data files next
    /// to whatever the process happened to be run from.
    ///
    /// Errors too, as [`ExternalDataReason::RefusedName`], for a name that is not
    /// to be followed ([`crate::external_name`]). Not redirected beside the
    /// package: the numbers would silently leave the file the package means.
    pub fn destination_for(&self, name: &str) -> Result<PathBuf> {
        let nowhere = || Error::ExternalData {
            location: name.to_string(),
            reason: ExternalDataReason::FileMissing,
        };
        if name.is_empty() {
            return Err(nowhere());
        }
        if let Some(path) = self.pinned(name) {
            return Ok(path.clone());
        }
        if let Some(why) = external_name::refusal(name) {
            return Err(Error::ExternalData {
                location: name.to_string(),
                reason: ExternalDataReason::RefusedName {
                    name: name.to_string(),
                    why,
                },
            });
        }
        let candidate = Path::new(name);
        if candidate.is_absolute() {
            return Ok(candidate.to_path_buf());
        }
        // The name as written, never decoded: writers keep the raw name until a
        // separate decision (decoding here could write into another package's
        // file of the same folder).
        // Beside the package, which is where every real EPC keeps its arrays.
        self.root
            .as_deref()
            .map(|root| root.join(name))
            .ok_or_else(nowhere)
    }
}

/// The backends a store will try, in order.
#[derive(Default)]
pub struct Backends {
    entries: Vec<Box<dyn ArrayBackend>>,
}

impl Backends {
    /// No backend at all: every array read fails saying so.
    pub fn none() -> Self {
        Self::default()
    }

    /// Whatever this build was compiled with.
    ///
    /// HDF5 when the `hdf5` feature is on, nothing otherwise - and "nothing"
    /// is a supported state, not a broken one.
    pub fn compiled_in() -> Self {
        #[allow(unused_mut)]
        let mut backends = Self::default();
        #[cfg(feature = "hdf5")]
        backends.push(Box::new(crate::hdf5::Hdf5Backend));
        backends
    }

    /// Add a backend, tried before the ones already there.
    ///
    /// This is how a WebAssembly application plugs h5wasm in, and how CSV or
    /// Parquet will arrive.
    pub fn push(&mut self, backend: Box<dyn ArrayBackend>) -> &mut Self {
        self.entries.insert(0, backend);
        self
    }

    /// Which backend can read a file nobody named, by its rank here: one that
    /// handles it and [recognises][ArrayBackend::recognises] it.
    pub(crate) fn reader_of_unnamed(&self, mime: Option<&str>, file: &Path) -> Option<usize> {
        self.entries
            .iter()
            .position(|backend| backend.handles(mime, file) && backend.recognises(file))
    }

    /// The backend of this rank.
    pub(crate) fn at(&self, rank: usize) -> Option<&dyn ArrayBackend> {
        self.entries.get(rank).map(|backend| backend.as_ref())
    }

    /// One data file, to list and to read **by its own paths**: see [`crate::browse`].
    ///
    /// `file` is the caller's word, used as given. A name read in a package is not
    /// one: it goes through [`ExternalFiles`] first, which judges it.
    ///
    /// The file is not opened here. Refused when no backend takes it, and by the name
    /// of the missing capability when this build has none.
    pub fn data_file(&self, file: impl Into<PathBuf>) -> Result<DataFile<'_>> {
        let file = file.into();
        let reason = match self.entries.iter().find(|backend| backend.handles(None, &file)) {
            Some(backend) => return Ok(DataFile::new(backend.as_ref(), file)),
            None if self.entries.is_empty() || has_hdf5_extension(&file) => {
                ExternalDataReason::FeatureNotEnabled {
                    feature: "hdf5",
                    mime: None,
                }
            }
            None if !on_disk(&file) => ExternalDataReason::FileMissing,
            None => ExternalDataReason::Backend("no backend of this build reads this file".to_string()),
        };
        Err(Error::ExternalData {
            location: file.display().to_string(),
            reason,
        })
    }

    /// Whether anything at all can read an array.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The first backend that says it handles this file.
    pub fn find(&self, location: &ArrayLocation, file: &Path) -> Result<&dyn ArrayBackend> {
        self.entries
            .iter()
            .find(|backend| backend.handles(location.mime.as_deref(), file))
            .map(|backend| backend.as_ref())
            .ok_or_else(|| Error::ExternalData {
                location: format!("{}:{}", file.display(), location.path_in_file),
                reason: ExternalDataReason::FeatureNotEnabled {
                    feature: "hdf5",
                    mime: location.mime.clone(),
                },
            })
    }
}

/// Whether a path exists: the one question the lookup asks of the disk.
fn on_disk(path: &Path) -> bool {
    path.exists()
}

/// The folder a package is in, `.` for a package named by a bare relative name:
/// `Path::parent` answers an empty path there, which no folder listing accepts.
pub(crate) fn folder_of(package: &Path) -> Option<&Path> {
    package
        .parent()
        .map(|folder| match folder.as_os_str().is_empty() {
            true => Path::new("."),
            false => folder,
        })
}

/// The file beside a package that carries its name: `model.epc` gives `model.h5`.
pub(crate) fn companion_of(package: &Path) -> Option<PathBuf> {
    let beside = folder_of(package)?.join(package.file_name()?);
    Some(beside.with_extension("h5"))
}

/// Whether a file is called like an HDF5 file.
pub(crate) fn has_hdf5_extension(file: &Path) -> bool {
    file.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("h5") || e.eq_ignore_ascii_case("hdf5"))
}

/// The last segment of a file name written with either separator.
pub(crate) fn bare_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// The name with its percent-escapes undone, when that is **a different name
/// worth looking up**; `None` otherwise.
///
/// The one door every file name goes through, whether it came from the `Target`
/// of a `.rels` or from the `URI` of an `ExternalDataArrayPart`: the decoder is
/// [`crate::percent::decode`], shared with `energyml-build`.
///
/// `None` when nothing was escaped, when an escape is malformed (the name as
/// written is the only one, and nothing panics), and when decoding would change
/// *where* the name points rather than what it is called. A decoded name is
/// refused when it contains any `..` path segment (even if the written name had
/// one), when it contains a `:` (an NTFS alternate data stream such as `A.h5:x`,
/// and so also a drive letter), or when it becomes absolute while the written
/// name was relative. `%2F` or `%2E%2E%2F` is the way to smuggle a path out of
/// the package's folder through a name that looked harmless. The name as
/// written is still tried in every one of these cases.
///
/// A `+` is **not** read as a space: in the path of a URI it is a plus sign, and
/// reading it otherwise would be a guess.
fn decoded_name(name: &str) -> Option<String> {
    let decoded = crate::percent::decode(name)?;
    if decoded == name || decoded.is_empty() || decoded.contains(['\0', ':']) {
        return None;
    }
    let rooted = |text: &str| text.starts_with(['/', '\\']) || Path::new(text).is_absolute();
    if decoded.split(['/', '\\']).any(|part| part == "..") || (rooted(&decoded) && !rooted(name)) {
        return None;
    }
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own, one per call: tests run in parallel threads.
    fn folder(case: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("energyml-external-names-{}-{case}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary folder");
        dir
    }

    #[test]
    fn a_package_named_by_a_bare_name_is_in_the_current_folder() {
        assert_eq!(folder_of(Path::new("model.epc")), Some(Path::new(".")));
        assert_eq!(folder_of(Path::new("data/model.epc")), Some(Path::new("data")));
        assert_eq!(
            companion_of(Path::new("model.epc")),
            Some(Path::new(".").join("model.h5"))
        );
        // Break it: return the empty parent as it is.
    }

    #[test]
    fn the_data_files_of_the_folder_come_before_the_others() {
        let dir = folder("order");
        for name in ["a.txt", "b.HDF5", "c.h5", "d.epc", "z.h5"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let files = ExternalFiles::with_root(&dir);
        let expected: Vec<PathBuf> = ["b.HDF5", "c.h5", "z.h5", "a.txt"]
            .iter()
            .map(|name| dir.join(name))
            .collect();
        assert_eq!(files.neighbours(), expected);
        // Break it: sort by name only.
    }

    #[test]
    fn a_name_leads_to_a_file_by_itself_or_not_at_all() {
        let dir = folder("leads");
        let sub = dir.join("data");
        std::fs::create_dir_all(&sub).unwrap();
        for file in [dir.join("x.h5"), sub.join("x.h5"), sub.join("A B.h5")] {
            std::fs::write(file, b"x").unwrap();
        }
        let mut files = ExternalFiles::with_root(&dir);
        assert!(files.leads_to("data/x.h5", &sub.join("x.h5")));
        assert!(files.leads_to("data/A%20B.h5", &sub.join("A B.h5")));
        assert!(files.leads_to("data/../x.h5", &dir.join("x.h5")));
        // Found by the last segment alone, by nobody else.
        assert!(!files.leads_to("old/x.h5", &dir.join("x.h5")));
        assert!(!files.leads_to("//server.invalid/share/x.h5", &dir.join("x.h5")));
        // What the caller pins is not what the name says.
        files.set("data/x.h5", dir.join("x.h5"));
        assert!(!files.leads_to("data/x.h5", &dir.join("x.h5")));
        // Break it: answer by `resolve`.
    }

    #[test]
    fn an_escaped_name_finds_the_file_with_the_plain_name() {
        let dir = folder("escaped");
        std::fs::write(dir.join("A B.h5"), b"x").unwrap();
        let files = ExternalFiles::with_root(&dir);
        assert_eq!(files.resolve("A%20B.h5").unwrap(), dir.join("A B.h5"));
        // The candidates list carries it too, as `Declared`, which is what the
        // optimistic first guess of a read looks at.
        let stated = files.stated_candidates("A%20B.h5", None);
        assert_eq!(stated.len(), 1);
        assert_eq!(stated[0].path, dir.join("A B.h5"));
        assert_eq!(stated[0].origin, Origin::Declared);
        // ... and the store can tell that the decoded name is what was used.
        assert!(files.is_decoded_form("A%20B.h5", &stated[0].path));
        // Accented letters, as UTF-8 bytes.
        std::fs::write(dir.join("Lutétien.h5"), b"x").unwrap();
        assert_eq!(
            files.resolve("Lut%C3%A9tien.h5").unwrap(),
            dir.join("Lutétien.h5")
        );
        // The name as a path of a URI: decoded, then its last segment.
        assert_eq!(files.resolve("sub%2FA%20B.h5").unwrap(), dir.join("A B.h5"));
        // Break it: drop the decoded spelling in `resolve` and `gather`.
    }

    #[test]
    fn a_file_whose_name_really_holds_a_percent_is_used_as_written() {
        let dir = folder("literal");
        std::fs::write(dir.join("A%20B.h5"), b"x").unwrap();
        // The decoded file is there too: the name as written still wins.
        std::fs::write(dir.join("A B.h5"), b"y").unwrap();
        let files = ExternalFiles::with_root(&dir);
        assert_eq!(files.resolve("A%20B.h5").unwrap(), dir.join("A%20B.h5"));
        let stated = files.stated_candidates("A%20B.h5", None);
        assert_eq!(stated[0].path, dir.join("A%20B.h5"));
        assert!(
            !files.is_decoded_form("A%20B.h5", &stated[0].path),
            "no diagnostic for the name as written"
        );
        // Break it: try the decoded name first in `gather` and `resolve`.
    }

    #[test]
    fn a_malformed_escape_is_looked_up_as_written_and_never_panics() {
        let dir = folder("malformed");
        std::fs::write(dir.join("A%2.h5"), b"x").unwrap();
        std::fs::write(dir.join("A%ZZ.h5"), b"x").unwrap();
        let files = ExternalFiles::with_root(&dir);
        assert_eq!(files.resolve("A%2.h5").unwrap(), dir.join("A%2.h5"));
        assert_eq!(files.resolve("A%ZZ.h5").unwrap(), dir.join("A%ZZ.h5"));
        // Absent, and still no panic, whatever the tail of the name.
        for name in ["B%2.h5", "B%", "B%ZZ.h5", "%", "%%", "B%2"] {
            assert!(files.resolve(name).is_err(), "`{name}` names no file");
            let _ = files.candidates(name, None);
            assert!(!files.is_decoded_form(name, &dir.join(name)));
        }
        assert_eq!(decoded_name("A%2.h5"), None);
        // Break it: make `decode` skip a bad escape instead of refusing the name.
    }

    #[test]
    fn a_plus_is_not_a_space() {
        let dir = folder("plus");
        std::fs::write(dir.join("Base and Top.h5"), b"x").unwrap();
        let files = ExternalFiles::with_root(&dir);
        assert!(files.resolve("Base+and+Top.h5").is_err());
        // Break it: map `+` to a space before the lookup.
    }

    #[test]
    fn decoding_never_moves_a_name_out_of_the_folder() {
        let dir = folder("climb");
        std::fs::write(dir.join("secret.h5"), b"x").unwrap();
        let inner = dir.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let files = ExternalFiles::with_root(&inner);
        // `..` and an absolute path appear only once decoded: refused.
        assert!(files.resolve("%2E%2E%2Fsecret.h5").is_err());
        assert_eq!(decoded_name("%2Fetc%2Fx.h5"), None);
        assert_eq!(decoded_name("%2E%2E%2Fx.h5"), None);
        // Break it: drop the `rooted` / `climbs` guard in `decoded_name`.
    }

    #[test]
    fn a_write_keeps_the_name_as_written() {
        let dir = folder("destination");
        let files = ExternalFiles::with_root(&dir);
        std::fs::write(dir.join("A B.h5"), b"x").unwrap();
        assert_eq!(files.destination_for("A%20B.h5").unwrap(), dir.join("A%20B.h5"));
        // Break it: decode in `destination_for`, and a write lands in a file
        // that may belong to another package of the folder.
    }

    #[test]
    fn a_decoded_name_that_climbs_or_names_a_stream_is_refused() {
        let dir = folder("refused");
        let inner = dir.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("A.h5%3Ax"), b"x").unwrap();
        let files = ExternalFiles::with_root(&inner);
        // `..` in the decoded name, even when the written name has one too.
        assert_eq!(decoded_name("../%2E%2E/x.h5"), None);
        // A `:` once decoded (an NTFS alternate data stream): refused, and the
        // name as written is still the one tried.
        assert_eq!(decoded_name("A.h5%3Ax"), None);
        assert_eq!(files.resolve("A.h5%3Ax").unwrap(), inner.join("A.h5%3Ax"));
        // Break it: drop the `..` or `:` test in `decoded_name`.
    }

    /// Names that must not reach the disk, each ending in `x.h5`.
    const ELSEWHERE: [&str; 7] = [
        r"\\server.invalid\share\x.h5",
        "//server.invalid/share/x.h5",
        r"\/server.invalid\share/x.h5",
        r"\\?\UNC\server.invalid\share\x.h5",
        "file://server.invalid/share/x.h5",
        "%5C%5Cserver.invalid%5Cshare%5Cx.h5",
        "/%5Cserver.invalid/share/x.h5",
    ];

    /// The paths a lookup asks of the disk, none of which exists.
    fn asked(files: &ExternalFiles, name: &str, package: &Path) -> Vec<PathBuf> {
        let asked = std::cell::RefCell::new(Vec::new());
        let note = |path: &Path| {
            asked.borrow_mut().push(path.to_path_buf());
            false
        };
        let _ = files.gather(name, Some(package), true, &note);
        let _ = files.resolve_with(name, &note);
        asked.into_inner()
    }

    #[test]
    fn a_name_on_another_machine_is_never_asked_of_the_disk() {
        // A root that does not exist: the folder listing finds nothing, and every
        // other question goes through `note`, so no disk or network is touched.
        let root = Path::new("no-such-folder-of-this-test");
        let package = root.join("model.epc");
        let files = ExternalFiles::with_root(root);
        for name in ELSEWHERE {
            let asked = asked(&files, name, &package);
            assert!(
                asked.contains(&root.join("x.h5")),
                "`{name}`: its last segment is looked for beside the package: {asked:?}"
            );
            for path in &asked {
                assert!(
                    *path == root.join("x.h5") || *path == root.join("model.h5"),
                    "`{name}` made the lookup ask for {}",
                    path.display()
                );
            }
        }
        // A device, and a share with nothing plain at its end: only the companion.
        for name in [
            "NUL",
            r"\\.\COM1",
            "//server.invalid/share/con.h5",
            "//server.invalid/..",
        ] {
            let asked = asked(&files, name, &package);
            assert_eq!(asked, [root.join("model.h5")], "`{name}`");
        }
        // Break it: drop the refusal at the top of `spellings`.
    }

    #[test]
    fn a_local_absolute_name_is_still_asked_of_the_disk() {
        let root = Path::new("no-such-folder-of-this-test");
        let files = ExternalFiles::with_root(root);
        let name = if cfg!(windows) {
            r"N:\data\x.h5"
        } else {
            "/data/x.h5"
        };
        let asked = asked(&files, name, &root.join("model.epc"));
        assert_eq!(asked[0], Path::new(name));
        // Break it: refuse every absolute name in `external_name::refusal`.
    }

    #[test]
    fn the_file_beside_the_package_is_found_under_a_refused_name() {
        let dir = folder("elsewhere");
        std::fs::write(dir.join("x.h5"), b"x").unwrap();
        let files = ExternalFiles::with_root(&dir);
        for name in ELSEWHERE {
            // The pure part first: a broken door fails here, before any lookup.
            assert_eq!(files.spellings(name), [dir.join("x.h5")], "`{name}`");
            assert_eq!(files.resolve(name).unwrap(), dir.join("x.h5"), "`{name}`");
            let stated = files.stated_candidates(name, None);
            assert_eq!(stated.len(), 1, "`{name}`: {stated:?}");
            assert_eq!(stated[0].path, dir.join("x.h5"));
            assert_eq!(stated[0].origin, Origin::Declared);
        }
        // An escaped space in the last segment is still undone.
        std::fs::write(dir.join("A B.h5"), b"x").unwrap();
        assert_eq!(
            files.resolve("//server.invalid/share/A%20B.h5").unwrap(),
            dir.join("A B.h5")
        );
        // Break it: return no spelling at all for a refused name.
    }

    #[test]
    fn a_refused_name_says_so_and_how_to_go_on() {
        let files = ExternalFiles::with_root("no-such-folder-of-this-test");
        for name in ELSEWHERE {
            assert!(
                files
                    .spellings(name)
                    .iter()
                    .all(|path| path.starts_with("no-such-folder-of-this-test"))
            );
            for failure in [files.resolve(name), files.destination_for(name)] {
                let failure = failure.expect_err("nothing is there, and nothing may be written there");
                assert!(
                    matches!(
                        &failure,
                        Error::ExternalData {
                            reason: ExternalDataReason::RefusedName { name: said, .. },
                            ..
                        } if said == name
                    ),
                    "{failure}"
                );
                assert!(failure.to_string().contains("--h5"), "{failure}");
            }
        }
        // Break it: answer `FileMissing` in `external_name::absence`, or drop the
        // refusal in `destination_for`.
    }

    #[test]
    fn what_the_caller_designates_is_used_as_given_on_a_share_too() {
        // Paths only: `spellings`, `resolve` of a pin and `destination_for` do not
        // look at the disk, and `gather` is given an answer.
        let share = Path::new("//server.invalid/share");
        let everything = |_: &Path| true;
        // The package itself is on a share: its relative names resolve there.
        let files = ExternalFiles::with_root(share);
        assert_eq!(files.spellings("x.h5")[0], share.join("x.h5"));
        assert_eq!(files.destination_for("x.h5").unwrap(), share.join("x.h5"));
        // A file pinned to the very name that is refused, and one offered.
        let mut files = ExternalFiles::with_root("no-such-folder-of-this-test");
        files.set("x.h5", share.join("pinned.h5"));
        files.offer(share.join("offered.h5"));
        let name = "//server.invalid/share/x.h5";
        assert_eq!(files.resolve(name).unwrap(), share.join("pinned.h5"));
        assert_eq!(files.destination_for(name).unwrap(), share.join("pinned.h5"));
        let listed = files.gather(name, None, false, &everything);
        assert_eq!(listed[0].path, share.join("pinned.h5"));
        assert_eq!(listed[0].origin, Origin::Pinned);
        assert_eq!(listed[1].path, share.join("offered.h5"));
        // Break it: ask `external_name::refusal` of the pinned path, of the
        // offered ones or of the root.
    }

    #[test]
    fn an_h5_argument_with_an_equals_in_its_path_is_a_path() {
        let mut files = ExternalFiles::default();
        files.apply_spec("/data/run=1/x.h5");
        files.apply_spec("model.h5=/data/renamed.h5");
        files.apply_spec("C:\\data\\run=1\\x.h5");
        assert_eq!(
            files.offered(),
            [
                PathBuf::from("/data/run=1/x.h5"),
                PathBuf::from("C:\\data\\run=1\\x.h5")
            ]
        );
        assert_eq!(files.pinned("model.h5"), Some(&PathBuf::from("/data/renamed.h5")));
        // Break it: drop the separator guard on the name in `apply_spec`.
    }

    #[test]
    fn a_pinned_file_wins_over_the_package() {
        let mut files = ExternalFiles::with_root("/nowhere");
        files.set("model.h5", "/elsewhere/renamed.h5");
        assert_eq!(
            files.resolve("model.h5").unwrap(),
            Path::new("/elsewhere/renamed.h5")
        );
        // Pinned by bare name, matched against a path-shaped reference.
        assert_eq!(
            files.resolve("sub/model.h5").unwrap(),
            Path::new("/elsewhere/renamed.h5")
        );
    }

    #[test]
    fn an_unknown_file_says_it_is_missing() {
        let files = ExternalFiles::with_root("/nowhere");
        assert!(matches!(
            files.resolve("absent.h5"),
            Err(Error::ExternalData {
                reason: ExternalDataReason::FileMissing,
                ..
            })
        ));
        assert!(files.resolve("").is_err(), "an empty name resolves to nothing");
    }

    #[test]
    fn without_a_backend_the_error_names_the_capability() {
        let backends = Backends::none();
        let location = ArrayLocation {
            file: "model.h5".to_string(),
            path_in_file: "/a/b".to_string(),
            mime: Some("application/x-hdf5".to_string()),
            start: Vec::new(),
            count: Vec::new(),
            proxy_uuid: None,
            field_path: "Points".to_string(),
            resource_uri: None,
        };
        match backends.find(&location, Path::new("model.h5")) {
            Err(Error::ExternalData {
                reason: ExternalDataReason::FeatureNotEnabled { feature, .. },
                ..
            }) => assert_eq!(feature, "hdf5"),
            Err(other) => panic!("wrong error: {other}"),
            Ok(backend) => panic!("no backend was registered, yet `{}` answered", backend.name()),
        }
    }
}
