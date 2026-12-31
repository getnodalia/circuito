// SPDX-License-Identifier: MIT OR Apache-2.0
//! The linear solve of every analysis: LU factors, of the matrix as it is or equilibrated.
//!
//! The equations of a circuit mix conductances of 1e-12 and 1e6 siemens with the plain ones of a
//! voltage source. Partial pivoting compares entries across rows, so on such a matrix it can pick
//! a pivot that loses most of the digits. Equilibrating scales each row, then each column, until
//! its largest entry is near 1, by powers of two so that the scaling itself rounds nothing. It
//! changes which pivots are chosen, for better on some circuits and for worse on others, so the
//! plain factors are tried first and these are the second attempt (see `simulate`).

use crate::sparse::{Pattern, SparseLu};
use nodalia_numerics::{Lu, Matrix, NumError, Scalar};

/// From this many unknowns the sparse factorisation is used.
const SPARSE_FROM: usize = 50;

/// A diagonal entry this large against its column is kept as the sparse pivot. The second
/// attempt takes the largest entry instead.
const DIAGONAL_PIVOT: f64 = 1e-1;

enum Lower<T: Scalar> {
    Dense(Lu<T>),
    Sparse(SparseLu<T>),
}

/// The LU factors of `R A C`, with `R` and `C` diagonal.
pub(crate) struct Factors<T: Scalar> {
    lu: Lower<T>,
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

/// Scale `values`, at the places `at` gives, by rows and then by columns.
fn equilibrate<T: Scalar>(
    n: usize,
    values: &mut [T],
    at: impl Fn() -> Vec<(usize, usize)>,
) -> (Vec<f64>, Vec<f64>) {
    let places = at();
    let scales = |values: &[T], by: fn(&(usize, usize)) -> usize| {
        let mut big = vec![0.0f64; n];
        for (v, place) in values.iter().zip(&places) {
            if let Some(b) = big.get_mut(by(place)) {
                *b = b.max(v.modulus());
            }
        }
        big.into_iter().map(scale_for).collect::<Vec<_>>()
    };
    let rows = scales(values, |p| p.0);
    for (v, place) in values.iter_mut().zip(&places) {
        *v *= T::from_f64(rows.get(place.0).copied().unwrap_or(1.0));
    }
    let cols = scales(values, |p| p.1);
    for (v, place) in values.iter_mut().zip(&places) {
        *v *= T::from_f64(cols.get(place.1).copied().unwrap_or(1.0));
    }
    (rows, cols)
}

impl<T: Scalar> Factors<T> {
    /// Factor the row-major `n` by `n` matrix `a`, equilibrating it first if asked.
    pub(crate) fn new(n: usize, mut a: Vec<T>, careful: bool) -> Result<Self, NumError> {
        let (mut rows, mut cols) = (vec![1.0; n], vec![1.0; n]);
        if careful && n > 0 && a.len() == n.saturating_mul(n) {
            (rows, cols) = equilibrate(n, &mut a, || (0..n * n).map(|i| (i / n, i % n)).collect());
        }
        let lu = Lower::Dense(Lu::factor(&Matrix::new(n, n, a)?)?);
        Ok(Self { lu, rows, cols })
    }

    /// Factor the matrix with `values` on `pattern`: densely for a small circuit, and sparsely,
    /// taking columns in `order`, for the rest.
    ///
    /// A matrix the sparse factorisation calls singular is factored densely as well, so that the
    /// verdict, and the unknown it blames, never depend on the size of the circuit.
    pub(crate) fn assembled(
        pattern: &Pattern,
        values: Vec<T>,
        order: &[usize],
        careful: bool,
    ) -> Result<Self, NumError> {
        let n = pattern.order();
        let dense = |values: &[T]| {
            let mut a = vec![T::zero(); n.saturating_mul(n)];
            for ((r, c), &v) in pattern.entries().zip(values) {
                if let Some(e) = a.get_mut(r * n + c) {
                    *e = v;
                }
            }
            Self::new(n, a, careful)
        };
        if n < SPARSE_FROM {
            return dense(&values);
        }
        let mut scaled = values.clone();
        let (mut rows, mut cols) = (vec![1.0; n], vec![1.0; n]);
        if careful {
            (rows, cols) = equilibrate(n, &mut scaled, || pattern.entries().collect());
        }
        let tolerance = if careful { 1.0 } else { DIAGONAL_PIVOT };
        match SparseLu::factor(pattern, &scaled, order, tolerance) {
            Ok(lu) => Ok(Self {
                lu: Lower::Sparse(lu),
                rows,
                cols,
            }),
            Err(NumError::Singular { .. }) => dense(&values),
            Err(e) => Err(e),
        }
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
        let mut x = match &self.lu {
            Lower::Dense(lu) => lu.solve(&scaled)?,
            Lower::Sparse(lu) => lu.solve(&scaled)?,
        };
        for (v, &s) in x.iter_mut().zip(&self.cols) {
            *v *= T::from_f64(s);
        }
        Ok(x)
    }

    /// The reciprocal condition estimate of the matrix that was factored, when it was factored
    /// densely.
    pub(crate) fn rcond_estimate(&self) -> Option<f64> {
        match &self.lu {
            Lower::Dense(lu) => Some(lu.rcond_estimate()),
            Lower::Sparse(_) => None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::sparse::Stamps;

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

    /// A ladder of `n` conductances with its far end grounded through one more.
    fn ladder(n: usize, open: Option<usize>) -> Stamps {
        let mut a = Stamps::new(n);
        for i in 0..n {
            if Some(i) == open {
                continue;
            }
            a.add(i, i, 2.0);
            for j in [i.wrapping_sub(1), i + 1] {
                if Some(j) != open {
                    a.add(i, j, -1.0);
                }
            }
        }
        a
    }

    #[test]
    fn a_large_system_is_solved_sparsely_and_a_singular_one_blames_the_same_unknown() {
        for careful in [false, true] {
            let n = 400;
            let (pattern, values, _) = Pattern::union(&ladder(n, None), &Stamps::new(n));
            let order = pattern.minimum_degree();
            let lu = Factors::assembled(&pattern, values, &order, careful).unwrap();
            assert!(lu.rcond_estimate().is_none(), "not the sparse factors");
            let mut b = vec![0.0; n];
            b[0] = 1.0;
            let x = lu.solve(&b).unwrap();
            for (i, x) in x.iter().enumerate() {
                let want = (n - i) as f64 / (n + 1) as f64;
                assert!((x - want).abs() < 1e-9, "x[{i}] = {x}, want {want}");
            }
            let (pattern, values, _) = Pattern::union(&ladder(n, Some(123)), &Stamps::new(n));
            let order = pattern.minimum_degree();
            assert!(matches!(
                Factors::assembled(&pattern, values, &order, careful),
                Err(NumError::Singular { column: 123 })
            ));
        }
    }

    /// Every diagonal entry is small against the one below it. Keeping each as the pivot
    /// multiplies the last column a few hundred times per step, and all the digits are gone.
    #[test]
    fn a_weak_diagonal_is_not_kept_as_the_pivot() {
        let n = 60;
        let mut a = Stamps::new(n);
        for i in 0..n {
            a.add(i, i, if i + 1 == n { 1.0 } else { 2e-3 });
            if i + 1 < n {
                a.add(i + 1, i, 1.0);
                a.add(i, n - 1, 1.0);
            }
        }
        let dense = a.to_dense();
        let b: Vec<f64> = (0..n)
            .map(|r| dense[r * n..(r + 1) * n].iter().sum())
            .collect();
        let (pattern, values, _) = Pattern::union(&a, &Stamps::new(n));
        let order: Vec<usize> = (0..n).collect();
        let x = Factors::assembled(&pattern, values, &order, false)
            .unwrap()
            .solve(&b)
            .unwrap();
        for (i, x) in x.iter().enumerate() {
            assert!((x - 1.0).abs() < 1e-9, "x[{i}] = {x}");
        }
    }
}
