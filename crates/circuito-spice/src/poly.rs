// SPDX-License-Identifier: MIT OR Apache-2.0
//! SPICE2 polynomial sources: `E`, `F`, `G` and `H` with `POLY(n)`, as vendor macromodels write
//! them. A polynomial source is read as a behavioural one, so Newton and `.ac` get its exact
//! derivatives.
//!
//! The coefficients are taken in SPICE2's order: the constant, the `n` linear terms, then the
//! products of degree two (`x1*x1, x1*x2 ... x1*xn, x2*x2 ...`), of degree three, and so on. With
//! one dimension and a single coefficient, that coefficient is the linear one.

use circuito_core::behav::{Expr, Op};

/// Most controlling signals (two nodes each for voltage control).
pub(crate) const MAX_DIMENSIONS: usize = 16;
/// Most coefficients: keeps the expression, and the line it is written back as, short.
pub(crate) const MAX_COEFFICIENTS: usize = 64;

/// The controlling signals (0-based) multiplied in each term after the constant, in SPICE2 order,
/// `count` of them.
pub(crate) fn monomials(dimensions: usize, count: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::with_capacity(count);
    if dimensions == 0 {
        return out;
    }
    let mut current = vec![0usize];
    while out.len() < count {
        out.push(current.clone());
        // The next non-decreasing sequence of this length, or the first of the next length.
        match current.iter().rposition(|&i| i + 1 < dimensions) {
            Some(at) => {
                let value = current.get(at).map_or(0, |v| v + 1);
                for slot in current.iter_mut().skip(at) {
                    *slot = value;
                }
            }
            None => current = vec![0; current.len() + 1],
        }
    }
    out
}

/// A number as the expression reader builds it: a negative one is a negation, so that writing the
/// expression and reading it again gives an equal tree.
pub(crate) fn number(x: f64) -> Expr {
    if x < 0.0 {
        Expr::Neg(Box::new(Expr::Num(-x)))
    } else {
        Expr::Num(x)
    }
}

/// Joins `items` with `op` as a balanced tree, so depth grows with the logarithm of the count.
/// An empty list is zero.
pub(crate) fn balanced(mut items: Vec<Expr>, op: Op) -> Expr {
    while items.len() > 1 {
        let mut next = Vec::with_capacity(items.len().div_ceil(2));
        let mut it = items.into_iter();
        while let Some(a) = it.next() {
            next.push(match it.next() {
                Some(b) => Expr::Bin(op, Box::new(a), Box::new(b)),
                None => a,
            });
        }
        items = next;
    }
    items.pop().unwrap_or(Expr::Num(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_follow_spice2_order() {
        assert_eq!(monomials(1, 3), vec![vec![0], vec![0, 0], vec![0, 0, 0]]);
        assert_eq!(
            monomials(2, 6),
            vec![
                vec![0],
                vec![1],
                vec![0, 0],
                vec![0, 1],
                vec![1, 1],
                vec![0, 0, 0]
            ]
        );
        assert_eq!(
            monomials(3, 9),
            vec![
                vec![0],
                vec![1],
                vec![2],
                vec![0, 0],
                vec![0, 1],
                vec![0, 2],
                vec![1, 1],
                vec![1, 2],
                vec![2, 2]
            ]
        );
    }
}
