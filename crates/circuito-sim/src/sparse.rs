// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sparse matrices and their LU factors, for circuits too large to solve densely.
//!
//! The factorisation is the left-looking one of Gilbert and Peierls ("Sparse partial pivoting
//! in time proportional to arithmetic operations", 1988): column by column, a depth-first search
//! finds which earlier columns of `L` reach into the new one. Columns are taken in a minimum
//! degree order of the pattern of `A + A^T`, and rows are chosen by threshold partial pivoting
//! that prefers the diagonal, as circuit simulators usually do.

use nodalia_numerics::{NumError, Scalar};
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

const NOT_PIVOTED: usize = usize::MAX;

/// A square matrix as it is being assembled: each column's entries, sorted by row. Entries are
/// kept when the values are cleared, so the pattern settles after the first assembly.
#[derive(Debug, Clone)]
pub(crate) struct Stamps {
    cols: Vec<Vec<(usize, f64)>>,
}

impl Stamps {
    pub(crate) fn new(n: usize) -> Self {
        Stamps {
            cols: vec![Vec::new(); n],
        }
    }

    pub(crate) fn order(&self) -> usize {
        self.cols.len()
    }

    /// Add `v` at row `r` of column `c`; outside the matrix is ignored.
    #[inline]
    pub(crate) fn add(&mut self, r: usize, c: usize, v: f64) {
        if r >= self.cols.len() {
            return;
        }
        if let Some(col) = self.cols.get_mut(c) {
            match col.binary_search_by_key(&r, |e| e.0) {
                Ok(at) => {
                    if let Some(e) = col.get_mut(at) {
                        e.1 += v;
                    }
                }
                Err(at) => col.insert(at, (r, v)),
            }
        }
    }

    /// Zero every entry.
    pub(crate) fn clear(&mut self) {
        for e in self.cols.iter_mut().flatten() {
            e.1 = 0.0;
        }
    }

    /// The matrix row-major, with its zeros.
    pub(crate) fn to_dense(&self) -> Vec<f64> {
        let n = self.order();
        let mut a = vec![0.0; n.saturating_mul(n)];
        for (c, col) in self.cols.iter().enumerate() {
            for &(r, v) in col {
                if let Some(e) = a.get_mut(r * n + c) {
                    *e = v;
                }
            }
        }
        a
    }
}

/// Where a matrix has entries, by columns.
#[derive(Debug, Clone)]
pub(crate) struct Pattern {
    n: usize,
    /// Column `c` holds `rows[start[c]..start[c + 1]]`.
    start: Vec<usize>,
    rows: Vec<usize>,
}

impl Pattern {
    /// The union of the patterns of `g` and `c`, with the values of each laid out on it.
    pub(crate) fn union(g: &Stamps, c: &Stamps) -> (Pattern, Vec<f64>, Vec<f64>) {
        let n = g.order();
        let mut start = Vec::with_capacity(n + 1);
        let (mut rows, mut gv, mut cv) = (Vec::new(), Vec::new(), Vec::new());
        start.push(0);
        for col in 0..n {
            let a = g.cols.get(col).map_or(&[][..], Vec::as_slice);
            let b = c.cols.get(col).map_or(&[][..], Vec::as_slice);
            let (mut i, mut j) = (0, 0);
            loop {
                let (x, y) = (a.get(i), b.get(j));
                let row = match (x, y) {
                    (Some(x), Some(y)) => x.0.min(y.0),
                    (Some(x), None) => x.0,
                    (None, Some(y)) => y.0,
                    (None, None) => break,
                };
                let from = |e: Option<&(usize, f64)>, at: &mut usize| match e {
                    Some(&(r, v)) if r == row => {
                        *at += 1;
                        v
                    }
                    _ => 0.0,
                };
                rows.push(row);
                gv.push(from(x, &mut i));
                cv.push(from(y, &mut j));
            }
            start.push(rows.len());
        }
        (Pattern { n, start, rows }, gv, cv)
    }

    pub(crate) fn order(&self) -> usize {
        self.n
    }

    #[cfg(test)]
    pub(crate) fn nonzeros(&self) -> usize {
        self.rows.len()
    }

    /// The row of every entry, column by column.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.start
            .windows(2)
            .enumerate()
            .flat_map(move |(c, w)| self.rows[w[0]..w[1]].iter().map(move |&r| (r, c)))
    }

    /// An order of the columns that keeps the factors sparse: repeatedly the unknown with the
    /// fewest neighbours in the graph of `A + A^T`, joining its neighbours to each other.
    pub(crate) fn minimum_degree(&self) -> Vec<usize> {
        let n = self.n;
        let mut near: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        for (r, c) in self.entries() {
            if r != c {
                near[r].insert(c);
                near[c].insert(r);
            }
        }
        let mut queue: BinaryHeap<Reverse<(usize, usize)>> = near
            .iter()
            .enumerate()
            .map(|(v, a)| Reverse((a.len(), v)))
            .collect();
        let mut done = vec![false; n];
        let mut order = Vec::with_capacity(n);
        while let Some(Reverse((degree, v))) = queue.pop() {
            if done[v] || degree != near[v].len() {
                continue;
            }
            // What is left is a clique: any order fills it the same.
            if degree + 1 >= n - order.len() {
                break;
            }
            done[v] = true;
            order.push(v);
            let around: Vec<usize> = std::mem::take(&mut near[v]).into_iter().collect();
            for &u in &around {
                near[u].remove(&v);
                for &w in &around {
                    if u != w {
                        near[u].insert(w);
                    }
                }
                queue.push(Reverse((near[u].len(), u)));
            }
        }
        order.extend((0..n).filter(|&v| !done[v]));
        order
    }
}

/// `P A Q = L U` of a sparse matrix.
#[derive(Debug, Clone)]
pub(crate) struct SparseLu<T: Scalar> {
    /// Column `k` of `L` below its unit diagonal, by original row.
    l_start: Vec<usize>,
    l: Vec<(usize, T)>,
    /// Column `k` of `U` above its diagonal, by pivot position.
    u_start: Vec<usize>,
    u: Vec<(usize, T)>,
    diagonal: Vec<T>,
    /// The pivot position of each original row.
    row_position: Vec<usize>,
    /// The original column factored `k`th.
    columns: Vec<usize>,
}

impl<T: Scalar> SparseLu<T> {
    /// Factor the matrix with `values` on `pattern`, taking columns in `order`. A diagonal entry
    /// is the pivot when it is at least `tolerance` times the largest candidate in its column.
    ///
    /// # Errors
    /// [`NumError::Singular`], naming the column, when nothing is left to pivot on;
    /// [`NumError::NonFinite`] and [`NumError::DimensionMismatch`] as for dense factors.
    pub(crate) fn factor(
        pattern: &Pattern,
        values: &[T],
        order: &[usize],
        tolerance: f64,
    ) -> Result<Self, NumError> {
        let n = pattern.n;
        let mut seen = vec![false; n];
        let is_permutation = order.len() == n
            && order
                .iter()
                .all(|&c| seen.get_mut(c).is_some_and(|s| !std::mem::replace(s, true)));
        if !is_permutation
            || values.len() != pattern.rows.len()
            || pattern.rows.iter().any(|&r| r >= n)
        {
            return Err(NumError::DimensionMismatch(
                "the values or the column order do not fit the pattern".into(),
            ));
        }
        // From here every row and column index is below `n`.
        let mut lu = SparseLu {
            l_start: vec![0],
            l: Vec::new(),
            u_start: vec![0],
            u: Vec::new(),
            diagonal: Vec::with_capacity(n),
            row_position: vec![NOT_PIVOTED; n],
            columns: order.to_vec(),
        };
        let mut x = vec![T::zero(); n];
        let mut reached = vec![NOT_PIVOTED; n];
        // Rows of the new column, each after every row that changes it (in reverse).
        let mut found: Vec<usize> = Vec::new();
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for (k, &col) in order.iter().enumerate() {
            found.clear();
            let range = pattern.start[col]..pattern.start[col + 1];
            for &root in &pattern.rows[range.clone()] {
                if reached[root] == k {
                    continue;
                }
                reached[root] = k;
                stack.push((root, 0));
                while let Some(&(row, next)) = stack.last() {
                    let below = match lu.row_position[row] {
                        NOT_PIVOTED => &[][..],
                        p => &lu.l[lu.l_start[p]..lu.l_start[p + 1]],
                    };
                    match below.get(next) {
                        Some(&(child, _)) => {
                            if let Some(top) = stack.last_mut() {
                                top.1 += 1;
                            }
                            if reached[child] != k {
                                reached[child] = k;
                                stack.push((child, 0));
                            }
                        }
                        None => {
                            found.push(row);
                            stack.pop();
                        }
                    }
                }
            }
            for at in range {
                x[pattern.rows[at]] = values[at];
            }
            for &row in found.iter().rev() {
                let p = lu.row_position[row];
                if p != NOT_PIVOTED {
                    let factor = x[row];
                    if factor != T::zero() {
                        for &(child, l) in &lu.l[lu.l_start[p]..lu.l_start[p + 1]] {
                            x[child] -= l * factor;
                        }
                    }
                }
            }
            let mut pivot = NOT_PIVOTED;
            let mut best = 0.0f64;
            for &row in &found {
                if lu.row_position[row] == NOT_PIVOTED {
                    let size = x[row].modulus();
                    if size > best {
                        best = size;
                        pivot = row;
                    }
                }
            }
            if pivot == NOT_PIVOTED {
                return Err(NumError::Singular { column: col });
            }
            if reached[col] == k
                && lu.row_position[col] == NOT_PIVOTED
                && x[col].modulus() >= tolerance * best
            {
                pivot = col;
            }
            let diagonal = x[pivot];
            for &row in &found {
                let value = std::mem::replace(&mut x[row], T::zero());
                if value == T::zero() || row == pivot {
                    continue;
                }
                match lu.row_position[row] {
                    NOT_PIVOTED => lu.l.push((row, value / diagonal)),
                    p => lu.u.push((p, value)),
                }
            }
            lu.diagonal.push(diagonal);
            lu.row_position[pivot] = k;
            lu.l_start.push(lu.l.len());
            lu.u_start.push(lu.u.len());
        }
        let finite = |v: &T| v.is_finite_scalar();
        if !(lu.diagonal.iter().all(finite)
            && lu.l.iter().all(|e| finite(&e.1))
            && lu.u.iter().all(|e| finite(&e.1)))
        {
            return Err(NumError::NonFinite("LU factors"));
        }
        Ok(lu)
    }

    /// The entries the factors hold, the unit diagonal of `L` not counted.
    #[cfg(test)]
    pub(crate) fn nonzeros(&self) -> usize {
        self.l.len() + self.u.len() + self.diagonal.len()
    }

    /// Solve `A x = b`.
    ///
    /// # Errors
    /// [`NumError::DimensionMismatch`] or [`NumError::NonFinite`].
    pub(crate) fn solve(&self, b: &[T]) -> Result<Vec<T>, NumError> {
        let n = self.diagonal.len();
        if b.len() != n {
            return Err(NumError::DimensionMismatch(format!(
                "the right-hand side has {} values, the matrix has order {n}",
                b.len()
            )));
        }
        let mut y = vec![T::zero(); n];
        for (&value, &p) in b.iter().zip(&self.row_position) {
            y[p] = value;
        }
        for k in 0..n {
            let yk = y[k];
            if yk != T::zero() {
                for &(row, l) in &self.l[self.l_start[k]..self.l_start[k + 1]] {
                    y[self.row_position[row]] -= l * yk;
                }
            }
        }
        for k in (0..n).rev() {
            y[k] = y[k] / self.diagonal[k];
            let yk = y[k];
            if yk != T::zero() {
                for &(p, u) in &self.u[self.u_start[k]..self.u_start[k + 1]] {
                    y[p] -= u * yk;
                }
            }
        }
        let mut x = vec![T::zero(); n];
        for (&value, &col) in y.iter().zip(&self.columns) {
            x[col] = value;
        }
        if x.iter().any(|v| !v.is_finite_scalar()) {
            return Err(NumError::NonFinite("solution"));
        }
        Ok(x)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use nodalia_numerics::{Complex64, Lu, Matrix};

    /// A small deterministic generator, so the matrices are the same on every run.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % 10_000) as f64 / 10_000.0
        }
        fn index(&mut self, n: usize) -> usize {
            (self.next() * n as f64) as usize % n
        }
    }

    /// A circuit-like matrix: a chain of conductances with a few random ones, and voltage
    /// source rows with a zero diagonal.
    fn circuit_like(n: usize, sources: usize, random: &mut Random) -> Stamps {
        let nodes = n - sources;
        let mut a = Stamps::new(n);
        let conductance = |a: &mut Stamps, i: usize, j: usize, g: f64| {
            a.add(i, i, g);
            a.add(j, j, g);
            a.add(i, j, -g);
            a.add(j, i, -g);
        };
        for i in 1..nodes {
            let g = 1e-3 + random.next();
            conductance(&mut a, i - 1, i, g);
        }
        for _ in 0..nodes {
            let (i, j) = (random.index(nodes), random.index(nodes));
            if i != j {
                let g = 1e-6 + random.next() * 1e-3;
                conductance(&mut a, i, j, g);
            }
        }
        a.add(0, 0, 1.0);
        for s in 0..sources {
            // One source per node, so the matrix stays regular.
            let node = 1 + s * (nodes - 1) / sources;
            a.add(node, nodes + s, 1.0);
            a.add(nodes + s, node, 1.0);
        }
        a
    }

    fn dense_solution(n: usize, a: Vec<f64>, b: &[f64]) -> Vec<f64> {
        Lu::factor(&Matrix::new(n, n, a).unwrap())
            .unwrap()
            .solve(b)
            .unwrap()
    }

    fn values(a: &Stamps) -> (Pattern, Vec<f64>) {
        let none = Stamps::new(a.order());
        let (pattern, g, _) = Pattern::union(a, &none);
        (pattern, g)
    }

    #[test]
    fn solves_circuit_like_systems_as_the_dense_factorisation_does() {
        let mut random = Random(7);
        for (n, sources) in [(5, 1), (60, 4), (300, 25)] {
            let a = circuit_like(n, sources, &mut random);
            let b: Vec<f64> = (0..n).map(|_| random.next() - 0.5).collect();
            let (pattern, v) = values(&a);
            let order = pattern.minimum_degree();
            for tolerance in [1e-3, 1.0] {
                let x = SparseLu::factor(&pattern, &v, &order, tolerance)
                    .unwrap()
                    .solve(&b)
                    .unwrap();
                let want = dense_solution(n, a.to_dense(), &b);
                let size = want.iter().fold(1.0f64, |m, w| m.max(w.abs()));
                for (got, want) in x.iter().zip(&want) {
                    assert!((got - want).abs() < 1e-9 * size, "n = {n}: {got} vs {want}");
                }
            }
        }
    }

    #[test]
    fn solves_complex_systems() {
        let mut random = Random(11);
        let n = 80;
        let g = circuit_like(n, 5, &mut random);
        let mut c = Stamps::new(n);
        for i in 0..n - 5 {
            c.add(i, i, 1e-9 * (1.0 + random.next()));
        }
        let (pattern, gv, cv) = Pattern::union(&g, &c);
        let data: Vec<Complex64> = gv
            .iter()
            .zip(&cv)
            .map(|(&g, &c)| Complex64::new(g, 1e6 * c))
            .collect();
        let b: Vec<Complex64> = (0..n)
            .map(|_| Complex64::new(random.next(), random.next()))
            .collect();
        let x = SparseLu::factor(&pattern, &data, &pattern.minimum_degree(), 1e-3)
            .unwrap()
            .solve(&b)
            .unwrap();
        let (gd, cd) = (g.to_dense(), c.to_dense());
        for (r, want) in b.iter().enumerate() {
            let got: Complex64 = (0..n)
                .map(|k| Complex64::new(gd[r * n + k], 1e6 * cd[r * n + k]) * x[k])
                .sum();
            assert!((got - want).norm() < 1e-9, "row {r}: {got} vs {want}");
        }
    }

    #[test]
    fn a_column_with_nothing_to_pivot_on_is_singular() {
        let mut a = Stamps::new(3);
        a.add(0, 0, 1.0);
        a.add(2, 2, 1.0);
        a.add(0, 1, 1.0);
        // Column 1 depends on column 0 alone, row 1 is empty.
        let (pattern, v) = values(&a);
        assert!(SparseLu::factor(&pattern, &v, &[0, 1, 2], 1e-3).is_err());
    }

    #[test]
    fn the_hub_of_a_star_is_ordered_last_so_nothing_fills_in() {
        let n = 200;
        let mut a = Stamps::new(n);
        for i in 0..n {
            a.add(i, i, 4.0);
            if i > 0 {
                a.add(0, i, -0.01);
                a.add(i, 0, -0.01);
            }
        }
        let (pattern, v) = values(&a);
        let order = pattern.minimum_degree();
        let mut seen = order.clone();
        seen.sort_unstable();
        assert_eq!(seen, (0..n).collect::<Vec<_>>());
        let lu = SparseLu::factor(&pattern, &v, &order, 1e-3).unwrap();
        // The factors hold the pattern of the matrix and nothing more.
        assert_eq!(lu.nonzeros(), pattern.nonzeros());
    }

    #[test]
    fn clearing_keeps_the_pattern_and_drops_the_values() {
        let mut a = Stamps::new(2);
        a.add(0, 1, 2.0);
        a.add(0, 1, 3.0);
        assert_eq!(a.to_dense(), vec![0.0, 5.0, 0.0, 0.0]);
        a.clear();
        assert_eq!(a.to_dense(), vec![0.0; 4]);
        a.add(1, 0, 1.0);
        assert_eq!(a.to_dense(), vec![0.0, 0.0, 1.0, 0.0]);
    }
}
