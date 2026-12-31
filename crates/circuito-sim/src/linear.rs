// SPDX-License-Identifier: MIT OR Apache-2.0
//! The linear solve of every analysis: LU factors, of the matrix as it is or equilibrated.
//!
//! The equations of a circuit mix conductances of 1e-12 and 1e6 siemens with the plain ones of a
//! voltage source. Partial pivoting compares entries across rows, so on such a matrix it can pick
//! a pivot that loses most of the digits. Equilibrating scales each row, then each column, until
//! its largest entry is near 1, by powers of two so that the scaling itself rounds nothing. It
//! changes which pivots are chosen, for better on some circuits and for worse on others, so the
//! plain factors are tried first and these are the second attempt (see `simulate`).

use nodalia_numerics::{Lu, Matrix, NumError, Scalar};

/// The LU factors of `R A C`, with `R` and `C` diagonal.
pub(crate) struct Factors<T: Scalar> {
    lu: Lu<T>,
    rows: Vec<f64>,
    cols: Vec<f64>,
}

/// The power of two that brings `big` near 1; 1 for an empty or unusable row.
fn scale_for(big: f64) -> f64 {
    if big > 0.0 && big.is_finite() {
        // The exponent is clamped, so the cast and the power are exact.
        #[allow(clippy::cast_possible_truncation)]
        let e = big.log2().floor().clamp(-1000.0, 1000.0) as i32;
        2f64.powi(-e)
    } else {
        1.0
    }
}

impl<T: Scalar> Factors<T> {
    /// Factor the row-major `n` by `n` matrix `a`, equilibrating it first if asked.
    pub(crate) fn new(n: usize, mut a: Vec<T>, equilibrate: bool) -> Result<Self, NumError> {
        let mut rows = vec![1.0; n];
        let mut cols = vec![1.0; n];
        if equilibrate && n > 0 && a.len() == n.saturating_mul(n) {
            for (row, scale) in a.chunks_mut(n).zip(&mut rows) {
                *scale = scale_for(row.iter().map(|v| v.modulus()).fold(0.0, f64::max));
                let s = T::from_f64(*scale);
                row.iter_mut().for_each(|v| *v *= s);
            }
            let mut big = vec![0.0f64; n];
            for row in a.chunks(n) {
                for (b, v) in big.iter_mut().zip(row) {
                    *b = b.max(v.modulus());
                }
            }
            for (scale, b) in cols.iter_mut().zip(big) {
                *scale = scale_for(b);
            }
            for row in a.chunks_mut(n) {
                for (v, &s) in row.iter_mut().zip(&cols) {
                    *v *= T::from_f64(s);
                }
            }
        }
        let lu = Lu::factor(&Matrix::new(n, n, a)?)?;
        Ok(Self { lu, rows, cols })
    }

    /// Solve `A x = b`.
    pub(crate) fn solve(&self, b: &[T]) -> Result<Vec<T>, NumError> {
        let scaled: Vec<T> = if b.len() == self.rows.len() {
            b.iter()
                .zip(&self.rows)
                .map(|(&v, &s)| v * T::from_f64(s))
                .collect()
        } else {
            b.to_vec()
        };
        let mut x = self.lu.solve(&scaled)?;
        for (v, &s) in x.iter_mut().zip(&self.cols) {
            *v *= T::from_f64(s);
        }
        Ok(x)
    }

    /// The reciprocal condition estimate of the matrix that was factored.
    pub(crate) fn rcond_estimate(&self) -> f64 {
        self.lu.rcond_estimate()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// Without equilibration the first row is chosen as pivot and `x0` comes out as 0.
    #[test]
    fn rows_of_very_different_size_keep_their_digits() {
        let a = vec![1.0, 1e17, 1.0, 1.0];
        let x = Factors::new(2, a, true)
            .unwrap()
            .solve(&[1e17, 2.0])
            .unwrap();
        assert!((x[0] - 1.0).abs() < 1e-12, "{x:?}");
        assert!((x[1] - 1.0).abs() < 1e-12, "{x:?}");
    }

    #[test]
    fn columns_of_very_different_size_and_empty_ones() {
        // A current in amperes beside voltages: the second unknown is tiny.
        let a = vec![2.0, 3e12, 1.0, 1e12];
        let x = Factors::new(2, a, true)
            .unwrap()
            .solve(&[5.0, 2.0])
            .unwrap();
        assert!((x[0] - 1.0).abs() < 1e-12, "{x:?}");
        assert!((x[1] - 1e-12).abs() < 1e-24, "{x:?}");
        assert!(Factors::new(2, vec![1.0, 0.0, 0.0, 0.0], true).is_err());
        assert!(Factors::new(2, vec![1.0], true).is_err());
    }
}
