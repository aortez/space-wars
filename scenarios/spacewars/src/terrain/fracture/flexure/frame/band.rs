//! Lower triangle, row by row. Nodes are in column order, so even
//! with holes the farthest neighbour is at most one column away.
#[derive(Clone, Debug)]
pub(super) struct Band {
    stride: usize,
    data: Vec<f64>,
}

impl Band {
    pub(super) fn new(size: usize, stride: usize) -> Self {
        Self {
            stride,
            data: vec![0.; size * stride],
        }
    }
    pub(super) fn add(&mut self, i: usize, j: usize, value: f64) {
        if i >= j {
            assert!(i - j < self.stride);
            self.data[i * self.stride + i - j] += value;
        }
    }
    fn get(&self, i: usize, j: usize) -> f64 {
        self.data[i * self.stride + i - j]
    }
    /// In-place Cholesky. A disconnected island has rigid modes and
    /// must not be given an imaginary support to make it solvable.
    pub(super) fn factor(&mut self) -> bool {
        let n = self.data.len() / self.stride;
        for i in 0..n {
            let start = (i + 1).saturating_sub(self.stride);
            for j in start..=i {
                let mut v = self.get(i, j);
                for k in start..j {
                    v -= self.get(i, k) * self.get(j, k);
                }
                self.data[i * self.stride + i - j] = if i == j {
                    if !v.is_finite() || v < 1e-6 {
                        return false;
                    }
                    v.sqrt()
                } else {
                    v / self.get(j, j)
                };
            }
        }
        true
    }
    pub(super) fn solve(&self, f: &mut [f64]) {
        for i in 0..f.len() {
            for j in (i + 1).saturating_sub(self.stride)..i {
                f[i] -= self.get(i, j) * f[j];
            }
            f[i] /= self.get(i, i);
        }
        for i in (0..f.len()).rev() {
            for j in i + 1..(i + self.stride).min(f.len()) {
                f[i] -= self.get(j, i) * f[j];
            }
            f[i] /= self.get(i, i);
        }
    }
}
