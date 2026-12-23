# Importing interpretation exports

An interpretation project exports its horizons, its picks, its fault sticks and
its fault polygons as plain text files. Six operations of `energyml-build` read
them and write RESQML 2.2 and WITSML 2.1 objects. They follow the rule of the
rest of the library: **the file declares its fields, or the layout is declared
to the operation; nothing is guessed**, and what cannot be read safely is
refused with its line number. For the way operations are run, planned and
recorded, see [Creating objects](creating-objects.md).

All names below (`WELL-A`, `TOP-A`, `FAULT-1`, `SURVEY-A`) and all numbers are
invented for the examples.

## Overview

| File shape | Operation | What is written |
|---|---|---|
| OpenWorks horizon export, one horizon (or one chosen with `record`) | `seismic-horizon` | the horizon feature and interpretation, and the horizon as a grid carrying its own quadrillage (no survey is written; `surveyGrid` lays it on an existing survey grid, `survey = write` writes a survey), or as a point set when the samples are no lattice |
| OpenWorks horizon exports, one or several horizons each | `seismic-horizons` | every horizon a grid carrying its own quadrillage; with `survey = write`, one survey per survey named and every horizon a grid on it |
| Ruled or delimited table of picks, with an OSDU column template | `well-markers` | one WITSML marker per pick, on its wellbore; a minimal well and wellbore for a well the package does not hold |
| Fixed-column fault sticks, with a declared layout | `fault-sticks` | per fault: feature, interpretation, lofted surface, sticks; one colour set for the file |
| OpenWorks `MappingPolygon` export | `fault-polygons` | one set of closed polylines per polygon type, on a horizon interpretation |
| Interpretation sketch (JSON, see [below](#picks-made-by-a-program-the-interpretation-sketch)) | `sketch-commit` | per horizon: feature, interpretation, a grid on the lattice of the survey; per fault: feature, interpretation, sticks; how each pick was made |

```mermaid
graph LR
  h["horizon export (#)"] --> sh["seismic-horizon / seismic-horizons"]
  p["picks table + template"] --> wm["well-markers"]
  s["fault sticks (fixed columns)"] --> fs["fault-sticks"]
  g["polygon export (!)"] --> fp["fault-polygons"]
  sh --> r["RESQML 2.2"]
  fs --> r
  fp --> r
  wm --> w["WITSML 2.1"]
```

## Reading rules

A value that lands under the wrong column is wrong forever and says nothing.
So whatever **cannot** change a value is tolerated, and whatever **could**
shift a column or a line is refused, with the line a text editor shows.

| Tolerated | Refused (with its line) |
|---|---|
| spaces around a field, `\r\n`, a byte order mark | a tab where positions matter (fixed and ruled layouts) |
| blank lines among the rows | a row with another field count than the header declares |
| one empty field after a trailing delimiter | an empty field in a data row of a horizon export (no absent value is declared) |
| up to three stray lines before an OpenWorks comment block (set aside, said) | a comment among the rows, or a single value that has the shape of a row (a missing line) |
| a closing `;` in a column layout | two columns sharing a character, a name declared twice |
| a line shorter than the layout, when its missing columns are optional (`name?=a-b`) | text outside every declared column |
| the same record repeated row for row (written once, said) | the same record twice with different rows |

### OpenWorks horizon export (`#` header)

The leading comment block **describes the file**: for each item, the line and
the delimiter field it sits at, or a constant. Lines of the highest number are
the repeated data line, lower numbers are single values (one per line, in line
order). Nothing is counted: a header with one more comment line reads the same.

```text
# > Section name: 3DHorizon
# Default delimiter: ,
# Item:surveyName   line number: 3 delimiter field number: 1
# Item:horizonName  line number: 4 delimiter field number: 1
# Item:inline       line number: 5 delimiter field number: 1
# Item:crossline    line number: 5 delimiter field number: 2
# Item:x            line number: 5 delimiter field number: 3
# Item:y            line number: 5 delimiter field number: 4
# Item:z            line number: 5 delimiter field number: 5
# Item:dataDomain   constant:TIME
SURVEY-A
TOP-A
1001, 2001, 500100.0, 6200100.0, 1523.5
1001, 2002, 500112.5, 6200100.0, 1524.0
SURVEY-A
TOP-B
1001, 2001, 500100.0, 6200100.0, 1610.5
```

- One file may hold **several records** (the single values, then their rows,
  under one comment block). A record begins again where a one-field line
  follows rows.
- A blank line where a single value is due is that value, empty; skipping it
  would shift every value after it.
- A header that declares only constants, a data line with two items on one
  field, or two single values on one line is refused.

### Ruled table (rule of dashes)

For a layout with no separator, the columns are *where the text sits*. The line
of dashes is the **rule**: each run of dashes is a column, and its cell on any
other line of the block is the text under that run. A name may hold spaces and
a cell may be empty. Comment lines `# CODE: label` give a **legend** for a
column that holds codes.

```text
# NR: not reached
# FP: fault in pick
Block A
  Well name   Surface   MD       Quality
  ----------- --------- -------- -------
  WELL-A      TOP-A     1200.50
  WELL-A      TOP-B     1250.00  NR
```

A block is a title line, the line of column titles, the rule, then rows until a
blank line. Several blocks are one table when their column titles are the same.
Refused: text in a gap between columns or past the end of the rule (a cell too
wide for its column shows itself this way), a block with no rule, a column with
no title or two columns of one title, two blocks with other titles, a legend
code given two labels. One limit is not detected and is written down: a cell
that is too wide and whose overflow crosses a gap **on a space** reads as two
cells. Only the producer's discipline prevents it.

A table that is not ruled is read as a delimited table with the dialect the
template gives (separator, rows to skip, comment character, decimal); when the
template gives none, it is recognised from the first row and the plan says so
(`dialect-sniffed`).

### Fixed columns, declared (`name=a-b`)

Fault sticks carry no header and no separator: a README says where each field
is, so the layout is a **setting** of the operation (`columns`). Columns are
counted from 1, in characters, both ends included; `flag=49` is one column; a
name followed by `?` is optional.

```text
x=3-12;y=14-24;z=26-36;colour=37-47;flag=49;name=51-70
```

```text
  500100.250 6200100.500    1523.500163 129 237 1 FAULT-1
```

A time that fills its field touches the colour that follows (`1523.500163 129
237`). A split on blanks would read it as `1523.500163` and two colour numbers,
and nothing would flag it. Cutting at the declared columns reads `1523.500` and
`163 129 237`. A required column that a line does not reach refuses the line; an
optional one reads empty. A character that no column covers refuses the line,
so a value is never lost without a word: whoever means to ignore a field
declares it as an optional column.

### OpenWorks polygon export (`!` header)

The sibling of the horizon export, in another dialect: the `!` header declares
each item by the line and the characters it occupies, and a marker that opens
each record. Every cell is cut where the header says.

```text
!   > Section name:MappingPolygon
!     Marker:
!       value:Mapping Polygon
!         Location: line number: 6, start column: 1, end column: 15
!     Item:numPoints   location: line number: 7, start column: 26, end column: 36
!     Item:xCoord      location: line number: 8, start column: 1, end column: 20
...
```

A file holds one set record, then polygon records (marker line, single values,
then points one per line). The header line numbers are relative: what counts is
the distance from a section's marker to each item. Refused: no polygon section,
a marker that is not where the header says, a coordinate that is not a number,
a point count that is not the declared one, a second polygon set in one file,
a coordinate equal to the declared no-data value, text outside every declared
place.

## Column roles

A column is tied to its role by the **uuid of the PropertyType** that the
template gives it, never by the column name. The uuid is the Energistics
property kind's, which OSDU references. Titles are displayed, never compared:
3 662 kinds share 3 661 titles, so a title is a key that errs without warning.

Where OSDU has **no** PropertyType (an inline number, a surface name, an
observation number, an interpreter), a declared list of names is the only
evidence there is. It is compared with case and punctuation ignored, and only
among the columns the template declares *without* a PropertyType.

| Situation | What happens |
|---|---|
| a required role has no column | refused, naming the role and the PropertyTypes accepted |
| an optional role has no column | the value is absent from every object, and the plan says so |
| a cell is empty, or equals the column's `AbsentValue` | the value is absent, and the plan counts them |
| two columns answer to one role | refused, naming both |
| a column no role claims | set aside and listed, not an error |
| a value a role recognises but no schema field carries | kept in an `ExtensionNameValue` named after the role, with its unit |
| the unit of a value | the template column's own (`UnitOfMeasureID`); never assumed from the kind or the magnitude |

A template is an OSDU `ColumnBasedTableTemplate`, a `File.TabularData`, or the
bare list of its columns.

### `well-markers`

| Role | Required | PropertyType | uuid | Lands in |
|---|---|---|---|---|
| well, by record id | one of the three | a column with `RelationshipTargetKind` `osdu:wks:master-data--Wellbore:` (no PropertyType needed) | - | the wellbore the marker hangs on |
| well, by name | one of the three | well name | `348c9a4d-e3e4-4beb-8456-f07a46660de1` | the same |
| well, by UWI | one of the three | uwi | `a77dfdb9-76be-4c06-b920-f25f07b54413` | the same |
| surface | yes | formation name, else an alias | `48a02f88-8cfe-44e5-acb3-45038443d8f7` | the marker title |
| measured depth | yes | measured depth | `c48c65d4-9680-4d10-903c-a1b2e30f66b5` | `Md` (a length unit) |
| true vertical depth | no | true vertical depth | `c17d98b8-17f5-4a1b-9a1c-e95e06ea5628` | `Tvd` (a length unit) |
| subsea vertical depth | no | subsea vertical depth | `8f4fbd79-87c9-4232-8934-f663e2fbf538` | extension `subseaVerticalDepth` |
| two way time | no | two way time | `4e6ed722-eb26-4175-b743-c15b80e92b46` | extension `twoWayTime` |
| x | no | x coordinate | `620cec71-5ce3-4ea5-9120-833756b427d7` | extension `xCoordinate` |
| y | no | y coordinate | `cfcfdb04-02c1-4262-b66b-459b0aab3e8e` | extension `yCoordinate` |
| dip | no | dip angle | `df4dff81-6714-4bfc-b2d9-ef9ddb961ab1` | `DipAngle` (an angle unit) |
| dip azimuth | no | dip azimuth | `ace68d4c-7400-431d-9a33-0541b8bfc4b4` | `DipDirection` (an angle unit) |
| pick quality | no | pick quality | `c4b1e46b-b00c-4e7c-83a1-507fcc156704` | `MarkerQualifier`, and the legend's label in extension `pickQualifierLabel` |
| observation number | no | none: alias `obs`, `observation`, `observationnumber`, `observationno`, `obsno` | - | `ObservationNumber` (a whole number) |
| interpreter | no | none: alias `intrp`, `interpreter`, `interpretedby`, `pickedby`, `picker` | - | extension `interpreter` |

Aliases for the surface, when the column has no PropertyType: `surfacename`,
`surface`, `markername`, `marker`, `pickname`, `pick`, `horizonname`,
`horizon`, `formation`, `formationname` (so `Obs#` and `Surface name` match).

A pick with a qualifier (`NR`, `NL`, `FP`, `FO`, `ER`, and any code the file
uses) **stays a marker**, with its qualifier: dropping it would lose what the
file says about the well. The one thing a row needs and may lack is its
measured depth, which the schema requires; such a row is set aside, counted and
named with its qualifier.

A template for a table of picks (a bare list; the identifiers are examples):

```json
[
  {"ColumnName": "Wellbore id",
   "RelationshipTargetKind": "osdu:wks:master-data--Wellbore:",
   "ValueType": "string"},
  {"ColumnName": "Well name", "ValueType": "string",
   "PropertyType": {"PropertyTypeID": "osdu:reference-data--PropertyType:348c9a4d-e3e4-4beb-8456-f07a46660de1:",
                    "Name": "well name"}},
  {"ColumnName": "Surface", "ValueType": "string"},
  {"ColumnName": "MD", "ValueType": "number",
   "UnitOfMeasureID": "osdu:reference-data--UnitOfMeasure:m:",
   "AbsentValue": "-999.25",
   "PropertyType": {"PropertyTypeID": "osdu:reference-data--PropertyType:c48c65d4-9680-4d10-903c-a1b2e30f66b5:",
                    "Name": "measured depth"}},
  {"ColumnName": "TVD", "ValueType": "number",
   "UnitOfMeasureID": "osdu:reference-data--UnitOfMeasure:m:",
   "PropertyType": {"PropertyTypeID": "osdu:reference-data--PropertyType:c17d98b8-17f5-4a1b-9a1c-e95e06ea5628:",
                    "Name": "true vertical depth"}},
  {"ColumnName": "Quality", "ValueType": "string",
   "PropertyType": {"PropertyTypeID": "osdu:reference-data--PropertyType:c4b1e46b-b00c-4e7c-83a1-507fcc156704:",
                    "Name": "pick quality"}},
  {"ColumnName": "Obs#", "ValueType": "integer"},
  {"ColumnName": "Intrp", "ValueType": "string"}
]
```

Here `Surface`, `Obs#` and `Intrp` have no PropertyType and are found by their
aliases. A column the file has and this template does not declare is not read.
A column the template declares for a role and the file lacks is refused,
naming the file's columns.

### `seismic-horizon` and `seismic-horizons`

| Role | Required | PropertyType | uuid | Notes |
|---|---|---|---|---|
| x | yes | x coordinate | `620cec71-5ce3-4ea5-9120-833756b427d7` | no unit read (TODO(verify)): the frame's plane unit |
| y | yes | y coordinate | `cfcfdb04-02c1-4262-b66b-459b0aab3e8e` | no unit read (TODO(verify)): the frame's plane unit |
| z | yes, exactly one of the two | z coordinate | `0bb1762f-e8d7-42e7-afb1-d24297bf4171` | domain not said by the kind: `domain` or the export says it |
| z, as a time | (the other one) | two way time | `4e6ed722-eb26-4175-b743-c15b80e92b46` | implies the time domain |
| inline number | yes | none: alias `inline`, `inlinenumber`, `inlinenum`, `inlineno`, `iline`, `il`, `line`, `linenumber`, `lineno` | - | name compared, two answers refused |
| crossline number | yes | none: alias `crossline`, `crosslinenumber`, `crosslinenum`, `crosslineno`, `xline`, `xlinenumber`, `xl`, `trace`, `tracenumber`, `traceno` | - | an OpenWorks `trace` is a crossline |

Both a z coordinate and a two way time in one template is refused. Without a
template, an OpenWorks export names its own items: `x`, `y`, `z`, and the
aliases above. The unit of z is `zUom`, else the template column's unit, and a
template that says metres for a time export is refused naming both sources
rather than picked from. The domain is `domain`, else the export's
`dataDomain` (or its `horizonAttribute` when it is `TIME` or `DEPTH`; any other
attribute is a value, refused as geometry). A z equal to the column's
`AbsentValue` is a hole of the horizon, written as NaN.

### `fault-sticks`

There is no PropertyType here: the file has no template, and the **name a
column is given in the layout** says its role.

| Role | Required | Layout name (case and punctuation ignored) | Notes |
|---|---|---|---|
| x, y, z | yes | `x`, `y`, `z` | x and y in metres |
| flag | yes | `flag` | 1 begins a stick, 2 continues it, 3 ends it |
| fault name | yes | `name`, `fault` | faults are grouped by name |
| colour | no | `colour`, `color` | three whole numbers; one constant colour per fault |
| source | no | `source`, `interpreter` | recorded in the fault's source |
| remark, marker | no | `remark`, `marker` | kept as written in a note (the schema has no field); a remark of `UNKNOWN` means "not stated" |
| domain, survey | no | `domain`, `survey` | the domain read from the file |
| x and y unit, z unit | no | `xyUnit`, `zUnit` | the unit of z read from the file |

A column whose name matches no role is set aside and listed. Two columns of one
role are refused.

### `fault-polygons`

The header declares the items; the operation reads these by name:

| Record | Items read |
|---|---|
| set | `surfaceName`, `polygonSetName`, `dataSource`, `workingDatum`, `depthDomain`, `remark`, bounds `minX` `maxX` `minY` `maxY` |
| polygon | `fault`, `polySeqNo`, `workingDatum`, `depthDomain`, `numPoints` (required), `noDataValue`, `polygonType`, `polygonSetDatatype`, and the points `xCoord`, `yCoord`, `zValue` (required) |

A value the project writes where it does not know (`UNKNOWN`) is not written,
and the plan counts them.

## Finding the well

A pick names its well in whatever way the file can. The order is fixed, and a
well that nothing answers to is **made, minimal, and said**.

```mermaid
flowchart TD
  start["a well named by the file"] --> choice{"a `wells` choice\nname=uuid?"}
  choice -- yes --> chosen["that wellbore of the package"]
  choice -- no --> link{"a column declared as a link to\nWellbore records, and the\npackage holds that uuid?"}
  link -- yes --> byid["that wellbore"]
  link -- no --> name{"well name or UWI matches a\nWITSML wellbore, then a RESQML\nwellbore interpretation?"}
  name -- one --> byname["that wellbore"]
  name -- several --> refuse["refused, naming the candidates"]
  name -- none --> witsml{"RESQML interpretation whose\nWITSML wellbore the package\nalready holds?"}
  witsml -- yes --> reuse["that WITSML wellbore"]
  witsml -- no --> make["a minimal Well and Wellbore\nare made: well-created"]
```

- **A choice** is `--set wells="WELL-A=<wellbore uuid>"` (pairs separated by
  `;`). It is the exception and wins over the matching; a uuid that is not a
  wellbore of the package is refused.
- **A record id** is read from its last uuid segment. An id the package does
  not hold falls back on the name only when no other well of the file bears
  that name (`well-id-not-in-package`); otherwise those wells are refused,
  naming the ids.
- **A name** is compared with case and spaces ignored, nothing else (a slash or
  a dash tells two wells apart), against the title and aliases of the WITSML
  wellbores first, then the RESQML wellbore interpretations.
- **Rows are grouped** into wells by the record id when the row has one, else
  the name, else the UWI. Two ids with one name are two wells. A well whose
  rows do not all carry the id is refused as a whole, naming the lines.

A **minimal well** is a WITSML `Well` and a `Wellbore` on it, both with the
name the file gives and an inactive status, and a description that says who
made them and why. It has **no** head, no datum, no trajectory and no
position. A markers' measured depth is therefore written with no datum
(`md-datum-unsaid`). When the package holds a RESQML wellbore that has no WITSML
wellbore yet, the made `Wellbore` takes the uuid `witsml-wells` would give it,
and the `Well` above it is this operation's own: a package that later gains
the output of `witsml-wells` can then hold two wells for that wellbore, and the
plan says so.

## What is written

### A horizon and, when asked, its survey

By default **no survey is written**: the horizon's grid carries its own
quadrillage.

```mermaid
graph TD
  crs["frame (LocalEngineeringCompoundCrs)"]
  hf["BoundaryFeature (horizon)"]
  hi["HorizonInterpretation (+ domain)"]
  hg["Grid2dRepresentation\n(Point3dZValueArray:\nPoint3dLatticeArray + z values)"]
  h5[("HDF5 data file")]
  hi --> hf
  hg --> hi
  hg --> crs
  hg --> h5
```

Two options change where the horizon's x and y come from:

```mermaid
graph TD
  existing["Grid2dRepresentation\n(an existing survey grid,\ndesignated as surveyGrid)"]
  survey["SeismicLatticeFeature\n(survey = write)"]
  surveyi["GenericFeatureInterpretation\n(survey = write)"]
  sgrid["Grid2dRepresentation\n(survey = write: survey nodes, x and y)"]
  hg["Grid2dRepresentation\n(horizon: only the z values)"]
  surveyi --> survey
  sgrid --> surveyi
  hg -.borrows x, y.-> existing
  hg -.borrows x, y.-> sgrid
```

- `seismic-horizon` measures the samples: when they lie on one regular lattice,
  the horizon is a grid whose `Point3dZValueArray` states the lattice itself (a
  `Point3dLatticeArray` as `SupportingGeometry`: origin, one direction and
  spacing per axis, inline first, `Count` = nodes - 1) and stores z. No other
  object is written: the survey is somebody else's object, and a survey made
  up here would be a second, false copy of it. A node no sample reached is a
  hole, written as NaN (`holes`). When the samples are **no lattice** (a survey
  that bends, an edited coordinate, a scatter), no grid is written: the
  samples become a `PointSetRepresentation` and the plan says why
  (`not-a-lattice`). A grid would place nodes where the file never said.
- **`surveyGrid`: lay the horizon on a survey that exists.** The input
  designates an object of the package, the survey's `Grid2dRepresentation`
  (its points a `Point3dLatticeArray`, alone or under a `Point3dZValueArray`),
  by its identity. The horizon names it with a
  `Point3dFromRepresentationLatticeArray`, takes its frame, creates nothing, and
  the grid is recorded as an `input` of the Activity (`survey-designated`), its
  frame as `crs`. The grid carries no inline and crossline numbers, so the
  horizon is matched to it by **position**: its first node must fall on a node
  of the grid and its two steps must run along the grid's two axes, a whole
  number of steps at a time, and **every** node of the horizon must lie on the
  grid's node it is laid on, to `positionTolerance`. The grid's nodes are read
  by the same reader as any consumer of the horizon will use, for a designated
  grid and for a survey of the package alike; a `Point3dZValueArray` lends only
  its supporting lattice's x and y (RESQML TRG 2.2 §3.20 p. 44: its z is
  ignored). Refused by name (`surveyGrid`): an object that is not in the
  package or was not read, that is not a `Grid2dRepresentation`, a RESQML 2.0.1
  grid (translate the package first), whose points are not a point lattice or
  not one regular lattice, whose lattice does not put the horizon's nodes where
  the horizon has them, or that is too small for the horizon. A `crs` other
  than the grid's frame is refused on `crs`, and a `sourceEpsg` other than the
  EPSG code of the grid frame's projected system on `sourceEpsg`, each naming
  both systems. Not combined with `survey = write`. Samples that are no lattice
  are written as a point set, laid on no grid, and the plan says so
  (`survey-grid-unused`). On the command line the grid is an object of the
  package given to the slot by name:

  ```sh
  energyml create seismic-horizon --from file=horizon-a.dat \
      --from surveyGrid=model.epc#<grid uuid> --set zUom=ms \
      --into model.epc --out model+horizon.epc
  ```

  **On part of a grid**, the selection (`NodeIndicesOnSupportingRepresentation`,
  an `IntegerLatticeArray`) counts in the grid's own extents: `StartValue` is
  the grid's node of the horizon's first node, `jStart * ni + iStart` with `ni`
  the grid's fastest count, and each `Offset` is the step along one axis of the
  grid. Common TRG 2.3 §6.42 p. 128 linearises the array as
  `startValue + n_i * offset(n) + (n-1)_i * count(n) * offset(n-1) + ...`, the
  counts being those of the index space the start is linearised in, the
  grid's; the reader reads it so (`energyml_geometry::derived`), and a horizon
  laid on part of a grid at a step of 2 reads back node by node.
- **`survey = write`: the survey written, as the operation did by default.**
  The values of `survey` are `none` (the default) and `write`. With `write`,
  `seismic-horizon` writes a `SeismicLatticeFeature` (with the inline and
  crossline numbers), its `GenericFeatureInterpretation` and a survey grid
  (z = 0 in the frame), and lays the horizon on that grid. `surveyTitle` names
  that survey and **has no effect without `survey = write`** (said:
  `survey-title-unused`).
- `seismic-horizons` follows the same rule: by default each horizon carries
  its own quadrillage; `surveyGrid` lays all of them on one existing grid; with
  `survey = write` it writes **one survey per survey named** (`surveyName`, or
  `surveyTitle` for the one survey of the files) and lays every horizon on it.
  The survey grid is the union of the horizons' index boxes. Horizons of one
  survey must agree on what the indices mean (the same x, y to
  `positionTolerance`); otherwise the run is refused, naming both horizons and
  the distance. Two surveys that number their lines alike are two names, never
  merged. A horizon that is no lattice, two domains or units in one run, two
  source systems, or a horizon with no name are refused. A survey name is
  needed only with `survey = write`.
- **With `survey = write`, a survey of the package is reused** when it is
  titled like the survey (taken from `--into`, or the `existing` input) and
  maps the indices as the horizons do: no survey object is written, the
  horizons are laid on its grid and its frame (`survey-reused`,
  `frame-from-survey`). A horizon that runs outside that grid is refused: an
  object of the package is never modified. The `existing` input is read only
  with `survey = write`; to lay a horizon on a survey of the package without
  matching by title, designate its grid with `surveyGrid`.

**What changes for a package already written.** The uuid of a horizon's grid does
not change, but its content does: the same run on a package written before
(with the survey) replaces the grid, which then carries its own lattice, and
the `SeismicLatticeFeature`, its `GenericFeatureInterpretation` and the survey
grid the older run wrote stay in the package, referenced by nothing: they are
orphans, to remove by hand (or by a new version of the package). The Activity of
the new run lists no `survey`, `survey-interpretation` or `survey-grid`
output. A run that wants the previous result exactly asks for `survey = write`.
The inline and crossline numbers lived on the `SeismicLatticeFeature`: without
it, the horizon's grid no longer carries them (the schema's
`SeismicCoordinates`, one value per node, could, and is not written).

### Markers and wells

```mermaid
graph TD
  m["WellboreMarker\n(Md, Tvd, dip, qualifier, extensions)"]
  wb["Wellbore (WITSML 2.1)\nfound, or made minimal"]
  w["Well (WITSML 2.1)\nonly when made"]
  m --> wb
  wb --> w
```

One marker per pick that states a measured depth. Its identity comes from the
wellbore, the surface, the observation number and the depth; a second identical
row is a second marker, counted, never the first one rewritten. No RESQML
`WellboreIntervalSet` is written: its boundaries need a horizon-or-fault kind
the file does not state, and an invented one is worse than none.

### Faults from sticks

```mermaid
graph TD
  bf["BoundaryFeature (fault)"]
  fi["FaultInterpretation (+ domain)"]
  ts["TriangulatedSetRepresentation\n(surface lofted between the sticks)"]
  ps["PolylineSetRepresentation\n(the sticks)"]
  gi["GraphicalInformationSet\n(one constant colour per fault)"]
  fi --> bf
  ts --> fi
  ps --> fi
  gi -.colours.-> bf
  gi -.colours.-> fi
  gi -.colours.-> ts
  gi -.colours.-> ps
```

Sticks run from a flag 1 to the next flag 3; a flag out of order (a 2 outside a
stick, a 1 inside one, a stick left open at the end) is refused with its line.
The sticks of a fault need not be contiguous in the file: they are ordered by
their position on the fault's principal horizontal axis (not a curvilinear
abscissa: a fault that bends back on itself can be ordered wrongly) and each is
turned top to bottom, and both are said. A fault with one stick has no surface:
its feature, interpretation and stick are written. A stick with every point at
one place is set aside. All faults share one frame, created from `sourceEpsg`
or taken from a `crs` of the package.

### Polygons

```mermaid
graph TD
  fi["HorizonInterpretation (+ domain)\nof the package, or made here with its BoundaryFeature"]
  pl["PolylineSetRepresentation\nclosed lines, one patch, role inner ring"]
  fi --- pl
```

One set per polygon type (`polygonType`, `polygonSetDatatype`), under one
interpretation. The ring a polygon repeats at its end is dropped (RESQML does
not repeat the first node); a polygon whose ends do not coincide is still a
ring, closing segment implied. What the file says that no field carries (the
type, the data source, the working datum, the project's sequence numbers, the
fault each polygon is said to belong to) goes into `ExtensionNameValue`s of the
set. The role `inner ring` is a choice: RESQML 2.2 has no role for a fault
polygon, and an exclusive polygon is where the horizon is not defined, so the
role is the closest one; the type is kept so a reader is not bound to it
(TODO(verify): the meaning of `EXCLUSIVE` in the format).

### Picks made by a program: the interpretation sketch

`sketch-commit` takes no export of an interpretation project: it takes a
description a program writes, `"format": "interpretation-sketch"`. The type
`energyml_build::sketch::Sketch` reads and writes it, and its documentation shows
a whole one. It holds what a text export loses:

| In the description | Why |
|---|---|
| `uuid` of the sketch, `key` of each thing picked | the uuids of the objects are derived from them: committing again replaces the same objects |
| `source` of the vertical axis, of the lattice, of the EPSG code: `read`, `declared`, `sampled`, `assumed`, `unknown` | only what was read or declared is written |
| `how`, one letter per pick (`c` clicked, `s` snapped, `i` interpolated, `r` carried, `m` imported, `o` other), and `by` | written as a property on the nodes |
| `roles`: a unit and a side | the titles `<unit> TOP` and `<unit> BOTTOM` |

What is written:

- **per horizon** a `BoundaryFeature`, a `HorizonInterpretation` with its
  domain, and a `Grid2dRepresentation` that carries its own quadrillage: the
  least part of the lattice of the survey that holds every pick. A node nobody
  picked is NaN. A limit picked once for two units is **two** horizons of the
  same geometry;
- **the numbers of its lines**, as extensions of the grid (`inlineFirst`,
  `inlineStep`, `crosslineFirst`, `crosslineStep`) and parameters of the
  activity. No survey is invented; `surveyGrid` lays the horizons on the grid
  of a survey the package holds;
- **per fault** a feature, a `FaultInterpretation` and its sticks, one polyline
  each, top to bottom and ordered along the fault: what the `lines` of
  `fault-from-sticks` take to make the surface;
- **per representation** a `DiscreteProperty` that says how each pick was made
  and by whom, read in the table `Pick provenance`; 0 is a node without a pick.

An inline and a crossline share a trace. Two values on it further apart than
`crossingTolerance` (0 unless told) are refused with their sections; closer, the
pick placed by hand is kept over the one interpolated, and the plan counts them.

Committing the same sketch again replaces what was written, and keeps what was
added to the interpretations since. `asNew=<word>` writes other representations
beside, titled with the word. The path of an array carries a digest of its
content, so no array is ever written over another one: those of the former run
stay in the data file, where nothing names them any more
([ADR 0061](adr/0061-an-interpretation-sketch-written-as-objects.md)).

### What is never assumed

The domain (time or depth), the unit of z, and the projected system are asked
for (`domain`, `zUom`, `sourceEpsg` or `crs`) unless the file states them; the
caller's word wins and the plan says when it differs. An EPSG code read from a
system name is only **proposed**. The unit of x and y must be metres for faults.
A lattice is never reprojected: a frame created for it is the lattice's own
system.

## Notes and refusals

A run says what it did in notes (`--plan` shows them, and Python returns them
as `quote["notes"]`, a list of `{key, detail}`). A refusal names the slot it is
about.

| Key | Operation | Meaning |
|---|---|---|
| `preamble-set-aside` | seismic | a stray line stood before the comment block and was set aside |
| `records-set-aside` | `seismic-horizon` | the export holds other horizons, not written by this run |
| `record-repeated` | seismic | a horizon read twice, row for row the same, is written once |
| `survey-title-derived` | `seismic-horizon` | with `survey = write`: no survey name was given or stated, so the survey takes the horizon's title |
| `survey-title-unused` | seismic | `surveyTitle` was given without `survey = write`: it has no effect |
| `survey-designated` | seismic | the horizon is laid on the grid the caller designated (`surveyGrid`); nothing of a survey is written |
| `survey-grid-unused` | `seismic-horizon` | `surveyGrid` was given but the samples are no lattice: no grid is laid on |
| `survey-reused` | seismic | a survey of the package was reused; no survey object is written |
| `frame-from-survey` | seismic | the horizon takes the frame of the reused survey or of the designated grid; a `sourceEpsg` given agrees with it, or could not be compared, and creates nothing |
| `holes` | seismic | nodes with no height are written as NaN |
| `not-a-lattice` | `seismic-horizon` | the samples are no lattice and are written as a point set |
| `lattice-not-orthogonal` | seismic | the axes are not orthogonal, so `AllDimensionsAreOrthogonal` is not written |
| `domain-overridden`, `z-unit-overridden` | seismic, faults | the caller's `domain` or `zUom` differs from the file and wins |
| `frame-axis-unchecked` | seismic, faults | the vertical axis of the named frame could not be read; the frame is taken on its word |
| `dialect-sniffed` | seismic, `well-markers` | the template did not say how the table is read; separator and decimal were recognised from the first row |
| `well-found` | `well-markers` | wells found in the package, with the wellbore used |
| `well-created` | `well-markers` | wells not found and made minimal |
| `well-id-not-in-package` | `well-markers` | a record id names no wellbore of the package, so the well is looked up by name |
| `columns-set-aside` | `well-markers`, `fault-sticks` | columns no role claims, left out and listed |
| `optional-role-absent` | `well-markers` | the template declares no column for these optional roles |
| `value-absent` | `well-markers` | how many picks state no value for a role |
| `qualified` | `well-markers` | picks with a qualifier, kept as markers, by code |
| `tvdss-sign-unsaid` | `well-markers` | the subsea depth is kept as written, its sign not interpreted |
| `dip-reference-unsaid` | `well-markers` | the dip azimuth has no reference north, the file does not say |
| `md-datum-unsaid` | `well-markers` | the measured depth has no datum |
| `marker-kind-unsaid` | `well-markers` | `WellboreMarkerKind` is left out |
| `interval-set-not-written` | `well-markers` | no RESQML interval set is written, and why |
| `template` | `well-markers` | a remark about the template itself (for example a unit on a text column) |
| `stick-degenerate` | `fault-sticks` | sticks with every point at one place, set aside |
| `fault-remarks`, `fault-markers` | `fault-sticks` | remark and marker values kept as written in a note |
| `sticks-reordered`, `sticks-turned` | `fault-sticks` | sticks were ordered along the fault, or turned top to bottom |
| `colour-varies`, `no-colour` | `fault-sticks` | the first colour read is kept; or a fault has none, so none is written |
| `single-stick`, `single-stick-faults` | `fault-sticks` | a fault with one stick has no surface |
| `fault-not-written` | `fault-sticks` | a fault left with no stick once the degenerate ones are set aside |
| `ring-not-repeated` | `fault-polygons` | polygons that do not repeat their first point are closed all the same |
| `epsg-differs`, `source-system-differs` | `fault-polygons` | the given EPSG code differs from the export's; or the data was picked in another system than the export's |
| `not-stated` | `fault-polygons` | `UNKNOWN` values were not written |
| `sets` | `fault-polygons` | one set per type of polygon |
| `line-role` | `fault-polygons` | the role `inner ring` was chosen, and why |
| `limit-written-twice` | `sketch-commit` | one limit picked for two units is written as two horizons |
| `crossings-reconciled` | `sketch-commit` | traces picked on two sections with two values, within `crossingTolerance` |
| `one-section` | `sketch-commit` | a horizon picked on one section has the line beside it in its grid, without a value |
| `interpretation-taken` | `sketch-commit` | the horizon represents an interpretation of the package titled `<unit> TOP` or `<unit> BOTTOM` |

`fault-sticks` also relays, per fault, the notes of the `fault-from-sticks`
writer it calls: `stick-order` (a stick does not advance along the strike from
the one before; the order is kept, check it), `single-stick` (one stick: no
surface), `orientation-not-measured`, `no-throw` and `not-dated` (what the file
does not say about the fault).

## Examples

Command line. A slot is given with `--from <slot>=<file>`, the column template
included (`--from template=<file>`); a list slot takes the flag once per file:

```sh
# what would be written, from a horizon export; nothing is written
energyml create seismic-horizon --from file=horizon-a.dat \
    --set sourceEpsg=23031 --set zUom=ms --set record=TOP-A --plan

# the horizon export, into a new package
energyml create seismic-horizon --from file=horizon-a.dat \
    --set sourceEpsg=23031 --set zUom=ms --set record=TOP-A --out horizon.epc

# several exports at once (add `--set survey=write` for one survey per survey)
energyml create seismic-horizons --from files=top-a.dat --from files=top-b.dat \
    --set sourceEpsg=23031 --set zUom=ms --out horizons.epc

# picks into a package that holds the wells; the one exception given by name
energyml create well-markers --from table=picks.txt --from template=picks-template.json \
    --into model.epc --set wells="WELL-A=<wellbore uuid>" --out model+picks.epc

# fault sticks, with the layout of the export
energyml create fault-sticks --from file=sticks.txt \
    --set columns="x=3-12;y=14-24;z=26-36;colour=37-47;flag=49;name=51-70" \
    --set sourceEpsg=23031 --set domain=time --set zUom=ms --out faults.epc

# fault polygons
energyml create fault-polygons --from file=polygons.txt \
    --set sourceEpsg=23031 --out polygons.epc

# the picks of a program, into the package they belong to; again after more picking
energyml create sketch-commit --from sketch=picks.json \
    --into model.epc --set crossingTolerance=4 --out model+picks.epc
```

`energyml create <operation> --list` shows every slot, choice and default of an
operation.

Python, through the one door described in [Python](python.md):

```python
from energyml.rust.operations import create, plan

inputs = [
    {"slot": "table", "path": "picks.txt"},
    {"slot": "template", "path": "picks-template.json"},   # the template is a slot
]
# the wellbores to recognise are those of the package given as `into`
quote = plan("well-markers", inputs, {"wells": "WELL-A=<wellbore uuid>"}, into="model.epc")
quote["notes"]       # well-found, well-created, columns-set-aside, ...
quote["refusals"]    # the line and the role, when the file is refused

made = create("well-markers", inputs, {"wells": "WELL-A=<wellbore uuid>"},
              into="model.epc", out="model+picks.epc")
made["manifest"]     # what each role wrote, with full URIs
```

See also: [House rules](house-rules.md) for the decisions this library makes
where a format is silent, and [ADR 0005](adr/0005-refuse-rather-than-draw.md)
for the principle behind the refusals.
