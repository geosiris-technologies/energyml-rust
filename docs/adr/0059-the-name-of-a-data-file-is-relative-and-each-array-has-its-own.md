# 0059 - The name of a data file is relative, and each array has its own

Status: accepted. Decides what `energyml_storage::repair` writes; completes [ADR 0057](0057-a-name-in-a-document-is-not-followed-to-another-machine.md).

## Context

A package whose data files were renamed is still read, because the search finds them ([Where the arrays are looked for](../array-files.md)).
Writing the answer down asks what to write. The repair resolved one array per declared name and gave its file to all of them, which is
wrong when two files hold a part each. It wrote the last segment of the path, which leads nowhere when the file is not beside the package.

EPC v1.1 section 3.2.3.1 (p. 13): the relationship entry has "the attribute "Target" set to its relative file name", there is one "for each
of its physical HDF5 files", and it is "recommended that the HDF5 files are stored in the same location as the EPC file". The `URI` of an eml
2.3 array part "should follow the corresponding rel entry URI syntax" (Common Technical Reference Guide v2.3, section 17.5, p. 405).

## Decision

- **Relative to the folder of the package**, `/` between the segments on every system: `model.h5`, `data/model.h5`. An absolute name of a
  file that is in the folder is replaced too.
- **Outside the folder, only on request** (`PlanOptions::outside`, `energyml h5 --fix --outside`): `../data/x.h5` on the same volume, an
  absolute path otherwise. The specification does not forbid it, and such a name may lead nowhere on another computer. Without the request
  the name is left and the plan says so. A file on another machine is never named, since ADR 0057 would not follow it.
- **The name is the one on the disk, without percent-escapes.** The reader tries a name as written before it decodes it, a write goes to
  the name as written, and a reader that does not decode finds the file. The cost: a name that holds a `%` or a `#` is not a valid URI
  reference.
- **Each array names the file it is in.** An `EpcExternalPartReference` stands for one file: arrays in two files behind one of them are a refusal.
- **No guess.** When several files of the folder hold the same arrays, the uuid at the root of an HDF5 file (EPC section 3.2.3) decides if
  it is that of the proxy; otherwise the repair is refused and names the files. A file the caller designates is not in doubt.
- **The entries of ordinary objects follow** the names of their arrays. The writer keeps one such entry per object, so an object whose
  arrays are in two files has an entry for the first only.
- **All or nothing, and undone.** `plan` changes nothing, `apply` checks everything on copies before it writes, `revert` puts it back.

## Consequences

- A name is right when it leads to the file by itself: from the folder, as written or decoded, without a pin. One found only by its last
  segment (`old/place/model.h5` with the file beside the package) is corrected, where it was taken for right.
- A `--fix` that guessed between two copies of a file is now refused.
- The target of a relationship is read with its XML entities undone: a file called `A&B.h5` is found by its name.
