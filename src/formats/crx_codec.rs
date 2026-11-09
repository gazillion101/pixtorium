//! The coding of a CR3's sensor data (spec/Crx.agda): a bit reader, the
//! adaptive Golomb lines of one subband, the quantization steps, the tile
//! geometry and the inverse 5/3 wavelet. Everything here works on integers
//! and never panics on any input: a stream that ends early is an `Err`.

use super::{Error, Result};

fn bad<T>(what: &str) -> Result<T> {
    Err(Error::Corrupt(format!("Canon CR3 sensor data: {what}")))
}

// ---------------------------------------------------------------------------
// Bits

/// The bits of a byte string, first byte first, most significant bit first.
pub struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    total: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Bits {
            data,
            pos: 0,
            total: data.len().saturating_mul(8),
        }
    }

    /// How many bits have been taken.
    #[cfg(test)]
    pub fn position(&self) -> usize {
        self.pos
    }

    /// The 64 bits from the current position (zeros past the end).
    #[inline]
    fn peek(&self) -> u64 {
        let byte = self.pos >> 3;
        let w = match self.data.get(byte..byte + 8) {
            Some(s) => u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]),
            None => {
                let mut v = [0u8; 8];
                if let Some(s) = self.data.get(byte..) {
                    v[..s.len()].copy_from_slice(s);
                }
                u64::from_be_bytes(v)
            }
        };
        w << (self.pos & 7)
    }

    /// `n` bits (at most 32) as a number.
    #[inline]
    pub fn get(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        if n > 32 || self.pos + n as usize > self.total {
            return bad("the bit stream ends early");
        }
        let v = (self.peek() >> (64 - n)) as u32;
        self.pos += n as usize;
        Ok(v)
    }

    /// The zero bits before the next one bit; the one is taken too.
    #[inline]
    pub fn zeros(&mut self) -> Result<u32> {
        let mut count = 0u32;
        loop {
            let v = self.peek();
            if v != 0 {
                let lz = v.leading_zeros() as usize;
                if self.pos + lz >= self.total {
                    return bad("the bit stream ends early");
                }
                self.pos += lz + 1;
                return Ok(count.saturating_add(lz as u32));
            }
            let step = 64 - (self.pos & 7);
            self.pos += step;
            count = count.saturating_add(step as u32);
            if self.pos >= self.total {
                return bad("the bit stream ends early");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Symbols

const RUN_BLOCK: [u32; 32] = [
    1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 8, 8, 8, 8, 16, 16, 32, 32, 64, 64, 128, 128, 256, 512,
    1024, 2048, 4096, 8192, 16384, 32768,
];
const RUN_TAIL: [u32; 32] = [
    0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 9, 10, 11, 12, 13,
    14, 15,
];

/// The state a subband's coder carries from line to line: the Golomb
/// parameter and the stage of the run code.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Coder {
    pub k: u32,
    pub s: u32,
}

/// A code word: an escape (many zeros) gives the next `esc_bits` bits,
/// otherwise the zero count scaled by 2^k plus k literal bits.
#[inline]
fn escape_code(b: &mut Bits, esc: u32, esc_bits: u32, k: u32) -> Result<u32> {
    let z = b.zeros()?;
    if z >= esc {
        return b.get(esc_bits);
    }
    if k == 0 {
        return Ok(z);
    }
    let low = b.get(k.min(32))?;
    Ok(((z as u64) << k.min(32))
        .saturating_add(low as u64)
        .min(u32::MAX as u64) as u32)
}

#[inline]
fn coef(b: &mut Bits, k: u32) -> Result<u32> {
    escape_code(b, 41, 21, k)
}

/// The next Golomb parameter after code word `c` was read with `k`; `cap` 0
/// means no limit.
#[inline]
fn k_next(k: u32, c: u32, cap: u32) -> u32 {
    let k = k.min(40);
    let q = (c as u64) >> k;
    let dec = u32::from((c as u64) < (1u64 << k) / 2);
    let n = k.saturating_sub(dec) + u32::from(q > 2) + u32::from(q > 5);
    if cap == 0 { n } else { n.min(cap) }
}

/// The unsigned code to a signed value: 0, -1, 1, -2, 2, ...
#[inline]
fn zigzag(c: u32) -> i32 {
    if c & 1 == 1 {
        -((c >> 1) as i32) - 1
    } else {
        (c >> 1) as i32
    }
}

/// `zigzag(c + 1)`, for a value known to be nonzero.
#[inline]
fn zigzag1(c: u32) -> i32 {
    zigzag(c.wrapping_add(1))
}

/// The step of the parameter from the code and the gradient above.
#[inline]
fn steer(c: u32, d: i32) -> u32 {
    ((c as u64 + 2 * d.unsigned_abs() as u64) / 2).min(u32::MAX as u64) as u32
}

/// A run of repeated values of at most `len` (`len` >= 2).
fn read_run(b: &mut Bits, st: &mut Coder, len: usize) -> Result<usize> {
    if b.get(1)? == 0 {
        return Ok(0);
    }
    let mut n = 1usize;
    let mut s = st.s.min(31);
    loop {
        if b.get(1)? == 1 {
            n += RUN_BLOCK[s as usize] as usize;
            if n > len {
                st.s = s;
                return Ok(len);
            }
            s = (s + 1).min(31);
            if n == len {
                st.s = s;
                return Ok(n);
            }
        } else {
            n += b.get(RUN_TAIL[s as usize])? as usize;
            if n > len {
                return bad("a run is longer than its line");
            }
            st.s = s.saturating_sub(1);
            return Ok(n);
        }
    }
}

/// The median-edge prediction from the left value, the value above and the
/// two slopes.
#[inline]
fn predict(left: i32, above: i32, dh: i32, dv: i32) -> i32 {
    if (dv < 0) != (dh < 0) {
        if (left < above) != (dh < 0) {
            above
        } else {
            left
        }
    } else {
        left.wrapping_add(dh)
    }
}

// ---------------------------------------------------------------------------
// Lines
//
// An extended line of W values holds W + 2 numbers: the pad, the values and
// the end, so the next line can read its above-left, above and above-right
// neighbours of position x from places x, x + 1, x + 2.

/// A predicted line. `above` is the extended line above, none on the first
/// line; `out` is the extended line to fill (W + 2 numbers).
pub fn predicted_line(
    b: &mut Bits,
    st: &mut Coder,
    w: usize,
    above: Option<&[i32]>,
    out: &mut [i32],
) -> Result<()> {
    let mut i = 0usize;
    match above {
        None => {
            out[0] = 0;
            while w - i >= 2 {
                let len = w - i;
                let left = out[i];
                if left != 0 {
                    let c = coef(b, st.k)?;
                    out[i + 1] = left.wrapping_add(zigzag(c));
                    st.k = k_next(st.k, c, 15);
                    i += 1;
                } else {
                    let n = read_run(b, st, len)?;
                    out[i + 1..i + 1 + n].fill(left);
                    i += n;
                    if i == w {
                        break;
                    }
                    let c = coef(b, st.k)?;
                    out[i + 1] = zigzag(c);
                    st.k = k_next(st.k, c, 15);
                    i += 1;
                }
            }
            if w - i == 1 {
                let c = coef(b, st.k)?;
                out[i + 1] = out[i].wrapping_add(zigzag(c));
                st.k = k_next(st.k, c, 15);
            }
        }
        Some(p) => {
            out[0] = p[1];
            while w - i >= 2 {
                let len = w - i;
                let left = out[i];
                let (p0, p1, p2) = (p[i], p[i + 1], p[i + 2]);
                if !(left == p1 && left == p2) {
                    let c = coef(b, st.k)?;
                    out[i + 1] = predict(left, p1, p1.wrapping_sub(p0), p0.wrapping_sub(left))
                        .wrapping_add(zigzag(c));
                    st.k = k_next(st.k, steer(c, p2.wrapping_sub(p1)), 15);
                    i += 1;
                } else {
                    let n = read_run(b, st, len)?;
                    out[i + 1..i + 1 + n].fill(left);
                    i += n;
                    if i == w {
                        break;
                    }
                    let left_over = w - i;
                    let (q1, q2) = (p[i + 1], p[i + 2]);
                    let c = coef(b, st.k)?;
                    out[i + 1] = q1.wrapping_add(zigzag(c));
                    st.k = if left_over > 1 {
                        k_next(st.k, steer(c, q2.wrapping_sub(q1)), 15)
                    } else {
                        k_next(st.k, c, 15)
                    };
                    i += 1;
                }
            }
            if w - i == 1 {
                let (left, p0, p1) = (out[i], p[i], p[i + 1]);
                let c = coef(b, st.k)?;
                out[i + 1] = predict(left, p1, p1.wrapping_sub(p0), p0.wrapping_sub(left))
                    .wrapping_add(zigzag(c));
                st.k = k_next(st.k, c, 15);
            }
        }
    }
    out[w + 1] = out[w].wrapping_add(1);
    Ok(())
}

/// The next parameter of a plain line, steered by the one above.
#[inline]
fn adjust_k(k_above: u32, k1: u32) -> u32 {
    if k_above < k1 + 2 { k1.min(15) } else { k1 + 1 }
}

/// A plain line: `above` and `k_above` are the extended line and the
/// parameters recorded on the line above (none on the first line). `out` is
/// the extended line (W + 2, both ends 0) and `ks` the line's own record of
/// the parameter, one per position.
pub fn plain_line(
    b: &mut Bits,
    st: &mut Coder,
    w: usize,
    above: Option<(&[i32], &[u32])>,
    out: &mut [i32],
    ks: &mut [u32],
) -> Result<()> {
    out[0] = 0;
    out[w + 1] = 0;
    let mut i = 0usize;
    let mut done = false;
    match above {
        None => {
            while w - i >= 2 {
                let len = w - i;
                if out[i] != 0 {
                    let c = coef(b, st.k)?;
                    out[i + 1] = zigzag(c);
                    st.k = k_next(st.k, c, 15);
                    ks[i] = st.k;
                    i += 1;
                } else {
                    let n = read_run(b, st, len)?;
                    out[i + 1..i + 1 + n].fill(0);
                    ks[i..i + n].fill(0);
                    i += n;
                    if i == w {
                        done = true;
                        break;
                    }
                    let c = coef(b, st.k)?;
                    out[i + 1] = zigzag1(c);
                    st.k = k_next(st.k, c, 15);
                    ks[i] = st.k;
                    i += 1;
                }
            }
        }
        Some((p, kk)) => {
            let ka = |j: usize| kk.get(j).copied().unwrap_or(0);
            while w - i >= 2 {
                let len = w - i;
                if p[i + 2] != 0 || p[i + 1] != 0 || out[i] != 0 {
                    let c = coef(b, st.k)?;
                    let k = adjust_k(ka(i + 1), k_next(st.k, c, 0));
                    out[i + 1] = zigzag(c);
                    ks[i] = k;
                    st.k = k;
                    i += 1;
                } else {
                    let n = read_run(b, st, len)?;
                    out[i + 1..i + 1 + n].fill(0);
                    ks[i..i + n].fill(0);
                    i += n;
                    let rest = w - i;
                    if rest <= 1 {
                        if rest == 1 {
                            let c = coef(b, st.k)?;
                            out[i + 1] = zigzag1(c);
                            st.k = k_next(st.k, c, 15);
                            ks[i] = st.k;
                        }
                        done = true;
                        break;
                    }
                    let c = coef(b, st.k)?;
                    let k = adjust_k(ka(i + 1), k_next(st.k, c, 0));
                    out[i + 1] = zigzag1(c);
                    ks[i] = k;
                    st.k = k;
                    i += 1;
                }
            }
        }
    }
    if !done && w - i == 1 {
        let c = coef(b, st.k)?;
        out[i + 1] = zigzag(c);
        st.k = k_next(st.k, c, 15);
        ks[i] = st.k;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// One subband

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineCode {
    Predicted,
    Plain,
}

/// Decodes a `w` x `h` subband from `data`. With `adaptive`, each line is
/// preceded by an update of the quantization index (starting at `q0`); the
/// returned vector holds the index in force for each line.
pub fn decode_subband(
    data: &[u8],
    code: LineCode,
    adaptive: bool,
    q0: i32,
    w: usize,
    h: usize,
) -> Result<(Vec<i32>, Vec<i32>)> {
    let mut out = vec![0i32; w * h];
    let mut qs = vec![q0; h];
    let mut b = Bits::new(data);
    let mut st = Coder::default();
    let mut kq = 0u32;
    let mut q = q0;
    let mut ext = [vec![0i32; w + 2], vec![0i32; w + 2]];
    let mut ks = [vec![0u32; w], vec![0u32; w]];
    for y in 0..h {
        if adaptive {
            let c = escape_code(&mut b, 23, 8, kq)?;
            kq = k_next(kq, c, 0);
            if kq > 7 {
                return bad("the quantization index changes too fast");
            }
            q = q.wrapping_add(zigzag(c));
        }
        qs[y] = q;
        let (cur, prev) = (y & 1, (y & 1) ^ 1);
        let (e0, e1) = ext.split_at_mut(1);
        let (cur_e, prev_e) = if cur == 0 {
            (&mut e0[0], &e1[0])
        } else {
            (&mut e1[0], &e0[0])
        };
        let (k0, k1) = ks.split_at_mut(1);
        let (cur_k, prev_k) = if cur == 0 {
            (&mut k0[0], &k1[0])
        } else {
            (&mut k1[0], &k0[0])
        };
        let _ = prev;
        match code {
            LineCode::Predicted => {
                let above = (y > 0).then_some(prev_e.as_slice());
                predicted_line(&mut b, &mut st, w, above, cur_e)?;
            }
            LineCode::Plain => {
                let above = (y > 0).then_some((prev_e.as_slice(), prev_k.as_slice()));
                plain_line(&mut b, &mut st, w, above, cur_e, cur_k)?;
            }
        }
        out[y * w..(y + 1) * w].copy_from_slice(&cur_e[1..=w]);
    }
    Ok((out, qs))
}

// ---------------------------------------------------------------------------
// Quantization

const STEP_BASE: [u64; 6] = [40, 45, 51, 57, 64, 72];

/// The multiplier of an old-style quantization index (0..=35).
pub fn old_multiplier(q: i32) -> Result<i32> {
    if !(0..=35).contains(&q) {
        return bad("a quantization index is out of range");
    }
    let q = q as usize;
    Ok((STEP_BASE[q % 6] >> (6 - q / 6)) as i32)
}

/// The step of a quantization-map index.
fn index_to_step(u: u64) -> u64 {
    let (q, r) = (u / 6, (u % 6) as usize);
    if q >= 6 {
        STEP_BASE[r] << (q - 6).min(40)
    } else {
        STEP_BASE[r] >> (6 - q)
    }
}

/// The index grid of a tile's quantization map: `ceil(h / 2)` rows of
/// `ceil(w / 8)` columns, each at least 0.
pub fn quant_grid(data: &[u8], w: usize, h: usize) -> Result<Vec<Vec<u64>>> {
    let qw = w.div_ceil(8);
    let qh = h.div_ceil(2);
    let mut b = Bits::new(data);
    let mut k = 0u32;
    let mut rows: Vec<Vec<i32>> = Vec::with_capacity(qh);
    let mut above: Vec<i32> = Vec::new();
    for r in 0..qh {
        let mut out = vec![0i32; qw + 2];
        if r == 0 {
            for x in 0..qw {
                let c = escape_code(&mut b, 23, 8, k)?;
                out[x + 1] = out[x].wrapping_add(zigzag(c));
                k = k_next(k, c, 7);
            }
        } else {
            out[0] = above[1];
            for x in 0..qw {
                let (left, p0, p1, p2) = (out[x], above[x], above[x + 1], above[x + 2]);
                let c = escape_code(&mut b, 23, 8, k)?;
                out[x + 1] = predict(left, p1, p1.wrapping_sub(p0), p0.wrapping_sub(left))
                    .wrapping_add(zigzag(c));
                k = if x + 1 == qw {
                    k_next(k, c, 7)
                } else {
                    k_next(k, steer(c, p2.wrapping_sub(p1)), 7)
                };
            }
        }
        out[qw + 1] = out[qw].wrapping_add(1);
        rows.push(out[1..=qw].to_vec());
        above = out;
    }
    rows.into_iter()
        .map(|r| {
            r.into_iter()
                .map(|v| {
                    let u = v as i64 + 4;
                    if u < 0 {
                        bad("a quantization-map index is negative")
                    } else {
                        Ok(u as u64)
                    }
                })
                .collect::<Result<Vec<u64>>>()
        })
        .collect()
}

/// The tables of steps of a tile with `levels` wavelet levels and plane
/// height `h`: table 0 for the coarsest level.
pub fn step_tables(levels: usize, h: usize, grid: &[Vec<u64>]) -> Vec<Vec<Vec<u64>>> {
    (0..levels)
        .map(|l| {
            let g = 1usize << (levels - 1 - l);
            let step = 1usize << (levels - l);
            let rows = h.div_ceil(step);
            (0..rows)
                .map(|r| {
                    let qw = grid.first().map_or(0, |row| row.len());
                    (0..qw)
                        .map(|x| {
                            let sum: u64 = (0..g)
                                .map(|j| {
                                    let row = (g * r + j).min(grid.len().saturating_sub(1));
                                    grid.get(row).and_then(|v| v.get(x)).copied().unwrap_or(0)
                                })
                                .sum();
                            index_to_step(sum / g as u64)
                        })
                        .collect()
                })
                .collect()
        })
        .collect()
}

/// Where a subband sits among the extra rows and columns it carries from
/// neighbouring tiles.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Box {
    pub w: usize,
    pub h: usize,
    pub cs: usize,
    pub ce: usize,
    pub rs: usize,
    pub re: usize,
}

/// The table row that serves line `r` of a subband.
pub fn table_row(r: usize, h: usize, bx: &Box) -> usize {
    if r < bx.rs {
        0
    } else if r < h.saturating_sub(bx.re) {
        r.saturating_sub(bx.re)
    } else {
        h.saturating_sub(bx.re)
            .saturating_sub(bx.rs)
            .saturating_sub(1)
    }
}

/// The table column that serves column `i`.
pub fn table_col(i: usize, bx: &Box, ls: usize) -> usize {
    let ls = ls.min(63);
    if i < bx.cs {
        0
    } else if i < bx.w.saturating_sub(bx.ce) {
        (i - bx.cs) >> ls
    } else {
        bx.w.saturating_sub(bx.ce)
            .saturating_sub(bx.cs)
            .saturating_sub(1)
            >> ls
    }
}

/// The multiplier from the quantization map at a position.
pub fn map_multiplier(q_base: i32, q_mult: u32, step: u64) -> i32 {
    let v = q_base as i64 + (step.saturating_mul(q_mult as u64) >> 3).min(1 << 40) as i64;
    v.clamp(1, 1_474_560) as i32
}

// ---------------------------------------------------------------------------
// Geometry of a tile's subbands

/// Extra coefficients that the bands of a tile carry past a shared edge.
const OVERLAP: [u8; 144] = [
    1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 1, 0,
    0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, //
    1, 1, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0, 1, 2, 2, 1, 0, 0, 1, 1, 1, 1, 0, 0, 1, 1, 1, 1, 0, 0, 1, 0,
    1, 0, 0, 0, 1, 2, 2, 1, 0, 0, 1, 1, 1, 1, 0, 0, //
    1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 0, 1, 2, 2, 2, 2, 1, 1, 1, 1, 2, 2, 1, 1, 1, 1, 2, 2, 1, 1, 0,
    1, 1, 1, 1, 1, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1,
];

fn overlap(levels: usize, r: usize, j: usize) -> usize {
    OVERLAP
        .get(48 * (levels - 1) + 6 * r + j)
        .copied()
        .unwrap_or(0) as usize
}

/// Which sides of a tile have a neighbour.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Side {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

pub fn tile_side(cols: usize, rows: usize, c: usize, r: usize) -> Side {
    Side {
        left: cols > 1 && c > 0,
        right: cols > 1 && c + 1 < cols,
        top: rows > 1 && r > 0,
        bottom: rows > 1 && r + 1 < rows,
    }
}

fn halvings(n: usize, d: usize) -> usize {
    (0..d).fold(n, |n, _| n.div_ceil(2))
}

fn flag(b: bool, n: usize) -> usize {
    if b { n } else { 0 }
}

/// The three detail subbands (HL, LH, HH) at depth `d` (0 = finest).
fn level_boxes(levels: usize, w: usize, h: usize, s: Side, d: usize) -> [Box; 3] {
    let (wd, hd) = (halvings(w, d), halvings(h, d));
    let (bw, bh) = (wd.div_ceil(2), hd.div_ceil(2));
    let (odd_w, odd_h) = (wd & 1, hd & 1);
    let ex0 = flag(s.right, overlap(levels, w % 8, 2 * d)) + flag(s.left, 1);
    let ex1 = flag(s.right, overlap(levels, w % 8, 2 * d + 1));
    let hx0 = flag(s.bottom, overlap(levels, h % 8, 2 * d)) + flag(s.top, 1);
    let hx1 = flag(s.bottom, overlap(levels, h % 8, 2 * d + 1));
    let (c0, r0) = (flag(s.left, 1), flag(s.top, 1));
    let sub = |a: usize, b: usize| a.saturating_sub(b);
    [
        Box {
            w: sub(bw + ex0, odd_w),
            h: bh + hx1,
            cs: c0,
            ce: sub(ex0, c0),
            rs: 0,
            re: hx1,
        },
        Box {
            w: bw + ex1,
            h: sub(bh + hx0, odd_h),
            cs: 0,
            ce: ex1,
            rs: r0,
            re: sub(hx0, r0),
        },
        Box {
            w: sub(bw + ex0, odd_w),
            h: sub(bh + hx0, odd_h),
            cs: c0,
            ce: sub(ex0, c0),
            rs: r0,
            re: sub(hx0, r0),
        },
    ]
}

/// All subbands of a tile-plane in the order of the data: subband 0, then
/// for each level from the coarsest the three detail subbands.
pub fn subband_boxes(levels: usize, w: usize, h: usize, s: Side) -> Vec<Box> {
    if levels == 0 {
        return vec![Box {
            w,
            h,
            ..Box::default()
        }];
    }
    let last = 2 * levels - 1;
    let ow = flag(s.right, overlap(levels, w % 8, last));
    let oh = flag(s.bottom, overlap(levels, h % 8, last));
    let mut v = vec![Box {
        w: halvings(w, levels) + ow,
        h: halvings(h, levels) + oh,
        cs: 0,
        ce: ow,
        rs: 0,
        re: oh,
    }];
    for d in (0..levels).rev() {
        v.extend(level_boxes(levels, w, h, s, d));
    }
    v
}

/// The size the inverse transform at level `k` (0 = coarsest) produces.
pub fn level_output(levels: usize, w: usize, h: usize, s: Side, k: usize) -> (usize, usize) {
    if k + 1 == levels {
        return (w, h);
    }
    let bs = subband_boxes(levels, w, h, s);
    (
        bs.get(3 * (k + 1) + 2).map_or(0, |b| b.w),
        bs.get(3 * (k + 1) + 1).map_or(0, |b| b.h),
    )
}

// ---------------------------------------------------------------------------
// The inverse wavelet

/// A w x h array of coefficients, row by row.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Arr {
    pub w: usize,
    pub h: usize,
    pub d: Vec<i32>,
}

impl Arr {
    pub fn row(&self, y: usize) -> &[i32] {
        &self.d[y * self.w..(y + 1) * self.w]
    }
}

/// The value at `i` of a sequence, the last one past the end, 0 for none.
#[inline]
fn clamped(s: &[i32], i: usize) -> i32 {
    match s.get(i) {
        Some(&v) => v,
        None => s.last().copied().unwrap_or(0),
    }
}

/// One dimension of the inverse step: rebuilds `n` samples from the low
/// samples `lo` and the high samples `hi` (which start with an extra one
/// when `left`); `right` says the arrays carry what one more even sample
/// needs. `e` is scratch.
pub fn inverse_1d(lo: &[i32], hi: &[i32], n: usize, left: bool, right: bool, out: &mut Vec<i32>) {
    out.clear();
    if n == 0 {
        return;
    }
    if n == 1 {
        out.push(lo.first().copied().unwrap_or(0));
        return;
    }
    let n_even = n.div_ceil(2);
    let ne = if right && n.is_multiple_of(2) {
        n_even + 1
    } else {
        n_even
    };
    // hs(j) is the high sample j - 1.
    let hs = |j: usize| clamped(hi, if left { j } else { j.saturating_sub(1) });
    let mut e: Vec<i32> = Vec::with_capacity(ne);
    for i in 0..ne {
        let v = clamped(lo, i).wrapping_sub(
            hs(i)
                .wrapping_add(hs(i + 1))
                .wrapping_add(2)
                .wrapping_shr(2),
        );
        e.push(v);
    }
    let eg = |i: usize| e[i.min(ne - 1)];
    for p in 0..n {
        let i = p / 2;
        out.push(if p % 2 == 0 {
            eg(i)
        } else {
            hs(i + 1).wrapping_add(eg(i).wrapping_add(eg(i + 1)) >> 1)
        });
    }
}

/// One level: four arrays into one of `w_out` x `h_out`.
pub fn inverse_level(
    ll: &Arr,
    hl: &Arr,
    lh: &Arr,
    hh: &Arr,
    w_out: usize,
    h_out: usize,
    s: Side,
) -> Arr {
    let mut tmp = Vec::new();
    let mut across = |a: &Arr, b: &Arr| -> Arr {
        let rows = a.h.min(b.h);
        let mut d = Vec::with_capacity(rows * w_out);
        for y in 0..rows {
            inverse_1d(a.row(y), b.row(y), w_out, s.left, s.right, &mut tmp);
            d.extend_from_slice(&tmp);
            d.resize((y + 1) * w_out, 0);
        }
        Arr {
            w: w_out,
            h: rows,
            d,
        }
    };
    let low = across(ll, hl);
    let high = across(lh, hh);
    // Down: every column of the low rows with the same column of the high rows.
    let mut d = vec![0i32; w_out * h_out];
    let (mut lc, mut hc, mut oc) = (Vec::new(), Vec::new(), Vec::new());
    for x in 0..w_out {
        lc.clear();
        hc.clear();
        lc.extend((0..low.h).map(|y| low.d[y * w_out + x]));
        hc.extend((0..high.h).map(|y| high.d[y * w_out + x]));
        inverse_1d(&lc, &hc, h_out, s.top, s.bottom, &mut oc);
        for (y, &v) in oc.iter().enumerate().take(h_out) {
            d[y * w_out + x] = v;
        }
    }
    Arr {
        w: w_out,
        h: h_out,
        d,
    }
}

/// All levels: the `3 * levels + 1` subbands (in the order of the data) into
/// the tile-plane's `w` x `h` array.
pub fn reconstruct(levels: usize, w: usize, h: usize, s: Side, bands: &[Arr]) -> Result<Arr> {
    let Some(first) = bands.first() else {
        return bad("a plane has no subbands");
    };
    if bands.len() != 3 * levels + 1 {
        return bad("a plane has the wrong number of subbands");
    }
    let mut cur = first.clone();
    for k in 0..levels {
        let (wo, ho) = level_output(levels, w, h, s, k);
        cur = inverse_level(
            &cur,
            &bands[3 * k + 1],
            &bands[3 * k + 2],
            &bands[3 * k + 3],
            wo,
            ho,
            s,
        );
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bit string such as "0110" as bytes (zero padded) and its length.
    fn bits_of(s: &str) -> (Vec<u8>, usize) {
        let mut v = vec![0u8; s.len().div_ceil(8)];
        for (i, c) in s.chars().enumerate() {
            if c == '1' {
                v[i / 8] |= 0x80 >> (i % 8);
            }
        }
        (v, s.len())
    }

    #[test]
    fn small_arithmetic() {
        assert_eq!(
            [0, 1, 2, 3, 4].map(zigzag),
            [0, -1, 1, -2, 2],
            "the signed value of a code"
        );
        assert_eq!(zigzag1(0), -1);
        assert_eq!(-5i32 >> 1, -3);
        assert_eq!(5i32 >> 1, 2);
    }

    #[test]
    fn bits_and_zero_counts() {
        let (d, n) = bits_of("101100");
        let mut b = Bits::new(&d);
        assert_eq!(b.get(3).unwrap(), 5);
        assert_eq!(b.position(), 3);
        assert!(n == 6);
        let (d, _) = bits_of("0001101");
        let mut b = Bits::new(&d);
        assert_eq!(b.zeros().unwrap(), 3);
        assert_eq!(b.position(), 4);
        // Zeros to the end are an error, not a hang.
        let mut b = Bits::new(&[0, 0, 0]);
        assert!(b.zeros().is_err());
        let mut b = Bits::new(&[0xFF]);
        assert!(b.get(9).is_err());
        assert_eq!(b.get(8).unwrap(), 255);
        assert!(b.get(1).is_err());
    }

    #[test]
    fn parameter_steps() {
        let cases = [
            ((0, 0, 15), 0),
            ((0, 2, 15), 0),
            ((0, 3, 15), 1),
            ((0, 6, 15), 2),
            ((0, 20, 15), 2),
            ((3, 1, 15), 2),
            ((14, 100000, 15), 15),
            ((5, 9, 0), 4),
        ];
        for ((k, c, cap), want) in cases {
            assert_eq!(k_next(k, c, cap), want, "k {k} c {c} cap {cap}");
        }
    }

    #[test]
    fn escapes_and_runs() {
        // k = 2, one zero, then "10": (1 << 2) | 2 = 6.
        let (d, _) = bits_of("0110");
        assert_eq!(escape_code(&mut Bits::new(&d), 41, 21, 2).unwrap(), 6);
        let (d, _) = bits_of("0001");
        assert_eq!(escape_code(&mut Bits::new(&d), 41, 21, 0).unwrap(), 3);
        let run = |s: &str, len: usize, stage: u32| {
            let (d, n) = bits_of(s);
            let mut b = Bits::new(&d);
            let mut st = Coder { k: 0, s: stage };
            let r = read_run(&mut b, &mut st, len).unwrap();
            assert_eq!(b.position(), n, "all bits used");
            (r, st.s)
        };
        assert_eq!(run("1110", 10, 0), (3, 1));
        assert_eq!(run("0", 10, 5), (0, 5));
        assert_eq!(run("101", 10, 4), (2, 3));
    }

    /// Runs one line from a bit string and checks the bits are all used.
    fn first_line_values(plain: bool, w: usize, s: &str) -> (Vec<i32>, Vec<u32>, Coder) {
        let (d, n) = bits_of(s);
        let mut b = Bits::new(&d);
        let mut st = Coder::default();
        let mut out = vec![0i32; w + 2];
        let mut ks = vec![0u32; w];
        if plain {
            plain_line(&mut b, &mut st, w, None, &mut out, &mut ks).unwrap();
        } else {
            predicted_line(&mut b, &mut st, w, None, &mut out).unwrap();
        }
        assert_eq!(b.position(), n, "all bits used");
        (out, ks, st)
    }

    #[test]
    fn a_predicted_first_line() {
        let (e, _, st) = first_line_values(false, 9, "0110101000010010000100001100000100");
        assert_eq!(e, [0, 0, 0, 0, 0, -2, 0, 2, -2, 8, 9]);
        assert_eq!(st, Coder { k: 3, s: 0 });
        let (e, _, st) = first_line_values(false, 9, "0100000001000101101101010010010100011101");
        assert_eq!(e, [0, 0, 3, -4, -6, -9, -5, -6, -10, -11, -10]);
        assert_eq!(st, Coder { k: 1, s: 0 });
    }

    #[test]
    fn a_plain_first_line() {
        let (e, ks, st) = first_line_values(true, 9, "1110011100000010000100101");
        assert_eq!(e, [0, 0, 0, 0, 1, 0, 0, 3, 4, -3, 0]);
        assert_eq!(ks, [0, 0, 0, 0, 0, 0, 1, 2, 2]);
        assert_eq!(st, Coder { k: 2, s: 0 });
        let (e, ks, st) = first_line_values(true, 9, "01101010000100100001000011000001001");
        assert_eq!(e, [0, -1, 0, -1, -1, 2, 2, 3, 7, -17, 0]);
        assert_eq!(ks, [0, 0, 0, 0, 1, 1, 2, 3, 4]);
        assert_eq!(st, Coder { k: 4, s: 0 });
    }

    fn next_predicted(above: &[i32], w: usize, s: &str, k: u32, stage: u32) -> (Vec<i32>, Coder) {
        let (d, n) = bits_of(s);
        let mut b = Bits::new(&d);
        let mut st = Coder { k, s: stage };
        let mut out = vec![0i32; w + 2];
        predicted_line(&mut b, &mut st, w, Some(above), &mut out).unwrap();
        assert_eq!(b.position(), n, "all bits used");
        (out, st)
    }

    #[test]
    fn a_predicted_later_line() {
        let p = [5, 5, 5, 5, 6, 8, 8, 8, 8, 9];
        let (e, st) = next_predicted(&p, 8, "1110011100000010000100101", 2, 3);
        assert_eq!(e, [5, 5, 5, 5, 5, 6, 12, 18, 17, 18]);
        assert_eq!(st, Coder { k: 1, s: 4 });
        let p = [3, 4, 2, 7, 6, 6, 9, 8, 5, 1, 0];
        let (e, st) = next_predicted(&p, 9, "011010100001001000010000110000010010100100", 2, 3);
        assert_eq!(e, [4, 7, 4, 15, 14, 16, 12, 16, 10, 10, 11]);
        assert_eq!(st, Coder { k: 2, s: 3 });
        let p = [5, 5, 5, 5, 6, 8, 8, 8, 8, 9];
        let (e, st) = next_predicted(&p, 8, "011010100001001000010000110000010", 2, 3);
        assert_eq!(e, [5, 6, 6, 6, 8, 9, 12, 8, 13, 14]);
        assert_eq!(st, Coder { k: 2, s: 3 });
    }

    fn next_plain(
        above: &[i32],
        kk: &[u32],
        w: usize,
        s: &str,
        k: u32,
        stage: u32,
    ) -> (Vec<i32>, Vec<u32>, Coder) {
        let (d, n) = bits_of(s);
        let mut b = Bits::new(&d);
        let mut st = Coder { k, s: stage };
        let mut out = vec![0i32; w + 2];
        let mut ks = vec![0u32; w];
        plain_line(&mut b, &mut st, w, Some((above, kk)), &mut out, &mut ks).unwrap();
        assert_eq!(b.position(), n, "all bits used");
        (out, ks, st)
    }

    #[test]
    fn a_plain_later_line() {
        let zero = [0i32; 10];
        let (e, ks, st) = next_plain(
            &zero,
            &[2, 2, 3, 3, 4, 4, 1, 1],
            8,
            "100110101010010101111000101111100",
            2,
            1,
        );
        assert_eq!(e, [0, 0, -4, -1, 2, 1, -4, -14, 6, 0]);
        assert_eq!(ks, [0, 2, 2, 3, 3, 3, 4, 4]);
        assert_eq!(st, Coder { k: 4, s: 0 });
        let p = [0, 3, 0, 0, -2, 0, 5, 1, 0, 0];
        let (e, ks, st) = next_plain(
            &p,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            8,
            "0110101000010010000100001100000100101001001101",
            2,
            1,
        );
        assert_eq!(e, [0, 3, -1, 8, 0, 4, 12, -35, -71, 0]);
        assert_eq!(ks, [2, 2, 3, 3, 4, 5, 6, 6]);
        assert_eq!(st, Coder { k: 6, s: 1 });
        let (e, ks, st) = next_plain(
            &zero,
            &[2, 2, 3, 3, 4, 4, 1, 1],
            8,
            "01101010000100100001000011000001001010010",
            2,
            1,
        );
        assert_eq!(e, [0, -2, -1, 8, 0, -1, 6, -13, 9, 0]);
        assert_eq!(ks, [2, 2, 3, 3, 3, 3, 4, 4]);
        assert_eq!(st, Coder { k: 4, s: 1 });
    }

    #[test]
    fn old_style_multipliers() {
        assert_eq!(old_multiplier(4).unwrap(), 1);
        assert_eq!(old_multiplier(6).unwrap(), 1);
        assert_eq!(old_multiplier(16).unwrap(), 4);
        assert_eq!(old_multiplier(32).unwrap(), 25);
        assert!(old_multiplier(36).is_err());
        assert!(old_multiplier(-1).is_err());
    }

    #[test]
    fn a_quantization_map_and_its_steps() {
        let (d, _) = bits_of("000010010111001001110000101100110001000010011000100000100");
        let grid = quant_grid(&d, 24, 10).unwrap();
        let want: Vec<Vec<u64>> = vec![
            vec![6, 8, 7],
            vec![6, 9, 6],
            vec![6, 12, 10],
            vec![9, 16, 18],
            vec![10, 20, 26],
        ];
        assert_eq!(grid, want);
        let t = step_tables(3, 10, &grid);
        assert_eq!(t[0], vec![vec![1, 2, 2], vec![2, 6, 12]]);
        assert_eq!(t[1], vec![vec![1, 1, 1], vec![1, 3, 3], vec![2, 6, 12]]);
        assert_eq!(
            t[2],
            vec![
                vec![1, 1, 1],
                vec![1, 1, 1],
                vec![1, 2, 2],
                vec![1, 4, 5],
                vec![2, 6, 12]
            ]
        );
    }

    fn tuples(v: Vec<Box>) -> Vec<(usize, usize, usize, usize, usize, usize)> {
        v.iter()
            .map(|b| (b.w, b.h, b.cs, b.ce, b.rs, b.re))
            .collect()
    }

    fn side(l: bool, r: bool, t: bool, b: bool) -> Side {
        Side {
            left: l,
            right: r,
            top: t,
            bottom: b,
        }
    }

    #[test]
    fn the_geometry_of_subbands() {
        assert_eq!(
            tuples(subband_boxes(
                3,
                1088,
                1425,
                side(false, false, false, false)
            )),
            [
                (136, 179, 0, 0, 0, 0),
                (136, 179, 0, 0, 0, 0),
                (136, 178, 0, 0, 0, 0),
                (136, 178, 0, 0, 0, 0),
                (272, 357, 0, 0, 0, 0),
                (272, 356, 0, 0, 0, 0),
                (272, 356, 0, 0, 0, 0),
                (544, 713, 0, 0, 0, 0),
                (544, 712, 0, 0, 0, 0),
                (544, 712, 0, 0, 0, 0)
            ]
        );
        let s = side(false, false, false, false);
        let out: Vec<_> = (0..3).map(|k| level_output(3, 1088, 1425, s, k)).collect();
        assert_eq!(out, [(272, 357), (544, 713), (1088, 1425)]);
        assert_eq!(
            tuples(subband_boxes(3, 1088, 1425, side(true, true, false, false))),
            [
                (137, 179, 0, 1, 0, 0),
                (138, 179, 1, 1, 0, 0),
                (137, 178, 0, 1, 0, 0),
                (138, 178, 1, 1, 0, 0),
                (274, 357, 1, 1, 0, 0),
                (273, 356, 0, 1, 0, 0),
                (274, 356, 1, 1, 0, 0),
                (546, 713, 1, 1, 0, 0),
                (545, 712, 0, 1, 0, 0),
                (546, 712, 1, 1, 0, 0)
            ]
        );
        assert_eq!(
            tuples(subband_boxes(3, 1093, 1090, side(true, true, true, true))),
            [
                (138, 138, 0, 1, 0, 1),
                (139, 138, 1, 1, 0, 1),
                (138, 139, 0, 1, 1, 2),
                (139, 139, 1, 1, 1, 2),
                (275, 275, 1, 1, 0, 2),
                (275, 275, 0, 1, 1, 2),
                (275, 275, 1, 1, 1, 2),
                (548, 547, 1, 1, 0, 2),
                (547, 547, 0, 0, 1, 1),
                (548, 547, 1, 1, 1, 1)
            ]
        );
        let s = side(true, true, true, true);
        let out: Vec<_> = (0..3).map(|k| level_output(3, 1093, 1090, s, k)).collect();
        assert_eq!(out, [(275, 275), (547, 547), (1093, 1090)]);
        assert_eq!(
            tuples(subband_boxes(2, 1093, 1090, side(false, true, false, true))),
            [
                (274, 274, 0, 0, 0, 1),
                (274, 274, 0, 1, 0, 1),
                (274, 274, 0, 0, 0, 2),
                (274, 274, 0, 1, 0, 2),
                (547, 547, 0, 1, 0, 2),
                (547, 546, 0, 0, 0, 1),
                (547, 546, 0, 1, 0, 1)
            ]
        );
        assert_eq!(
            tuples(subband_boxes(1, 70, 45, side(true, false, true, false))),
            [
                (35, 23, 0, 0, 0, 0),
                (36, 23, 1, 0, 0, 0),
                (35, 23, 0, 0, 1, 0),
                (36, 23, 1, 0, 1, 0)
            ]
        );
    }

    fn run_1d(lo: &[i32], hi: &[i32], n: usize, l: bool, r: bool) -> Vec<i32> {
        let mut out = Vec::new();
        inverse_1d(lo, hi, n, l, r, &mut out);
        out
    }

    #[test]
    fn the_inverse_step_in_one_dimension() {
        assert_eq!(
            run_1d(&[9, -14, 17, -8, 20], &[14, 30, 23, 17], 9, false, false),
            [2, 2, -25, 19, 4, 16, -18, 13, 11]
        );
        assert_eq!(
            run_1d(
                &[11, 29, 3, -29, 23],
                &[-1, 19, 30, -15, 11],
                8,
                false,
                true
            ),
            [11, 16, 24, 26, -9, 9, -33, -20]
        );
        assert_eq!(
            run_1d(
                &[-27, 27, -20, -23, -7],
                &[0, 25, -15, -6, 4, -24],
                8,
                true,
                true
            ),
            [-33, 20, 24, -11, -15, -25, -23, -9]
        );
        assert_eq!(
            run_1d(&[6, -15, -30, 16], &[-17, -4, -13, -19], 7, true, false),
            [11, -4, -11, -30, -22, -18, 25]
        );
        assert_eq!(
            run_1d(
                &[28, 25, 19, -6, -20],
                &[18, 21, -26, -22, 9],
                10,
                false,
                false
            ),
            [19, 35, 15, 38, 20, -13, 6, -28, -17, -8]
        );
        assert_eq!(
            run_1d(&[9, -2, -22, -22], &[-30, 25, -30, -17, 19], 7, true, true),
            [10, 29, -1, -36, -10, -34, -23]
        );
        assert_eq!(run_1d(&[7], &[], 1, false, false), [7]);
        assert_eq!(run_1d(&[], &[], 3, true, true), [0, 0, 0]);
    }

    /// The transform's forward step (no neighbours) and its inverse agree.
    #[test]
    fn the_inverse_step_undoes_the_forward_one() {
        let sets: [&[i32]; 5] = [
            &[7, -3],
            &[5, 100, -41],
            &[1, 2, 4, 8, 16],
            &[9, -6, 0, 33, 31, -71, 2, 2],
            &[100, 90, 80, 70, 60, 70, 80, 90, 100],
        ];
        for x in sets {
            let n = x.len();
            let xs = |i: usize| if i > n - 1 { x[n - 2] } else { x[i] };
            let high: Vec<i32> = (0..n / 2)
                .map(|i| x[2 * i + 1] - ((xs(2 * i) + xs(2 * i + 2)) >> 1))
                .collect();
            let h = |j: usize| clamped(&high, j.saturating_sub(1));
            let low: Vec<i32> = (0..n.div_ceil(2))
                .map(|i| x[2 * i] + ((h(i) + h(i + 1) + 2) >> 2))
                .collect();
            assert_eq!(run_1d(&low, &high, n, false, false), x);
        }
    }

    fn rows(v: &[&[i32]]) -> Arr {
        Arr {
            w: v[0].len(),
            h: v.len(),
            d: v.iter().flat_map(|r| r.iter().copied()).collect(),
        }
    }

    #[test]
    fn two_levels_of_the_inverse_wavelet() {
        let bands = [
            rows(&[&[-7, -10, -10], &[-2, 0, -8]]),
            rows(&[&[14, 20], &[-7, -9]]),
            rows(&[&[-8, 4, -1], &[-19, 3, 6]]),
            rows(&[&[-10, -11], &[-4, -16]]),
            rows(&[
                &[1, -1, 18, 17],
                &[-20, 18, 1, -16],
                &[-1, 2, -1, 10],
                &[0, -9, 10, 10],
            ]),
            rows(&[
                &[-9, -17, -4, -19, 2],
                &[5, -19, 15, 6, 3],
                &[4, 17, -20, 8, -18],
            ]),
            rows(&[&[-9, 19, -8, -13], &[-5, 9, 2, 12], &[2, 13, -4, 9]]),
        ];
        let want = rows(&[
            &[-12, 5, 10, -18, -25, 9, 0, 6, -35],
            &[-10, -27, -14, -1, -24, -16, -15, -23, -12],
            &[2, -15, 2, 7, -9, -3, -1, -19, -5],
            &[9, -19, -19, 7, 8, 5, -4, -1, -10],
            &[3, 1, 1, -2, 2, -5, -11, -5, -8],
            &[-2, 3, 6, 0, -12, -9, -9, -2, -22],
            &[-13, -15, -15, -13, 19, 11, -21, 0, 11],
        ]);
        let got = reconstruct(2, 9, 7, side(false, false, false, false), &bands).unwrap();
        assert_eq!(got, want);
    }

    /// Whatever the bytes are, a subband decodes to something or is refused.
    #[test]
    fn noise_never_panics() {
        let mut x = 12345u32;
        for len in [0usize, 1, 2, 7, 40, 300] {
            let data: Vec<u8> = (0..len)
                .map(|_| {
                    x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                    (x >> 24) as u8
                })
                .collect();
            for code in [LineCode::Predicted, LineCode::Plain] {
                for adaptive in [false, true] {
                    let _ = decode_subband(&data, code, adaptive, 4, 17, 9);
                    let _ = decode_subband(&data, code, adaptive, 4, 1, 3);
                }
            }
            let _ = quant_grid(&data, 24, 10);
        }
    }
}
