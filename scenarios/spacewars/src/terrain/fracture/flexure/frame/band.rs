//! Skyline Cholesky of the frame stiffness matrix. Each lower-triangle
//! block links two cells, with two translations and a rotation each.
use super::{End, Link};

// Column major inside a block. Each row of blocks starts at the first
// neighbour of the cell, including space for any fill up to the diagonal.
type Block = [[f64; 3]; 3];

#[derive(Clone, Debug)]
pub(super) struct Band {
    width: usize,
    diagonal: Vec<usize>,
    data: Vec<Block>,
}

impl Band {
    pub(super) fn new(n: usize, links: impl Iterator<Item = Link>) -> Self {
        let mut diagonal = vec![0; n];
        for link in links {
            if let End::Node(b) = link.b {
                let i = link.a.max(b);
                diagonal[i] = diagonal[i].max(link.a.abs_diff(b));
            }
        }
        let width = diagonal.iter().max().copied().unwrap_or(0) + 1;
        let mut offset = 0;
        for d in &mut diagonal {
            *d += offset;
            offset = *d + 1;
        }
        Self {
            width,
            diagonal,
            data: vec![[[0.; 3]; 3]; offset],
        }
    }

    pub(super) fn add(&mut self, i: usize, j: usize, value: f64) {
        if i >= j {
            let at = self.diagonal[i / 3] - (i / 3 - j / 3);
            debug_assert!(i < 3 || at > self.diagonal[i / 3 - 1]);
            self.data[at][j % 3][i % 3] += value;
        }
    }

    #[inline]
    fn row(&self, i: usize) -> &[Block] {
        let start = if i == 0 { 0 } else { self.diagonal[i - 1] + 1 };
        &self.data[start..=self.diagonal[i]]
    }

    /// Refuse an unsupported island instead of adding stiffness to a
    /// singular pivot. Only a successful factor can seed the next solve.
    pub(super) fn factor(&mut self, previous: Option<(&Self, usize)>) -> bool {
        // Row i depends only on earlier rows. The caller proves the input
        // prefix unchanged, including every link that loads its diagonal.
        let mut start = 0;
        if let Some((other, rows)) = previous
            && rows > 0
        {
            assert_eq!(self.diagonal[..rows], other.diagonal[..rows]);
            let count = self.diagonal[rows - 1] + 1;
            self.data[..count].copy_from_slice(&other.data[..count]);
            start = rows;
        }
        for (i, &end) in self.diagonal.iter().enumerate().skip(start) {
            let first = i + 1 - self.row(i).len();
            for j in first..=i {
                let at = end - (i - j);
                let mut block = self.data[at];
                let row = &self.row(i)[..j - first];
                let (diag, prev) = self.row(j).split_last().unwrap();
                // Subtract the common columns in increasing cell and mode
                // order, just as in scalar Cholesky.
                let len = row.len().min(prev.len());
                for (a, b) in row[row.len() - len..].iter().zip(&prev[prev.len() - len..]) {
                    for k in 0..3 {
                        for c in 0..3 {
                            for r in 0..3 {
                                block[c][r] -= a[k][r] * b[k][c];
                            }
                        }
                    }
                }
                if i == j {
                    // Factor the symmetric diagonal block in place.
                    for c in 0..3 {
                        for k in 0..c {
                            for r in c..3 {
                                block[c][r] -= block[k][r] * block[k][c];
                            }
                        }
                        let v = block[c][c];
                        if !v.is_finite() || v < 1e-6 {
                            return false;
                        }
                        block[c][c] = v.sqrt();
                        for r in c + 1..3 {
                            block[c][r] /= block[c][c];
                        }
                    }
                } else {
                    // Solve L_ij L_jjᵀ = block for the three rows of L_ij.
                    for c in 0..3 {
                        for k in 0..c {
                            for r in 0..3 {
                                block[c][r] -= block[k][r] * diag[k][c];
                            }
                        }
                        for value in &mut block[c] {
                            *value /= diag[c][c];
                        }
                    }
                }
                self.data[at] = block;
            }
        }
        true
    }

    pub(super) fn solve(&self, f: &mut [f64]) {
        assert_eq!(f.len(), self.diagonal.len() * 3);
        let (rhs, _) = f.as_chunks_mut::<3>();
        for i in 0..rhs.len() {
            let (diag, row) = self.row(i).split_last().unwrap();
            let mut value = rhs[i];
            for (block, g) in row.iter().zip(&rhs[i - row.len()..i]) {
                for c in 0..3 {
                    for r in 0..3 {
                        value[r] -= block[c][r] * g[c];
                    }
                }
            }
            for c in 0..3 {
                for k in 0..c {
                    value[c] -= diag[k][c] * value[k];
                }
                value[c] /= diag[c][c];
            }
            rhs[i] = value;
        }
        // Keep the original order of subtraction in back substitution.
        for i in (0..rhs.len()).rev() {
            let mut value = rhs[i];
            let d = &self.data[self.diagonal[i]];
            for c in (0..3).rev() {
                for k in c + 1..3 {
                    value[c] -= d[c][k] * value[k];
                }
                let end = rhs.len().min(i + self.width);
                for (j, x) in rhs.iter().enumerate().take(end).skip(i + 1) {
                    // Count back from row j's diagonal. Each row has at
                    // least its diagonal, so the subtraction cannot wrap.
                    // Reaching the previous diagonal means a skyline gap.
                    let at = self.diagonal[j] - (j - i);
                    if at <= self.diagonal[j - 1] {
                        continue;
                    }
                    let b = &self.data[at];
                    for r in 0..3 {
                        value[c] -= b[c][r] * x[r];
                    }
                }
                value[c] /= d[c][c];
            }
            rhs[i] = value;
        }
    }
}
