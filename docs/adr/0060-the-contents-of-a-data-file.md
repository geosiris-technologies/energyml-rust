# 0060 - The contents of a data file are read from it alone, by pages

Status: accepted. Adds `energyml_storage::browse` and `ArrayBackend::browser`; applies [ADR 0058](0058-a-data-file-is-not-followed-into-another-file.md)
to listing.

## Context

The library reads an array whose path an object gives. It could not say what else a data file holds: the arrays no object points at, their
attributes, how they are stored. An application had to open the file by its own means, past the rules of this library.

The existing door is also the wrong one for this question. When a file does not hold a path, a read goes on to the other files of the
folder ([Where the arrays are looked for](../array-files.md)). That is right for the pointer of an object, and wrong for someone who looks
inside one file: the values shown would come from another.

The file is not trusted. HDF5 lets a group hold itself through a hard link, a link lead to another file, a small file declare huge shapes,
and a group hold hundreds of thousands of children.

## Decision

- **One file, chosen by the caller.** `EpcStore::data_file(path)` and `Backends::data_file(path)` give a `DataFile`. It lists, describes and
  reads by the paths of that file; nothing is searched, recorded as a departure, or remembered. A path that is not there is a refusal.
- **A trait of its own**, `ArrayBrowser`, that a backend offers through `ArrayBackend::browser`. Reading and listing are two abilities; a
  backend without the second is refused by name, and a build without a backend answers `FeatureNotEnabled`.
- **Every child is an entry.** A symbolic link, a link to another file, an object that cannot be read, an array whose values are elsewhere, a
  type that is not decoded: each is in the list with its reason, and in the count.
- **No link is followed by a listing.** The kind of a link is read before its target is asked for, because asking the library about a child
  by its name follows it. A name that is not one the format allows (empty, `.`, with a separator, not UTF-8) is not asked for at all.
- **By pages.** A group is given from a rank and for a number of children, in the order of the names, with its total. Above 250 000 children
  the order is that of the file, and the answer says so: sorting means keeping every name.
- **A walk enters an object once**, recognised by its address in the file, and has a depth (64) and a number of nodes (a million). It says
  what it left.
- **An attribute is measured before it is read**, since the library reads one whole: up to 16 MiB, or 256 texts of variable length, whose
  length is not known before. The first values are given with the count of all.
- **A window is exact.** Its bounds have one figure per axis and lie in the array, and it holds no more values than the caller allows;
  otherwise it is refused. The tolerance of a pointer (a flat count over a table of points) does not apply here.

## Consequences

- The target of a symbolic link is not shown: the binding does not give it. The path of the link can be listed or read when the file holds no
  link to another file.
- A page of a group above 250 000 children reads the group again from its start.
- A compressed array is read by whole blocks: `ArrayNode::chunk` says what one value costs, and nothing here bounds the size of a block.
- A text of a data file that is not UTF-8 now shows a replacement character, in a listing and in a read alike.
- A data file that is not there is `FileMissing` when it is opened, where it was the message of the HDF5 library.
