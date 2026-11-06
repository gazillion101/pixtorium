//! Fujifilm's compressed sensor data (F-6f): the samples of each strip of
//! 768 columns are coded in reading order, six rows at a time, each as the
//! difference from a prediction out of the neighbors of its own color, in
//! an adaptive code (a count of leading zeros times a width that follows
//! the running size of the differences, then that many bits). Lossless
//! files code every difference; lossy ones quantize it by a step set for
//! each line of a strip. The stream starts with a 16-byte description, the
//! byte size of each strip, and, for lossy files, the steps.

use super::Result;
use super::raw::bad;

/// The description at the start of the compressed data.
pub(super) struct Header {
    pub(super) lossless: bool,
    pub(super) xtrans: bool,
    pub(super) bits: u32,
    pub(super) height: usize,
    pub(super) width: usize,
    rounded_width: usize,
    block: usize,
    blocks: usize,
    lines: usize,
}

const BLOCK: usize = 0x300;

pub(super) fn header(d: &[u8]) -> Option<Header> {
    if d.len() < 16 || d[0] != 0x49 || d[1] != 0x53 || d[2] > 1 {
        return None;
    }
    let u16 = |o: usize| u16::from_be_bytes([d[o], d[o + 1]]) as usize;
    let h = Header {
        lossless: d[2] == 1,
        xtrans: d[3] == 16,
        bits: d[4] as u32,
        height: u16(5),
        rounded_width: u16(7),
        width: u16(9),
        block: u16(11),
        blocks: d[13] as usize,
        lines: u16(14),
    };
    let ok = (d[3] == 16 || d[3] == 0)
        && matches!(h.bits, 12 | 14 | 16)
        && h.block == BLOCK
        && h.height >= 6
        && h.height <= 0x4002
        && h.height.is_multiple_of(6)
        && h.lines == h.height / 6
        && h.width >= BLOCK
        && h.width <= 0x4200
        && h.width.is_multiple_of(24)
        && h.rounded_width.is_multiple_of(BLOCK)
        && h.rounded_width >= h.width
        && h.rounded_width - h.width < BLOCK
        && h.blocks > 0
        && h.blocks <= 16
        && h.blocks == h.rounded_width / BLOCK;
    ok.then_some(h)
}

/// A quantization table: how a difference of two neighbors is classed (-4
/// to 4, by thresholds), and the step of the samples coded with it.
struct QTable {
    /// Class of a difference v, at index v + max.
    table: Vec<i8>,
    q_base: i32,
    /// The largest sum of neighbor differences this table serves (the
    /// extra tables of lossy files).
    max_grad: i32,
    /// Weight of the first difference in the class pair.
    mult: i32,
    total: i32,
    raw_bits: i32,
}

fn log2ceil(v: i32) -> i32 {
    let mut n = 0;
    let mut v = v - 1;
    while v > 0 {
        n += 1;
        v >>= 1;
    }
    n
}

impl QTable {
    fn new(max: i32, q_base: i32, mult: i32, max_grad: i32) -> QTable {
        let top = max + 1;
        let mut qp = [
            q_base,
            3 * q_base + 0x12,
            5 * q_base + 0x43,
            7 * q_base + 0x114,
            max,
        ];
        if qp[1] >= top || qp[1] < q_base + 1 {
            qp[1] = q_base + 1;
        }
        if qp[2] < qp[1] || qp[2] >= top {
            qp[2] = qp[1];
        }
        if qp[3] < qp[2] || qp[3] >= top {
            qp[3] = qp[2];
        }
        let table = (-max..=max)
            .map(|v| {
                if v <= -qp[3] {
                    -4
                } else if v <= -qp[2] {
                    -3
                } else if v <= -qp[1] {
                    -2
                } else if v < -qp[0] {
                    -1
                } else if v <= qp[0] {
                    0
                } else if v < qp[1] {
                    1
                } else if v < qp[2] {
                    2
                } else if v < qp[3] {
                    3
                } else {
                    4
                }
            })
            .collect();
        let total = (max + 2 * q_base) / (2 * q_base + 1) + 1;
        QTable {
            table,
            q_base,
            max_grad,
            mult,
            total,
            raw_bits: log2ceil(total),
        }
    }

    fn class(&self, max: i32, v: i32) -> i32 {
        self.table[(max + v).clamp(0, 2 * max) as usize] as i32
    }
}

#[derive(Clone, Copy)]
struct Grad {
    sum: i32,
    n: i32,
}

/// The running sizes of the differences, by class, for one parity of
/// column and one row class: the main table's 41 classes, and 5 for each
/// extra table of a lossy file.
#[derive(Clone)]
struct GradSet {
    main: [Grad; 41],
    extra: [[Grad; 5]; 3],
}

const MIN_VALUE: i32 = 0x40;

/// The 18 line buffers: 5 red (two carried in, three decoded), 8 green, 5
/// blue, each `lw + 2` wide with a helper column at each end.
const R: usize = 0;
const G: usize = 5;
const B: usize = 13;
const LINES: usize = 18;

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        let b = self
            .d
            .get(self.pos >> 3)
            .map_or(0, |b| (b >> (7 - (self.pos & 7))) & 1);
        self.pos += 1;
        b as u32
    }

    /// Leading zeros up to and not counting the 1 that ends them.
    fn zeros(&mut self, most: i32) -> i32 {
        let mut n = 0;
        while self.bit() == 0 {
            n += 1;
            if n > most {
                break;
            }
        }
        n
    }
    fn get(&mut self, n: i32) -> i32 {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit() as i32;
        }
        v
    }
}

struct Strip<'a> {
    bits: Bits<'a>,
    lines: Vec<u16>,
    lw: usize,
    max: i32,
    max_bits: i32,
    main: QTable,
    extra: Vec<QTable>,
    even: [GradSet; 3],
    odd: [GradSet; 3],
}

fn fresh(total: i32) -> Grad {
    Grad {
        sum: ((total + 0x20) >> 6).max(2),
        n: 1,
    }
}

impl Strip<'_> {
    fn at(&self, line: usize, i: usize) -> i32 {
        self.lines[line * (self.lw + 2) + i] as i32
    }
    fn set(&mut self, line: usize, i: usize, v: i32) {
        self.lines[line * (self.lw + 2) + i] = v as u16;
    }

    fn reset_main_grads(&mut self) {
        let g = fresh(self.main.total);
        for s in self.even.iter_mut().chain(self.odd.iter_mut()) {
            s.main = [g; 41];
        }
    }

    /// The main table for a lossy line's step.
    fn set_q_base(&mut self, q_base: i32) {
        if self.main.q_base != q_base {
            self.main = QTable::new(self.max, q_base, 9, 0);
        }
        self.reset_main_grads();
    }

    /// Which table (0 the main, 1 to 3 the extras) codes a sample whose
    /// neighbors differ this little, in a lossy file.
    fn table_for(&self, diff_sum: i32) -> usize {
        for (i, t) in self.extra.iter().enumerate() {
            if self.main.q_base > i as i32 && diff_sum <= t.max_grad {
                return i + 1;
            }
        }
        0
    }

    fn table(&self, k: usize) -> &QTable {
        if k == 0 {
            &self.main
        } else {
            &self.extra[k - 1]
        }
    }

    /// The prediction and the class for an even column of line `c`.
    fn even_terms(&self, c: usize, col: usize) -> (usize, i32, i32) {
        let rb = self.at(c - 1, 1 + 2 * col);
        let rc = self.at(c - 1, 2 * col);
        let rd = self.at(c - 1, 2 + 2 * col);
        let rf = self.at(c - 2, 1 + 2 * col);
        let (d_cb, d_fb, d_db) = ((rc - rb).abs(), (rf - rb).abs(), (rd - rb).abs());
        let interp = if d_cb > d_fb && d_cb > d_db {
            rf + rd + 2 * rb
        } else if d_db > d_cb && d_db > d_fb {
            rf + rc + 2 * rb
        } else {
            rd + rc + 2 * rb
        };
        let k = self.table_for(d_fb + d_cb);
        let t = self.table(k);
        let grad = t.mult * t.class(self.max, rb - rf) + t.class(self.max, rc - rb);
        (k, grad, interp >> 2)
    }

    /// The prediction and the class for an odd column of line `c`.
    fn odd_terms(&self, c: usize, col: usize) -> (usize, i32, i32) {
        let ra = self.at(c, 1 + 2 * col);
        let rb = self.at(c - 1, 2 + 2 * col);
        let rc = self.at(c - 1, 1 + 2 * col);
        let rd = self.at(c - 1, 3 + 2 * col);
        let rg = self.at(c, 3 + 2 * col);
        let interp = if (rb > rc && rb > rd) || (rb < rc && rb < rd) {
            (rg + ra + 2 * rb) >> 2
        } else {
            (ra + rg) >> 1
        };
        let k = self.table_for((rb - rc).abs() + (rc - ra).abs());
        let t = self.table(k);
        let grad = t.mult * t.class(self.max, rb - rc) + t.class(self.max, rc - ra);
        (k, grad, interp)
    }

    /// One coded sample: the difference read with the class's running
    /// size, added to the prediction.
    fn sample(&mut self, k: usize, grad: i32, interp: i32, row: usize, even: bool) -> Result<i32> {
        let (total, raw_bits, q_base) = {
            let t = self.table(k);
            (t.total, t.raw_bits, t.q_base)
        };
        let set = if even {
            &mut self.even[row % 3]
        } else {
            &mut self.odd[row % 3]
        };
        let gi = grad.unsigned_abs() as usize;
        let g = if k == 0 {
            &mut set.main[gi]
        } else {
            &mut set.extra[k - 1][gi]
        };
        let zeros = self.bits.zeros(self.max_bits);
        let code = if zeros < self.max_bits - raw_bits - 1 {
            let width = bit_diff(g.sum, g.n);
            self.bits.get(width) + (zeros << width)
        } else {
            self.bits.get(raw_bits) + 1
        };
        if code < 0 || code >= total {
            return bad("the compressed sensor data is damaged");
        }
        let code = if code & 1 == 1 {
            -1 - code / 2
        } else {
            code / 2
        };
        g.sum += code.abs();
        if g.n == MIN_VALUE {
            g.sum >>= 1;
            g.n >>= 1;
        }
        g.n += 1;
        let step = 2 * q_base + 1;
        let mut v = if grad < 0 {
            interp - code * step
        } else {
            interp + code * step
        };
        if v < -q_base {
            v += total * step;
        } else if v > q_base + self.max {
            v -= total * step;
        }
        Ok(v.clamp(0, self.max))
    }

    /// The helper columns of lines `from` to `to` from the line above.
    fn extend(&mut self, from: usize, to: usize) {
        let w = self.lw + 2;
        for l in from..=to {
            let a = self.at(l - 1, 1);
            let b = self.at(l - 1, w - 2);
            self.set(l, 0, a);
            self.set(l, w - 1, b);
        }
    }

    /// Six rows: each row codes two lines, in step, evens four columns
    /// ahead of odds. On an X-Trans sensor some even columns are not coded
    /// (the pattern has no sample there) and take their prediction. `f`
    /// gives each coded sample from its table, class and prediction (the
    /// decoder reads it; a test's encoder writes it).
    fn rows<F>(&mut self, xtrans: bool, mut f: F) -> Result<()>
    where
        F: FnMut(&mut Self, usize, usize, usize, i32, i32, usize, bool) -> Result<i32>,
    {
        let half = self.lw / 2;
        let (mut nr, mut ng, mut nb) = (0, 0, 0);
        for row in 0..6 {
            let pair: [usize; 2] = if row % 2 == 0 {
                let p = [R + 2 + nr, G + 2 + ng];
                nr += 1;
                ng += 1;
                p
            } else {
                let p = [G + 2 + ng, B + 2 + nb];
                ng += 1;
                nb += 1;
                p
            };
            let (mut even, mut odd) = ([0usize; 2], [0usize; 2]);
            for i in 0..half + 4 {
                if i < half {
                    for (comp, &c) in pair.iter().enumerate() {
                        let col = even[comp];
                        let skip = xtrans
                            && ((comp == 0
                                && (row == 0
                                    || (row == 2 && i % 2 == 0)
                                    || (row == 4 && i % 2 != 0)
                                    || row == 5))
                                || (comp == 1
                                    && (row == 1
                                        || row == 2
                                        || (row == 3 && i % 2 != 0)
                                        || (row == 5 && i % 2 == 0))));
                        let (k, grad, interp) = self.even_terms(c, col);
                        let v = if skip {
                            interp
                        } else {
                            f(self, c, 1 + 2 * col, k, grad, interp, row, true)?
                        };
                        self.set(c, 1 + 2 * col, v);
                        even[comp] += 1;
                    }
                }
                if i >= 4 {
                    for (comp, &c) in pair.iter().enumerate() {
                        let col = odd[comp];
                        let (k, grad, interp) = self.odd_terms(c, col);
                        let v = f(self, c, 2 + 2 * col, k, grad, interp, row, false)?;
                        self.set(c, 2 + 2 * col, v);
                        odd[comp] += 1;
                    }
                }
            }
            if row % 2 == 0 {
                self.extend(R + 2, R + 4);
                self.extend(G + 2, G + 7);
            } else {
                self.extend(G + 2, G + 7);
                self.extend(B + 2, B + 4);
            }
        }
        Ok(())
    }

    fn decode_rows(&mut self, xtrans: bool) -> Result<()> {
        self.rows(xtrans, |s, _, _, k, grad, interp, row, even| {
            s.sample(k, grad, interp, row, even)
        })
    }

    /// The decoded six rows into the mosaic, `cols` wide at `x0`, `y0`.
    #[allow(clippy::too_many_arguments)]
    fn copy_out(
        &self,
        out: &mut [u16],
        w: usize,
        x0: usize,
        y0: usize,
        cols: usize,
        cell: &[[u8; 6]; 6],
        xtrans: bool,
    ) {
        for row in 0..6 {
            for col in 0..cols {
                let (color, idx) = if xtrans {
                    let i = ((col * 2 / 3) & !1) | ((col % 3) & 1);
                    (cell[row][col % 6], i + ((col % 3) >> 1))
                } else {
                    (cell[row % 2][col % 2], col >> 1)
                };
                let line = match color {
                    0 => R + 2 + (row >> 1),
                    1 => G + 2 + row,
                    _ => B + 2 + (row >> 1),
                };
                out[(y0 + row) * w + x0 + col] = self.lines[line * (self.lw + 2) + 1 + idx];
            }
        }
    }

    /// After six rows: the last two lines of each color are carried in as
    /// the first two, and the rest start clear.
    fn carry(&mut self) {
        let w = self.lw + 2;
        for (first, count) in [(R, 5), (G, 8), (B, 5)] {
            for k in 0..2 {
                let (dst, src) = (first + k, first + count - 2 + k);
                self.lines.copy_within(src * w..(src + 1) * w, dst * w);
            }
            for l in first + 2..first + count {
                self.lines[l * w..(l + 1) * w].fill(0);
            }
            let a = self.at(first + 1, w - 2);
            self.set(first + 2, w - 1, a);
        }
    }
}

/// How many doublings of `n` reach `sum`, at most 15.
fn bit_diff(sum: i32, n: i32) -> i32 {
    let mut d = 0;
    if n < sum {
        while d < 15 && (n << (d + 1)) < sum {
            d += 1;
        }
        d += 1;
    }
    d
}

const RGGB: [[u8; 6]; 6] = [
    [0, 1, 0, 1, 0, 1],
    [1, 2, 1, 2, 1, 2],
    [0; 6],
    [0; 6],
    [0; 6],
    [0; 6],
];

/// The mosaic, `h.width` x `h.height`, from the compressed data `d` (the
/// description included). `cell`: the X-Trans pattern from the file's
/// corner, for the X-Trans layout.
pub(super) fn decode(d: &[u8], h: &Header, cell: Option<&[[u8; 6]; 6]>) -> Result<Vec<u16>> {
    let max = (1i32 << h.bits) - 1;
    let lw = if h.xtrans { BLOCK * 2 / 3 } else { BLOCK / 2 };
    let cell = match (h.xtrans, cell) {
        (true, Some(c)) => *c,
        (true, None) => return bad("an X-Trans file without its pattern"),
        (false, _) => RGGB,
    };
    // The strips' sizes, then (lossy) the steps of each line, then the strips.
    let mut at = 16;
    let mut sizes = Vec::with_capacity(h.blocks);
    for _ in 0..h.blocks {
        let Some(s) = d.get(at..at + 4) else {
            return bad("the compressed sensor data is short");
        };
        sizes.push(u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize);
        at += 4;
    }
    at = (at + 15) & !15;
    let line_step = (h.lines + 15) & !15;
    let mut q_bases: &[u8] = &[];
    if !h.lossless {
        let n = h.blocks * line_step;
        let Some(q) = d.get(at..at + n) else {
            return bad("the compressed sensor data is short");
        };
        q_bases = q;
        at += n;
    }
    let mut out = vec![0u16; h.width * h.height];
    let extra: Vec<QTable> = if h.lossless {
        Vec::new()
    } else {
        (0..3).map(|q| QTable::new(max, q, 3, 5 + q)).collect()
    };
    for (block, &size) in sizes.iter().enumerate() {
        let Some(data) = d.get(at..(at + size).min(d.len())) else {
            return bad("the compressed sensor data is short");
        };
        at += size;
        let main = QTable::new(max, 0, 9, 0);
        let g = fresh(main.total);
        let set = GradSet {
            main: [g; 41],
            extra: [[Grad { sum: 0, n: 1 }; 5]; 3],
        };
        let mut s = Strip {
            bits: Bits { d: data, pos: 0 },
            lines: vec![0; LINES * (lw + 2)],
            lw,
            max,
            max_bits: 4 * log2ceil(max + 1),
            main,
            extra: extra
                .iter()
                .map(|t| QTable::new(max, t.q_base, 3, t.max_grad))
                .collect(),
            even: [set.clone(), set.clone(), set.clone()],
            odd: [set.clone(), set.clone(), set],
        };
        for (k, t) in s.extra.iter().enumerate() {
            let g = fresh(t.total);
            for gs in s.even.iter_mut().chain(s.odd.iter_mut()) {
                gs.extra[k] = [g; 5];
            }
        }
        let x0 = block * BLOCK;
        let cols = if block + 1 == h.blocks {
            h.width - x0
        } else {
            BLOCK
        };
        for line in 0..h.lines {
            if !h.lossless {
                let q = q_bases[block * line_step + line] as i32;
                if line == 0 || q != s.main.q_base {
                    s.set_q_base(q);
                }
            }
            s.decode_rows(h.xtrans)?;
            s.copy_out(&mut out, h.width, x0, line * 6, cols, &cell, h.xtrans);
            if line + 1 < h.lines {
                s.carry();
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::raw_fit::testing::Bw;
    use super::*;

    const XTRANS: [[u8; 6]; 6] = [
        [1, 1, 0, 1, 1, 2],
        [1, 1, 2, 1, 1, 0],
        [2, 0, 1, 0, 2, 1],
        [1, 1, 2, 1, 1, 0],
        [1, 1, 0, 1, 1, 2],
        [0, 2, 1, 2, 0, 1],
    ];

    /// A picture: smooth waves, a little noise, and a few extreme samples.
    fn picture(w: usize, h: usize, max: i32) -> Vec<u16> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f64, (i / w) as f64);
                let v = 0.5
                    + 0.4 * (x / 37.0).sin() * (y / 5.0).cos()
                    + 0.05 * ((i * 7919) % 13) as f64 / 13.0;
                let v = (v * max as f64) as i32;
                (match i % 997 {
                    0 => 0,
                    500 => max,
                    _ => v.clamp(0, max),
                }) as u16
            })
            .collect()
    }

    /// Codes `px` (`w` x `h`, `w` a multiple of 768) as a compressed stream:
    /// the decoder's own predictions, each difference written the way the
    /// decoder reads it. `q_bases`: the step of each line (lossy), or none.
    fn encode(
        px: &[u16],
        w: usize,
        h: usize,
        bits: u32,
        xtrans: bool,
        q_bases: Option<&[u8]>,
    ) -> Vec<u8> {
        let max = (1i32 << bits) - 1;
        let lossless = q_bases.is_none();
        let lw = if xtrans { BLOCK * 2 / 3 } else { BLOCK / 2 };
        let cell = if xtrans { XTRANS } else { RGGB };
        let blocks = w / BLOCK;
        let lines = h / 6;
        let line_step = (lines + 15) & !15;
        let extra: Vec<QTable> = if lossless {
            Vec::new()
        } else {
            (0..3).map(|q| QTable::new(max, q, 3, 5 + q)).collect()
        };
        let mut strips: Vec<Vec<u8>> = Vec::new();
        for block in 0..blocks {
            let main = QTable::new(max, 0, 9, 0);
            let g = fresh(main.total);
            let set = GradSet {
                main: [g; 41],
                extra: [[Grad { sum: 0, n: 1 }; 5]; 3],
            };
            let mut s = Strip {
                bits: Bits { d: &[], pos: 0 },
                lines: vec![0; LINES * (lw + 2)],
                lw,
                max,
                max_bits: 4 * log2ceil(max + 1),
                main,
                extra: extra
                    .iter()
                    .map(|t| QTable::new(max, t.q_base, 3, t.max_grad))
                    .collect(),
                even: [set.clone(), set.clone(), set.clone()],
                odd: [set.clone(), set.clone(), set],
            };
            for (k, t) in s.extra.iter().enumerate() {
                let g = fresh(t.total);
                for gs in s.even.iter_mut().chain(s.odd.iter_mut()) {
                    gs.extra[k] = [g; 5];
                }
            }
            let mut bw = Bw::new();
            for line in 0..lines {
                if let Some(q) = q_bases {
                    let q = q[block * line_step + line] as i32;
                    if line == 0 || q != s.main.q_base {
                        s.set_q_base(q);
                    }
                }
                // What each coded slot of the six rows holds, by the
                // decoder's own mapping.
                let mut want = vec![-1i32; LINES * (lw + 2)];
                for row in 0..6 {
                    for col in 0..BLOCK {
                        let (color, idx) = if xtrans {
                            let i = ((col * 2 / 3) & !1) | ((col % 3) & 1);
                            (cell[row][col % 6], i + ((col % 3) >> 1))
                        } else {
                            (cell[row % 2][col % 2], col >> 1)
                        };
                        let l = match color {
                            0 => R + 2 + (row >> 1),
                            1 => G + 2 + row,
                            _ => B + 2 + (row >> 1),
                        };
                        want[l * (lw + 2) + 1 + idx] =
                            px[(line * 6 + row) * w + block * BLOCK + col] as i32;
                    }
                }
                s.rows(xtrans, |s, c, slot, k, grad, interp, row, even| {
                    let value = want[c * (lw + 2) + slot].max(0);
                    let (total, raw_bits, q_base) = {
                        let t = s.table(k);
                        (t.total, t.raw_bits, t.q_base)
                    };
                    let step = 2 * q_base + 1;
                    // The difference in steps, within the code's range.
                    let diff = value - interp;
                    let mut code = if diff >= 0 {
                        (diff + step / 2) / step
                    } else {
                        -((-diff + step / 2) / step)
                    };
                    if grad < 0 {
                        code = -code;
                    }
                    while code > (total - 1) / 2 {
                        code -= total;
                    }
                    while code < -(total / 2) {
                        code += total;
                    }
                    let u = if code >= 0 { 2 * code } else { -2 * code - 1 };
                    assert!(u < total, "{u} {total}");
                    let set = if even {
                        &mut s.even[row % 3]
                    } else {
                        &mut s.odd[row % 3]
                    };
                    let gi = grad.unsigned_abs() as usize;
                    let g = if k == 0 {
                        &mut set.main[gi]
                    } else {
                        &mut set.extra[k - 1][gi]
                    };
                    let threshold = s.max_bits - raw_bits - 1;
                    let width = bit_diff(g.sum, g.n);
                    let high = u >> width;
                    if high < threshold {
                        for _ in 0..high {
                            bw.put(0, 1);
                        }
                        bw.put(1, 1);
                        if width > 0 {
                            bw.put((u & ((1 << width) - 1)) as u32, width as u32);
                        }
                    } else {
                        for _ in 0..threshold {
                            bw.put(0, 1);
                        }
                        bw.put(1, 1);
                        bw.put((u - 1) as u32, raw_bits as u32);
                    }
                    g.sum += code.abs();
                    if g.n == MIN_VALUE {
                        g.sum >>= 1;
                        g.n >>= 1;
                    }
                    g.n += 1;
                    // What the decoder will hold.
                    let mut v = if grad < 0 {
                        interp - code * step
                    } else {
                        interp + code * step
                    };
                    if v < -q_base {
                        v += total * step;
                    } else if v > q_base + max {
                        v -= total * step;
                    }
                    Ok(v.clamp(0, max))
                })
                .unwrap();
                if line + 1 < lines {
                    s.carry();
                }
            }
            strips.push(bw.finish());
        }
        let mut out = vec![
            0x49,
            0x53,
            lossless as u8,
            if xtrans { 16 } else { 0 },
            bits as u8,
        ];
        out.extend((h as u16).to_be_bytes());
        out.extend((w as u16).to_be_bytes());
        out.extend((w as u16).to_be_bytes());
        out.extend((BLOCK as u16).to_be_bytes());
        out.push(blocks as u8);
        out.extend((lines as u16).to_be_bytes());
        for s in &strips {
            out.extend((s.len() as u32).to_be_bytes());
        }
        while !out.len().is_multiple_of(16) {
            out.push(0);
        }
        if let Some(q) = q_bases {
            out.extend_from_slice(&q[..blocks * line_step]);
        }
        for s in strips {
            out.extend(s);
        }
        out
    }

    #[test]
    fn lossless_x_trans_and_bayer_come_back_exactly() {
        for (xtrans, bits) in [(true, 14), (false, 14), (false, 16), (true, 12)] {
            let (w, h) = (BLOCK * 2, 12);
            let px = picture(w, h, (1 << bits) - 1);
            let d = encode(&px, w, h, bits, xtrans, None);
            let hd = header(&d).expect("a header");
            assert!(hd.lossless && hd.xtrans == xtrans && (hd.width, hd.height) == (w, h));
            let got = decode(&d, &hd, Some(&XTRANS)).unwrap();
            assert_eq!(got, px, "xtrans {xtrans}, {bits} bits");
        }
    }

    #[test]
    fn lossy_lines_come_back_within_their_step() {
        let (w, h) = (BLOCK, 24);
        let px = picture(w, h, 16383);
        let q_bases = [0u8, 1, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let d = encode(&px, w, h, 14, true, Some(&q_bases));
        let hd = header(&d).expect("a header");
        assert!(!hd.lossless);
        let got = decode(&d, &hd, Some(&XTRANS)).unwrap();
        for (i, (&g, &p)) in got.iter().zip(&px).enumerate() {
            let q = q_bases[i / w / 6] as i32;
            assert!(
                (g as i32 - p as i32).abs() <= q,
                "at {i}: {g} vs {p}, step {q}"
            );
        }
    }

    #[test]
    fn a_damaged_stream_is_an_error_not_a_crash() {
        let (w, h) = (BLOCK, 6);
        let px = picture(w, h, 16383);
        let mut d = encode(&px, w, h, 14, false, None);
        let hd = header(&d).expect("a header");
        for i in (32..d.len()).step_by(17) {
            d[i] ^= 0xa5;
        }
        let _ = decode(&d, &hd, None);
        let _ = decode(&d[..40], &hd, None);
        assert!(header(&d[..10]).is_none());
    }
}
