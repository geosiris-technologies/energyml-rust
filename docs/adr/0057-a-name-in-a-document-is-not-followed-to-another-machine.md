# 0057 - A name in a document is not followed to another machine

Status: accepted. Adds `energyml_storage::external_name` and `ExternalDataReason::RefusedName`; narrows the third place of the search
described in [Where the arrays are looked for](../array-files.md).

## Context

A package names its data files, and the names are whatever its author wrote. EPC §3.2.3 describes a bare file name, beside the package.
The reader also accepts an absolute path, because producers write some, and asked the disk whether that path exists. For a path to a
share, or to a device, that question is not neutral: on some systems it opens a connection to the machine the path names, under the
identity of the person, before anything is read. Opening a package received from someone must not have that effect.

Joining the name to the folder of the package does not help: joined to a folder, an absolute path is that absolute path.

## Decision

- **One door**, `external_name::refusal(name)`, judges a name written in a document before it is tested, opened or joined to a folder.
  It reads the text only: no disk, no condition on the system, the same answer everywhere.
- It refuses a path that begins with two separators in any mix of `/` and `\` (the `?` and `.` namespaces included), a `file:` URI whose
  host is neither empty nor `localhost` (RFC 8089 section 2), and a device name reserved by Windows, with or without an extension. A name
  with percent-escapes is judged as written and decoded, up to three times.
- It accepts a relative name, a local absolute path (`/home/...`, `C:\...`) and a drive letter, whatever the drive is mapped to.
- **The search goes on.** The last segment of a refused name is looked for beside the package, then the companion and the neighbours, as
  for any other name.
- **The refusal is named.** The store records one warning per name, and when nothing else holds the data the error is
  `ExternalDataReason::RefusedName`. Both give the name and the remedy: designate the file yourself.
- **What the caller says is not judged**: a file pinned or offered (`--h5`), and the folder of the package, may be on a share. A package
  opened from a share resolves its relative names there.
- Nothing is written under a refused name: `destination_for` refuses it, and no backend is asked about it. A copy between packages names
  such a dataset among the missed ones and goes on.
- The name of a **part** is a name from a document too. `energyml repair --extract` writes a part only when its name stays under the folder
  given (`external_name::path_under_folder`), and says which it leaves.
- `energyml_section::png::render` opens no file named by the `<image>` of an SVG.

## Consequences

- A package that names a file on a share is read when the file is beside it, with a warning, and asks for `--h5` otherwise. Before, the
  share was read without a word.
- A data file named like a device (`aux.h5`), possible outside Windows, is no longer found by its name: the search of the folder finds it.
- `is_missing_file` (`energyml-domain`, `energyml-geometry`) is true for a refused name, because the remedy is the same. A caller that
  matches `ExternalDataReason::FileMissing` itself adds `RefusedName`.
- An application that takes a file name out of a document and opens it itself asks `external_name::refusal` first.
