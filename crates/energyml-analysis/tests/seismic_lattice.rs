//! A seismic lattice from picked samples: every lattice is fabricated here,
//! and every expected value is worked out by hand beside it.

use energyml_analysis::seismic_lattice::{Axis, LatticeError, Sample, Tolerance, fit};

/// A rotated lattice at map coordinates: 12.5 m bins, the inline axis
/// about 14 degrees east of north, every expected value written by hand.
fn survey(inlines: std::ops::RangeInclusive<i64>, crosslines: std::ops::RangeInclusive<i64>) -> Vec<Sample> {
    // 12.5 m along (sin 14.03 deg, cos 14.03 deg) per inline, the same
    // turned a quarter counter-clockwise per crossline: (3.0300, 12.1275) and
    // (-12.1275, 3.0300) give 12.5 m within 0.3 mm.
    let (o, il, xl) = ([431_964.05, 6_348_566.03], [3.03, 12.1275], [-12.1275, 3.03]);
    let mut out = Vec::new();
    for a in inlines.clone() {
        for b in crosslines.clone() {
            let (fa, fb) = (a as f64, b as f64);
            out.push(Sample {
                inline: fa,
                crossline: fb,
                x: o[0] + fa * il[0] + fb * xl[0],
                y: o[1] + fa * il[1] + fb * xl[1],
                z: 2000.0 + fa + fb / 100.0,
            });
        }
    }
    out
}

#[test]
fn a_rotated_survey_is_recovered_exactly() {
    let samples = survey(100..=104, 20..=26);
    let lattice = fit(&samples, Tolerance::default()).unwrap();
    assert_eq!(
        lattice.inline,
        Axis {
            first: 100,
            increment: 1,
            count: 5
        }
    );
    assert_eq!(
        lattice.crossline,
        Axis {
            first: 20,
            increment: 1,
            count: 7
        }
    );
    assert!((lattice.inline_step[0] - 3.03).abs() < 1e-6);
    assert!((lattice.inline_step[1] - 12.1275).abs() < 1e-6);
    assert!((lattice.crossline_step[0] + 12.1275).abs() < 1e-6);
    assert!((lattice.crossline_step[1] - 3.03).abs() < 1e-6);
    // The origin is the node (100, 20), computed here by hand.
    let expect = [
        431_964.05 + 100.0 * 3.03 - 20.0 * 12.1275,
        6_348_566.03 + 100.0 * 12.1275 + 20.0 * 3.03,
    ];
    assert!((lattice.origin[0] - expect[0]).abs() < 1e-6);
    assert!((lattice.origin[1] - expect[1]).abs() < 1e-6);
    assert!(lattice.is_orthogonal());
    assert_eq!(lattice.holes, 0);
    // Crossline fastest: the second value is (100, 21).
    assert_eq!(lattice.z[1], 2000.0 + 100.0 + 0.21);
    assert_eq!(lattice.z[7], 2000.0 + 101.0 + 0.20);
}

#[test]
fn the_row_order_does_not_matter() {
    // Four inlines, three crosslines: a transposed layout cannot pass.
    let mut samples = survey(1..=4, 1..=3);
    samples.reverse();
    samples.swap(3, 9);
    let lattice = fit(&samples, Tolerance::default()).unwrap();
    assert_eq!(lattice.z[0], 2000.0 + 1.0 + 0.01);
    // Crossline fastest: rank 1 is (1, 2), rank 3 is (2, 1).
    assert_eq!(lattice.z[1], 2000.0 + 1.0 + 0.02);
    assert_eq!(lattice.z[3], 2000.0 + 2.0 + 0.01);
    assert_eq!(lattice.z[11], 2000.0 + 4.0 + 0.03);
}

#[test]
fn a_missing_node_is_a_counted_hole() {
    let mut samples = survey(1..=3, 1..=3);
    samples.remove(4); // the centre node (2, 2)
    samples[0].z = f64::NAN;
    let lattice = fit(&samples, Tolerance::default()).unwrap();
    assert!(lattice.z[4].is_nan());
    assert_eq!(lattice.holes, 2);
    assert_eq!(lattice.valueless, 1);
}

#[test]
fn an_increment_above_one_is_kept() {
    let samples: Vec<Sample> = survey(0..=8, 0..=6)
        .into_iter()
        .filter(|s| s.inline as i64 % 4 == 0 && s.crossline as i64 % 2 == 0)
        .collect();
    let lattice = fit(&samples, Tolerance::default()).unwrap();
    assert_eq!(
        lattice.inline,
        Axis {
            first: 0,
            increment: 4,
            count: 3
        }
    );
    assert_eq!(
        lattice.crossline,
        Axis {
            first: 0,
            increment: 2,
            count: 4
        }
    );
    assert!((lattice.inline_step[1] - 4.0 * 12.1275).abs() < 1e-6);
}

#[test]
fn a_moved_sample_is_refused_by_name() {
    let mut samples = survey(1..=4, 1..=4);
    samples[6].x += 2.0;
    match fit(&samples, Tolerance::default()) {
        Err(LatticeError::Irregular {
            worst, max_residual, ..
        }) => {
            assert_eq!(worst, 7);
            assert!(max_residual > 1.0);
        }
        other => panic!("a moved sample must be refused: {other:?}"),
    }
}

#[test]
fn a_node_given_twice_is_refused() {
    let mut samples = survey(1..=3, 1..=3);
    samples.push(samples[2]);
    assert!(matches!(
        fit(&samples, Tolerance::default()),
        Err(LatticeError::Duplicate {
            first: 3,
            second: 10,
            ..
        })
    ));
}

#[test]
fn a_fractional_index_is_refused() {
    let mut samples = survey(1..=3, 1..=3);
    samples[5].crossline += 0.5;
    assert!(matches!(
        fit(&samples, Tolerance::default()),
        Err(LatticeError::NotInteger {
            at: 6,
            axis: "crossline",
            ..
        })
    ));
}

#[test]
fn one_inline_is_not_a_lattice() {
    let samples = survey(7..=7, 1..=6);
    assert!(matches!(
        fit(&samples, Tolerance::default()),
        Err(LatticeError::Degenerate { .. })
    ));
}

#[test]
fn a_diagonal_is_not_a_lattice() {
    let samples: Vec<Sample> = survey(1..=6, 1..=6)
        .into_iter()
        .filter(|s| s.inline == s.crossline)
        .collect();
    // Six samples on a 6 x 6 lattice is also too sparse; ask for no fill
    // so the alignment is what is measured.
    let tolerance = Tolerance {
        fill: 1e-9,
        ..Tolerance::default()
    };
    assert!(matches!(
        fit(&samples, tolerance),
        Err(LatticeError::Degenerate { .. })
    ));
}

#[test]
fn a_scatter_on_a_wide_range_is_sparse() {
    let samples = vec![
        Sample {
            inline: 1.0,
            crossline: 1.0,
            x: 0.0,
            y: 0.0,
            z: 1.0,
        },
        Sample {
            inline: 1.0,
            crossline: 100.0,
            x: 990.0,
            y: 0.0,
            z: 1.0,
        },
        Sample {
            inline: 100.0,
            crossline: 1.0,
            x: 0.0,
            y: 990.0,
            z: 1.0,
        },
        Sample {
            inline: 100.0,
            crossline: 100.0,
            x: 990.0,
            y: 990.0,
            z: 1.0,
        },
        Sample {
            inline: 50.0,
            crossline: 50.0,
            x: 490.0,
            y: 490.0,
            z: 1.0,
        },
    ];
    assert!(matches!(
        fit(&samples, Tolerance::default()),
        Err(LatticeError::Sparse { nodes: 10_000, .. })
    ));
}

#[test]
fn a_skewed_lattice_says_it_is_not_orthogonal() {
    let mut samples = Vec::new();
    for a in 0..4 {
        for b in 0..4 {
            let (fa, fb) = (a as f64, b as f64);
            samples.push(Sample {
                inline: fa,
                crossline: fb,
                x: 10.0 * fb + 5.0 * fa,
                y: 10.0 * fa,
                z: 0.0,
            });
        }
    }
    let lattice = fit(&samples, Tolerance::default()).unwrap();
    assert!(!lattice.is_orthogonal());
    // cos between (5, 10) and (10, 0) = 50 / (sqrt(125) * 10).
    assert!((lattice.cosine - 50.0 / (125.0_f64.sqrt() * 10.0)).abs() < 1e-12);
}
