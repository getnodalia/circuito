// SPDX-License-Identifier: MIT OR Apache-2.0
//! Poles and zeros of one small-signal transfer function, from the linearised circuit
//! `(G + sC) x = b u`, `y = eᵀ x`.
//!
//! The circuit matrices are not a standard state-space model: rows and unknowns that carry no
//! capacitance or inductance are algebraic. Eliminating them first is what keeps the roots at
//! infinity out of the answer. A full-pivot elimination of `C` splits the unknowns into `r`
//! differential ones and the algebraic rest; the algebraic block of `G` is then eliminated
//! exactly, which leaves `x_d' = A x_d + B u`, `y = Cx_d + D u` of order `r` (the number of
//! independent energy-storing states). The poles are the eigenvalues of `A`. The zeros are
//! those of `H(s) = C (sI − A)⁻¹ B + D`: when `D ≠ 0` the eigenvalues of `A − B C / D`;
//! otherwise, with relative degree `k` (the first non-zero Markov parameter `C A^{k−1} B`), the
//! eigenvalues of `A − B (C A^{k−1} A)/(C A^{k−1} B)` after removing the `k` that sit at the
//! origin because of the chain of integrators.

// The dense elimination below indexes matrices whose shapes are checked once at the entry.
#![allow(clippy::needless_range_loop)]

use nodalia_numerics::{Complex64, Matrix};

type Dense = Vec<Vec<f64>>;

/// The poles and zeros found, and the relative degree when the transfer function is not zero.
pub struct Roots {
    /// Natural frequencies, in rad/s.
    pub poles: Vec<Complex64>,
    /// Transmission zeros, in rad/s.
    pub zeros: Vec<Complex64>,
    /// Number of energy-storing states the model reduced to.
    pub order: usize,
    /// Whether the transfer function is identically zero (no path from the input to the output).
    pub null_transfer: bool,
}

fn rows_of(a: &[f64], n: usize) -> Dense {
    (0..n)
        .map(|i| {
            a.get(i * n..(i + 1) * n)
                .map(<[f64]>::to_vec)
                .unwrap_or_default()
        })
        .collect()
}

fn frob(v: &[f64]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn mat(a: &Dense) -> Result<Matrix<f64>, String> {
    let n = a.len();
    Matrix::new(n, n, a.iter().flatten().copied().collect()).map_err(|e| e.to_string())
}

fn eigenvalues(a: &Dense) -> Result<Vec<Complex64>, String> {
    if a.is_empty() {
        return Ok(Vec::new());
    }
    if a.iter().flatten().any(|x| !x.is_finite()) {
        return Err("the reduced circuit matrix is not finite".into());
    }
    nodalia_numerics::eigen::general(&mat(a)?).map_err(|e| e.to_string())
}

/// Solve `T X = R` for upper-triangular `T` by back substitution.
fn solve_upper(t: &Dense, rhs: &Dense) -> Dense {
    let r = t.len();
    let cols = rhs.first().map_or(0, Vec::len);
    let mut x = rhs.clone();
    for c in 0..cols {
        for i in (0..r).rev() {
            let mut v = x[i][c];
            for j in i + 1..r {
                v -= t[i][j] * x[j][c];
            }
            x[i][c] = v / t[i][i];
        }
    }
    x
}

/// Solve `A X = R` by Gaussian elimination with partial pivoting; `None` when `A` is singular.
fn solve_dense(a: &Dense, rhs: &Dense) -> Option<Dense> {
    let m = a.len();
    let cols = rhs.first().map_or(0, Vec::len);
    let mut a = a.clone();
    let mut x = rhs.clone();
    let big = a.iter().flatten().fold(0.0_f64, |s, v| s.max(v.abs()));
    for k in 0..m {
        let p = (k..m).max_by(|&i, &j| a[i][k].abs().total_cmp(&a[j][k].abs()))?;
        let pivot = a[p][k].abs();
        if pivot.is_nan() || pivot <= 1.0e-14 * big {
            return None;
        }
        a.swap(k, p);
        x.swap(k, p);
        for i in k + 1..m {
            let f = a[i][k] / a[k][k];
            if f == 0.0 {
                continue;
            }
            for j in k..m {
                a[i][j] -= f * a[k][j];
            }
            for j in 0..cols {
                x[i][j] -= f * x[k][j];
            }
        }
    }
    for c in 0..cols {
        for i in (0..m).rev() {
            let mut v = x[i][c];
            for j in i + 1..m {
                v -= a[i][j] * x[j][c];
            }
            x[i][c] = v / a[i][i];
        }
    }
    Some(x)
}

fn matvec(a: &Dense, v: &[f64]) -> Vec<f64> {
    a.iter()
        .map(|row| row.iter().zip(v).map(|(x, y)| x * y).sum())
        .collect()
}

fn rowvec_mat(v: &[f64], a: &Dense) -> Vec<f64> {
    let cols = a.first().map_or(0, Vec::len);
    (0..cols)
        .map(|j| v.iter().zip(a).map(|(x, row)| x * row[j]).sum())
        .collect()
}

/// The poles and zeros of the response of unknown `out` to the unit stimulus `stim`, for the
/// circuit `(G + sC) x = stim · u` given as dense row-major `n × n` matrices.
///
/// # Errors
/// A message when the circuit cannot be reduced: its algebraic part is singular (a loop of
/// voltage sources and capacitors, or a cut set of current sources and inductors, whose response
/// would contain impulses) or a matrix is not finite.
pub fn poles_zeros(
    g: &[f64],
    c: &[f64],
    n: usize,
    stim: &[f64],
    out: usize,
) -> Result<Roots, String> {
    if g.len() != n * n || c.len() != n * n || stim.len() != n || out >= n {
        return Err("the circuit matrices do not have the shape of the circuit".into());
    }
    let mut gw = rows_of(g, n);
    let mut cw = rows_of(c, n);
    let mut bw: Vec<f64> = stim.to_vec();
    let mut cout = vec![0.0; n];
    if let Some(slot) = cout.get_mut(out) {
        *slot = 1.0;
    }
    let tol = 1.0e-13 * c.iter().fold(0.0_f64, |s, v| s.max(v.abs()));
    // Full-pivot elimination of C, with the same row operations on G and b and the same column
    // swaps on G and the output selector.
    let mut r = 0;
    for k in 0..n {
        let mut best = (0.0, k, k);
        for (i, row) in cw.iter().enumerate().skip(k) {
            for (j, v) in row.iter().enumerate().skip(k) {
                if v.abs() > best.0 {
                    best = (v.abs(), i, j);
                }
            }
        }
        if best.0.is_nan() || best.0 <= tol {
            break;
        }
        let (_, pi, pj) = best;
        cw.swap(k, pi);
        gw.swap(k, pi);
        bw.swap(k, pi);
        for row in cw.iter_mut().chain(gw.iter_mut()) {
            row.swap(k, pj);
        }
        cout.swap(k, pj);
        for i in k + 1..n {
            let f = cw[i][k] / cw[k][k];
            if f == 0.0 {
                continue;
            }
            for j in k..n {
                let sub = f * cw[k][j];
                cw[i][j] -= sub;
            }
            for j in 0..n {
                let sub = f * gw[k][j];
                gw[i][j] -= sub;
            }
            bw[i] -= f * bw[k];
            cw[i][k] = 0.0;
        }
        r += 1;
    }
    if r == 0 {
        return Ok(Roots {
            poles: Vec::new(),
            zeros: Vec::new(),
            order: 0,
            null_transfer: false,
        });
    }
    let m = n - r;
    let t: Dense = cw[..r].iter().map(|row| row[..r].to_vec()).collect();
    let c12: Dense = cw[..r].iter().map(|row| row[r..].to_vec()).collect();
    // Column operations that clear C12: x_d = y_d − T⁻¹ C12 x_a.
    let y = solve_upper(&t, &c12);
    for row in gw.iter_mut() {
        for jj in 0..m {
            let sub: f64 = (0..r).map(|l| row[l] * y[l][jj]).sum();
            row[r + jj] -= sub;
        }
    }
    for jj in 0..m {
        let sub: f64 = (0..r).map(|l| cout[l] * y[l][jj]).sum();
        cout[r + jj] -= sub;
    }
    let a11: Dense = gw[..r].iter().map(|row| row[..r].to_vec()).collect();
    let a12: Dense = gw[..r].iter().map(|row| row[r..].to_vec()).collect();
    let a21: Dense = gw[r..].iter().map(|row| row[..r].to_vec()).collect();
    let a22: Dense = gw[r..].iter().map(|row| row[r..].to_vec()).collect();
    let (b1, b2) = (&bw[..r], &bw[r..]);
    let (c1, c2) = (&cout[..r], &cout[r..]);
    let mut abar = a11;
    let mut bbar = b1.to_vec();
    let mut cs = c1.to_vec();
    let mut ds = 0.0;
    let mut d_ref = 0.0;
    if m > 0 {
        // Z = A22⁻¹ [A21 | b2].
        let mut rhs: Dense = a21;
        for (row, &b) in rhs.iter_mut().zip(b2) {
            row.push(b);
        }
        let z = solve_dense(&a22, &rhs).ok_or_else(|| {
            "the algebraic part of the circuit is singular (a loop of voltage sources and capacitors, or a cut set of current sources and inductors); its response would contain impulses".to_string()
        })?;
        for i in 0..r {
            for j in 0..r {
                let sub: f64 = (0..m).map(|l| a12[i][l] * z[l][j]).sum();
                abar[i][j] -= sub;
            }
            let sub: f64 = (0..m).map(|l| a12[i][l] * z[l][r]).sum();
            bbar[i] -= sub;
        }
        for (j, slot) in cs.iter_mut().enumerate() {
            let sub: f64 = (0..m).map(|l| c2[l] * z[l][j]).sum();
            *slot -= sub;
        }
        let zb: Vec<f64> = (0..m).map(|l| z[l][r]).collect();
        ds = c2.iter().zip(&zb).map(|(x, y)| x * y).sum::<f64>();
        d_ref = frob(c2) * frob(&zb);
    }
    let a_s: Dense = solve_upper(
        &t,
        &abar
            .iter()
            .map(|row| row.iter().map(|x| -x).collect())
            .collect(),
    );
    let b_s: Vec<f64> = solve_upper(&t, &bbar.iter().map(|&x| vec![x]).collect())
        .into_iter()
        .map(|row| row[0])
        .collect();
    let poles = eigenvalues(&a_s)?;

    // Relative degree: the first non-vanishing Markov parameter.
    let mut k_rel: Option<usize> = None;
    if d_ref > 0.0 && ds.abs() > 1.0e-9 * d_ref {
        k_rel = Some(0);
    } else {
        let (nc, mut v) = (frob(&cs), b_s.clone());
        for j in 1..=r {
            let reference = nc * frob(&v);
            let markov: f64 = cs.iter().zip(&v).map(|(x, y)| x * y).sum();
            if reference > 0.0 && markov.abs() > 1.0e-8 * reference {
                k_rel = Some(j);
                break;
            }
            v = matvec(&a_s, &v);
        }
    }
    let mut zeros = Vec::new();
    let mut null_transfer = false;
    match k_rel {
        None => null_transfer = true,
        Some(0) => {
            let mut a0 = a_s.clone();
            for (i, row) in a0.iter_mut().enumerate() {
                for (j, v) in row.iter_mut().enumerate() {
                    *v -= b_s[i] * cs[j] / ds;
                }
            }
            zeros = eigenvalues(&a0)?;
        }
        Some(k) => {
            let mut zk = cs.clone();
            for _ in 1..k {
                zk = rowvec_mat(&zk, &a_s);
            }
            let markov: f64 = zk.iter().zip(&b_s).map(|(x, y)| x * y).sum();
            let zka = rowvec_mat(&zk, &a_s);
            let mut a0 = a_s.clone();
            for (i, row) in a0.iter_mut().enumerate() {
                for (j, v) in row.iter_mut().enumerate() {
                    *v -= b_s[i] * zka[j] / markov;
                }
            }
            let mut all = eigenvalues(&a0)?;
            all.sort_by(|x, y| x.norm().total_cmp(&y.norm()));
            zeros = all.into_iter().skip(k).collect();
        }
    }
    let top = poles
        .iter()
        .chain(&zeros)
        .map(|z| z.norm())
        .fold(0.0, f64::max);
    let clean = |mut z: Complex64| {
        if z.norm() <= 1.0e-9 * top {
            return Complex64::new(0.0, 0.0);
        }
        if z.im.abs() <= 1.0e-9 * z.norm() {
            z.im = 0.0;
        }
        z
    };
    Ok(Roots {
        poles: poles.into_iter().map(clean).collect(),
        zeros: zeros.into_iter().map(clean).collect(),
        order: r,
        null_transfer,
    })
}
