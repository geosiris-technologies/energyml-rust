# 0061 - An interpretation sketch is a neutral description, and writes only what was stated

Status: accepted. Decides what `sketch-commit` takes and writes; follows [ADR 0005](0005-refuse-rather-than-draw.md) and
[ADR 0017](0017-operation-is-a-pure-function.md).

## Context

Picks made on seismic sections reach a package through the text exports of an interpretation project
([Importing interpretation exports](../interpretation-exports.md)). Those lose three things: how a pick was made and by whom, whether the
domain and the positions were read or guessed, and what the thing picked was the last time it was exported. Without the last one, a second
import cannot tell a horizon picked further from another horizon.

RESQML has no field for "this horizon is the top of that unit" (Technical Reference Guide v2.2, section 6.47, p. 215), nor for the inline and
crossline numbers of a grid, unless the package holds the survey as an object.

## Decision

- **The input is a neutral JSON description** (`energyml_build::sketch`, `"format": "interpretation-sketch"`), of numbers of the survey and
  values of its vertical axis. It names no picking program. An unknown field is refused.
- **Each fact says how it is known**: `read`, `declared`, `sampled`, `assumed`, `unknown`. Only the first two are written. The others refuse
  the run by name (`assumed-field`, `sampled-field`, `undeclared-frame`). There is no setting to pass over it: the caller declares the fact.
- **A horizon is a grid on the lattice of the survey**, NaN where nobody picked. Nothing is interpolated. Its nodes are the least part of the
  lattice that holds every pick, so sections picked every tenth line make a grid of every tenth line.
- **One representation type per kind, whatever was picked.** A horizon picked on one section is still a grid: a second commit replaces an
  object of the same type under the same uuid.
- **A unit and a side are the title**: `<unit> TOP`, `<unit> BOTTOM`. A limit picked once for two units is two horizons of one geometry.
- **The numbers of the lines are extensions of the grid** (`inlineFirst`, `inlineStep`, `crosslineFirst`, `crosslineStep`) and parameters of
  the activity. No `SeismicLatticeFeature` is written for them. A survey of the package is used when it is designated.
- **How each pick was made is a discrete property on the nodes**, read through one table that is the same for every sketch.
- **Two values on one trace** (an inline and a crossline cross there) are refused beyond `crossingTolerance`, which is 0 unless the caller
  says otherwise.
- **The identity comes from the uuid of the sketch and the key of the thing picked**, never from a title: naming a horizon after a unit
  changes its title and nothing else. `asNew` writes other representations of the same interpretations.
- **The path of an array carries a digest of its content.** A second run never writes over an array, so a caller may defer or undo the
  writing of the arrays.

## Consequences

- The arrays of a former run stay in the data file, named by nothing. HDF5 does not give their room back; only a copy of the file does.
- A property laid by somebody else on the grid of a horizon keeps the number of values it had. After a second commit that changes the shape of
  the grid, it no longer fits. The operation cannot see it: the caller knows what leans on the object it replaces.
- What the sketch no longer holds stays in the package.
- The gaps a person explained (eroded there, absent there) are not in the description: RESQML has no place for them on a grid. They stay with
  the sketch.
- 2D lines are not taken: the description has one lattice, and a line has none.
