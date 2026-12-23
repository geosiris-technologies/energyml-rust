# Where the arrays are looked for

An EPC does not hold its big numeric arrays. It holds XML objects, and each
array pointer names an external file, usually an HDF5 file, and a dataset path
inside it. The name is a string, and strings go wrong: someone renames
`model.epc` and `model.h5`, a colleague sends only the `.h5` under whatever name
their tool chose, a folder is moved. Every number is still on disk. Only the
name is lost.

So the library does not ask "which file has the right name" but **which file
holds this dataset**. The name decides the order of the search; the content ends
it.

## The order

For every dataset, the places are tried in this order, and the first file that
holds it wins. A file that exists but does not hold the dataset steps aside for
the next one.

| # | Place | Where it comes from |
|---|---|---|
| 1 | A file **pinned** to the name the document uses | `--h5 model.h5=path/to/renamed.h5` |
| 2 | A file **offered** without a name, in the order given | `--h5 path/to/data.h5` |
| 3 | The name the document **writes**, absolute or relative to the package's folder | the pointer and the `.rels` of its proxy |
| 4 | The file beside the package with the **package's name** | `model.epc` gives `model.h5` |
| 5 | **Any other file** in the package's folder: `.h5` and `.hdf5` first, then the others, by name | the folder, not its subfolders |

Between 3 and 4 comes what the search has already learnt: once an array declared in
`model.h5` was found in another file of the folder, the next ones are asked of that
file first. The folder is listed once, and again only when it changes. A file of place
5 is opened only when it can be a data file: by its extension or by the HDF5 signature,
or because another registered format accepts it.

Three details:

- `--h5` is read once, by the library (`ExternalFiles::apply_spec`), for the command line
  and the MCP server alike. The text before the first `=` is a name only when it is a
  bare file name: `--h5 /data/run=1/x.h5` offers that path, it does not pin `1/x.h5`
  to the name `/data/run`.
- An offer comes before the document's own name, because offering a file is an
  instruction, and people give one precisely when the package is wrong.
- Another `.epc` in the folder is never a candidate: a folder holding two
  packages is the ordinary case, and one is not a place to look for the other's
  numbers.

A package whose names are correct is not searched: it resolves through its own
declaration, and nothing is said.

## Names that are not followed

The name a package writes was chosen by whoever made the package. When it points
to another machine (a network share, a `file:` URI with a host) or to a device,
it is not opened, and not even tested: only its last segment is looked for, beside
the package, and the search goes on with the places 4 and 5. A relative name, a
local absolute path and a drive letter are followed as before.

This is about names written **in the package** only. What you say yourself is used
as given: `--h5` may name a file on a share, and a package opened from a share
finds the files beside it there. If you know the file and trust it, designate it:

```sh
energyml --h5 '//server/share/model.h5' h5 model.epc
```

The decision is in [ADR 0057](adr/0057-a-name-in-a-document-is-not-followed-to-another-machine.md).

The same holds inside a data file. HDF5 lets a file point at others (an external
link, external raw storage, a virtual dataset over other files): that array is
refused, by name, and the rest of the file is read. If another file of the folder
holds the dataset at the same path, the search finds it; otherwise designate one
with `--h5`, or write the values into the file itself
([ADR 0058](adr/0058-a-data-file-is-not-followed-into-another-file.md)).

## What you are told

The search never goes somewhere unexpected in silence. What it says depends on
what it did:

- **A file found by the search (4 or 5)** is reported on stderr when the command
  ends, one line per file, with how many datasets came from it:

  ```text
  warning: 736 dataset(s) read from `folder/export.h5` instead of the file they point at (the package names `model.h5`): another file in the package's folder
  ```

  It counts datasets, not array pointers: two objects can point at the same one,
  and it is counted once. A file you pinned or offered is used as you said, and
  is not reported when it holds the data.

- **A `--h5` path that is not on disk** is reported at once, and ignored:

  ```text
  warning: --h5 `typo.h5` does not exist and is ignored
  ```

  It is dropped from the search because there is nothing to open, and a mistyped
  path used to look like a package with no data file.

- **A name that is not followed** is a warning of the store
  (`EpcStore::diagnostics`), once per name, and the error of the array when no
  other file holds it. It gives the name and the remedy.

- **Nothing holds a dataset**: `energyml arrays --values` says how many arrays
  could not be read on stderr, and each failing array names what was tried,
  including an offered path that is not there:

  ```text
  `/resqml22/…/values` is in none of the 0 candidate file(s) for `model.h5`; offered by the caller and not found on disk: `typo.h5`
  ```

  A file that is there and does not open (damaged, held by another program) is said
  apart, with the reason: it is not a file that does not hold the array.

  `arrays` still exits 0 when some arrays could not be read. A script that needs
  the arrays to be there should ask `energyml h5`, which exits 1 when a file is
  not found.

## The command that answers the question: `energyml h5`

```sh
energyml h5 model.epc                  # where each array's numbers really are
energyml h5 model.epc --fix fixed.epc  # write the answer into a package
```

`h5` prints, for each file name the package declares, one line per file its arrays
were found in and why, `NOT FOUND` with the number of arrays that are in no file, the
files that could not be opened, and the other files of the folder that hold the same
arrays. It exits 1 when an array is in no file. `--fix` writes a package whose
declarations name the files the search found, so that the next reader does not pay for
the search again. The data files are never changed.

What `--fix` writes ([ADR 0059](adr/0059-the-name-of-a-data-file-is-relative-and-each-array-has-its-own.md)):

- **Each array names its own file**, when the arrays of one name are in two. An
  external part reference (`EpcExternalPartReference`) names one file: if its arrays are in two, the
  fix is refused.
- **A name relative to the folder of the package**: `model.h5`, `data/model.h5`. A file
  outside that folder keeps its old name in the package, and the command says so;
  `--outside` writes a path that climbs (`../data/x.h5`) on the same volume, an absolute
  one otherwise. A file on another machine is never named: the name would not be
  followed.
- **No guess**: when several files of the folder hold the same arrays, the fix is
  refused and names them. Designate one with `--h5 model.h5=PATH`.

A refusal changes nothing at all.

To rename on purpose, use `energyml rename`, which changes the fields, the
relationships and the file together.

A rename never replaces a file: if a file named like the new name already sits
beside the package and the package does not name it, the rename is refused (in
the quote, and again when it is applied, since a quote can be stale), because
moving a file onto another destroys the other. And it does nothing by halves:
every object is rewritten on a copy first, so a rename that cannot be carried
out leaves the package exactly as it was.

An array split over several `ExternalFileProxy` parts (eml 2.1 and 2.2) comes
back as one location per part, each carrying its own flat `StartIndex` and
`Count`. A reader that cannot take a flat range of a multi-dimensional dataset
refuses by name; it never reads the whole dataset once per part.

## What a data file really holds: `energyml h5 --list`

A package lists what its objects point at. Its data file may hold more: arrays of an
object that was removed, a table nobody refers to. `--list` takes the **data file**
itself, not the package:

```sh
energyml h5 model.h5 --list                          # everything, by group
energyml h5 model.h5 --list --group /RESQML --depth 1
energyml h5 model.h5 --list --attributes             # with the first values of the attributes
```

```text
/
  RESQML/  2 child(ren)
    points_patch0  double  18200 x 3  blocks of 1024 x 3  shuffle, deflate(6)  240113 bytes
    table  compound (depth: double, code: int32)  40  640 bytes  values not read: ...
  archive_2024  link to another file, not followed
  shortcut  symbolic link, not followed
```

- **The file is read alone.** No other file of the folder is looked at, and a path that
  is not in this file is an error, even when a file beside it holds that path.
- **Nothing is skipped.** A link, an array whose values are in another file, an object that
  cannot be read, a type that is not decoded: each has its line, with the reason.
- **What is cut is said**, on stderr: a group deeper than `--depth`, more entries than
  `--limit`. A group reached by two paths is listed once, and named at the second.
- A symbolic link is not entered by the list. `--group` accepts its path, when the file has
  no link to another file (see [Names that are not followed](#names-that-are-not-followed)).
- An attribute is read up to 16 MiB, or 256 texts of variable length; past that its type and
  its size are given, not its values.

The decision is in [ADR 0060](adr/0060-the-contents-of-a-data-file.md).

## From the library

- `ExternalFiles::offer(path)` and `ExternalFiles::set(name, path)` (through
  `EpcStore::external_files_mut`) are `--h5`'s two forms.
- `EpcStore::array_departures()` lists, once the arrays have been read, the
  fallbacks the search took: the name the document wrote, the file read, why,
  and how many datasets came from it. Empty for a package that was right.
- `external_name::refusal(name)` says whether a name taken from a document may
  reach the file system. An application that opens such a name itself asks it
  first. The error of a refused name is `ExternalDataReason::RefusedName`.
- `ExternalFiles::missing_offers()` lists the pinned and offered paths that are
  not on disk.
- `EpcStore::resolve_array(location)` says, for one array, which file holds it
  and what put that file in the search.
- `EpcStore::array_pointers(progress, cancel)` lists every array pointer in one pass.
  The functions of `energyml_storage::repair` take that list: `survey_of` (what
  `energyml h5` prints), `probe` (how many arrays a file holds, before designating it),
  `plan_of`, then `apply`, and `revert` to undo it.
- `EpcStore::data_file(path)`, or `Backends::data_file(path)` without a package, opens one
  file by its own paths (`energyml_storage::browse`): `children(group, skip, limit)` gives a
  group by pages, `describe(path)` one entry, `attributes(path, values)` its attributes,
  `read(path, start, count, limits)` a window of an array **of this file**, and `walk` the
  whole tree, with a depth, a number of nodes, and a way to stop. Without the `hdf5` feature
  each file is refused as `FeatureNotEnabled`, never listed empty.
- `EpcStore::forget_data_files()` is "try again": the search starts afresh. Designating
  a file does it.

Which file was read is a fact the library knows and a face tells: the library
has no terminal. See also [Troubleshooting](troubleshooting.md) for the symptom
"arrays cannot be found".
