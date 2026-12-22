# 0058 - A data file is not followed into another file

Status: accepted. Completes [ADR 0057](0057-a-name-in-a-document-is-not-followed-to-another-machine.md). Adds
`ExternalDataReason::RefusedReference` and `FileReference`.

## Context

An EnergyML pointer says which file and which dataset. An HDF5 file can add a step of its own: a link to an object of another file,
values kept in external raw files, a virtual dataset assembled from other files. The HDF5 library follows these by itself, to the place
the file names. That name comes from whoever made the file, like the names of ADR 0057, and it never passes through the door of that
decision. None was found in a survey of 207 real data files.

## Decision

- **A data file is read in itself.** The three forms are refused, whatever file they name, before the library is asked to follow them. A
  virtual dataset whose sources are all in its own file is read, after its sources are judged the same way.
- **One door**, `hdf5::inside::Opened`, for every dataset opened (shape, byte order, whole and partial reads, existence) and every path
  written. A group that is a link to another file is not written into. The `uuid` of the file is an attribute of its root and goes through no
  link.
- A **symbolic link** is followed when no group of the file links to another file, and refused otherwise: the binding does not give its target.
- **One array is refused, not the file.** The error names the file, the path, the other file when its name is known, and the remedy: write the
  values into the file, or designate a file that holds them at that path. The search goes on first, so such a file in the folder of the
  package is found without a word from the person.
- What cannot be checked is not read, and the error says so.

## Consequences

- The binding gives the kind of a link only while listing a group. A group is listed once per opening of the file and only its unusual links
  are kept: at most one reading of each link per opening, however many arrays are read (`hdf5::links_read` counts them). A symbolic link
  costs one walk of the whole file. With the cache of open files turned off, each read pays again.
- Writing a new array into a large group lists only the groups that lead to it.
- The `hdf5` feature needs HDF5 1.10 or later, the first version with virtual datasets.
- No `unsafe`, no new dependency.
