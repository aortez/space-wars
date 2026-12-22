//! Sparse 3x3 block Cholesky with 2D nested dissection and low-rank
//! Sherman-Morrison-Woodbury updates for the gravity-loaded hill frame.
use super::{End, Link};
use engine_terrain::CellCoord;

// Column-major 3x3 block: block[col][row].
type Block = [[f64; 3]; 3];
const ZERO_BLOCK: Block = [[0.0; 3]; 3];

#[derive(Clone, Debug)]
pub(super) struct SparseFactor {
    n: usize,
    old_to_new: Vec<usize>,
    diag: Vec<Block>,
    col_ptr: Vec<usize>,
    row_idx: Vec<usize>,
    values: Vec<Block>,
}

fn order_nested_dissection(cells: &[CellCoord], links: &[Link]) -> Vec<usize> {
    let n = cells.len();
    // Flat CSR adjacency (zero per-node heap allocations).
    let mut deg = vec![0usize; n];
    for link in links {
        if let End::Node(b) = link.b {
            deg[link.a] += 1;
            deg[b] += 1;
        }
    }
    let mut adj_ptr = vec![0usize; n + 1];
    for i in 0..n {
        adj_ptr[i + 1] = adj_ptr[i] + deg[i];
    }
    let mut adj_idx = vec![0usize; adj_ptr[n]];
    let mut cur = adj_ptr[..n].to_vec();
    for link in links {
        if let End::Node(b) = link.b {
            adj_idx[cur[link.a]] = b;
            cur[link.a] += 1;
            adj_idx[cur[b]] = link.a;
            cur[b] += 1;
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut nodes: Vec<usize> = (0..n).collect();
    let mut mark = vec![0u32; n];
    let mut stamp = 0u32;
    let mut left_inner = Vec::new();
    let mut sep = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn bisect(
        subset: &mut [usize],
        cells: &[CellCoord],
        adj_ptr: &[usize],
        adj_idx: &[usize],
        mark: &mut [u32],
        stamp: &mut u32,
        left_buf: &mut Vec<usize>,
        sep_buf: &mut Vec<usize>,
        out: &mut Vec<usize>,
    ) {
        if subset.len() <= 8 {
            subset.sort_unstable();
            out.extend_from_slice(subset);
            return;
        }
        let mut min_x = i32::MAX;
        let mut max_x = i32::MIN;
        let mut min_y = i32::MAX;
        let mut max_y = i32::MIN;
        for &u in subset.iter() {
            let c = cells[u];
            min_x = min_x.min(c.x);
            max_x = max_x.max(c.x);
            min_y = min_y.min(c.y);
            max_y = max_y.max(c.y);
        }
        let split_x = (max_x - min_x) >= (max_y - min_y);
        if split_x {
            subset.sort_unstable_by_key(|&u| (cells[u].x, cells[u].y, u));
        } else {
            subset.sort_unstable_by_key(|&u| (cells[u].y, cells[u].x, u));
        }
        let mid = subset.len() / 2;
        *stamp += 1;
        let right_stamp = *stamp;
        for &u in &subset[mid..] {
            mark[u] = right_stamp;
        }
        left_buf.clear();
        sep_buf.clear();
        for &u in &subset[..mid] {
            if adj_idx[adj_ptr[u]..adj_ptr[u + 1]]
                .iter()
                .any(|&v| mark[v] == right_stamp)
            {
                sep_buf.push(u);
            } else {
                left_buf.push(u);
            }
        }
        let left_len = left_buf.len();
        let sep_len = sep_buf.len();
        let right_len = subset.len() - mid;
        if left_len == 0 || right_len == 0 || sep_len == 0 {
            if sep_len == 0 && left_len > 0 && right_len > 0 {
                // Disconnected halves: recurse independently.
                let (l, r) = subset.split_at_mut(mid);
                bisect(
                    l, cells, adj_ptr, adj_idx, mark, stamp, left_buf, sep_buf, out,
                );
                bisect(
                    r, cells, adj_ptr, adj_idx, mark, stamp, left_buf, sep_buf, out,
                );
                return;
            }
            subset.sort_unstable();
            out.extend_from_slice(subset);
            return;
        }
        // Rearrange subset in place: [left_inner | right | sep].
        let mut sep_owned = Vec::with_capacity(sep_len);
        sep_owned.extend_from_slice(sep_buf);
        subset[..left_len].copy_from_slice(left_buf);
        subset.copy_within(mid..mid + right_len, left_len);
        subset[left_len + right_len..].copy_from_slice(&sep_owned);

        let (rest, sep_slice) = subset.split_at_mut(left_len + right_len);
        let (left_slice, right_slice) = rest.split_at_mut(left_len);
        bisect(
            left_slice, cells, adj_ptr, adj_idx, mark, stamp, left_buf, sep_buf, out,
        );
        bisect(
            right_slice,
            cells,
            adj_ptr,
            adj_idx,
            mark,
            stamp,
            left_buf,
            sep_buf,
            out,
        );
        sep_slice.sort_unstable();
        out.extend_from_slice(sep_slice);
    }

    bisect(
        &mut nodes,
        cells,
        &adj_ptr,
        &adj_idx,
        &mut mark,
        &mut stamp,
        &mut left_inner,
        &mut sep,
        &mut order,
    );
    let mut old_to_new = vec![0usize; n];
    for (new_idx, &old_idx) in order.iter().enumerate() {
        old_to_new[old_idx] = new_idx;
    }
    old_to_new
}

impl SparseFactor {
    pub(super) fn new(cells: &[CellCoord], links: &[Link]) -> Self {
        let n = cells.len();
        let old_to_new = order_nested_dissection(cells, links);
        // Flat strictly-lower adjacency of permuted A (zero per-row Vec allocs).
        let mut row_deg = vec![0usize; n];
        for link in links {
            if let End::Node(b) = link.b {
                let hi = old_to_new[link.a].max(old_to_new[b]);
                row_deg[hi] += 1;
            }
        }
        let mut lower_ptr = vec![0usize; n + 1];
        for i in 0..n {
            lower_ptr[i + 1] = lower_ptr[i] + row_deg[i];
        }
        let mut lower_idx = vec![0usize; lower_ptr[n]];
        let mut cur = lower_ptr[..n].to_vec();
        for link in links {
            if let End::Node(b) = link.b {
                let pa = old_to_new[link.a];
                let pb = old_to_new[b];
                let (lo, hi) = if pa < pb { (pa, pb) } else { (pb, pa) };
                lower_idx[cur[hi]] = lo;
                cur[hi] += 1;
            }
        }

        // Elimination tree (Davis cs_etree with path compression).
        let mut parent = vec![usize::MAX; n];
        let mut ancestor = vec![usize::MAX; n];
        for i in 0..n {
            for &k in &lower_idx[lower_ptr[i]..lower_ptr[i + 1]] {
                let mut r = k;
                while r != usize::MAX && r != i {
                    let next = ancestor[r];
                    ancestor[r] = i;
                    if next == usize::MAX {
                        parent[r] = i;
                    }
                    r = next;
                }
            }
        }

        // Two-pass flat CSC pattern of L (strictly below diagonal): pass 1
        // counts nonzeros per column, pass 2 fills sorted row indices directly.
        let mut col_count = vec![0usize; n];
        let mut mark = vec![usize::MAX; n];
        for i in 0..n {
            mark[i] = i;
            for &k in &lower_idx[lower_ptr[i]..lower_ptr[i + 1]] {
                let mut curr = k;
                while curr != usize::MAX && mark[curr] != i {
                    mark[curr] = i;
                    col_count[curr] += 1;
                    curr = parent[curr];
                }
            }
        }
        let mut col_ptr = vec![0usize; n + 1];
        for j in 0..n {
            col_ptr[j + 1] = col_ptr[j] + col_count[j];
        }
        let total = col_ptr[n];
        let mut row_idx = vec![0usize; total];
        let mut fill = col_ptr[..n].to_vec();
        mark.fill(usize::MAX);
        for i in 0..n {
            mark[i] = i;
            for &k in &lower_idx[lower_ptr[i]..lower_ptr[i + 1]] {
                let mut curr = k;
                while curr != usize::MAX && mark[curr] != i {
                    mark[curr] = i;
                    row_idx[fill[curr]] = i;
                    fill[curr] += 1;
                    curr = parent[curr];
                }
            }
        }

        Self {
            n,
            old_to_new,
            diag: vec![ZERO_BLOCK; n],
            col_ptr,
            row_idx,
            values: vec![ZERO_BLOCK; total],
        }
    }

    pub(super) fn add_link(&mut self, link: Link, width: f64, stiffness: [f64; 3]) {
        let modes = link.modes(width);
        let pa = self.old_to_new[link.a];
        let pb = match link.b {
            End::Node(b) => Some(self.old_to_new[b]),
            End::Bank(_) => None,
        };
        // Pre-find off-diagonal slot once per link.
        let off_slot = pb.map(|pb| {
            let (lo, hi) = if pa < pb { (pa, pb) } else { (pb, pa) };
            let start = self.col_ptr[lo];
            let end = self.col_ptr[lo + 1];
            let off = self.row_idx[start..end]
                .binary_search(&hi)
                .expect("link present in symbolic pattern");
            (start + off, pa > pb)
        });

        for (mode, k) in modes.into_iter().zip(stiffness) {
            let ma = [mode[0], mode[1], mode[2]];
            // Diagonal block for cell a (lower triangle: r >= c).
            let da = &mut self.diag[pa];
            for c in 0..3 {
                let mc = ma[c] * k;
                if mc == 0.0 {
                    continue;
                }
                for r in c..3 {
                    da[c][r] += mc * ma[r];
                }
            }
            if let Some(pb) = pb {
                let mb = [mode[3], mode[4], mode[5]];
                // Diagonal block for cell b (lower triangle: r >= c).
                let db = &mut self.diag[pb];
                for c in 0..3 {
                    let mc = mb[c] * k;
                    if mc == 0.0 {
                        continue;
                    }
                    for r in c..3 {
                        db[c][r] += mc * mb[r];
                    }
                }
                // Off-diagonal block (hi row, lo col).
                let (slot, a_is_hi) = off_slot.unwrap();
                let (row_m, col_m) = if a_is_hi { (ma, mb) } else { (mb, ma) };
                let blk = &mut self.values[slot];
                for c in 0..3 {
                    let mc = col_m[c] * k;
                    if mc == 0.0 {
                        continue;
                    }
                    for r in 0..3 {
                        blk[c][r] += mc * row_m[r];
                    }
                }
            }
        }
    }

    /// Left-looking sparse 3x3 block Cholesky with an L1-resident active column
    /// workspace. Refuses singular pivots just as `Band::factor` does.
    pub(super) fn factor(&mut self) -> bool {
        let n = self.n;
        let mut head = vec![usize::MAX; n];
        let mut next = vec![usize::MAX; n];
        let mut pos = vec![0usize; n];
        // Map global row index -> dense offset inside the active column `j`.
        // Keeps the scattered destination buffer under a few KB (inside L1).
        let mut row_slot = vec![0u32; n];
        let mut col_work = Vec::<Block>::new();

        for j in 0..n {
            let mut diag_blk = self.diag[j];
            let j_start = self.col_ptr[j];
            let j_end = self.col_ptr[j + 1];
            let col_len = j_end - j_start;
            col_work.clear();
            col_work.extend_from_slice(&self.values[j_start..j_end]);
            for (slot, &r) in self.row_idx[j_start..j_end].iter().enumerate() {
                row_slot[r] = slot as u32;
            }

            let mut k = head[j];
            while k != usize::MAX {
                let next_k = next[k];
                let pk = pos[k];
                let k_end = self.col_ptr[k + 1];
                let b = self.values[pk];
                let b00 = b[0][0];
                let b01 = b[0][1];
                let b02 = b[0][2];
                let b10 = b[1][0];
                let b11 = b[1][1];
                let b12 = b[1][2];
                let b20 = b[2][0];
                let b21 = b[2][1];
                let b22 = b[2][2];

                // Update diagonal block: diag_blk -= b * b^T (lower triangle).
                diag_blk[0][0] -= b00 * b00 + b10 * b10 + b20 * b20;
                diag_blk[0][1] -= b01 * b00 + b11 * b10 + b21 * b20;
                diag_blk[0][2] -= b02 * b00 + b12 * b10 + b22 * b20;
                diag_blk[1][1] -= b01 * b01 + b11 * b11 + b21 * b21;
                diag_blk[1][2] -= b02 * b01 + b12 * b11 + b22 * b21;
                diag_blk[2][2] -= b02 * b02 + b12 * b12 + b22 * b22;

                // Update off-diagonal rows r > j: col_work[slot[r]] -= L[r, k] * b^T.
                // Load `a` once and update each destination column with one load/store.
                for (&r, a) in self.row_idx[pk + 1..k_end]
                    .iter()
                    .zip(&self.values[pk + 1..k_end])
                {
                    let dst = &mut col_work[row_slot[r] as usize];
                    let a00 = a[0][0];
                    let a01 = a[0][1];
                    let a02 = a[0][2];
                    let a10 = a[1][0];
                    let a11 = a[1][1];
                    let a12 = a[1][2];
                    let a20 = a[2][0];
                    let a21 = a[2][1];
                    let a22 = a[2][2];
                    dst[0][0] -= a00 * b00 + a10 * b10 + a20 * b20;
                    dst[0][1] -= a01 * b00 + a11 * b10 + a21 * b20;
                    dst[0][2] -= a02 * b00 + a12 * b10 + a22 * b20;
                    dst[1][0] -= a00 * b01 + a10 * b11 + a20 * b21;
                    dst[1][1] -= a01 * b01 + a11 * b11 + a21 * b21;
                    dst[1][2] -= a02 * b01 + a12 * b11 + a22 * b21;
                    dst[2][0] -= a00 * b02 + a10 * b12 + a20 * b22;
                    dst[2][1] -= a01 * b02 + a11 * b12 + a21 * b22;
                    dst[2][2] -= a02 * b02 + a12 * b12 + a22 * b22;
                }
                let next_p = pk + 1;
                pos[k] = next_p;
                if next_p < k_end {
                    let next_row = self.row_idx[next_p];
                    next[k] = head[next_row];
                    head[next_row] = k;
                }
                k = next_k;
            }

            // Factor 3x3 symmetric diagonal block in place.
            for c in 0..3 {
                for m in 0..c {
                    for r in c..3 {
                        diag_blk[c][r] -= diag_blk[m][r] * diag_blk[m][c];
                    }
                }
                let v = diag_blk[c][c];
                if !v.is_finite() || v < 1e-6 {
                    return false;
                }
                diag_blk[c][c] = v.sqrt();
                let inv = 1.0 / diag_blk[c][c];
                for item in diag_blk[c].iter_mut().skip(c + 1) {
                    *item *= inv;
                }
            }
            self.diag[j] = diag_blk;

            // Solve L_{r, j} L_{j, j}^T = col_work[slot] directly into self.values.
            let inv0 = 1.0 / diag_blk[0][0];
            let inv1 = 1.0 / diag_blk[1][1];
            let inv2 = 1.0 / diag_blk[2][2];
            let d01 = diag_blk[0][1];
            let d02 = diag_blk[0][2];
            let d12 = diag_blk[1][2];
            for (dst, mut blk) in self.values[j_start..j_end]
                .iter_mut()
                .zip(col_work.iter().copied())
            {
                blk[0][0] *= inv0;
                blk[0][1] *= inv0;
                blk[0][2] *= inv0;
                blk[1][0] = (blk[1][0] - blk[0][0] * d01) * inv1;
                blk[1][1] = (blk[1][1] - blk[0][1] * d01) * inv1;
                blk[1][2] = (blk[1][2] - blk[0][2] * d01) * inv1;
                blk[2][0] = (blk[2][0] - blk[0][0] * d02 - blk[1][0] * d12) * inv2;
                blk[2][1] = (blk[2][1] - blk[0][1] * d02 - blk[1][1] * d12) * inv2;
                blk[2][2] = (blk[2][2] - blk[0][2] * d02 - blk[1][2] * d12) * inv2;
                *dst = blk;
            }

            if col_len > 0 {
                pos[j] = j_start;
                let first_row = self.row_idx[j_start];
                next[j] = head[first_row];
                head[first_row] = j;
            }
        }
        true
    }

    fn solve_permuted(&self, x: &mut [[f64; 3]]) {
        let n = self.n;
        // Forward substitution: L y = x (column-oriented, sequential memory).
        for j in 0..n {
            let d = &self.diag[j];
            let mut y = x[j];
            y[0] /= d[0][0];
            y[1] = (y[1] - d[0][1] * y[0]) / d[1][1];
            y[2] = (y[2] - d[0][2] * y[0] - d[1][2] * y[1]) / d[2][2];
            x[j] = y;
            let range = self.col_ptr[j]..self.col_ptr[j + 1];
            for (&r, blk) in self.row_idx[range.clone()].iter().zip(&self.values[range]) {
                let xr = &mut x[r];
                xr[0] -= blk[0][0] * y[0] + blk[1][0] * y[1] + blk[2][0] * y[2];
                xr[1] -= blk[0][1] * y[0] + blk[1][1] * y[1] + blk[2][1] * y[2];
                xr[2] -= blk[0][2] * y[0] + blk[1][2] * y[1] + blk[2][2] * y[2];
            }
        }
        // Backward substitution: L^T u = y (sequential memory per column).
        for j in (0..n).rev() {
            let mut v = x[j];
            let range = self.col_ptr[j]..self.col_ptr[j + 1];
            for (&r, blk) in self.row_idx[range.clone()].iter().zip(&self.values[range]) {
                let xr = x[r];
                v[0] -= blk[0][0] * xr[0] + blk[0][1] * xr[1] + blk[0][2] * xr[2];
                v[1] -= blk[1][0] * xr[0] + blk[1][1] * xr[1] + blk[1][2] * xr[2];
                v[2] -= blk[2][0] * xr[0] + blk[2][1] * xr[1] + blk[2][2] * xr[2];
            }
            let d = &self.diag[j];
            v[2] /= d[2][2];
            v[1] = (v[1] - d[1][2] * v[2]) / d[1][1];
            v[0] = (v[0] - d[0][2] * v[2] - d[0][1] * v[1]) / d[0][0];
            x[j] = v;
        }
    }

    /// Solve `K` right-hand sides simultaneously in a single forward + backward
    /// pass over the CSC factor so `self.values` is streamed from memory once.
    fn solve_permuted_batch<const K: usize>(&self, x: &mut [[[f64; 3]; K]]) {
        let n = self.n;
        for j in 0..n {
            let d = &self.diag[j];
            let inv0 = 1.0 / d[0][0];
            let inv1 = 1.0 / d[1][1];
            let inv2 = 1.0 / d[2][2];
            let d01 = d[0][1];
            let d02 = d[0][2];
            let d12 = d[1][2];
            let mut y = x[j];
            for v in &mut y {
                v[0] *= inv0;
                v[1] = (v[1] - d01 * v[0]) * inv1;
                v[2] = (v[2] - d02 * v[0] - d12 * v[1]) * inv2;
            }
            x[j] = y;
            let range = self.col_ptr[j]..self.col_ptr[j + 1];
            for (&r, blk) in self.row_idx[range.clone()].iter().zip(&self.values[range]) {
                let b00 = blk[0][0];
                let b01 = blk[0][1];
                let b02 = blk[0][2];
                let b10 = blk[1][0];
                let b11 = blk[1][1];
                let b12 = blk[1][2];
                let b20 = blk[2][0];
                let b21 = blk[2][1];
                let b22 = blk[2][2];
                let xr = &mut x[r];
                for q in 0..K {
                    let yq = y[q];
                    xr[q][0] -= b00 * yq[0] + b10 * yq[1] + b20 * yq[2];
                    xr[q][1] -= b01 * yq[0] + b11 * yq[1] + b21 * yq[2];
                    xr[q][2] -= b02 * yq[0] + b12 * yq[1] + b22 * yq[2];
                }
            }
        }
        for j in (0..n).rev() {
            let mut v = x[j];
            let range = self.col_ptr[j]..self.col_ptr[j + 1];
            for (&r, blk) in self.row_idx[range.clone()].iter().zip(&self.values[range]) {
                let b00 = blk[0][0];
                let b01 = blk[0][1];
                let b02 = blk[0][2];
                let b10 = blk[1][0];
                let b11 = blk[1][1];
                let b12 = blk[1][2];
                let b20 = blk[2][0];
                let b21 = blk[2][1];
                let b22 = blk[2][2];
                let xr = &x[r];
                for q in 0..K {
                    let xq = xr[q];
                    v[q][0] -= b00 * xq[0] + b01 * xq[1] + b02 * xq[2];
                    v[q][1] -= b10 * xq[0] + b11 * xq[1] + b12 * xq[2];
                    v[q][2] -= b20 * xq[0] + b21 * xq[1] + b22 * xq[2];
                }
            }
            let d = &self.diag[j];
            let inv0 = 1.0 / d[0][0];
            let inv1 = 1.0 / d[1][1];
            let inv2 = 1.0 / d[2][2];
            let d01 = d[0][1];
            let d02 = d[0][2];
            let d12 = d[1][2];
            for vq in &mut v {
                vq[2] *= inv2;
                vq[1] = (vq[1] - d12 * vq[2]) * inv1;
                vq[0] = (vq[0] - d02 * vq[2] - d01 * vq[1]) * inv0;
            }
            x[j] = v;
        }
    }

    pub(super) fn solve(&self, f: &mut [f64]) {
        assert_eq!(f.len(), self.n * 3);
        let (rhs, _) = f.as_chunks_mut::<3>();
        let mut x = vec![[0.0; 3]; self.n];
        for (old, &new) in self.old_to_new.iter().enumerate() {
            x[new] = rhs[old];
        }
        self.solve_permuted(&mut x);
        for (old, &new) in self.old_to_new.iter().enumerate() {
            rhs[old] = x[new];
        }
    }

    /// Solve `(K_old - U C U^T) u = f` using the Sherman-Morrison-Woodbury
    /// identity for a small set of weakened/removed links (`c > 0` is stiffness
    /// removed). Returns `false` if the capacitance matrix is ill-conditioned
    /// or non-SPD, signaling the caller to fall back to a fresh factorization.
    pub(super) fn solve_woodbury(
        &self,
        removed: &[(Link, [f64; 3])],
        width: f64,
        f: &mut [f64],
    ) -> bool {
        const MAX_MODES: usize = 12;
        struct Mode {
            pa: usize,
            pb: Option<usize>,
            ma: [f64; 3],
            mb: [f64; 3],
            c: f64,
        }
        let mut modes = Vec::with_capacity(removed.len() * 3);
        for &(link, dk) in removed {
            let pa = self.old_to_new[link.a];
            let pb = match link.b {
                End::Node(b) => Some(self.old_to_new[b]),
                End::Bank(_) => None,
            };
            for (m, c) in link.modes(width).into_iter().zip(dk) {
                if c == 0.0 {
                    continue;
                }
                if c < 0.0 || !c.is_finite() || modes.len() >= MAX_MODES {
                    return false;
                }
                modes.push(Mode {
                    pa,
                    pb,
                    ma: [m[0], m[1], m[2]],
                    mb: [m[3], m[4], m[5]],
                    c,
                });
            }
        }
        let m = modes.len();
        if m == 0 {
            self.solve(f);
            return true;
        }
        assert_eq!(f.len(), self.n * 3);

        // Solve K_old * [y_0 .. y_{m-1}, u0] = [u_0 .. u_{m-1}, f] in one
        // batched pass for common crack counts (1-4 links), falling back to
        // separate solves for other mode counts.
        fn finish<const K: usize>(factor: &SparseFactor, modes: &[Mode], f: &mut [f64]) -> bool {
            let m = modes.len();
            debug_assert_eq!(m + 1, K);
            let (rhs, _) = f.as_chunks_mut::<3>();
            let mut batch = vec![[[0.0; 3]; K]; factor.n];
            for (r, mode) in modes.iter().enumerate() {
                batch[mode.pa][r] = mode.ma;
                if let Some(pb) = mode.pb {
                    batch[pb][r] = mode.mb;
                }
            }
            for (old, &new) in factor.old_to_new.iter().enumerate() {
                batch[new][m] = rhs[old];
            }
            factor.solve_permuted_batch::<K>(&mut batch);

            let dot_col = |mode: &Mode, col: usize| -> f64 {
                let xa = batch[mode.pa][col];
                let mut sum = mode.ma[0] * xa[0] + mode.ma[1] * xa[1] + mode.ma[2] * xa[2];
                if let Some(pb) = mode.pb {
                    let xb = batch[pb][col];
                    sum += mode.mb[0] * xb[0] + mode.mb[1] * xb[1] + mode.mb[2] * xb[2];
                }
                sum
            };

            let mut s = [[0.0; MAX_MODES]; MAX_MODES];
            for (r, sr) in s.iter_mut().enumerate().take(m) {
                for (c, cell) in sr.iter_mut().enumerate().take(r + 1) {
                    let mut val = -dot_col(&modes[r], c);
                    if r == c {
                        val += 1.0 / modes[r].c;
                    }
                    *cell = val;
                }
            }
            for i in 0..m {
                for j in 0..=i {
                    let mut v = s[i][j];
                    for k in 0..j {
                        v -= s[i][k] * s[j][k];
                    }
                    if i == j {
                        let min_pivot = (1.0 / modes[i].c) * 1e-6;
                        if !v.is_finite() || v < min_pivot {
                            return false;
                        }
                        s[i][i] = v.sqrt();
                    } else {
                        s[i][j] = v / s[j][j];
                    }
                }
            }
            let mut w = [0.0; MAX_MODES];
            for i in 0..m {
                let mut v = dot_col(&modes[i], m);
                for k in 0..i {
                    v -= s[i][k] * w[k];
                }
                w[i] = v / s[i][i];
            }
            for i in (0..m).rev() {
                let mut v = w[i];
                for k in i + 1..m {
                    v -= s[k][i] * w[k];
                }
                w[i] = v / s[i][i];
            }
            for (old, &new) in factor.old_to_new.iter().enumerate() {
                let row = &batch[new];
                let mut acc = row[m];
                for (r, &wr) in w.iter().enumerate().take(m) {
                    acc[0] += wr * row[r][0];
                    acc[1] += wr * row[r][1];
                    acc[2] += wr * row[r][2];
                }
                rhs[old] = acc;
            }
            true
        }

        match m {
            1 => finish::<2>(self, &modes, f),
            2 => finish::<3>(self, &modes, f),
            3 => finish::<4>(self, &modes, f),
            4 => finish::<5>(self, &modes, f),
            5 => finish::<6>(self, &modes, f),
            6 => finish::<7>(self, &modes, f),
            7 => finish::<8>(self, &modes, f),
            8 => finish::<9>(self, &modes, f),
            9 => finish::<10>(self, &modes, f),
            10 => finish::<11>(self, &modes, f),
            11 => finish::<12>(self, &modes, f),
            12 => finish::<13>(self, &modes, f),
            _ => unreachable!("MAX_MODES = 12"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Vec2;
    use super::super::band::Band;
    use super::*;

    fn grid_problem(cols: i32, rows: i32) -> (Vec<CellCoord>, Vec<Link>) {
        let mut cells = Vec::new();
        for y in 0..rows {
            for x in 0..cols {
                cells.push(CellCoord::new(x, y));
            }
        }
        let idx = |x: i32, y: i32| (y * cols + x) as usize;
        let mut links = Vec::new();
        for y in 0..rows {
            for x in 0..cols {
                let a = idx(x, y);
                if y == 0 {
                    links.push(Link {
                        a,
                        b: End::Bank(0),
                        axis: Vec2::new(0.0, -1.0),
                    });
                } else {
                    links.push(Link {
                        a: idx(x, y - 1),
                        b: End::Node(a),
                        axis: Vec2::new(0.0, 1.0),
                    });
                }
                if x + 1 < cols {
                    links.push(Link {
                        a,
                        b: End::Node(idx(x + 1, y)),
                        axis: Vec2::new(1.0, 0.0),
                    });
                }
            }
        }
        (cells, links)
    }

    #[test]
    fn sparse_factor_and_woodbury_match_band_solve() {
        let (cells, links) = grid_problem(8, 6);
        let width = 0.5;
        let solid = [120.0, 48.0, 2.5];
        let opened = [12.0, 0.0, 0.0];

        let mut band = Band::new(cells.len(), links.iter().copied());
        let mut sparse = SparseFactor::new(&cells, &links);
        for &link in &links {
            link.assemble(&mut band, width, solid);
            sparse.add_link(link, width, solid);
        }
        assert!(band.factor(None));
        assert!(sparse.factor());

        let rhs: Vec<f64> = (0..cells.len() * 3)
            .map(|i| ((i as f64) * 0.37).sin())
            .collect();
        let mut x_band = rhs.clone();
        let mut x_sparse = rhs.clone();
        band.solve(&mut x_band);
        sparse.solve(&mut x_sparse);
        for (a, b) in x_band.iter().zip(&x_sparse) {
            assert!((a - b).abs() < 1e-11, "fresh mismatch: {a} vs {b}");
        }

        // Downdate two links via Woodbury and verify against a fresh Band solve.
        let opened_indices = [10usize, 23usize];
        let mut fresh_band = Band::new(cells.len(), links.iter().copied());
        let mut changes = Vec::new();
        for (i, &link) in links.iter().enumerate() {
            if opened_indices.contains(&i) {
                link.assemble(&mut fresh_band, width, opened);
                changes.push((
                    link,
                    [
                        solid[0] - opened[0],
                        solid[1] - opened[1],
                        solid[2] - opened[2],
                    ],
                ));
            } else {
                link.assemble(&mut fresh_band, width, solid);
            }
        }
        assert!(fresh_band.factor(None));
        let mut x_fresh = rhs.clone();
        fresh_band.solve(&mut x_fresh);
        let mut x_woodbury = rhs.clone();
        assert!(sparse.solve_woodbury(&changes, width, &mut x_woodbury));
        for (a, b) in x_fresh.iter().zip(&x_woodbury) {
            assert!((a - b).abs() < 1e-10, "woodbury mismatch: {a} vs {b}");
        }
    }
}
