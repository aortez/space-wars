//! Supernodal sparse 3x3 block Cholesky with 2D nested dissection, relaxed
//! supernode amalgamation, and low-rank Sherman-Morrison-Woodbury updates
//! for the gravity-loaded hill frame.
use super::{End, Link};
use engine_terrain::CellCoord;
use wide::f64x2;

/// Maximum explicit zero 3x3 blocks allowed when amalgamating consecutive
/// columns along the elimination tree into a single dense supernode.
const RELAX_ZEROS: usize = 16;

#[derive(Clone, Debug)]
pub(super) struct SparseFactor {
    n: usize,
    old_to_new: Vec<usize>,
    num_sn: usize,
    max_off_h: usize,
    sn_col_start: Vec<usize>,
    sn_parent: Vec<usize>,
    col_to_sn: Vec<usize>,
    sn_row_ptr: Vec<usize>,
    sn_rows: Vec<usize>,
    sn_val_ptr: Vec<usize>,
    vals: Vec<f64>,
}

fn order_nested_dissection(cells: &[CellCoord], links: &[Link]) -> Vec<usize> {
    let n = cells.len();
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
    let mut adj_idx = vec![0u32; adj_ptr[n]];
    let mut cur = adj_ptr[..n].to_vec();
    for link in links {
        if let End::Node(b) = link.b {
            adj_idx[cur[link.a]] = b as u32;
            cur[link.a] += 1;
            adj_idx[cur[b]] = link.a as u32;
            cur[b] += 1;
        }
    }
    let mut order = Vec::with_capacity(n);
    // Pack `(x, y, id)` inline so partitioning avoids indirect `cells[u]` loads.
    let mut nodes: Vec<(i32, i32, u32)> = cells
        .iter()
        .enumerate()
        .map(|(u, c)| (c.x, c.y, u as u32))
        .collect();
    let mut mark = vec![0u32; n];
    let mut stamp = 0u32;
    let mut left_inner = Vec::with_capacity(n);
    let mut sep = Vec::with_capacity(n);

    #[allow(clippy::too_many_arguments)]
    fn bisect(
        subset: &mut [(i32, i32, u32)],
        adj_ptr: &[usize],
        adj_idx: &[u32],
        mark: &mut [u32],
        stamp: &mut u32,
        left_buf: &mut Vec<(i32, i32, u32)>,
        sep_buf: &mut Vec<(i32, i32, u32)>,
        out: &mut Vec<usize>,
        allow_parallel: bool,
    ) {
        if subset.len() <= 8 {
            subset.sort_unstable_by_key(|&(_, _, u)| u);
            out.extend(subset.iter().map(|&(_, _, u)| u as usize));
            return;
        }
        let mut min_x = i32::MAX;
        let mut max_x = i32::MIN;
        let mut min_y = i32::MAX;
        let mut max_y = i32::MIN;
        for &(x, y, _) in subset.iter() {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let mid = subset.len() / 2;
        if (max_x - min_x) >= (max_y - min_y) {
            subset.select_nth_unstable_by_key(mid, |&(x, y, u)| (x, y, u));
        } else {
            subset.select_nth_unstable_by_key(mid, |&(x, y, u)| (y, x, u));
        }
        *stamp += 1;
        let right_stamp = *stamp;
        for &(_, _, u) in &subset[mid..] {
            mark[u as usize] = right_stamp;
        }
        left_buf.clear();
        sep_buf.clear();
        for &entry in &subset[..mid] {
            let u = entry.2 as usize;
            if adj_idx[adj_ptr[u]..adj_ptr[u + 1]]
                .iter()
                .any(|&v| mark[v as usize] == right_stamp)
            {
                sep_buf.push(entry);
            } else {
                left_buf.push(entry);
            }
        }
        let left_len = left_buf.len();
        let sep_len = sep_buf.len();
        let right_len = subset.len() - mid;
        if left_len == 0 || right_len == 0 || sep_len == 0 {
            if sep_len == 0 && left_len > 0 && right_len > 0 {
                let (l, r) = subset.split_at_mut(mid);
                bisect(
                    l, adj_ptr, adj_idx, mark, stamp, left_buf, sep_buf, out, false,
                );
                bisect(
                    r, adj_ptr, adj_idx, mark, stamp, left_buf, sep_buf, out, false,
                );
                return;
            }
            subset.sort_unstable_by_key(|&(_, _, u)| u);
            out.extend(subset.iter().map(|&(_, _, u)| u as usize));
            return;
        }
        subset[..left_len].copy_from_slice(left_buf);
        subset.copy_within(mid..mid + right_len, left_len);
        subset[left_len + right_len..].copy_from_slice(sep_buf);

        let (rest, sep_slice) = subset.split_at_mut(left_len + right_len);
        let (left_slice, right_slice) = rest.split_at_mut(left_len);
        if allow_parallel && left_len >= 64 && right_len >= 64 && engine_core::parallel::enabled() {
            let total_n = mark.len();
            let ((), out_r) = engine_core::parallel::join(
                || {
                    bisect(
                        left_slice, adj_ptr, adj_idx, mark, stamp, left_buf, sep_buf, out, false,
                    );
                },
                || {
                    let mut mark_r = vec![0u32; total_n];
                    let mut stamp_r = 0u32;
                    let mut left_r = Vec::with_capacity(right_len);
                    let mut sep_r = Vec::with_capacity(right_len);
                    let mut out_r = Vec::with_capacity(right_len);
                    bisect(
                        right_slice,
                        adj_ptr,
                        adj_idx,
                        &mut mark_r,
                        &mut stamp_r,
                        &mut left_r,
                        &mut sep_r,
                        &mut out_r,
                        false,
                    );
                    out_r
                },
            );
            out.extend(out_r);
        } else {
            bisect(
                left_slice, adj_ptr, adj_idx, mark, stamp, left_buf, sep_buf, out, false,
            );
            bisect(
                right_slice,
                adj_ptr,
                adj_idx,
                mark,
                stamp,
                left_buf,
                sep_buf,
                out,
                false,
            );
        }
        sep_slice.sort_unstable_by_key(|&(_, _, u)| u);
        out.extend(sep_slice.iter().map(|&(_, _, u)| u as usize));
    }

    bisect(
        &mut nodes,
        &adj_ptr,
        &adj_idx,
        &mut mark,
        &mut stamp,
        &mut left_inner,
        &mut sep,
        &mut order,
        true,
    );
    let mut old_to_new = vec![0usize; n];
    for (new_idx, &old_idx) in order.iter().enumerate() {
        old_to_new[old_idx] = new_idx;
    }
    old_to_new
}

fn fill_lower_csr(
    n: usize,
    old_to_new: &[usize],
    links: &[Link],
    row_deg: &mut [usize],
    lower_ptr: &mut [usize],
    lower_idx: &mut Vec<usize>,
    cur: &mut [usize],
) {
    row_deg.fill(0);
    for link in links {
        if let End::Node(b) = link.b {
            let hi = old_to_new[link.a].max(old_to_new[b]);
            row_deg[hi] += 1;
        }
    }
    lower_ptr[0] = 0;
    for i in 0..n {
        lower_ptr[i + 1] = lower_ptr[i] + row_deg[i];
    }
    lower_idx.resize(lower_ptr[n], 0);
    cur.copy_from_slice(&lower_ptr[..n]);
    for link in links {
        if let End::Node(b) = link.b {
            let pa = old_to_new[link.a];
            let pb = old_to_new[b];
            let (lo, hi) = if pa < pb { (pa, pb) } else { (pb, pa) };
            lower_idx[cur[hi]] = lo;
            cur[hi] += 1;
        }
    }
}

fn etree_postorder(parent: &[usize]) -> Vec<usize> {
    let n = parent.len();
    let mut head = vec![usize::MAX; n];
    let mut next = vec![usize::MAX; n];
    for j in (0..n).rev() {
        let p = parent[j];
        if p != usize::MAX {
            next[j] = head[p];
            head[p] = j;
        }
    }
    let mut post_inv = vec![0usize; n];
    let mut stack = Vec::with_capacity(n);
    let mut k = 0usize;
    for root in 0..n {
        if parent[root] != usize::MAX {
            continue;
        }
        stack.push(root);
        while let Some(&top) = stack.last() {
            let child = head[top];
            if child != usize::MAX {
                head[top] = next[child];
                stack.push(child);
            } else {
                stack.pop();
                post_inv[top] = k;
                k += 1;
            }
        }
    }
    debug_assert_eq!(k, n);
    post_inv
}

#[inline(always)]
unsafe fn load_f64x2(ptr: *const f64) -> f64x2 {
    // SAFETY: caller guarantees `ptr` is valid for reading 2 contiguous `f64`s.
    f64x2::from_array(unsafe { core::ptr::read_unaligned(ptr as *const [f64; 2]) })
}

#[inline(always)]
unsafe fn store_f64x2(ptr: *mut f64, v: f64x2) {
    // SAFETY: caller guarantees `ptr` is valid for writing 2 contiguous `f64`s.
    unsafe { core::ptr::write_unaligned(ptr as *mut [f64; 2], v.to_array()) }
}

/// Lower-trapezoidal `f64x2` register-blocked GEMM kernel (`U = A * B^T`),
/// using 6x6 tiles (18 accumulators) on aarch64 and 6x3 tiles (9 accumulators)
/// on 16-register architectures / odd block-column tails.
/// `A` is `(nr x k_len)` column-major with stride `lda`, `B` is the top `nc`
/// rows of `A`, and `nr`, `nc` are multiples of 3 with `nr >= nc`.
#[inline(never)]
fn gemm_lower<const SUB_IN_PLACE: bool>(
    a: &[f64],
    lda: usize,
    k_len: usize,
    dst: &mut [f64],
    ldd: usize,
    nr: usize,
    nc: usize,
) {
    if k_len == 0 || nc == 0 {
        return;
    }
    assert!(nr % 3 == 0 && nc % 3 == 0 && nr >= nc);
    assert!((k_len - 1) * lda + nr <= a.len());
    assert!((nc - 1) * ldd + nr <= dst.len());

    let a_base = a.as_ptr();
    let d_base = dst.as_mut_ptr();

    // SAFETY: Entry assertions guarantee every offset `k * lda + row` for
    // `k < k_len, row < nr` is within `a`, and every offset `col * ldd + row`
    // for `col < nc, row < nr` is within `dst`.
    unsafe {
        let mut c = 0;

        #[cfg(target_arch = "aarch64")]
        while c + 6 <= nc {
            // 6x6 diagonal triangle (lower half: 21 entries).
            // Split into: top-left 3x3 diag, bottom-left 3x3 rect, bottom-right 3x3 diag.
            {
                let mut d00 = 0.0;
                let mut d10 = 0.0;
                let mut d20 = 0.0;
                let mut d11 = 0.0;
                let mut d21 = 0.0;
                let mut d22 = 0.0;
                let mut d33 = 0.0;
                let mut d43 = 0.0;
                let mut d53 = 0.0;
                let mut d44 = 0.0;
                let mut d54 = 0.0;
                let mut d55 = 0.0;
                let mut b00 = f64x2::ZERO;
                let mut b01 = f64x2::ZERO;
                let mut b02 = f64x2::ZERO;
                let mut s50 = 0.0;
                let mut s51 = 0.0;
                let mut s52 = 0.0;
                let mut ap = a_base.add(c);
                for _ in 0..k_len {
                    let x0 = *ap;
                    let x1 = *ap.add(1);
                    let x2 = *ap.add(2);
                    let y01 = load_f64x2(ap.add(3));
                    let x3 = *ap.add(3);
                    let x4 = *ap.add(4);
                    let x5 = *ap.add(5);
                    d00 += x0 * x0;
                    d10 += x1 * x0;
                    d20 += x2 * x0;
                    d11 += x1 * x1;
                    d21 += x2 * x1;
                    d22 += x2 * x2;
                    d33 += x3 * x3;
                    d43 += x4 * x3;
                    d53 += x5 * x3;
                    d44 += x4 * x4;
                    d54 += x5 * x4;
                    d55 += x5 * x5;
                    b00 = y01.mul_add(f64x2::splat(x0), b00);
                    b01 = y01.mul_add(f64x2::splat(x1), b01);
                    b02 = y01.mul_add(f64x2::splat(x2), b02);
                    s50 += x5 * x0;
                    s51 += x5 * x1;
                    s52 += x5 * x2;
                    ap = ap.add(lda);
                }
                let p0 = d_base.add(c * ldd + c);
                let p1 = d_base.add((c + 1) * ldd + c);
                let p2 = d_base.add((c + 2) * ldd + c);
                let p3 = d_base.add((c + 3) * ldd + c + 3);
                let p4 = d_base.add((c + 4) * ldd + c + 3);
                let p5 = d_base.add((c + 5) * ldd + c + 3);
                if SUB_IN_PLACE {
                    *p0 -= d00;
                    *p0.add(1) -= d10;
                    *p0.add(2) -= d20;
                    *p1.add(1) -= d11;
                    *p1.add(2) -= d21;
                    *p2.add(2) -= d22;
                    store_f64x2(p0.add(3), load_f64x2(p0.add(3)) - b00);
                    *p0.add(5) -= s50;
                    store_f64x2(p1.add(3), load_f64x2(p1.add(3)) - b01);
                    *p1.add(5) -= s51;
                    store_f64x2(p2.add(3), load_f64x2(p2.add(3)) - b02);
                    *p2.add(5) -= s52;
                    *p3 -= d33;
                    *p3.add(1) -= d43;
                    *p3.add(2) -= d53;
                    *p4.add(1) -= d44;
                    *p4.add(2) -= d54;
                    *p5.add(2) -= d55;
                } else {
                    *p0 = d00;
                    *p0.add(1) = d10;
                    *p0.add(2) = d20;
                    *p1.add(1) = d11;
                    *p1.add(2) = d21;
                    *p2.add(2) = d22;
                    store_f64x2(p0.add(3), b00);
                    *p0.add(5) = s50;
                    store_f64x2(p1.add(3), b01);
                    *p1.add(5) = s51;
                    store_f64x2(p2.add(3), b02);
                    *p2.add(5) = s52;
                    *p3 = d33;
                    *p3.add(1) = d43;
                    *p3.add(2) = d53;
                    *p4.add(1) = d44;
                    *p4.add(2) = d54;
                    *p5.add(2) = d55;
                }
            }

            // 6x6 tiles below diagonal: 18 f64x2 accumulators = 24 NEON registers.
            let mut r = c + 6;
            while r + 6 <= nr {
                let mut t00 = f64x2::ZERO;
                let mut t10 = f64x2::ZERO;
                let mut t20 = f64x2::ZERO;
                let mut t01 = f64x2::ZERO;
                let mut t11 = f64x2::ZERO;
                let mut t21 = f64x2::ZERO;
                let mut t02 = f64x2::ZERO;
                let mut t12 = f64x2::ZERO;
                let mut t22 = f64x2::ZERO;
                let mut t03 = f64x2::ZERO;
                let mut t13 = f64x2::ZERO;
                let mut t23 = f64x2::ZERO;
                let mut t04 = f64x2::ZERO;
                let mut t14 = f64x2::ZERO;
                let mut t24 = f64x2::ZERO;
                let mut t05 = f64x2::ZERO;
                let mut t15 = f64x2::ZERO;
                let mut t25 = f64x2::ZERO;
                let mut ap = a_base.add(r);
                let mut bp = a_base.add(c);
                for _ in 0..k_len {
                    let a0 = load_f64x2(ap);
                    let a1 = load_f64x2(ap.add(2));
                    let a2 = load_f64x2(ap.add(4));
                    let b0 = f64x2::splat(*bp);
                    let b1 = f64x2::splat(*bp.add(1));
                    let b2 = f64x2::splat(*bp.add(2));
                    let b3 = f64x2::splat(*bp.add(3));
                    let b4 = f64x2::splat(*bp.add(4));
                    let b5 = f64x2::splat(*bp.add(5));
                    t00 = a0.mul_add(b0, t00);
                    t10 = a1.mul_add(b0, t10);
                    t20 = a2.mul_add(b0, t20);
                    t01 = a0.mul_add(b1, t01);
                    t11 = a1.mul_add(b1, t11);
                    t21 = a2.mul_add(b1, t21);
                    t02 = a0.mul_add(b2, t02);
                    t12 = a1.mul_add(b2, t12);
                    t22 = a2.mul_add(b2, t22);
                    t03 = a0.mul_add(b3, t03);
                    t13 = a1.mul_add(b3, t13);
                    t23 = a2.mul_add(b3, t23);
                    t04 = a0.mul_add(b4, t04);
                    t14 = a1.mul_add(b4, t14);
                    t24 = a2.mul_add(b4, t24);
                    t05 = a0.mul_add(b5, t05);
                    t15 = a1.mul_add(b5, t15);
                    t25 = a2.mul_add(b5, t25);
                    ap = ap.add(lda);
                    bp = bp.add(lda);
                }
                for (col_delta, (v0, v1, v2)) in [
                    (0usize, (t00, t10, t20)),
                    (1, (t01, t11, t21)),
                    (2, (t02, t12, t22)),
                    (3, (t03, t13, t23)),
                    (4, (t04, t14, t24)),
                    (5, (t05, t15, t25)),
                ] {
                    let dp = d_base.add((c + col_delta) * ldd + r);
                    if SUB_IN_PLACE {
                        store_f64x2(dp, load_f64x2(dp) - v0);
                        store_f64x2(dp.add(2), load_f64x2(dp.add(2)) - v1);
                        store_f64x2(dp.add(4), load_f64x2(dp.add(4)) - v2);
                    } else {
                        store_f64x2(dp, v0);
                        store_f64x2(dp.add(2), v1);
                        store_f64x2(dp.add(4), v2);
                    }
                }
                r += 6;
            }

            if r < nr {
                let mut t00 = f64x2::ZERO;
                let mut t01 = f64x2::ZERO;
                let mut t02 = f64x2::ZERO;
                let mut t03 = f64x2::ZERO;
                let mut t04 = f64x2::ZERO;
                let mut t05 = f64x2::ZERO;
                let mut s20 = 0.0;
                let mut s21 = 0.0;
                let mut s22 = 0.0;
                let mut s23 = 0.0;
                let mut s24 = 0.0;
                let mut s25 = 0.0;
                let mut ap = a_base.add(r);
                let mut bp = a_base.add(c);
                for _ in 0..k_len {
                    let a0 = load_f64x2(ap);
                    let a2 = *ap.add(2);
                    let x0 = *bp;
                    let x1 = *bp.add(1);
                    let x2 = *bp.add(2);
                    let x3 = *bp.add(3);
                    let x4 = *bp.add(4);
                    let x5 = *bp.add(5);
                    t00 = a0.mul_add(f64x2::splat(x0), t00);
                    t01 = a0.mul_add(f64x2::splat(x1), t01);
                    t02 = a0.mul_add(f64x2::splat(x2), t02);
                    t03 = a0.mul_add(f64x2::splat(x3), t03);
                    t04 = a0.mul_add(f64x2::splat(x4), t04);
                    t05 = a0.mul_add(f64x2::splat(x5), t05);
                    s20 += a2 * x0;
                    s21 += a2 * x1;
                    s22 += a2 * x2;
                    s23 += a2 * x3;
                    s24 += a2 * x4;
                    s25 += a2 * x5;
                    ap = ap.add(lda);
                    bp = bp.add(lda);
                }
                for (col_delta, (v0, v2)) in [
                    (0usize, (t00, s20)),
                    (1, (t01, s21)),
                    (2, (t02, s22)),
                    (3, (t03, s23)),
                    (4, (t04, s24)),
                    (5, (t05, s25)),
                ] {
                    let dp = d_base.add((c + col_delta) * ldd + r);
                    if SUB_IN_PLACE {
                        store_f64x2(dp, load_f64x2(dp) - v0);
                        *dp.add(2) -= v2;
                    } else {
                        store_f64x2(dp, v0);
                        *dp.add(2) = v2;
                    }
                }
            }
            c += 6;
        }

        while c < nc {
            {
                let mut d00 = 0.0;
                let mut d10 = 0.0;
                let mut d20 = 0.0;
                let mut d11 = 0.0;
                let mut d21 = 0.0;
                let mut d22 = 0.0;
                let mut ap = a_base.add(c);
                for _ in 0..k_len {
                    let x0 = *ap;
                    let x1 = *ap.add(1);
                    let x2 = *ap.add(2);
                    d00 += x0 * x0;
                    d10 += x1 * x0;
                    d20 += x2 * x0;
                    d11 += x1 * x1;
                    d21 += x2 * x1;
                    d22 += x2 * x2;
                    ap = ap.add(lda);
                }
                let p0 = d_base.add(c * ldd + c);
                let p1 = d_base.add((c + 1) * ldd + c);
                let p2 = d_base.add((c + 2) * ldd + c);
                if SUB_IN_PLACE {
                    *p0 -= d00;
                    *p0.add(1) -= d10;
                    *p0.add(2) -= d20;
                    *p1.add(1) -= d11;
                    *p1.add(2) -= d21;
                    *p2.add(2) -= d22;
                } else {
                    *p0 = d00;
                    *p0.add(1) = d10;
                    *p0.add(2) = d20;
                    *p1.add(1) = d11;
                    *p1.add(2) = d21;
                    *p2.add(2) = d22;
                }
            }

            let mut r = c + 3;
            while r + 6 <= nr {
                let mut t00 = f64x2::ZERO;
                let mut t10 = f64x2::ZERO;
                let mut t20 = f64x2::ZERO;
                let mut t01 = f64x2::ZERO;
                let mut t11 = f64x2::ZERO;
                let mut t21 = f64x2::ZERO;
                let mut t02 = f64x2::ZERO;
                let mut t12 = f64x2::ZERO;
                let mut t22 = f64x2::ZERO;
                let mut ap = a_base.add(r);
                let mut bp = a_base.add(c);
                for _ in 0..k_len {
                    let a0 = load_f64x2(ap);
                    let a1 = load_f64x2(ap.add(2));
                    let a2 = load_f64x2(ap.add(4));
                    let b0 = f64x2::splat(*bp);
                    let b1 = f64x2::splat(*bp.add(1));
                    let b2 = f64x2::splat(*bp.add(2));
                    t00 = a0.mul_add(b0, t00);
                    t10 = a1.mul_add(b0, t10);
                    t20 = a2.mul_add(b0, t20);
                    t01 = a0.mul_add(b1, t01);
                    t11 = a1.mul_add(b1, t11);
                    t21 = a2.mul_add(b1, t21);
                    t02 = a0.mul_add(b2, t02);
                    t12 = a1.mul_add(b2, t12);
                    t22 = a2.mul_add(b2, t22);
                    ap = ap.add(lda);
                    bp = bp.add(lda);
                }
                for (col_delta, (v0, v1, v2)) in [
                    (0usize, (t00, t10, t20)),
                    (1, (t01, t11, t21)),
                    (2, (t02, t12, t22)),
                ] {
                    let dp = d_base.add((c + col_delta) * ldd + r);
                    if SUB_IN_PLACE {
                        store_f64x2(dp, load_f64x2(dp) - v0);
                        store_f64x2(dp.add(2), load_f64x2(dp.add(2)) - v1);
                        store_f64x2(dp.add(4), load_f64x2(dp.add(4)) - v2);
                    } else {
                        store_f64x2(dp, v0);
                        store_f64x2(dp.add(2), v1);
                        store_f64x2(dp.add(4), v2);
                    }
                }
                r += 6;
            }

            if r < nr {
                let mut t00 = f64x2::ZERO;
                let mut t01 = f64x2::ZERO;
                let mut t02 = f64x2::ZERO;
                let mut s20 = 0.0;
                let mut s21 = 0.0;
                let mut s22 = 0.0;
                let mut ap = a_base.add(r);
                let mut bp = a_base.add(c);
                for _ in 0..k_len {
                    let a0 = load_f64x2(ap);
                    let a2 = *ap.add(2);
                    let x0 = *bp;
                    let x1 = *bp.add(1);
                    let x2 = *bp.add(2);
                    t00 = a0.mul_add(f64x2::splat(x0), t00);
                    t01 = a0.mul_add(f64x2::splat(x1), t01);
                    t02 = a0.mul_add(f64x2::splat(x2), t02);
                    s20 += a2 * x0;
                    s21 += a2 * x1;
                    s22 += a2 * x2;
                    ap = ap.add(lda);
                    bp = bp.add(lda);
                }
                for (col_delta, (v0, v2)) in
                    [(0usize, (t00, s20)), (1, (t01, s21)), (2, (t02, s22))]
                {
                    let dp = d_base.add((c + col_delta) * ldd + r);
                    if SUB_IN_PLACE {
                        store_f64x2(dp, load_f64x2(dp) - v0);
                        *dp.add(2) -= v2;
                    } else {
                        store_f64x2(dp, v0);
                        *dp.add(2) = v2;
                    }
                }
            }
            c += 3;
        }
    }
}

/// Factor a dense supernode panel `panel` of shape `h x w` (column-major,
/// `h >= w`, both multiples of 3) in place using blocked Cholesky + TRSM +
/// register-blocked trailing updates.
fn factor_dense_panel(panel: &mut [f64], h: usize, w: usize, parallel: bool) -> bool {
    assert!(panel.len() >= h * w && h >= w);
    const NB: usize = 12; // 4 block-columns
    let mut b0 = 0;
    while b0 < w {
        let bw = (w - b0).min(NB);
        let p_base = panel.as_mut_ptr();
        // SAFETY: `panel.len() >= h * w` and all accesses stay within `0..w` cols, `0..h` rows.
        unsafe {
            for j in b0..(b0 + bw) {
                let jp = p_base.add(j * h);
                for k in b0..j {
                    let kp = p_base.add(k * h);
                    let ljk = *kp.add(j);
                    if ljk == 0.0 {
                        continue;
                    }
                    let v_neg_ljk = f64x2::splat(-ljk);
                    let mut r = j;
                    while r + 2 <= h {
                        store_f64x2(
                            jp.add(r),
                            load_f64x2(kp.add(r)).mul_add(v_neg_ljk, load_f64x2(jp.add(r))),
                        );
                        r += 2;
                    }
                    if r < h {
                        *jp.add(r) -= *kp.add(r) * ljk;
                    }
                }
                let v = *jp.add(j);
                if !v.is_finite() || v < 1e-6 {
                    return false;
                }
                let diag = v.sqrt();
                *jp.add(j) = diag;
                let inv = 1.0 / diag;
                let v_inv = f64x2::splat(inv);
                let mut r = j + 1;
                while r + 2 <= h {
                    store_f64x2(jp.add(r), load_f64x2(jp.add(r)) * v_inv);
                    r += 2;
                }
                if r < h {
                    *jp.add(r) *= inv;
                }
            }
        }

        let next_b = b0 + bw;
        if next_b < w {
            let split_col = next_b * h;
            let (left_cols, right_cols) = panel.split_at_mut(split_col);
            let a_slice = &left_cols[b0 * h + next_b..];
            let dst_slice = &mut right_cols[next_b..];
            let nr = h - next_b;
            let nc = w - next_b;
            if parallel && nr * nc * bw >= 40_000 {
                gemm_lower_parallel::<true>(a_slice, h, bw, dst_slice, h, nr, nc);
            } else {
                gemm_lower::<true>(a_slice, h, bw, dst_slice, h, nr, nc);
            }
        }
        b0 = next_b;
    }
    true
}

impl SparseFactor {
    #[cfg(test)]
    pub(super) fn new(cells: &[CellCoord], links: &[Link]) -> Self {
        Self::new_with_buf(cells, links, None)
    }

    pub(super) fn into_vals(self) -> Vec<f64> {
        self.vals
    }

    pub(super) fn new_with_buf(
        cells: &[CellCoord],
        links: &[Link],
        reuse_vals: Option<Vec<f64>>,
    ) -> Self {
        let n = cells.len();
        let mut old_to_new = order_nested_dissection(cells, links);
        let mut row_deg = vec![0usize; n];
        let mut lower_ptr = vec![0usize; n + 1];
        let mut lower_idx = Vec::with_capacity(links.len());
        let mut cur = vec![0usize; n];
        fill_lower_csr(
            n,
            &old_to_new,
            links,
            &mut row_deg,
            &mut lower_ptr,
            &mut lower_idx,
            &mut cur,
        );
        let mut parent0 = vec![usize::MAX; n];
        let mut ancestor = vec![usize::MAX; n];
        for i in 0..n {
            for &k in &lower_idx[lower_ptr[i]..lower_ptr[i + 1]] {
                let mut r = k;
                while r != usize::MAX && r != i {
                    let next = ancestor[r];
                    ancestor[r] = i;
                    if next == usize::MAX {
                        parent0[r] = i;
                    }
                    r = next;
                }
            }
        }
        let post_inv = etree_postorder(&parent0);
        for p in &mut old_to_new {
            *p = post_inv[*p];
        }
        // Postordering preserves the elimination tree up to relabeling.
        let mut parent = vec![usize::MAX; n];
        for j in 0..n {
            let p = parent0[j];
            if p != usize::MAX {
                parent[post_inv[j]] = post_inv[p];
            }
        }
        fill_lower_csr(
            n,
            &old_to_new,
            links,
            &mut row_deg,
            &mut lower_ptr,
            &mut lower_idx,
            &mut cur,
        );

        // Pass 1: column counts of L (strictly below diagonal).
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

        // Detect relaxed supernodes directly from `parent` and `col_count`
        // before constructing off-diagonal row lists, avoiding the unused
        // internal-column entries of full CSC `row_idx`.
        let mut sn_col_start = Vec::new();
        let mut col_to_sn = vec![0usize; n];
        let mut sn_row_ptr = Vec::new();
        let mut sn_val_ptr = Vec::new();
        let mut total_rows = 0usize;
        let mut total_vals = 0usize;

        let mut j = 0;
        while j < n {
            let sn = sn_col_start.len();
            sn_col_start.push(j);
            let mut s = 1;
            let mut extra_zeros = 0usize;
            while j + s < n && parent[j + s - 1] == j + s {
                let d_prev = col_count[j + s - 1];
                let d_next = col_count[j + s];
                let diff = (d_next + 1).saturating_sub(d_prev);
                let added = s * diff;
                if extra_zeros + added > RELAX_ZEROS {
                    break;
                }
                extra_zeros += added;
                s += 1;
            }
            for col in j..(j + s) {
                col_to_sn[col] = sn;
            }
            let last_col = j + s - 1;
            let m_off = col_count[last_col];
            sn_row_ptr.push(total_rows);
            total_rows += m_off;
            let h = 3 * (s + m_off);
            let w = 3 * s;
            sn_val_ptr.push(total_vals);
            total_vals += h * w;
            j += s;
        }
        let num_sn = sn_col_start.len();
        sn_col_start.push(n);
        sn_row_ptr.push(total_rows);
        sn_val_ptr.push(total_vals);

        // Pass 2: fill only supernode off-diagonal row lists (strictly sorted)
        // by hopping directly from each supernode's last column to its parent.
        let mut sn_rows = vec![0usize; total_rows];
        let mut sn_fill = sn_row_ptr[..num_sn].to_vec();
        let mut sn_mark = vec![usize::MAX; num_sn];
        for i in 0..n {
            for &k in &lower_idx[lower_ptr[i]..lower_ptr[i + 1]] {
                let mut curr = k;
                while curr != usize::MAX {
                    let sn = col_to_sn[curr];
                    let last = sn_col_start[sn + 1] - 1;
                    if i <= last || sn_mark[sn] == i {
                        break;
                    }
                    sn_mark[sn] = i;
                    sn_rows[sn_fill[sn]] = i;
                    sn_fill[sn] += 1;
                    curr = parent[last];
                }
            }
        }

        let mut sn_parent = vec![usize::MAX; num_sn];
        let mut max_off_h = 0usize;
        for sn in 0..num_sn {
            let r0 = sn_row_ptr[sn];
            let r1 = sn_row_ptr[sn + 1];
            max_off_h = max_off_h.max(3 * (r1 - r0));
            if r0 < r1 {
                sn_parent[sn] = col_to_sn[sn_rows[r0]];
            }
        }

        let vals = match reuse_vals {
            Some(mut buf) => {
                buf.clear();
                buf.resize(total_vals, 0.0);
                buf
            }
            None => vec![0.0; total_vals],
        };

        Self {
            n,
            old_to_new,
            num_sn,
            max_off_h,
            sn_col_start,
            sn_parent,
            col_to_sn,
            sn_row_ptr,
            sn_rows,
            sn_val_ptr,
            vals,
        }
    }

    pub(super) fn add_link(&mut self, link: Link, width: f64, stiffness: [f64; 3]) {
        let modes = link.modes(width);
        let pa = self.old_to_new[link.a];
        let sn_a = self.col_to_sn[pa];
        let c0_a = self.sn_col_start[sn_a];
        let c1_a = self.sn_col_start[sn_a + 1];
        let s_a = c1_a - c0_a;
        let r0_a = self.sn_row_ptr[sn_a];
        let r1_a = self.sn_row_ptr[sn_a + 1];
        let h_a = 3 * (s_a + (r1_a - r0_a));
        let lc_a = pa - c0_a;
        let base_a = self.sn_val_ptr[sn_a] + 3 * lc_a * h_a + 3 * lc_a;

        let pb_info = match link.b {
            End::Node(b) => {
                let pb = self.old_to_new[b];
                let sn_b = self.col_to_sn[pb];
                let c0_b = self.sn_col_start[sn_b];
                let c1_b = self.sn_col_start[sn_b + 1];
                let s_b = c1_b - c0_b;
                let r0_b = self.sn_row_ptr[sn_b];
                let r1_b = self.sn_row_ptr[sn_b + 1];
                let h_b = 3 * (s_b + (r1_b - r0_b));
                let lc_b = pb - c0_b;
                let base_b = self.sn_val_ptr[sn_b] + 3 * lc_b * h_b + 3 * lc_b;

                let (hi, a_is_hi, sn_lo, c0_lo, c1_lo, s_lo, r0_lo, r1_lo, h_lo, lc_lo) = if pa > pb
                {
                    (pa, true, sn_b, c0_b, c1_b, s_b, r0_b, r1_b, h_b, lc_b)
                } else {
                    (pb, false, sn_a, c0_a, c1_a, s_a, r0_a, r1_a, h_a, lc_a)
                };
                let lr_lo = if hi < c1_lo {
                    hi - c0_lo
                } else {
                    s_lo + self.sn_rows[r0_lo..r1_lo]
                        .binary_search(&hi)
                        .expect("link present in symbolic supernode pattern")
                };
                let base_off = self.sn_val_ptr[sn_lo] + 3 * lc_lo * h_lo + 3 * lr_lo;
                Some((base_b, h_b, base_off, h_lo, a_is_hi))
            }
            End::Bank(_) => None,
        };

        for (mode, k) in modes.into_iter().zip(stiffness) {
            if k == 0.0 {
                continue;
            }
            let ma = [mode[0], mode[1], mode[2]];
            for c in 0..3 {
                let mc = ma[c] * k;
                if mc == 0.0 {
                    continue;
                }
                let col_off = base_a + c * h_a;
                for r in c..3 {
                    self.vals[col_off + r] += mc * ma[r];
                }
            }
            if let Some((base_b, h_b, base_off, h_lo, a_is_hi)) = pb_info {
                let mb = [mode[3], mode[4], mode[5]];
                for c in 0..3 {
                    let mc = mb[c] * k;
                    if mc == 0.0 {
                        continue;
                    }
                    let col_off = base_b + c * h_b;
                    for r in c..3 {
                        self.vals[col_off + r] += mc * mb[r];
                    }
                }
                let (row_m, col_m) = if a_is_hi { (ma, mb) } else { (mb, ma) };
                for c in 0..3 {
                    let mc = col_m[c] * k;
                    if mc == 0.0 {
                        continue;
                    }
                    let col_off = base_off + c * h_lo;
                    self.vals[col_off] += mc * row_m[0];
                    self.vals[col_off + 1] += mc * row_m[1];
                    self.vals[col_off + 2] += mc * row_m[2];
                }
            }
        }
    }

    /// Left-looking supernodal Cholesky factorization.
    ///
    /// When bounded 2-thread execution is enabled on a large postordered mesh,
    /// factors two independent elimination-tree subtrees concurrently and splits
    /// large top-separator GEMM updates across column panels while preserving the
    /// exact sequential update order and bit-identical floating-point results.
    pub(super) fn factor(&mut self) -> bool {
        let num_sn = self.num_sn;
        let mut head = vec![usize::MAX; num_sn];
        let mut next = vec![usize::MAX; num_sn];
        let mut pos = vec![0usize; num_sn];

        // Choose a complete postordered subtree `B = b_lo..=b_hi` such that
        // `A = 0..b_lo` and `B` have zero mutual elimination-tree dependencies
        // and roughly balanced work, leaving `(b_hi + 1)..num_sn` as the shared
        // top separator.
        let parallel_split = if engine_core::parallel::enabled() && self.vals.len() >= 16_000 {
            let mut sub_cost = vec![0u64; num_sn];
            let mut sub_lo = vec![0usize; num_sn];
            let mut total_cost = 0u64;
            for sn in 0..num_sn {
                let s = self.sn_col_start[sn + 1] - self.sn_col_start[sn];
                let m = s + (self.sn_row_ptr[sn + 1] - self.sn_row_ptr[sn]);
                let w = (s as u64) * (m as u64) * (m as u64);
                sub_cost[sn] = w;
                sub_lo[sn] = sn;
                total_cost += w;
            }
            for sn in 0..num_sn {
                let p = self.sn_parent[sn];
                if p != usize::MAX {
                    sub_cost[p] += sub_cost[sn];
                    sub_lo[p] = sub_lo[p].min(sub_lo[sn]);
                }
            }
            let mut best: Option<(u64, usize, usize)> = None;
            let mut prefix_cost = 0u64;
            let mut prefix_costs = vec![0u64; num_sn + 1];
            for sn in 0..num_sn {
                let s = self.sn_col_start[sn + 1] - self.sn_col_start[sn];
                let m = s + (self.sn_row_ptr[sn + 1] - self.sn_row_ptr[sn]);
                prefix_cost += (s as u64) * (m as u64) * (m as u64);
                prefix_costs[sn + 1] = prefix_cost;
            }
            for b_hi in 0..num_sn {
                let b_lo = sub_lo[b_hi];
                if b_lo == 0 {
                    continue;
                }
                let cost_a = prefix_costs[b_lo];
                let cost_b = sub_cost[b_hi];
                let min_ab = cost_a.min(cost_b);
                if min_ab * 8 >= total_cost && best.is_none_or(|(best_min, _, _)| min_ab > best_min)
                {
                    best = Some((min_ab, b_lo, b_hi));
                }
            }
            best.map(|(_, b_lo, b_hi)| (b_lo, b_hi))
        } else {
            None
        };

        let sep_start = if let Some((b_lo, b_hi)) = parallel_split {
            let split_v = self.sn_val_ptr[b_lo];
            let end_b_v = self.sn_val_ptr[b_hi + 1];
            let (vals_a, rest) = self.vals.split_at_mut(split_v);
            let vals_b = &mut rest[..end_b_v - split_v];
            let sn_col_start = &self.sn_col_start;
            let col_to_sn = &self.col_to_sn;
            let sn_row_ptr = &self.sn_row_ptr;
            let sn_rows = &self.sn_rows;
            let sn_val_ptr = &self.sn_val_ptr;
            let n = self.n;
            let (res_a, res_b) = engine_core::parallel::join(
                || {
                    factor_subtree_range(
                        0,
                        b_lo,
                        0,
                        n,
                        sn_col_start,
                        col_to_sn,
                        sn_row_ptr,
                        sn_rows,
                        sn_val_ptr,
                        vals_a,
                    )
                },
                || {
                    factor_subtree_range(
                        b_lo,
                        b_hi + 1,
                        split_v,
                        n,
                        sn_col_start,
                        col_to_sn,
                        sn_row_ptr,
                        sn_rows,
                        sn_val_ptr,
                        vals_b,
                    )
                },
            );
            let (Some(out_a), Some(out_b)) = (res_a, res_b) else {
                return false;
            };
            // Push outgoing updates from `A` then `B` in strict original order so
            // every separator `head[target]` list matches sequential factorization.
            for (k_sn, target, p) in out_a.into_iter().chain(out_b) {
                pos[k_sn] = p;
                next[k_sn] = head[target];
                head[target] = k_sn;
            }
            b_hi + 1
        } else {
            0
        };

        let mut row_slot = vec![0u32; self.n];
        let mut map = Vec::<u32>::new();
        let mut work = Vec::<f64>::new();
        let parallel_sep = engine_core::parallel::enabled();

        for j_sn in sep_start..num_sn {
            let j_c0 = self.sn_col_start[j_sn];
            let j_c1 = self.sn_col_start[j_sn + 1];
            let s_j = j_c1 - j_c0;
            let w_j = 3 * s_j;
            let j_r0 = self.sn_row_ptr[j_sn];
            let j_r1 = self.sn_row_ptr[j_sn + 1];
            let m_off_j = j_r1 - j_r0;
            let m_j = s_j + m_off_j;
            let h_j = 3 * m_j;
            let j_v0 = self.sn_val_ptr[j_sn];

            let mut k_sn = head[j_sn];
            if k_sn != usize::MAX {
                for q in 0..s_j {
                    row_slot[j_c0 + q] = q as u32;
                }
                for (idx, &r) in self.sn_rows[j_r0..j_r1].iter().enumerate() {
                    row_slot[r] = (s_j + idx) as u32;
                }
            }

            while k_sn != usize::MAX {
                let next_k = next[k_sn];
                let k_r0 = self.sn_row_ptr[k_sn];
                let k_r1 = self.sn_row_ptr[k_sn + 1];
                let k_m_off = k_r1 - k_r0;
                let s_k = self.sn_col_start[k_sn + 1] - self.sn_col_start[k_sn];
                let w_k = 3 * s_k;
                let h_k = 3 * (s_k + k_m_off);
                let p0 = pos[k_sn];
                let mut p1 = p0 + 1;
                while p1 < k_m_off && self.sn_rows[k_r0 + p1] < j_c1 {
                    p1 += 1;
                }
                let n_cols_hit = p1 - p0;
                let n_rows_hit = k_m_off - p0;
                let nc = 3 * n_cols_hit;
                let nr = 3 * n_rows_hit;

                map.clear();
                let first_slot = row_slot[self.sn_rows[k_r0 + p0]];
                let mut contiguous = true;
                for idx in 0..n_rows_hit {
                    let sl = row_slot[self.sn_rows[k_r0 + p0 + idx]];
                    if sl != first_slot + idx as u32 {
                        contiguous = false;
                    }
                    map.push(sl);
                }

                let k_a_start = self.sn_val_ptr[k_sn] + 3 * (s_k + p0);
                let (left_vals, right_vals) = self.vals.split_at_mut(j_v0);
                let a_slice = &left_vals[k_a_start..];
                let j_panel = &mut right_vals[..h_j * w_j];

                if contiguous {
                    let dst_off = 3 * first_slot as usize;
                    let dst_slice = &mut j_panel[dst_off * h_j + dst_off..];
                    if parallel_sep && nr * nc * w_k >= 40_000 {
                        gemm_lower_parallel::<true>(a_slice, h_k, w_k, dst_slice, h_j, nr, nc);
                    } else {
                        gemm_lower::<true>(a_slice, h_k, w_k, dst_slice, h_j, nr, nc);
                    }
                } else {
                    if work.len() < nr * nc {
                        work.resize(nr * nc, 0.0);
                    }
                    if parallel_sep && nr * nc * w_k >= 40_000 {
                        gemm_lower_parallel::<false>(
                            a_slice,
                            h_k,
                            w_k,
                            &mut work[..nr * nc],
                            nr,
                            nr,
                            nc,
                        );
                    } else {
                        gemm_lower::<false>(a_slice, h_k, w_k, &mut work[..nr * nc], nr, nr, nc);
                    }
                    assert!(map.len() >= n_rows_hit);
                    assert!(map[n_cols_hit - 1] < s_j as u32);
                    assert!(map[n_rows_hit - 1] < m_j as u32);
                    let jp = j_panel.as_mut_ptr();
                    let wp = work.as_ptr();
                    let mp = map.as_ptr();
                    // SAFETY: `map` is strictly increasing with `map[n_cols_hit - 1] < s_j`
                    // and `map[n_rows_hit - 1] < m_j`, so every destination offset is inside
                    // `j_panel` (`h_j * w_j`) and every source offset is inside `work` (`nr * nc`).
                    unsafe {
                        for bc in 0..n_cols_hit {
                            let dst_c = 3 * (*mp.add(bc) as usize);
                            let u_c = 3 * bc;
                            // Diagonal 3x3 block (lower triangle).
                            let d0 = jp.add(dst_c * h_j + dst_c);
                            let u0 = wp.add(u_c * nr + u_c);
                            *d0 -= *u0;
                            *d0.add(1) -= *u0.add(1);
                            *d0.add(2) -= *u0.add(2);
                            let d1 = d0.add(h_j);
                            let u1 = u0.add(nr);
                            *d1.add(1) -= *u1.add(1);
                            *d1.add(2) -= *u1.add(2);
                            let d2 = d1.add(h_j);
                            let u2 = u1.add(nr);
                            *d2.add(2) -= *u2.add(2);
                            // Strictly below-diagonal 3x3 blocks.
                            let col0_j = jp.add(dst_c * h_j);
                            let col1_j = col0_j.add(h_j);
                            let col2_j = col1_j.add(h_j);
                            let col0_u = wp.add(u_c * nr);
                            let col1_u = col0_u.add(nr);
                            let col2_u = col1_u.add(nr);
                            for br in (bc + 1)..n_rows_hit {
                                let dst_r = 3 * (*mp.add(br) as usize);
                                let u_r = 3 * br;
                                store_f64x2(
                                    col0_j.add(dst_r),
                                    load_f64x2(col0_j.add(dst_r)) - load_f64x2(col0_u.add(u_r)),
                                );
                                *col0_j.add(dst_r + 2) -= *col0_u.add(u_r + 2);
                                store_f64x2(
                                    col1_j.add(dst_r),
                                    load_f64x2(col1_j.add(dst_r)) - load_f64x2(col1_u.add(u_r)),
                                );
                                *col1_j.add(dst_r + 2) -= *col1_u.add(u_r + 2);
                                store_f64x2(
                                    col2_j.add(dst_r),
                                    load_f64x2(col2_j.add(dst_r)) - load_f64x2(col2_u.add(u_r)),
                                );
                                *col2_j.add(dst_r + 2) -= *col2_u.add(u_r + 2);
                            }
                        }
                    }
                }

                pos[k_sn] = p1;
                if p1 < k_m_off {
                    let next_sn = self.col_to_sn[self.sn_rows[k_r0 + p1]];
                    next[k_sn] = head[next_sn];
                    head[next_sn] = k_sn;
                }
                k_sn = next_k;
            }

            if !factor_dense_panel(
                &mut self.vals[j_v0..j_v0 + h_j * w_j],
                h_j,
                w_j,
                parallel_sep,
            ) {
                return false;
            }

            if m_off_j > 0 {
                pos[j_sn] = 0;
                let target = self.col_to_sn[self.sn_rows[j_r0]];
                next[j_sn] = head[target];
                head[target] = j_sn;
            }
        }
        true
    }

    #[inline(always)]
    fn forward_solve_supernode(&self, sn: usize, x: &mut [f64], tmp: &mut Vec<f64>) {
        let c0 = self.sn_col_start[sn];
        let s = self.sn_col_start[sn + 1] - c0;
        let r0 = self.sn_row_ptr[sn];
        let r1 = self.sn_row_ptr[sn + 1];
        let m_off = r1 - r0;
        let panel = &self.vals[self.sn_val_ptr[sn]..self.sn_val_ptr[sn + 1]];
        let x_base = 3 * c0;

        if s == 1 {
            let h = 3 * (1 + m_off);
            let p_ptr = panel.as_ptr();
            let x_ptr = x.as_mut_ptr();
            // SAFETY: `panel` has `3 * h` elements (`h = 3 + 3 * m_off`), `x` has `3 * n`,
            // and every `row` in `sn_rows[r0..r1]` satisfies `row < self.n`.
            unsafe {
                let y0 = *x_ptr.add(x_base) / *p_ptr;
                let y1 = (*x_ptr.add(x_base + 1) - *p_ptr.add(1) * y0) / *p_ptr.add(h + 1);
                let y2 = (*x_ptr.add(x_base + 2) - *p_ptr.add(2) * y0 - *p_ptr.add(h + 2) * y1)
                    / *p_ptr.add(2 * h + 2);
                *x_ptr.add(x_base) = y0;
                *x_ptr.add(x_base + 1) = y1;
                *x_ptr.add(x_base + 2) = y2;
                let mut p0 = p_ptr.add(3);
                let mut p1 = p_ptr.add(h + 3);
                let mut p2 = p_ptr.add(2 * h + 3);
                for &row in &self.sn_rows[r0..r1] {
                    let dst = x_ptr.add(3 * row);
                    *dst -= *p0 * y0 + *p1 * y1 + *p2 * y2;
                    *dst.add(1) -= *p0.add(1) * y0 + *p1.add(1) * y1 + *p2.add(1) * y2;
                    *dst.add(2) -= *p0.add(2) * y0 + *p1.add(2) * y1 + *p2.add(2) * y2;
                    p0 = p0.add(3);
                    p1 = p1.add(3);
                    p2 = p2.add(3);
                }
            }
            return;
        }

        let w = 3 * s;
        let h = 3 * (s + m_off);
        let p_ptr = panel.as_ptr();
        let x_ptr = x.as_mut_ptr();
        // SAFETY: `panel` has `h * w` elements and `x` has `3 * n` elements.
        unsafe {
            for j in 0..w {
                let cp = p_ptr.add(j * h);
                let yj = *x_ptr.add(x_base + j) / *cp.add(j);
                *x_ptr.add(x_base + j) = yj;
                if yj == 0.0 {
                    continue;
                }
                let v_yj = f64x2::splat(yj);
                let mut r = j + 1;
                while r + 2 <= w {
                    let xp = x_ptr.add(x_base + r);
                    store_f64x2(xp, load_f64x2(xp) - load_f64x2(cp.add(r)) * v_yj);
                    r += 2;
                }
                if r < w {
                    *x_ptr.add(x_base + r) -= *cp.add(r) * yj;
                }
            }
        }

        if m_off > 0 {
            let off_h = 3 * m_off;
            debug_assert!(tmp.len() >= off_h);
            let t_ptr = tmp.as_mut_ptr();
            // SAFETY: `tmp` was preallocated to `max_off_h >= off_h` and `panel` has `w` cols of height `h = w + off_h`.
            unsafe {
                // `w = 3 * s` with `s >= 2`, so `w >= 6`. Initialize `tmp` on the first
                // 3 columns instead of zeroing first, then accumulate in 6-column tiles.
                let y0 = *x_ptr.add(x_base);
                let y1 = *x_ptr.add(x_base + 1);
                let y2 = *x_ptr.add(x_base + 2);
                let vy0 = f64x2::splat(y0);
                let vy1 = f64x2::splat(y1);
                let vy2 = f64x2::splat(y2);
                let cp0 = p_ptr.add(w);
                let cp1 = cp0.add(h);
                let cp2 = cp1.add(h);
                let mut r = 0;
                while r + 2 <= off_h {
                    let acc = load_f64x2(cp0.add(r)) * vy0;
                    let acc = load_f64x2(cp1.add(r)).mul_add(vy1, acc);
                    let acc = load_f64x2(cp2.add(r)).mul_add(vy2, acc);
                    store_f64x2(t_ptr.add(r), acc);
                    r += 2;
                }
                if r < off_h {
                    *t_ptr.add(r) = *cp0.add(r) * y0 + *cp1.add(r) * y1 + *cp2.add(r) * y2;
                }

                let mut j = 3;
                while j + 6 <= w {
                    let y0 = *x_ptr.add(x_base + j);
                    let y1 = *x_ptr.add(x_base + j + 1);
                    let y2 = *x_ptr.add(x_base + j + 2);
                    let y3 = *x_ptr.add(x_base + j + 3);
                    let y4 = *x_ptr.add(x_base + j + 4);
                    let y5 = *x_ptr.add(x_base + j + 5);
                    let vy0 = f64x2::splat(y0);
                    let vy1 = f64x2::splat(y1);
                    let vy2 = f64x2::splat(y2);
                    let vy3 = f64x2::splat(y3);
                    let vy4 = f64x2::splat(y4);
                    let vy5 = f64x2::splat(y5);
                    let cp0 = p_ptr.add(j * h + w);
                    let cp1 = cp0.add(h);
                    let cp2 = cp1.add(h);
                    let cp3 = cp2.add(h);
                    let cp4 = cp3.add(h);
                    let cp5 = cp4.add(h);
                    let mut r = 0;
                    while r + 2 <= off_h {
                        let tp = t_ptr.add(r);
                        let acc = load_f64x2(cp0.add(r)).mul_add(vy0, load_f64x2(tp));
                        let acc = load_f64x2(cp1.add(r)).mul_add(vy1, acc);
                        let acc = load_f64x2(cp2.add(r)).mul_add(vy2, acc);
                        let acc = load_f64x2(cp3.add(r)).mul_add(vy3, acc);
                        let acc = load_f64x2(cp4.add(r)).mul_add(vy4, acc);
                        let acc = load_f64x2(cp5.add(r)).mul_add(vy5, acc);
                        store_f64x2(tp, acc);
                        r += 2;
                    }
                    if r < off_h {
                        *t_ptr.add(r) += *cp0.add(r) * y0
                            + *cp1.add(r) * y1
                            + *cp2.add(r) * y2
                            + *cp3.add(r) * y3
                            + *cp4.add(r) * y4
                            + *cp5.add(r) * y5;
                    }
                    j += 6;
                }
                while j + 3 <= w {
                    let y0 = *x_ptr.add(x_base + j);
                    let y1 = *x_ptr.add(x_base + j + 1);
                    let y2 = *x_ptr.add(x_base + j + 2);
                    let vy0 = f64x2::splat(y0);
                    let vy1 = f64x2::splat(y1);
                    let vy2 = f64x2::splat(y2);
                    let cp0 = p_ptr.add(j * h + w);
                    let cp1 = cp0.add(h);
                    let cp2 = cp1.add(h);
                    let mut r = 0;
                    while r + 2 <= off_h {
                        let tp = t_ptr.add(r);
                        let acc = load_f64x2(cp0.add(r)).mul_add(vy0, load_f64x2(tp));
                        let acc = load_f64x2(cp1.add(r)).mul_add(vy1, acc);
                        let acc = load_f64x2(cp2.add(r)).mul_add(vy2, acc);
                        store_f64x2(tp, acc);
                        r += 2;
                    }
                    if r < off_h {
                        *t_ptr.add(r) += *cp0.add(r) * y0 + *cp1.add(r) * y1 + *cp2.add(r) * y2;
                    }
                    j += 3;
                }
                let mut src = t_ptr;
                for &row in &self.sn_rows[r0..r1] {
                    let dst = x_ptr.add(3 * row);
                    *dst -= *src;
                    *dst.add(1) -= *src.add(1);
                    *dst.add(2) -= *src.add(2);
                    src = src.add(3);
                }
            }
        }
    }

    fn forward_solve_permuted(&self, x: &mut [f64], tmp: &mut Vec<f64>) {
        assert!(x.len() >= self.n * 3);
        for sn in 0..self.num_sn {
            self.forward_solve_supernode(sn, x, tmp);
        }
    }

    fn backward_solve_permuted(&self, x: &mut [f64], tmp: &mut Vec<f64>) {
        assert!(x.len() >= self.n * 3);
        for sn in (0..self.num_sn).rev() {
            let c0 = self.sn_col_start[sn];
            let s = self.sn_col_start[sn + 1] - c0;
            let r0 = self.sn_row_ptr[sn];
            let r1 = self.sn_row_ptr[sn + 1];
            let m_off = r1 - r0;
            let panel = &self.vals[self.sn_val_ptr[sn]..self.sn_val_ptr[sn + 1]];
            let x_base = 3 * c0;

            if s == 1 {
                let h = 3 * (1 + m_off);
                let p_ptr = panel.as_ptr();
                let x_ptr = x.as_mut_ptr();
                // SAFETY: `panel` has `3 * h` elements (`h = 3 + 3 * m_off`), `x` has `3 * n`,
                // and every `row` in `sn_rows[r0..r1]` satisfies `row < self.n`.
                unsafe {
                    let mut v0 = *x_ptr.add(x_base);
                    let mut v1 = *x_ptr.add(x_base + 1);
                    let mut v2 = *x_ptr.add(x_base + 2);
                    let mut p0 = p_ptr.add(3);
                    let mut p1 = p_ptr.add(h + 3);
                    let mut p2 = p_ptr.add(2 * h + 3);
                    for &row in &self.sn_rows[r0..r1] {
                        let src = x_ptr.add(3 * row);
                        let x0 = *src;
                        let x1 = *src.add(1);
                        let x2 = *src.add(2);
                        v0 -= *p0 * x0 + *p0.add(1) * x1 + *p0.add(2) * x2;
                        v1 -= *p1 * x0 + *p1.add(1) * x1 + *p1.add(2) * x2;
                        v2 -= *p2 * x0 + *p2.add(1) * x1 + *p2.add(2) * x2;
                        p0 = p0.add(3);
                        p1 = p1.add(3);
                        p2 = p2.add(3);
                    }
                    v2 /= *p_ptr.add(2 * h + 2);
                    v1 = (v1 - *p_ptr.add(h + 2) * v2) / *p_ptr.add(h + 1);
                    v0 = (v0 - *p_ptr.add(2) * v2 - *p_ptr.add(1) * v1) / *p_ptr;
                    *x_ptr.add(x_base) = v0;
                    *x_ptr.add(x_base + 1) = v1;
                    *x_ptr.add(x_base + 2) = v2;
                }
                continue;
            }

            let w = 3 * s;
            let h = 3 * (s + m_off);
            let p_ptr = panel.as_ptr();
            let x_ptr = x.as_mut_ptr();

            if m_off > 0 {
                let off_h = 3 * m_off;
                debug_assert!(tmp.len() >= off_h);
                let t_ptr = tmp.as_mut_ptr();
                // SAFETY: `tmp` was preallocated to `max_off_h >= off_h` and `panel` has `w` cols of height `h = w + off_h`.
                unsafe {
                    let mut dst = t_ptr;
                    for &row in &self.sn_rows[r0..r1] {
                        let src = x_ptr.add(3 * row);
                        *dst = *src;
                        *dst.add(1) = *src.add(1);
                        *dst.add(2) = *src.add(2);
                        dst = dst.add(3);
                    }
                    let mut j = 0;
                    while j + 6 <= w {
                        let cp0 = p_ptr.add(j * h + w);
                        let cp1 = cp0.add(h);
                        let cp2 = cp1.add(h);
                        let cp3 = cp2.add(h);
                        let cp4 = cp3.add(h);
                        let cp5 = cp4.add(h);
                        let mut a0 = f64x2::ZERO;
                        let mut a1 = f64x2::ZERO;
                        let mut a2 = f64x2::ZERO;
                        let mut a3 = f64x2::ZERO;
                        let mut a4 = f64x2::ZERO;
                        let mut a5 = f64x2::ZERO;
                        let mut r = 0;
                        while r + 2 <= off_h {
                            let tv = load_f64x2(t_ptr.add(r));
                            a0 = load_f64x2(cp0.add(r)).mul_add(tv, a0);
                            a1 = load_f64x2(cp1.add(r)).mul_add(tv, a1);
                            a2 = load_f64x2(cp2.add(r)).mul_add(tv, a2);
                            a3 = load_f64x2(cp3.add(r)).mul_add(tv, a3);
                            a4 = load_f64x2(cp4.add(r)).mul_add(tv, a4);
                            a5 = load_f64x2(cp5.add(r)).mul_add(tv, a5);
                            r += 2;
                        }
                        let [s0a, s0b] = a0.to_array();
                        let [s1a, s1b] = a1.to_array();
                        let [s2a, s2b] = a2.to_array();
                        let [s3a, s3b] = a3.to_array();
                        let [s4a, s4b] = a4.to_array();
                        let [s5a, s5b] = a5.to_array();
                        let mut sum0 = s0a + s0b;
                        let mut sum1 = s1a + s1b;
                        let mut sum2 = s2a + s2b;
                        let mut sum3 = s3a + s3b;
                        let mut sum4 = s4a + s4b;
                        let mut sum5 = s5a + s5b;
                        if r < off_h {
                            let tr = *t_ptr.add(r);
                            sum0 += *cp0.add(r) * tr;
                            sum1 += *cp1.add(r) * tr;
                            sum2 += *cp2.add(r) * tr;
                            sum3 += *cp3.add(r) * tr;
                            sum4 += *cp4.add(r) * tr;
                            sum5 += *cp5.add(r) * tr;
                        }
                        *x_ptr.add(x_base + j) -= sum0;
                        *x_ptr.add(x_base + j + 1) -= sum1;
                        *x_ptr.add(x_base + j + 2) -= sum2;
                        *x_ptr.add(x_base + j + 3) -= sum3;
                        *x_ptr.add(x_base + j + 4) -= sum4;
                        *x_ptr.add(x_base + j + 5) -= sum5;
                        j += 6;
                    }
                    while j + 3 <= w {
                        let cp0 = p_ptr.add(j * h + w);
                        let cp1 = cp0.add(h);
                        let cp2 = cp1.add(h);
                        let mut a0 = f64x2::ZERO;
                        let mut a1 = f64x2::ZERO;
                        let mut a2 = f64x2::ZERO;
                        let mut r = 0;
                        while r + 2 <= off_h {
                            let tv = load_f64x2(t_ptr.add(r));
                            a0 = load_f64x2(cp0.add(r)).mul_add(tv, a0);
                            a1 = load_f64x2(cp1.add(r)).mul_add(tv, a1);
                            a2 = load_f64x2(cp2.add(r)).mul_add(tv, a2);
                            r += 2;
                        }
                        let [s0a, s0b] = a0.to_array();
                        let [s1a, s1b] = a1.to_array();
                        let [s2a, s2b] = a2.to_array();
                        let mut sum0 = s0a + s0b;
                        let mut sum1 = s1a + s1b;
                        let mut sum2 = s2a + s2b;
                        if r < off_h {
                            let tr = *t_ptr.add(r);
                            sum0 += *cp0.add(r) * tr;
                            sum1 += *cp1.add(r) * tr;
                            sum2 += *cp2.add(r) * tr;
                        }
                        *x_ptr.add(x_base + j) -= sum0;
                        *x_ptr.add(x_base + j + 1) -= sum1;
                        *x_ptr.add(x_base + j + 2) -= sum2;
                        j += 3;
                    }
                }
            }

            // SAFETY: `panel` has `h * w` elements and `x_base + w <= x.len()`.
            unsafe {
                for j in (0..w).rev() {
                    let cp = p_ptr.add(j * h);
                    let mut acc = f64x2::ZERO;
                    let mut r = j + 1;
                    while r + 2 <= w {
                        acc = load_f64x2(cp.add(r)).mul_add(load_f64x2(x_ptr.add(x_base + r)), acc);
                        r += 2;
                    }
                    let [a0, a1] = acc.to_array();
                    let mut sum = a0 + a1;
                    if r < w {
                        sum += *cp.add(r) * *x_ptr.add(x_base + r);
                    }
                    *x_ptr.add(x_base + j) = (*x_ptr.add(x_base + j) - sum) / *cp.add(j);
                }
            }
        }
    }

    pub(super) fn solve(&self, f: &mut [f64]) {
        assert_eq!(f.len(), self.n * 3);
        let mut x = vec![0.0; self.n * 3];
        for (old, &new) in self.old_to_new.iter().enumerate() {
            let s = 3 * old;
            let d = 3 * new;
            x[d] = f[s];
            x[d + 1] = f[s + 1];
            x[d + 2] = f[s + 2];
        }
        let mut tmp = vec![0.0; self.max_off_h];
        self.forward_solve_permuted(&mut x, &mut tmp);
        self.backward_solve_permuted(&mut x, &mut tmp);
        for (old, &new) in self.old_to_new.iter().enumerate() {
            let s = 3 * new;
            let d = 3 * old;
            f[d] = x[s];
            f[d + 1] = x[s + 1];
            f[d + 2] = x[s + 2];
        }
    }

    /// Solve `(K_old - U C U^T) u = f` using the Sherman-Morrison-Woodbury
    /// identity in factored form: with `K = L L^T`, `Y = L^{-1} U`, and
    /// `y_f = L^{-1} f`, the capacitance matrix is `C^{-1} - Y^T Y`, the RHS
    /// is `Y^T y_f`, and `u = L^{-T} (y_f + Y w)`. Each column of `U` touches
    /// only 1–2 nodes, so `Y` is computed along elimination-tree ancestor paths
    /// without ever back-solving the `m` mode columns.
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

        // Single dense forward solve for `y_f = L^{-1} f`.
        let mut yf = vec![0.0; self.n * 3];
        for (old, &new) in self.old_to_new.iter().enumerate() {
            let s = 3 * old;
            let d = 3 * new;
            yf[d] = f[s];
            yf[d + 1] = f[s + 1];
            yf[d + 2] = f[s + 2];
        }
        let mut tmp = vec![0.0; self.max_off_h];
        self.forward_solve_permuted(&mut yf, &mut tmp);

        // Collect the supernodal elimination-tree ancestor paths for each mode
        // and their union across all modes.
        let mut union_seen = vec![false; self.num_sn];
        let mut union_sns = Vec::new();
        let mut mode_seen = vec![0u8; self.num_sn];
        let mut paths: Vec<Vec<usize>> = Vec::with_capacity(m);
        for (idx, mode) in modes.iter().enumerate() {
            let stamp = (idx + 1) as u8;
            let mut path = Vec::new();
            let mut walk = |mut sn: usize| {
                while sn != usize::MAX && mode_seen[sn] != stamp {
                    mode_seen[sn] = stamp;
                    path.push(sn);
                    if !union_seen[sn] {
                        union_seen[sn] = true;
                        union_sns.push(sn);
                    }
                    sn = self.sn_parent[sn];
                }
            };
            walk(self.col_to_sn[mode.pa]);
            if let Some(pb) = mode.pb {
                walk(self.col_to_sn[pb]);
            }
            path.sort_unstable();
            paths.push(path);
        }
        union_sns.sort_unstable();

        // Compact storage offset for each active supernode in `union_sns`.
        let mut sn_off = vec![0usize; self.num_sn];
        let mut active_dofs = 0usize;
        for &sn in &union_sns {
            sn_off[sn] = active_dofs;
            active_dofs += 3 * (self.sn_col_start[sn + 1] - self.sn_col_start[sn]);
        }

        // Gather `y_f` on the active supernodes.
        let mut yf_compact = vec![0.0; active_dofs];
        for &sn in &union_sns {
            let c0 = self.sn_col_start[sn];
            let w = 3 * (self.sn_col_start[sn + 1] - c0);
            let off = sn_off[sn];
            yf_compact[off..off + w].copy_from_slice(&yf[3 * c0..3 * c0 + w]);
        }

        // Sparse forward solves `L y_r = u_r` touching only each mode's ancestor path.
        let mut yr = vec![0.0; self.n * 3];
        let mut y_compact = vec![0.0; m * active_dofs];
        for (r, mode) in modes.iter().enumerate() {
            let pa = 3 * mode.pa;
            yr[pa] = mode.ma[0];
            yr[pa + 1] = mode.ma[1];
            yr[pa + 2] = mode.ma[2];
            if let Some(pb) = mode.pb {
                let pb = 3 * pb;
                yr[pb] = mode.mb[0];
                yr[pb + 1] = mode.mb[1];
                yr[pb + 2] = mode.mb[2];
            }
            for &sn in &paths[r] {
                self.forward_solve_supernode(sn, &mut yr, &mut tmp);
            }
            let dst = &mut y_compact[r * active_dofs..(r + 1) * active_dofs];
            for &sn in &paths[r] {
                let c0 = self.sn_col_start[sn];
                let w = 3 * (self.sn_col_start[sn + 1] - c0);
                let off = sn_off[sn];
                dst[off..off + w].copy_from_slice(&yr[3 * c0..3 * c0 + w]);
                yr[3 * c0..3 * c0 + w].fill(0.0);
            }
        }

        #[inline(always)]
        fn dot(a: &[f64], b: &[f64]) -> f64 {
            let n = a.len();
            debug_assert_eq!(n, b.len());
            let ap = a.as_ptr();
            let bp = b.as_ptr();
            let mut acc = f64x2::ZERO;
            let mut i = 0;
            // SAFETY: `i + 2 <= n == a.len() == b.len()`.
            unsafe {
                while i + 2 <= n {
                    acc = load_f64x2(ap.add(i)).mul_add(load_f64x2(bp.add(i)), acc);
                    i += 2;
                }
            }
            let [s0, s1] = acc.to_array();
            let mut sum = s0 + s1;
            if i < n {
                sum += a[i] * b[i];
            }
            sum
        }

        // Capacitance matrix `S = C^{-1} - Y^T Y` and its dense Cholesky factor.
        let mut s = [[0.0; MAX_MODES]; MAX_MODES];
        for (r, sr) in s.iter_mut().enumerate().take(m) {
            let yr_slice = &y_compact[r * active_dofs..(r + 1) * active_dofs];
            for (c, cell) in sr.iter_mut().enumerate().take(r + 1) {
                let yc_slice = &y_compact[c * active_dofs..(c + 1) * active_dofs];
                let mut val = -dot(yr_slice, yc_slice);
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
            let yi_slice = &y_compact[i * active_dofs..(i + 1) * active_dofs];
            let mut v = dot(yi_slice, &yf_compact);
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

        // Combine `y_f <- y_f + Y w` on active supernodes only, then one backward solve.
        for r in 0..m {
            let wr = w[r];
            let v_wr = f64x2::splat(wr);
            let yr_slice = &y_compact[r * active_dofs..(r + 1) * active_dofs];
            let yp = yr_slice.as_ptr();
            let fp = yf_compact.as_mut_ptr();
            let mut i = 0;
            // SAFETY: `i + 2 <= active_dofs`.
            unsafe {
                while i + 2 <= active_dofs {
                    let dst = fp.add(i);
                    store_f64x2(dst, load_f64x2(yp.add(i)).mul_add(v_wr, load_f64x2(dst)));
                    i += 2;
                }
                if i < active_dofs {
                    *fp.add(i) += *yp.add(i) * wr;
                }
            }
        }
        for &sn in &union_sns {
            let c0 = self.sn_col_start[sn];
            let w_sn = 3 * (self.sn_col_start[sn + 1] - c0);
            let off = sn_off[sn];
            yf[3 * c0..3 * c0 + w_sn].copy_from_slice(&yf_compact[off..off + w_sn]);
        }

        self.backward_solve_permuted(&mut yf, &mut tmp);
        for (old, &new) in self.old_to_new.iter().enumerate() {
            let s = 3 * new;
            let d = 3 * old;
            f[d] = yf[s];
            f[d + 1] = yf[s + 1];
            f[d + 2] = yf[s + 2];
        }
        true
    }
}

/// Split lower-triangle GEMM columns `[0..nc)` at a multiple-of-6 boundary
/// balancing triangular flop area across 2 threads with zero FP reordering.
fn gemm_lower_parallel<const SUB_IN_PLACE: bool>(
    a: &[f64],
    lda: usize,
    k_len: usize,
    dst: &mut [f64],
    ldd: usize,
    nr: usize,
    nc: usize,
) {
    // Balance `sum_{c=0..mid}(nr - c)` ~= half of `sum_{c=0..nc}(nr - c)`,
    // aligned to a multiple of 6 so 6-column SIMD blocking matches sequential.
    let total_area = nc * (2 * nr - nc);
    let mut best_mid = 0usize;
    let mut best_diff = usize::MAX;
    let mut m = 6;
    while m < nc {
        let left_area = m * (2 * nr - m);
        let diff = (left_area * 2).abs_diff(total_area);
        if diff < best_diff {
            best_diff = diff;
            best_mid = m;
        }
        m += 6;
    }
    if best_mid == 0 || best_mid >= nc {
        gemm_lower::<SUB_IN_PLACE>(a, lda, k_len, dst, ldd, nr, nc);
        return;
    }
    let (dst_l, dst_r) = dst.split_at_mut(best_mid * ldd);
    let a_r = &a[best_mid..];
    let dst_r_sub = &mut dst_r[best_mid..];
    engine_core::parallel::join(
        || gemm_lower::<SUB_IN_PLACE>(a, lda, k_len, dst_l, ldd, nr, best_mid),
        || {
            gemm_lower::<SUB_IN_PLACE>(
                a_r,
                lda,
                k_len,
                dst_r_sub,
                ldd,
                nr - best_mid,
                nc - best_mid,
            )
        },
    );
}

/// Factor an independent contiguous supernode range `[sn_start..sn_end)` whose
/// panels occupy `vals` starting at global value offset `base_v`. Returns
/// outgoing updates `(k_sn, target_sn, pos)` for targets `>= sn_end` in exact
/// sequential push order.
#[allow(clippy::too_many_arguments)]
fn factor_subtree_range(
    sn_start: usize,
    sn_end: usize,
    base_v: usize,
    n: usize,
    sn_col_start: &[usize],
    col_to_sn: &[usize],
    sn_row_ptr: &[usize],
    sn_rows: &[usize],
    sn_val_ptr: &[usize],
    vals: &mut [f64],
) -> Option<Vec<(usize, usize, usize)>> {
    let len = sn_end - sn_start;
    let mut head = vec![usize::MAX; len];
    let mut next = vec![usize::MAX; len];
    let mut pos = vec![0usize; len];
    let mut row_slot = vec![0u32; n];
    let mut map = Vec::<u32>::new();
    let mut work = Vec::<f64>::new();
    let mut outgoing = Vec::<(usize, usize, usize)>::new();

    for j_sn in sn_start..sn_end {
        let j_loc = j_sn - sn_start;
        let j_c0 = sn_col_start[j_sn];
        let j_c1 = sn_col_start[j_sn + 1];
        let s_j = j_c1 - j_c0;
        let w_j = 3 * s_j;
        let j_r0 = sn_row_ptr[j_sn];
        let j_r1 = sn_row_ptr[j_sn + 1];
        let m_off_j = j_r1 - j_r0;
        let m_j = s_j + m_off_j;
        let h_j = 3 * m_j;
        let j_v0 = sn_val_ptr[j_sn] - base_v;

        let mut k_sn = head[j_loc];
        if k_sn != usize::MAX {
            for q in 0..s_j {
                row_slot[j_c0 + q] = q as u32;
            }
            for (idx, &r) in sn_rows[j_r0..j_r1].iter().enumerate() {
                row_slot[r] = (s_j + idx) as u32;
            }
        }

        while k_sn != usize::MAX {
            let k_loc = k_sn - sn_start;
            let next_k = next[k_loc];
            let k_r0 = sn_row_ptr[k_sn];
            let k_r1 = sn_row_ptr[k_sn + 1];
            let k_m_off = k_r1 - k_r0;
            let s_k = sn_col_start[k_sn + 1] - sn_col_start[k_sn];
            let w_k = 3 * s_k;
            let h_k = 3 * (s_k + k_m_off);
            let p0 = pos[k_loc];
            let mut p1 = p0 + 1;
            while p1 < k_m_off && sn_rows[k_r0 + p1] < j_c1 {
                p1 += 1;
            }
            let n_cols_hit = p1 - p0;
            let n_rows_hit = k_m_off - p0;
            let nc = 3 * n_cols_hit;
            let nr = 3 * n_rows_hit;

            map.clear();
            let first_slot = row_slot[sn_rows[k_r0 + p0]];
            let mut contiguous = true;
            for idx in 0..n_rows_hit {
                let sl = row_slot[sn_rows[k_r0 + p0 + idx]];
                if sl != first_slot + idx as u32 {
                    contiguous = false;
                }
                map.push(sl);
            }

            let k_a_start = (sn_val_ptr[k_sn] - base_v) + 3 * (s_k + p0);
            let (left_vals, right_vals) = vals.split_at_mut(j_v0);
            let a_slice = &left_vals[k_a_start..];
            let j_panel = &mut right_vals[..h_j * w_j];

            if contiguous {
                let dst_off = 3 * first_slot as usize;
                let dst_slice = &mut j_panel[dst_off * h_j + dst_off..];
                gemm_lower::<true>(a_slice, h_k, w_k, dst_slice, h_j, nr, nc);
            } else {
                if work.len() < nr * nc {
                    work.resize(nr * nc, 0.0);
                }
                gemm_lower::<false>(a_slice, h_k, w_k, &mut work[..nr * nc], nr, nr, nc);
                assert!(map.len() >= n_rows_hit);
                assert!(map[n_cols_hit - 1] < s_j as u32);
                assert!(map[n_rows_hit - 1] < m_j as u32);
                let jp = j_panel.as_mut_ptr();
                let wp = work.as_ptr();
                let mp = map.as_ptr();
                // SAFETY: Same bounds invariants as `SupernodalCholesky::factor`.
                unsafe {
                    for bc in 0..n_cols_hit {
                        let dst_c = 3 * (*mp.add(bc) as usize);
                        let u_c = 3 * bc;
                        let d0 = jp.add(dst_c * h_j + dst_c);
                        let u0 = wp.add(u_c * nr + u_c);
                        *d0 -= *u0;
                        *d0.add(1) -= *u0.add(1);
                        *d0.add(2) -= *u0.add(2);
                        let d1 = d0.add(h_j);
                        let u1 = u0.add(nr);
                        *d1.add(1) -= *u1.add(1);
                        *d1.add(2) -= *u1.add(2);
                        let d2 = d1.add(h_j);
                        let u2 = u1.add(nr);
                        *d2.add(2) -= *u2.add(2);
                        let col0_j = jp.add(dst_c * h_j);
                        let col1_j = col0_j.add(h_j);
                        let col2_j = col1_j.add(h_j);
                        let col0_u = wp.add(u_c * nr);
                        let col1_u = col0_u.add(nr);
                        let col2_u = col1_u.add(nr);
                        for br in (bc + 1)..n_rows_hit {
                            let dst_r = 3 * (*mp.add(br) as usize);
                            let u_r = 3 * br;
                            store_f64x2(
                                col0_j.add(dst_r),
                                load_f64x2(col0_j.add(dst_r)) - load_f64x2(col0_u.add(u_r)),
                            );
                            *col0_j.add(dst_r + 2) -= *col0_u.add(u_r + 2);
                            store_f64x2(
                                col1_j.add(dst_r),
                                load_f64x2(col1_j.add(dst_r)) - load_f64x2(col1_u.add(u_r)),
                            );
                            *col1_j.add(dst_r + 2) -= *col1_u.add(u_r + 2);
                            store_f64x2(
                                col2_j.add(dst_r),
                                load_f64x2(col2_j.add(dst_r)) - load_f64x2(col2_u.add(u_r)),
                            );
                            *col2_j.add(dst_r + 2) -= *col2_u.add(u_r + 2);
                        }
                    }
                }
            }

            pos[k_loc] = p1;
            if p1 < k_m_off {
                let target = col_to_sn[sn_rows[k_r0 + p1]];
                if target < sn_end {
                    let t_loc = target - sn_start;
                    next[k_loc] = head[t_loc];
                    head[t_loc] = k_sn;
                } else {
                    outgoing.push((k_sn, target, p1));
                }
            }
            k_sn = next_k;
        }

        if !factor_dense_panel(&mut vals[j_v0..j_v0 + h_j * w_j], h_j, w_j, false) {
            return None;
        }

        if m_off_j > 0 {
            pos[j_loc] = 0;
            let target = col_to_sn[sn_rows[j_r0]];
            if target < sn_end {
                let t_loc = target - sn_start;
                next[j_loc] = head[t_loc];
                head[t_loc] = j_sn;
            } else {
                outgoing.push((j_sn, target, 0));
            }
        }
    }
    Some(outgoing)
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
        let (cells, links) = grid_problem(12, 10);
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
            .map(|i| libm::sin((i as f64) * 0.37))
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
