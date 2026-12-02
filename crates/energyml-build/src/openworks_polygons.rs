//! Reading an OpenWorks `MappingPolygon` export - a format, not a vocabulary.
//!
//! The sibling of [`crate::openworks`] for the polygon exports an
//! interpretation project writes. Like that one it **describes itself**, but in
//! another dialect: the header is a block of `!` lines, and it declares each
//! item by the line and the characters it occupies:
//!
//! ```text
//! !   > Section name:MappingPolygon
//! !     Marker:
//! !       value:Mapping Polygon
//! !         Location: line number: 6, start column: 1, end column: 15
//! !     Item:numPoints                  location: line number: 7, start column: 26, end column: 36
//! !     Item:xCoord                     location: line number: 8, start column: 1, end column: 20
//! ```
//!
//! What a polygon means (a fault, an exclusion) is the caller's; this module
//! returns what the file says and knows nothing of EnergyML.
//!
//! # What the header is read for
//!
//! - the **sections**, their marker (the text that opens a record) and the
//!   place of every item - the cells are cut where the header says, never at a
//!   count of columns written here;
//! - the **units** the export states (`default seismic time unit: ms`), its
//!   **cartographic system** (name, EPSG code, coordinate units), which the
//!   caller needs to place the points;
//! - nothing else: the rest of the header (the datum shift, the creation
//!   date) is commentary.
//!
//! # What a record is
//!
//! A file holds one **set** record - its marker line and the lines of its
//! single values (names, bounds, a remark) - then **polygon** records. A
//! polygon record is its marker line, the lines of its single values (the
//! fault, the number of points, the type), then its points, one per line, up to
//! the next marker or the end of the file.
//!
//! The line numbers the header gives are **relative**: in the exports this was
//! written against, the set occupies lines 1 to 4 and the first polygon is
//! declared at line 6, though it follows the set directly. What is used is the
//! distance from a section's marker to each of its items, and a blank line is
//! skipped **between** records but never inside the lines of a record's single
//! values, where it is a value (an empty remark). TODO(verify): what declared
//! line 5 is in the format definition (`.afm.xml`); no document of the format
//! was available.
//!
//! # What is refused, with its line
//!
//! A header that declares no polygon section; a marker that is not where the
//! header says; a coordinate that is not a number; a point count that is not
//! the one the polygon declares (`numPoints`, checked against the points
//! **read**); a second polygon set in one file; a value equal to the declared
//! no-data value. Each names the file line: a count that does not add up would
//! shift every following polygon.

use crate::mesh::Refused;

/// The section that holds the set of polygons.
pub const SET_SECTION: &str = "MappingPolySet";
/// The section that holds one polygon.
pub const POLYGON_SECTION: &str = "MappingPolygon";

/// Where an item or a marker sits: a line of its record, and its characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// The line number the header declares.
    pub line: usize,
    /// The first character, counted from 1.
    pub start: usize,
    /// The last character, counted from 1, included.
    pub end: usize,
}

/// One section of the export's format definition.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Section {
    /// `MappingPolySet`, `MappingPolygon`.
    pub name: String,
    /// The text that opens a record of it, and where.
    pub marker: Option<(String, Place)>,
    /// Every item, in the order declared.
    pub items: Vec<(String, Place)>,
}

impl Section {
    /// The place of an item, by name.
    pub fn item(&self, name: &str) -> Option<Place> {
        self.items
            .iter()
            .find(|(item, _)| item.eq_ignore_ascii_case(name))
            .map(|(_, place)| *place)
    }
}

/// What the `!` block says of the export.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Header {
    /// `Export measurement system:`, as written.
    pub measurement_system: Option<String>,
    /// The `default <what> unit:` lines, `what` lower case (`seismic time`) and
    /// the unit as written (`ms`).
    pub units: Vec<(String, String)>,
    /// The name of the export's cartographic system.
    pub system_name: Option<String>,
    /// Its EPSG code, when the header states one.
    pub system_epsg: Option<i64>,
    /// Its coordinate units, as written (`meters`).
    pub system_units: Option<String>,
    /// The name of the system the data was **picked** in.
    pub source_system_name: Option<String>,
    /// Its EPSG code, when the header states one.
    pub source_system_epsg: Option<i64>,
    /// The sections of the format definition.
    pub sections: Vec<Section>,
}

impl Header {
    /// A section, by name.
    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// A default unit, by what it counts (`seismic time`, `depth measure`).
    pub fn unit_of(&self, what: &str) -> Option<&str> {
        self.units
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(what))
            .map(|(_, unit)| unit.as_str())
    }
}

/// The values of the set record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PolySet {
    /// The surface the polygons belong to; `UNKNOWN` when the project does not say.
    pub surface_name: String,
    /// The name of the set of polygons.
    pub polygon_set_name: String,
    /// Where the polygons come from, as written.
    pub data_source: String,
    /// The working datum, as written.
    pub working_datum: String,
    /// `TIME` or `DEPTH`, as written.
    pub depth_domain: String,
    /// The remark, possibly empty.
    pub remark: String,
    /// The bounds the set declares: x min, x max, y min, y max.
    pub bounds: Option<[f64; 4]>,
}

/// One polygon.
#[derive(Debug, Clone, PartialEq)]
pub struct Polygon {
    /// The line of its marker, for a message.
    pub line: usize,
    /// The fault it is said to belong to; `UNKNOWN` when the project does not say.
    pub fault: String,
    /// Its sequence number in the project, as written.
    pub sequence: String,
    /// Its working datum, as written.
    pub working_datum: String,
    /// `TIME` or `DEPTH`, as written.
    pub depth_domain: String,
    /// The number of points it declares - checked against the points read.
    pub declared_points: usize,
    /// The value that stands for no value, when it states one.
    pub no_data: Option<f64>,
    /// `EXCLUSIVE`, `INCLUSIVE`... as written.
    pub polygon_type: String,
    /// What the polygons are of (`FAULT`), as written.
    pub set_datatype: String,
    /// The points, `[x, y, z]`, in file order. A closed polygon repeats its
    /// first point as its last.
    pub points: Vec<[f64; 3]>,
    /// The file line of each point.
    pub lines: Vec<usize>,
}

/// An export read.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    /// The `!` block.
    pub header: Header,
    /// The set record.
    pub set: PolySet,
    /// The polygons, in file order.
    pub polygons: Vec<Polygon>,
}

/// Whether this text declares itself a `MappingPolygon` export: a leading `!`
/// block that defines both sections.
///
/// Read from the bytes on purpose: `.dat` is an extension many formats share,
/// and the header is the export **stating** what it is.
pub fn recognises(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}');
    let mut set = false;
    let mut polygon = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(said) = line.strip_prefix('!') else {
            break;
        };
        let said = said.trim().trim_start_matches('>').trim();
        if let Some(name) = said.strip_prefix("Section name:") {
            let name = name.trim();
            set |= name.eq_ignore_ascii_case(SET_SECTION);
            polygon |= name.eq_ignore_ascii_case(POLYGON_SECTION);
        }
    }
    set && polygon
}

/// The characters `start..=end` of a line, trimmed - empty when the line stops
/// before them.
fn cell(line: &str, place: Place) -> String {
    line.chars()
        .skip(place.start.saturating_sub(1))
        .take((place.end + 1).saturating_sub(place.start))
        .collect::<String>()
        .trim()
        .to_string()
}

/// The places the header declares on the `offset`-th line of a record of
/// `section` (0 is its marker line, which the marker itself occupies).
fn places_on(header: &Header, section: &str, marker: &Place, offset: usize) -> Vec<Place> {
    let mut places: Vec<Place> = header
        .section(section)
        .into_iter()
        .flat_map(|s| s.items.iter())
        .filter(|(_, place)| place.line >= marker.line && place.line - marker.line == offset)
        .map(|(_, place)| *place)
        .collect();
    if offset == 0 {
        places.push(*marker);
    }
    places
}

/// Refuse a line that holds text no declared place covers: a value outside the
/// places the header declares would be lost without a word.
fn covered(name: &str, line: &str, at: usize, places: &[Place], what: &str) -> Result<(), Refused> {
    for (rank, c) in line.chars().enumerate() {
        let column = rank + 1;
        if !c.is_whitespace() && !places.iter().any(|p| p.start <= column && column <= p.end) {
            return Err(Refused::flat(format!(
                "{name}: line {at}, column {column}: text at column {column} lies outside every column the header declares for this line of a {what} - a value there would be lost"
            )));
        }
    }
    Ok(())
}

/// The digits that follow `key` in `said`.
fn number_after(said: &str, key: &str) -> Option<usize> {
    let at = said.find(key)?;
    let digits: String = said[at + key.len()..]
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse::<usize>().ok()
}

/// The `line number`, `start column` and `end column` a declaration states.
fn place_in(said: &str) -> Option<Place> {
    let place = Place {
        line: number_after(said, "line number:")?,
        start: number_after(said, "start column:")?,
        end: number_after(said, "end column:")?,
    };
    (place.line >= 1 && place.start >= 1 && place.end >= place.start).then_some(place)
}

/// The text after the first `:`, trimmed.
fn after_colon(said: &str) -> Option<&str> {
    said.split_once(':').map(|(_, rest)| rest.trim())
}

/// A code of digits, or nothing.
fn code_of(text: &str) -> Option<i64> {
    let digits: String = text.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().ok().filter(|code| *code > 0)
}

/// Which cartographic block a `name` / `epsg code` line belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    None,
    Export,
    Source,
}

/// Read the `!` block. Returns the header and the rank of the first line that
/// is not part of it.
fn read_header(name: &str, lines: &[&str]) -> Result<(Header, usize), Refused> {
    let mut header = Header::default();
    let mut block = Block::None;
    // The blocks whose `epsg code` line was met.
    let mut epsg_seen: Vec<Block> = Vec::new();
    let mut name_seen: Vec<Block> = Vec::new();
    let mut in_format = false;
    let mut expecting_marker = false;
    let mut marker_value: Option<String> = None;
    let mut end = lines.len();
    let mut seen_any = false;
    for (rank, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some(said) = line.strip_prefix('!') else {
            end = rank;
            break;
        };
        seen_any = true;
        let said = said.trim();
        if let Some(rest) = said.strip_prefix("Export measurement system:") {
            header.measurement_system = Some(rest.trim().to_string());
            block = Block::None;
        } else if said.starts_with("Export cartographic reference system") {
            block = Block::Export;
        } else if said.starts_with("Source cartographic reference system") {
            block = Block::Source;
        } else if said.starts_with("Export Format Definition") {
            block = Block::None;
            in_format = true;
        } else if !in_format {
            if let Some(rest) = said.strip_prefix("default ")
                && let Some((what, unit)) = rest.split_once(" unit:")
            {
                header
                    .units
                    .push((what.trim().to_ascii_lowercase(), unit.trim().to_string()));
            } else {
                // The first `name`, `epsg code` and `coordinate units` after a
                // block's title are the system's own: the datum's come later,
                // under the same words.
                let (name_slot, epsg_slot) = match block {
                    Block::Export => (&mut header.system_name, &mut header.system_epsg),
                    Block::Source => (&mut header.source_system_name, &mut header.source_system_epsg),
                    Block::None => continue,
                };
                if said.starts_with("name") {
                    // As for the code: the first `name` of the block is the
                    // system's, even empty; the next one is its datum's.
                    if !name_seen.contains(&block) {
                        name_seen.push(block);
                        *name_slot = after_colon(said).filter(|v| !v.is_empty()).map(str::to_string);
                    }
                } else if said.starts_with("epsg code") {
                    // The first line decides, empty or not: an empty one is a
                    // system with no code, and the next `epsg code` of the
                    // block is the datum's or the ellipsoid's.
                    if !epsg_seen.contains(&block) {
                        epsg_seen.push(block);
                        *epsg_slot = after_colon(said).and_then(code_of);
                    }
                } else if said.starts_with("coordinate units")
                    && block == Block::Export
                    && header.system_units.is_none()
                {
                    header.system_units = after_colon(said).map(str::to_string);
                }
            }
        } else {
            let said = said.trim_start_matches('>').trim();
            if let Some(name) = said.strip_prefix("Section name:") {
                header.sections.push(Section {
                    name: name.trim().to_string(),
                    ..Section::default()
                });
                expecting_marker = false;
                marker_value = None;
            } else if said.starts_with("Marker:") {
                expecting_marker = true;
                marker_value = None;
            } else if let Some(value) = said.strip_prefix("value:") {
                if expecting_marker {
                    marker_value = Some(value.trim().to_string());
                }
            } else if said.starts_with("Location:") {
                if expecting_marker
                    && let (Some(value), Some(place), Some(section)) =
                        (marker_value.take(), place_in(said), header.sections.last_mut())
                {
                    section.marker = Some((value, place));
                }
                expecting_marker = false;
            } else if let Some(item) = said.strip_prefix("Item:") {
                let item = item.trim();
                let (item_name, rest) = match item.find(char::is_whitespace) {
                    Some(cut) => (&item[..cut], &item[cut..]),
                    None => (item, ""),
                };
                let Some(section) = header.sections.last_mut() else {
                    return Err(Refused::flat(format!(
                        "{name}: line {} declares the item `{item_name}` before any section",
                        rank + 1
                    )));
                };
                let Some(place) = place_in(rest) else {
                    return Err(Refused::flat(format!(
                        "{name}: line {} declares the item `{item_name}` without a readable location (line number, start column, end column)",
                        rank + 1
                    )));
                };
                section.items.push((item_name.to_string(), place));
            }
        }
    }
    if !seen_any {
        return Err(Refused::flat(format!(
            "{name}: no `!` header block at the top, so nothing says where the fields of the export are"
        )));
    }
    Ok((header, end))
}

/// A section's marker, or the refusal that says the header does not give one.
fn marker_of<'a>(name: &str, header: &'a Header, section: &str) -> Result<&'a (String, Place), Refused> {
    let found = header.section(section).ok_or_else(|| {
        Refused::flat(format!(
            "{name}: the header defines no `{section}` section: this is not a polygon export, or its header was cut"
        ))
    })?;
    found.marker.as_ref().ok_or_else(|| {
        Refused::flat(format!(
            "{name}: the `{section}` section declares no marker: nothing says where a record of it begins"
        ))
    })
}

/// An item's place, or the refusal that says the header does not declare it.
fn place_of(
    name: &str,
    header: &Header,
    section: &str,
    item: &str,
    required: bool,
) -> Result<Option<Place>, Refused> {
    let found = header.section(section).and_then(|s| s.item(item));
    if found.is_none() && required {
        return Err(Refused::flat(format!(
            "{name}: the `{section}` section declares no item `{item}`: without it the file cannot be read"
        )));
    }
    Ok(found)
}

/// How many lines a record's single values take: from its marker line to the
/// last line a given item sits on. Each item's offset is its declared line
/// minus the marker's.
fn head_lines(
    name: &str,
    header: &Header,
    section: &str,
    marker: &Place,
    except: &[&str],
) -> Result<usize, Refused> {
    let found = header.section(section);
    let last = found
        .into_iter()
        .flat_map(|s| s.items.iter())
        .filter(|(item, _)| !except.iter().any(|e| e.eq_ignore_ascii_case(item)))
        .map(|(_, place)| place.line)
        .chain(std::iter::once(marker.line))
        .max()
        .unwrap_or(marker.line);
    for (item, place) in found.into_iter().flat_map(|s| s.items.iter()) {
        if place.line < marker.line {
            return Err(Refused::flat(format!(
                "{name}: the item `{item}` of `{section}` is declared at line {}, above the marker (line {}): the header does not describe a record this reading can follow",
                place.line, marker.line
            )));
        }
    }
    Ok(last - marker.line + 1)
}

/// Whether a line opens a record: its marker text, at the characters the header
/// declares.
fn matches_marker(line: &str, text: &str, place: &Place) -> bool {
    cell(line, *place) == text
}

/// How many lines [`head`] looks at: the header is a hundred and some lines, and
/// a form that proposes values must not read a whole export to do it.
const HEAD_LINES: usize = 2000;

/// What the header and the set record give, before any polygon.
struct Head {
    header: Header,
    set: PolySet,
    /// The rank of the line after the set record.
    at: usize,
    set_marker_text: String,
    set_marker: Place,
    poly_marker_text: String,
    poly_marker: Place,
    poly_len: usize,
    x_place: Place,
    y_place: Place,
    z_place: Place,
    num_points: Place,
}

/// The header and the set record of an export, without reading its polygons -
/// what a proposal needs (a name, a system, a domain).
pub fn head(name: &str, text: &str) -> Result<(Header, PolySet), Refused> {
    let text = text.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = text
        .lines()
        .take(HEAD_LINES)
        .map(|l| l.trim_end_matches('\r'))
        .collect();
    parse_head(name, &lines).map(|head| (head.header, head.set))
}

/// The header, the places it declares, and the set record.
fn parse_head(name: &str, lines: &[&str]) -> Result<Head, Refused> {
    let (header, mut at) = read_header(name, lines)?;

    let (set_marker_text, set_marker) = marker_of(name, &header, SET_SECTION)?.clone();
    let (poly_marker_text, poly_marker) = marker_of(name, &header, POLYGON_SECTION)?.clone();
    let set_len = head_lines(name, &header, SET_SECTION, &set_marker, &[])?;
    let coordinates = ["xCoord", "yCoord", "zValue"];
    let poly_len = head_lines(name, &header, POLYGON_SECTION, &poly_marker, &coordinates)?;

    let x_place = place_of(name, &header, POLYGON_SECTION, "xCoord", true)?.unwrap_or(poly_marker);
    let y_place = place_of(name, &header, POLYGON_SECTION, "yCoord", true)?.unwrap_or(poly_marker);
    let z_place = place_of(name, &header, POLYGON_SECTION, "zValue", true)?.unwrap_or(poly_marker);
    if x_place.line != y_place.line || x_place.line != z_place.line {
        return Err(Refused::flat(format!(
            "{name}: `xCoord`, `yCoord` and `zValue` are declared on lines {}, {} and {}: a point is one line",
            x_place.line, y_place.line, z_place.line
        )));
    }
    let points_line = x_place.line;
    if points_line < poly_marker.line + poly_len {
        return Err(Refused::flat(format!(
            "{name}: the points are declared at line {points_line}, not after the other items of `{POLYGON_SECTION}` (up to line {}): the header does not describe a record this reading can follow",
            poly_marker.line + poly_len - 1
        )));
    }
    let num_points = place_of(name, &header, POLYGON_SECTION, "numPoints", true)?.unwrap_or(poly_marker);

    // -- the set record ----------------------------------------------------------
    while at < lines.len() && lines[at].trim().is_empty() {
        at += 1;
    }
    if at >= lines.len() {
        return Err(Refused::flat(format!(
            "{name}: the header is followed by no data: no set record"
        )));
    }
    if !matches_marker(lines[at], &set_marker_text, &set_marker) {
        return Err(Refused::flat(format!(
            "{name}: line {} should open the set record with `{set_marker_text}` (characters {}-{}, as the header declares) and holds `{}`",
            at + 1,
            set_marker.start,
            set_marker.end,
            cell(lines[at], set_marker)
        )));
    }
    if at + set_len > lines.len() {
        return Err(Refused::flat(format!(
            "{name}: the file ends inside the set record that begins at line {}: its {set_len} line(s) are not all there",
            at + 1
        )));
    }
    let set_lines = &lines[at..at + set_len];
    for (k, text) in set_lines.iter().enumerate() {
        let places = places_on(&header, SET_SECTION, &set_marker, k);
        covered(name, text, at + 1 + k, &places, "set record")?;
    }
    let set_value = |item: &str| -> Result<String, Refused> {
        Ok(place_of(name, &header, SET_SECTION, item, false)?
            .map(|place| cell(set_lines[place.line - set_marker.line], place))
            .unwrap_or_default())
    };
    let mut set = PolySet {
        surface_name: set_value("surfaceName")?,
        polygon_set_name: set_value("polygonSetName")?,
        data_source: set_value("dataSource")?,
        working_datum: set_value("workingDatum")?,
        depth_domain: set_value("depthDomain")?,
        remark: set_value("remark")?,
        bounds: None,
    };
    let bounds: Vec<Option<f64>> = ["minX", "maxX", "minY", "maxY"]
        .iter()
        .map(|item| set_value(item).ok().and_then(|text| text.parse::<f64>().ok()))
        .collect();
    if let [Some(a), Some(b), Some(c), Some(d)] = bounds.as_slice() {
        set.bounds = Some([*a, *b, *c, *d]);
    }
    at += set_len;
    Ok(Head {
        header,
        set,
        at,
        set_marker_text,
        set_marker,
        poly_marker_text,
        poly_marker,
        poly_len,
        x_place,
        y_place,
        z_place,
        num_points,
    })
}

/// Read an export.
pub fn read(name: &str, text: &str) -> Result<Export, Refused> {
    let text = text.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    let Head {
        header,
        set,
        mut at,
        set_marker_text,
        set_marker,
        poly_marker_text,
        poly_marker,
        poly_len,
        x_place,
        y_place,
        z_place,
        num_points,
    } = parse_head(name, &lines)?;

    // -- the polygons ----------------------------------------------------------------
    let mut polygons: Vec<Polygon> = Vec::new();
    loop {
        while at < lines.len() && lines[at].trim().is_empty() {
            at += 1;
        }
        if at >= lines.len() {
            break;
        }
        if !matches_marker(lines[at], &poly_marker_text, &poly_marker) {
            let found = cell(lines[at], poly_marker);
            let hint = if matches_marker(lines[at], &set_marker_text, &set_marker) {
                " - a second polygon set begins here, and one set is read per file"
            } else {
                ""
            };
            return Err(Refused::flat(format!(
                "{name}: line {} should open a polygon with `{poly_marker_text}` (characters {}-{}, as the header declares) and holds `{found}`{hint}",
                at + 1,
                poly_marker.start,
                poly_marker.end
            )));
        }
        let first = at + 1;
        if at + poly_len > lines.len() {
            return Err(Refused::flat(format!(
                "{name}: the file ends inside the polygon that begins at line {first}: its {poly_len} line(s) of values are not all there"
            )));
        }
        let top = &lines[at..at + poly_len];
        for (k, text) in top.iter().enumerate() {
            let places = places_on(&header, POLYGON_SECTION, &poly_marker, k);
            covered(name, text, at + 1 + k, &places, "polygon record")?;
        }
        let value = |item: &str| -> Result<String, Refused> {
            Ok(place_of(name, &header, POLYGON_SECTION, item, false)?
                .map(|place| cell(top[place.line - poly_marker.line], place))
                .unwrap_or_default())
        };
        let declared_text = cell(top[num_points.line - poly_marker.line], num_points);
        let declared = declared_text.parse::<usize>().map_err(|_| {
            Refused::flat(format!(
                "{name}: line {}: the number of points `{declared_text}` of the polygon that begins at line {first} is not a whole number",
                at + 1 + (num_points.line - poly_marker.line)
            ))
        })?;
        let no_data_text = value("noDataValue")?;
        let no_data = if no_data_text.is_empty() {
            None
        } else {
            Some(no_data_text.parse::<f64>().map_err(|_| {
                Refused::flat(format!(
                    "{name}: the polygon that begins at line {first} states the no-data value `{no_data_text}`, which is not a number"
                ))
            })?)
        };
        let mut polygon = Polygon {
            line: first,
            fault: value("fault")?,
            sequence: value("polySeqNo")?,
            working_datum: value("workingDatum")?,
            depth_domain: value("depthDomain")?,
            declared_points: declared,
            no_data,
            polygon_type: value("polygonType")?,
            set_datatype: value("polygonSetDatatype")?,
            points: Vec::new(),
            lines: Vec::new(),
        };
        at += poly_len;
        while at < lines.len() {
            let line = lines[at];
            if line.trim().is_empty() {
                at += 1;
                continue;
            }
            if matches_marker(line, &poly_marker_text, &poly_marker) {
                break;
            }
            if matches_marker(line, &set_marker_text, &set_marker) {
                return Err(Refused::flat(format!(
                    "{name}: line {} opens a second polygon set: one set is read per file",
                    at + 1
                )));
            }
            covered(name, line, at + 1, &[x_place, y_place, z_place], "point")?;
            let mut point = [0.0f64; 3];
            for (slot, (place, what)) in
                point
                    .iter_mut()
                    .zip([(x_place, "x"), (y_place, "y"), (z_place, "z")])
            {
                let text = cell(line, place);
                *slot = text.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| {
                    Refused::flat(format!(
                        "{name}: line {}, characters {}-{}: `{text}` ({what}) is not a number - the polygon that begins at line {first} declares {declared} point(s)",
                        at + 1,
                        place.start,
                        place.end
                    ))
                })?;
            }
            if let Some(nd) = polygon.no_data
                && let Some(which) = point.iter().position(|v| *v == nd)
            {
                let axis = ["x", "y", "z"][which];
                return Err(Refused::flat(format!(
                    "{name}: line {}: {axis} equals the no-data value {nd} the polygon states: a point with a missing coordinate has no place in a polygon",
                    at + 1
                )));
            }
            polygon.points.push(point);
            polygon.lines.push(at + 1);
            at += 1;
        }
        if polygon.points.len() != declared {
            return Err(Refused::flat(format!(
                "{name}: the polygon that begins at line {first} declares {declared} point(s) and {} are read before {} - a count that does not add up would shift every polygon after it",
                polygon.points.len(),
                if at < lines.len() {
                    format!("the next marker at line {}", at + 1)
                } else {
                    "the end of the file".to_string()
                }
            )));
        }
        polygons.push(polygon);
    }
    Ok(Export {
        header,
        set,
        polygons,
    })
}
