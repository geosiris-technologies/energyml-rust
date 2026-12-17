//! The parts an index range covers: the selection of the `ByRange` messages of
//! ETP 1.2 (`GetPartsByRange`, `DeletePartsByRange` through `ReplacePartsByRange`),
//! as a pure function.
//!
//! ETP 1.2 specification, section 11.2.2.1.2 (pp. 242-243), with `startIndex`
//! and `endIndex` the request interval and `mdTop` and `mdBase` the part:
//!
//! - *"Operations/checks are inclusive of the startIndex and endIndex
//!   parameters ( >=, <=)"*;
//! - `includeOverlappingIntervals` true (the default): a part is selected when
//!   `(mdTop >= startIndex && mdTop <= endIndex) || (mdBase >= startIndex &&
//!   mdBase <= endIndex) || (mdTop <= startIndex && mdBase >= endIndex)`;
//! - false: only when `mdTop >= startIndex && mdTop <= endIndex && mdBase >=
//!   startIndex && mdBase <= endIndex`.
//!
//! A point part is a part whose `mdTop` and `mdBase` are its one depth, so both
//! rules select it exactly when its depth is within the range.
//!
//! The unit and datum of the request (`IndexInterval.uom` and `depthDatum`) must
//! agree with the object's index metadata (section 11.2.2, row 13, p. 241):
//! that check belongs to the caller, which holds both; these functions compare
//! numbers already in one unit and on one datum.

use super::index::PartIndex;
use super::{GrowingError, Result};

/// A request interval, both bounds included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MdRange {
    start: f64,
    end: f64,
}

impl MdRange {
    /// The range from `start` to `end`. Refused unless both are finite numbers
    /// and `start` does not exceed `end`.
    pub fn new(start: f64, end: f64) -> Result<Self> {
        if start.is_finite() && end.is_finite() && start <= end {
            Ok(MdRange { start, end })
        } else {
            Err(GrowingError::InvalidRange { start, end })
        }
    }

    /// `startIndex`.
    pub fn start(&self) -> f64 {
        self.start
    }

    /// `endIndex`.
    pub fn end(&self) -> f64 {
        self.end
    }

    fn contains(&self, value: f64) -> bool {
        value >= self.start && value <= self.end
    }
}

/// Whether a `ByRange` request over `range` covers a part at `index`.
pub fn selects(index: &PartIndex, range: &MdRange, include_overlapping_intervals: bool) -> bool {
    let (top, base) = index.bounds();
    if include_overlapping_intervals {
        range.contains(top) || range.contains(base) || (top <= range.start && base >= range.end)
    } else {
        range.contains(top) && range.contains(base)
    }
}

/// The parts a `ByRange` request over `range` covers, in the order given.
///
/// `index_of` says where each part sits: a [`Part`](super::Part)'s
/// `index`, or an index a store kept beside the part.
pub fn select_by_range<'a, P>(
    parts: &'a [P],
    index_of: impl Fn(&P) -> &PartIndex,
    range: &MdRange,
    include_overlapping_intervals: bool,
) -> Vec<&'a P> {
    parts
        .iter()
        .filter(|&part| selects(index_of(part), range, include_overlapping_intervals))
        .collect()
}
