//! **A seismic lattice from picked samples** - whether samples numbered by
//! inline and crossline lie on one regular lattice, and if they do, which one.
//!
//! An interpretation system exports a horizon as rows of `inline, crossline,
//! x, y, z`. When the horizon was picked on a 3D survey, `x, y` are a function
//! of the two indices - an origin and one displacement per index step - and
//! the export only repeats, rounded, what the survey geometry already says.
//! Such a horizon is a `Grid2dRepresentation` on the survey's lattice: the
//! indices and the positions are recovered exactly, and only the values are
//! stored. When `x, y` are **not** such a function - a survey that bends, an
//! edited coordinate, two surveys merged into one file - writing a lattice
//! would place every node somewhere the file never said. So this module
//! **measures** rather than assumes, and refuses by name.
//!
//! # What is measured
//!
//! - every index is an integer (within [`Tolerance::index`]);
//! - no `(inline, crossline)` pair appears twice;
//! - each axis has a constant increment (the greatest common divisor of the
//!   gaps between its distinct values) and at least two values;
//! - `x` and `y` are an affine function of the two indices, fitted by least
//!   squares, and the worst sample is within [`Tolerance::position`] of it;
//! - the lattice is filled enough ([`Tolerance::fill`]): a few picks spread over
//!   a large index range are a point set, not a grid with ninety-nine holes in
//!   every hundred nodes.
//!
//! The two step vectors are reported as fitted, with their cosine: whether
//! the lattice is orthogonal is a measured fact, never an assumption (RESQML
//! states it in `AllDimensionsAreOrthogonal`, and only when it is known).
//!
//! # Order of the values
//!
//! The house lattice order: `z[j * ni + i]`, the **crossline** index `i`
//! varying fastest and the **inline** index `j` slowest, which is the order
//! most exports list their rows in. A node no sample reaches is a hole, a
//! `NaN`, and the holes are counted.
//!
//! # Precision far from the origin
//!
//! Surveys sit at map coordinates (`y` about 6.5e6 in UTM). Every position is
//! taken **relative to the first sample** before anything is squared, and the
//! indices relative to their mean, so the normal equations are solved on
//! numbers of the size of the survey and not of its distance to the equator.

use std::collections::{BTreeSet, HashMap};

/// One picked sample, as an export writes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// The inline number, as read (checked to be an integer).
    pub inline: f64,
    /// The crossline number, as read (checked to be an integer).
    pub crossline: f64,
    /// The easting, in the export's projected system.
    pub x: f64,
    /// The northing, in the export's projected system.
    pub y: f64,
    /// The value picked at this node: a time or a depth. `NaN` is a sample
    /// without value, kept as a hole and counted.
    pub z: f64,
}

/// How strict the measure is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tolerance {
    /// The largest distance, in the unit of `x` and `y`, between a sample and
    /// the fitted lattice node of its indices.
    pub position: f64,
    /// How far from an integer an index may be read.
    pub index: f64,
    /// The smallest share of lattice nodes that samples must reach, in
    /// `]0, 1]`.
    pub fill: f64,
}

impl Default for Tolerance {
    /// One millimetre, one millionth of an index, and a quarter of the nodes.
    ///
    /// A millimetre is far above the rounding of a coordinate written with
    /// seven decimals, and far below any survey bin. A quarter is a choice:
    /// below it, the samples are a scatter on a lattice, not a lattice with
    /// holes.
    fn default() -> Self {
        Tolerance {
            position: 1e-3,
            index: 1e-6,
            fill: 0.25,
        }
    }
}

/// One index axis of the lattice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Axis {
    /// The smallest index.
    pub first: i64,
    /// The constant gap between two consecutive nodes, above zero.
    pub increment: i64,
    /// How many nodes, two at least.
    pub count: usize,
}

impl Axis {
    /// The largest index.
    pub fn last(&self) -> i64 {
        self.first + self.increment * (self.count as i64 - 1)
    }

    /// The rank of an index on this axis, if it is a node of it.
    pub fn rank(&self, index: i64) -> Option<usize> {
        let offset = index - self.first;
        if offset < 0 || offset % self.increment != 0 {
            return None;
        }
        let rank = (offset / self.increment) as usize;
        (rank < self.count).then_some(rank)
    }
}

/// The lattice the samples lie on, and the values at its nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct Lattice {
    /// The inline axis: the slow one.
    pub inline: Axis,
    /// The crossline axis: the fast one.
    pub crossline: Axis,
    /// The position of the node `(inline.first, crossline.first)`, which no
    /// sample may reach (it can be a hole).
    pub origin: [f64; 2],
    /// The displacement from one inline node to the next (one `increment`).
    pub inline_step: [f64; 2],
    /// The displacement from one crossline node to the next.
    pub crossline_step: [f64; 2],
    /// The cosine of the angle between the two steps: `0` for an orthogonal
    /// lattice.
    pub cosine: f64,
    /// The worst distance between a sample and its fitted node.
    pub max_residual: f64,
    /// `inline.count * crossline.count` values, crossline fastest; a hole is
    /// a `NaN`.
    pub z: Vec<f64>,
    /// How many nodes no sample reached.
    pub holes: usize,
    /// How many samples carried no value (a `NaN` z), counted among the holes.
    pub valueless: usize,
}

impl Lattice {
    /// Whether the two steps are orthogonal, to `1e-9` in cosine - which is
    /// about a micrometre over a kilometre.
    pub fn is_orthogonal(&self) -> bool {
        self.cosine.abs() < 1e-9
    }

    /// The fitted position of the node at these ranks.
    pub fn position(&self, inline_rank: usize, crossline_rank: usize) -> [f64; 2] {
        let (j, i) = (inline_rank as f64, crossline_rank as f64);
        [
            self.origin[0] + j * self.inline_step[0] + i * self.crossline_step[0],
            self.origin[1] + j * self.inline_step[1] + i * self.crossline_step[1],
        ]
    }
}

/// Why the samples are not a lattice.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LatticeError {
    /// Fewer than four samples: no two axes of two nodes each.
    #[error("{given} sample(s): a lattice needs two inlines and two crosslines, four samples at least")]
    TooFew {
        /// How many were given.
        given: usize,
    },
    /// A tolerance outside its range.
    #[error("the tolerance is not usable: {why}")]
    Tolerance {
        /// Which bound is wrong.
        why: String,
    },
    /// An index or a position is not a finite number.
    #[error("sample {at} has a {what} that is not a finite number")]
    NotFinite {
        /// Its rank, from 1.
        at: usize,
        /// `inline`, `crossline`, `x` or `y`.
        what: &'static str,
    },
    /// An index is not an integer.
    #[error("sample {at} has the {axis} number {value}, which is not an integer")]
    NotInteger {
        /// Its rank, from 1.
        at: usize,
        /// `inline` or `crossline`.
        axis: &'static str,
        /// What was read.
        value: f64,
    },
    /// The same node twice.
    #[error(
        "samples {first} and {second} are both at inline {inline}, crossline {crossline}: one node has one value, and keeping either would be choosing"
    )]
    Duplicate {
        /// The inline number.
        inline: i64,
        /// The crossline number.
        crossline: i64,
        /// The rank of the first sample, from 1.
        first: usize,
        /// The rank of the second, from 1.
        second: usize,
    },
    /// One axis has a single value, or the samples are aligned.
    #[error("the samples span a line, not a lattice: {why}")]
    Degenerate {
        /// Which axis, or why the fit has no solution.
        why: String,
    },
    /// The positions are not an affine function of the indices.
    #[error(
        "x and y are not a regular lattice of the indices: sample {worst} lies {max_residual} from its fitted node, and the tolerance is {tolerance}"
    )]
    Irregular {
        /// The worst distance.
        max_residual: f64,
        /// The rank of the worst sample, from 1.
        worst: usize,
        /// The tolerance it was held to.
        tolerance: f64,
    },
    /// Too few nodes reached.
    #[error(
        "the samples reach {samples} of the {nodes} nodes of their lattice ({share:.1} %), under the {minimum:.1} % asked: a scatter, not a grid"
    )]
    Sparse {
        /// How many distinct nodes the samples reach.
        samples: usize,
        /// How many nodes the lattice has.
        nodes: usize,
        /// `samples / nodes`, in percent.
        share: f64,
        /// The minimum, in percent.
        minimum: f64,
    },
}

/// The lattice these samples lie on, or why they do not.
pub fn fit(samples: &[Sample], tolerance: Tolerance) -> Result<Lattice, LatticeError> {
    check_tolerance(&tolerance)?;
    if samples.len() < 4 {
        return Err(LatticeError::TooFew { given: samples.len() });
    }

    // Integer indices, finite positions, no node twice.
    let mut nodes: Vec<(i64, i64)> = Vec::with_capacity(samples.len());
    let mut seen: HashMap<(i64, i64), usize> = HashMap::with_capacity(samples.len());
    for (rank, s) in samples.iter().enumerate() {
        let at = rank + 1;
        for (what, value) in [
            ("inline", s.inline),
            ("crossline", s.crossline),
            ("x", s.x),
            ("y", s.y),
        ] {
            if !value.is_finite() {
                return Err(LatticeError::NotFinite { at, what });
            }
        }
        let inline = integer(s.inline, tolerance.index).ok_or(LatticeError::NotInteger {
            at,
            axis: "inline",
            value: s.inline,
        })?;
        let crossline = integer(s.crossline, tolerance.index).ok_or(LatticeError::NotInteger {
            at,
            axis: "crossline",
            value: s.crossline,
        })?;
        if let Some(first) = seen.insert((inline, crossline), at) {
            return Err(LatticeError::Duplicate {
                inline,
                crossline,
                first,
                second: at,
            });
        }
        nodes.push((inline, crossline));
    }

    let inline = axis(nodes.iter().map(|n| n.0), "inline")?;
    let crossline = axis(nodes.iter().map(|n| n.1), "crossline")?;

    let total = inline.count.saturating_mul(crossline.count);
    let share = samples.len() as f64 / total as f64;
    if share < tolerance.fill {
        return Err(LatticeError::Sparse {
            samples: samples.len(),
            nodes: total,
            share: share * 100.0,
            minimum: tolerance.fill * 100.0,
        });
    }

    // Least squares of x and y on the centred indices, positions relative to
    // the first sample (see the module doc on precision).
    let n = samples.len() as f64;
    let (u_mean, v_mean) = nodes
        .iter()
        .fold((0.0, 0.0), |(u, v), &(a, b)| (u + a as f64, v + b as f64));
    let (u_mean, v_mean) = (u_mean / n, v_mean / n);
    let reference = [samples[0].x, samples[0].y];
    let (mut suu, mut suv, mut svv) = (0.0, 0.0, 0.0);
    let (mut sux, mut svx, mut suy, mut svy) = (0.0, 0.0, 0.0, 0.0);
    let (mut sx, mut sy) = (0.0, 0.0);
    for (s, &(a, b)) in samples.iter().zip(&nodes) {
        let (u, v) = (a as f64 - u_mean, b as f64 - v_mean);
        let (x, y) = (s.x - reference[0], s.y - reference[1]);
        suu += u * u;
        suv += u * v;
        svv += v * v;
        sux += u * x;
        svx += v * x;
        suy += u * y;
        svy += v * y;
        sx += x;
        sy += y;
    }
    let det = suu * svv - suv * suv;
    if det.abs() <= 1e-12 * suu.max(svv).max(1.0).powi(2) {
        return Err(LatticeError::Degenerate {
            why: "the inline and crossline numbers move together, so the two directions cannot be told apart"
                .into(),
        });
    }
    // Per index unit: x = c + a*u + b*v.
    let ax = (svv * sux - suv * svx) / det;
    let bx = (suu * svx - suv * sux) / det;
    let ay = (svv * suy - suv * svy) / det;
    let by = (suu * svy - suv * suy) / det;
    let (cx, cy) = (sx / n, sy / n);

    let located = |a: f64, b: f64| -> [f64; 2] {
        let (u, v) = (a - u_mean, b - v_mean);
        [cx + ax * u + bx * v, cy + ay * u + by * v]
    };

    let mut max_residual = 0.0_f64;
    let mut worst = 1;
    for (rank, (s, &(a, b))) in samples.iter().zip(&nodes).enumerate() {
        let p = located(a as f64, b as f64);
        let d = (s.x - reference[0] - p[0]).hypot(s.y - reference[1] - p[1]);
        if d > max_residual {
            max_residual = d;
            worst = rank + 1;
        }
    }
    if max_residual > tolerance.position {
        return Err(LatticeError::Irregular {
            max_residual,
            worst,
            tolerance: tolerance.position,
        });
    }

    let corner = located(inline.first as f64, crossline.first as f64);
    let origin = [corner[0] + reference[0], corner[1] + reference[1]];
    let inline_step = [ax * inline.increment as f64, ay * inline.increment as f64];
    let crossline_step = [bx * crossline.increment as f64, by * crossline.increment as f64];
    let norms = inline_step[0].hypot(inline_step[1]) * crossline_step[0].hypot(crossline_step[1]);
    let cosine = (inline_step[0] * crossline_step[0] + inline_step[1] * crossline_step[1]) / norms;

    let mut z = vec![f64::NAN; total];
    let mut valueless = 0usize;
    for (s, &(a, b)) in samples.iter().zip(&nodes) {
        // Both ranks exist: the axes were built from these very indices.
        let j = inline
            .rank(a)
            .expect("an index of the samples is a node of its axis");
        let i = crossline
            .rank(b)
            .expect("an index of the samples is a node of its axis");
        if s.z.is_nan() {
            valueless += 1;
        }
        z[j * crossline.count + i] = s.z;
    }
    let holes = z.iter().filter(|v| v.is_nan()).count();

    Ok(Lattice {
        inline,
        crossline,
        origin,
        inline_step,
        crossline_step,
        cosine,
        max_residual,
        z,
        holes,
        valueless,
    })
}

fn check_tolerance(t: &Tolerance) -> Result<(), LatticeError> {
    let why = if !(t.position.is_finite() && t.position >= 0.0) {
        Some(format!(
            "a position tolerance is a distance, and {} is not",
            t.position
        ))
    } else if !(t.index.is_finite() && (0.0..0.5).contains(&t.index)) {
        Some(format!(
            "an index tolerance is in [0, 0.5), and {} is not",
            t.index
        ))
    } else if !(t.fill > 0.0 && t.fill <= 1.0) {
        Some(format!("a fill share is in ]0, 1], and {} is not", t.fill))
    } else {
        None
    };
    match why {
        Some(why) => Err(LatticeError::Tolerance { why }),
        None => Ok(()),
    }
}

/// The integer a value is read as, if it is one.
fn integer(value: f64, tolerance: f64) -> Option<i64> {
    let rounded = value.round();
    ((value - rounded).abs() <= tolerance && rounded.abs() < 9.0e15).then_some(rounded as i64)
}

/// One axis from the indices the samples use.
fn axis(indices: impl Iterator<Item = i64>, name: &str) -> Result<Axis, LatticeError> {
    let distinct: BTreeSet<i64> = indices.collect();
    let values: Vec<i64> = distinct.into_iter().collect();
    if values.len() < 2 {
        return Err(LatticeError::Degenerate {
            why: format!("every sample is on {name} {}", values[0]),
        });
    }
    let increment = values.windows(2).map(|w| w[1] - w[0]).fold(0, gcd);
    let first = values[0];
    let count = ((values[values.len() - 1] - first) / increment) as usize + 1;
    Ok(Axis {
        first,
        increment,
        count,
    })
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}
