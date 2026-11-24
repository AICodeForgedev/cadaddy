//! JBIG2 images (the PDF `JBIG2Decode` filter, PDF 1.7 §7.4.7): the bi-level coding of ITU-T
//! Recommendation T.88 that scanned sheets and black-and-white pictures are often stored in.
//! Written from the public recommendation. PDF embeds the segments of one page (Annex D.3, the
//! embedded organisation), with shared symbol dictionaries in a `JBIG2Globals` stream.
//!
//! Handled: page information, end of stripe/page/file, generic regions (arithmetic coding with
//! templates 0–3 and typical prediction, or MMR coding, §6.2), symbol dictionaries and text
//! regions coded arithmetically (§6.5, §6.4), with refinement and refinement aggregation
//! (§6.3). Not handled (the image reports as not converted, or the segment is left out):
//! Huffman-coded symbol dictionaries and text regions, pattern dictionaries and halftone
//! regions, and intermediate regions refined later.
//!
//! Every size and count is checked against the image's own size; hostile data ends the image.

use cadaddy_render::images::MAX_PIXELS;

/// Most symbols in a dictionary or a text region (counts are hostile).
const MAX_SYMBOLS: u32 = 1 << 20;
/// Most pixels of all a dictionary's symbols together.
const MAX_SYMBOL_PIXELS: u64 = 1 << 28;
/// Most symbol instances in one text region.
const MAX_INSTANCES: u32 = 1 << 22;
/// Most segments in a stream.
const MAX_SEGMENTS: usize = 1 << 16;
/// Deepest refinement aggregation (a symbol made of symbols made of symbols ...).
const MAX_AGG_DEPTH: usize = 4;

// ---------------------------------------------------------------------------------------------
// The MQ arithmetic decoder (Annex E)
// ---------------------------------------------------------------------------------------------

/// Annex E table E.1: Qe, the next index after an MPS and after an LPS, and whether an LPS
/// swaps the MPS sense.
const QE: [(u32, u8, u8, bool); 47] = [
    (0x5601, 1, 1, true),
    (0x3401, 2, 6, false),
    (0x1801, 3, 9, false),
    (0x0AC1, 4, 12, false),
    (0x0521, 5, 29, false),
    (0x0221, 38, 33, false),
    (0x5601, 7, 6, true),
    (0x5401, 8, 14, false),
    (0x4801, 9, 14, false),
    (0x3801, 10, 14, false),
    (0x3001, 11, 17, false),
    (0x2401, 12, 18, false),
    (0x1C01, 13, 20, false),
    (0x1601, 29, 21, false),
    (0x5601, 15, 14, true),
    (0x5401, 16, 14, false),
    (0x5101, 17, 15, false),
    (0x4801, 18, 16, false),
    (0x3801, 19, 17, false),
    (0x3401, 20, 18, false),
    (0x3001, 21, 19, false),
    (0x2801, 22, 19, false),
    (0x2401, 23, 20, false),
    (0x2201, 24, 21, false),
    (0x1C01, 25, 22, false),
    (0x1801, 26, 23, false),
    (0x1601, 27, 24, false),
    (0x1401, 28, 25, false),
    (0x1201, 29, 26, false),
    (0x1101, 30, 27, false),
    (0x0AC1, 31, 28, false),
    (0x09C1, 32, 29, false),
    (0x08A1, 33, 30, false),
    (0x0521, 34, 31, false),
    (0x0441, 35, 32, false),
    (0x02A1, 36, 33, false),
    (0x0221, 37, 34, false),
    (0x0141, 38, 35, false),
    (0x0111, 39, 36, false),
    (0x0085, 40, 37, false),
    (0x0049, 41, 38, false),
    (0x0025, 42, 39, false),
    (0x0015, 43, 40, false),
    (0x0009, 44, 41, false),
    (0x0005, 45, 42, false),
    (0x0001, 45, 43, false),
    (0x5601, 46, 46, false),
];

/// A context's state: its index into [`QE`] and its MPS sense.
#[derive(Clone, Copy, Debug, Default)]
struct Cx {
    i: u8,
    mps: u8,
}

/// The decoder of §E.3 (the software-convention form: C split into a high and a low word).
struct Mq<'a> {
    data: &'a [u8],
    bp: usize,
    c: u32,
    a: u32,
    ct: u32,
}

impl<'a> Mq<'a> {
    fn new(data: &'a [u8]) -> Self {
        let mut d = Mq { data, bp: 0, c: 0, a: 0, ct: 0 };
        // INITDEC (E.3.5)
        d.c = u32::from(d.byte(0)) << 16;
        d.byte_in();
        d.c <<= 7;
        d.ct = d.ct.saturating_sub(7);
        d.a = 0x8000;
        d
    }

    /// A byte of the data; past its end, 0xFF (as the recommendation says the decoder sees).
    fn byte(&self, i: usize) -> u8 {
        self.data.get(i).copied().unwrap_or(0xFF)
    }

    /// BYTEIN (E.3.4).
    fn byte_in(&mut self) {
        if self.byte(self.bp) == 0xFF {
            if self.byte(self.bp + 1) > 0x8F {
                self.c = self.c.wrapping_add(0xFF00);
                self.ct = 8;
            } else {
                self.bp += 1;
                self.c = self.c.wrapping_add(u32::from(self.byte(self.bp)) << 9);
                self.ct = 7;
            }
        } else {
            self.bp += 1;
            self.c = self.c.wrapping_add(u32::from(self.byte(self.bp)) << 8);
            self.ct = 8;
        }
    }

    /// DECODE (E.3.2) of one bit in context `cx`.
    fn bit(&mut self, cx: &mut Cx) -> u8 {
        let Some(&(qe, nmps, nlps, switch)) = QE.get(usize::from(cx.i)) else { return 0 };
        self.a = self.a.wrapping_sub(qe);
        let d;
        if (self.c >> 16) < qe {
            // LPS_EXCHANGE
            if self.a < qe {
                d = cx.mps;
                cx.i = nmps;
            } else {
                d = 1 - cx.mps;
                if switch {
                    cx.mps = 1 - cx.mps;
                }
                cx.i = nlps;
            }
            self.a = qe;
        } else {
            self.c = self.c.wrapping_sub(qe << 16);
            if self.a & 0x8000 != 0 {
                return cx.mps;
            }
            // MPS_EXCHANGE
            if self.a < qe {
                d = 1 - cx.mps;
                if switch {
                    cx.mps = 1 - cx.mps;
                }
                cx.i = nlps;
            } else {
                d = cx.mps;
                cx.i = nmps;
            }
        }
        // RENORMD
        loop {
            if self.ct == 0 {
                self.byte_in();
            }
            self.a <<= 1;
            self.c <<= 1;
            self.ct = self.ct.saturating_sub(1);
            if self.a & 0x8000 != 0 {
                break;
            }
        }
        d
    }
}

/// An integer decoding procedure's contexts (Annex A.2: IADH, IADW, IAEX, ...).
struct IntCx(Vec<Cx>);

impl IntCx {
    fn new() -> Self {
        IntCx(vec![Cx::default(); 512])
    }

    /// The next integer, `None` for OOB.
    fn decode(&mut self, mq: &mut Mq) -> Option<i64> {
        let mut prev = 1usize;
        let mut bit = |mq: &mut Mq, prev: &mut usize| -> u8 {
            let d = self.0.get_mut(*prev).map_or(0, |cx| mq.bit(cx));
            *prev = if *prev < 256 { (*prev << 1) | usize::from(d) } else { (((*prev << 1) | usize::from(d)) & 511) | 256 };
            d
        };
        let s = bit(mq, &mut prev);
        let (bits, offset) = if bit(mq, &mut prev) == 0 {
            (2, 0)
        } else if bit(mq, &mut prev) == 0 {
            (4, 4)
        } else if bit(mq, &mut prev) == 0 {
            (6, 20)
        } else if bit(mq, &mut prev) == 0 {
            (8, 84)
        } else if bit(mq, &mut prev) == 0 {
            (12, 340)
        } else {
            (32, 4436)
        };
        let mut v: i64 = 0;
        for _ in 0..bits {
            v = (v << 1) | i64::from(bit(mq, &mut prev));
        }
        v += offset;
        match (s, v) {
            (1, 0) => None,
            (1, v) => Some(-v),
            (_, v) => Some(v),
        }
    }
}

/// IAID (Annex A.3): a symbol number of `len` bits.
struct IdCx {
    cx: Vec<Cx>,
    len: u32,
}

impl IdCx {
    fn new(len: u32) -> Self {
        IdCx { cx: vec![Cx::default(); 1usize << (len.min(30) + 1)], len: len.min(30) }
    }

    fn decode(&mut self, mq: &mut Mq) -> usize {
        let mut prev = 1usize;
        for _ in 0..self.len {
            let d = self.cx.get_mut(prev).map_or(0, |cx| mq.bit(cx));
            prev = (prev << 1) | usize::from(d);
        }
        prev - (1usize << self.len)
    }
}

// ---------------------------------------------------------------------------------------------
// Bitmaps
// ---------------------------------------------------------------------------------------------

/// A bi-level bitmap, a byte per pixel (1 = black).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Bitmap {
    fn new(w: usize, h: usize, fill: u8) -> Option<Bitmap> {
        let n = (w as u64).checked_mul(h as u64)?;
        (n <= MAX_PIXELS).then(|| Bitmap { w, h, px: vec![fill; n as usize] })
    }

    /// The pixel at (x, y); 0 outside.
    #[inline]
    fn get(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return 0;
        }
        self.px.get(y as usize * self.w + x as usize).copied().unwrap_or(0)
    }

    #[inline]
    fn set(&mut self, x: usize, y: usize, v: u8) {
        if x < self.w
            && let Some(p) = self.px.get_mut(y * self.w + x)
        {
            *p = v;
        }
    }

    /// Draws `src` at (x, y) with a combination operator (0 OR, 1 AND, 2 XOR, 3 XNOR, 4 REPLACE).
    fn compose(&mut self, src: &Bitmap, x: i64, y: i64, op: u8) {
        for sy in 0..src.h {
            let ty = y + sy as i64;
            if ty < 0 || ty as usize >= self.h {
                continue;
            }
            for sx in 0..src.w {
                let tx = x + sx as i64;
                if tx < 0 || tx as usize >= self.w {
                    continue;
                }
                let s = src.px.get(sy * src.w + sx).copied().unwrap_or(0);
                if let Some(d) = self.px.get_mut(ty as usize * self.w + tx as usize) {
                    *d = match op {
                        0 => *d | s,
                        1 => *d & s,
                        2 => *d ^ s,
                        3 => 1 - (*d ^ s),
                        _ => s,
                    };
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Generic region decoding (§6.2)
// ---------------------------------------------------------------------------------------------

/// The fixed context pixels of each template, the context's bit 0 first; `None` marks where
/// the adaptive pixels go (in order AT1, AT2, ...).
const TEMPLATES: [&[Option<(i8, i8)>]; 4] = [
    &[
        Some((-1, 0)),
        Some((-2, 0)),
        Some((-3, 0)),
        Some((-4, 0)),
        None,
        Some((2, -1)),
        Some((1, -1)),
        Some((0, -1)),
        Some((-1, -1)),
        Some((-2, -1)),
        None,
        None,
        Some((1, -2)),
        Some((0, -2)),
        Some((-1, -2)),
        None,
    ],
    &[
        Some((-1, 0)),
        Some((-2, 0)),
        Some((-3, 0)),
        None,
        Some((2, -1)),
        Some((1, -1)),
        Some((0, -1)),
        Some((-1, -1)),
        Some((-2, -1)),
        Some((2, -2)),
        Some((1, -2)),
        Some((0, -2)),
        Some((-1, -2)),
    ],
    &[Some((-1, 0)), Some((-2, 0)), None, Some((1, -1)), Some((0, -1)), Some((-1, -1)), Some((-2, -1)), Some((1, -2)), Some((0, -2)), Some((-1, -2))],
    &[Some((-1, 0)), Some((-2, 0)), Some((-3, 0)), Some((-4, 0)), None, Some((1, -1)), Some((0, -1)), Some((-1, -1)), Some((-2, -1)), Some((-3, -1))],
];

/// The context typical prediction's SLTP bit is decoded in, per template (§6.2.5.7).
const SLTP_CX: [usize; 4] = [0x9B25, 0x0795, 0x00E5, 0x0195];

/// The generic region decoding parameters.
#[derive(Clone, Debug)]
struct Generic {
    template: usize,
    tpgdon: bool,
    at: Vec<(i8, i8)>,
}

impl Generic {
    fn pixels(&self) -> Vec<(i64, i64)> {
        let t = TEMPLATES.get(self.template).copied().unwrap_or(&[]);
        let mut at = self.at.iter();
        t.iter().map(|p| p.or_else(|| at.next().copied()).map_or((0, -1), |(x, y)| (i64::from(x), i64::from(y)))).collect()
    }

    fn contexts(&self) -> Vec<Cx> {
        vec![Cx::default(); 1 << 16]
    }

    /// Decodes a `w × h` bitmap arithmetically with `cx` (shared across a dictionary's symbols).
    fn decode(&self, mq: &mut Mq, cx: &mut [Cx], w: usize, h: usize) -> Option<Bitmap> {
        let mut b = Bitmap::new(w, h, 0)?;
        let pixels = self.pixels();
        let sltp = SLTP_CX.get(self.template).copied().unwrap_or(0);
        let mut ltp = 0u8;
        for y in 0..h {
            if self.tpgdon {
                ltp ^= cx.get_mut(sltp).map_or(0, |c| mq.bit(c));
                if ltp == 1 {
                    // typical row: a copy of the one above
                    for x in 0..w {
                        let v = b.get(x as i64, y as i64 - 1);
                        b.set(x, y, v);
                    }
                    continue;
                }
            }
            let yi = y as i64;
            for x in 0..w {
                let xi = x as i64;
                let mut ctx = 0usize;
                for (k, (dx, dy)) in pixels.iter().enumerate() {
                    ctx |= usize::from(b.get(xi + dx, yi + dy)) << k;
                }
                let v = cx.get_mut(ctx).map_or(0, |c| mq.bit(c));
                if v == 1 {
                    b.set(x, y, 1);
                }
            }
        }
        Some(b)
    }
}

/// An MMR-coded generic region: T.6 coding, 1 = black.
fn decode_mmr(data: &[u8], w: usize, h: usize) -> Option<Bitmap> {
    let p = crate::pdf_ccitt::FaxParams { k: -1, columns: w, rows: h, encoded_byte_align: false, black_is_1: true };
    let packed = crate::pdf_ccitt::decode(data, &p, h)?;
    let rb = w.div_ceil(8);
    let mut b = Bitmap::new(w, h, 0)?;
    for y in 0..h {
        for x in 0..w {
            if packed.get(y * rb + x / 8).is_some_and(|byte| (byte >> (7 - x % 8)) & 1 == 1) {
                b.set(x, y, 1);
            }
        }
    }
    Some(b)
}

// ---------------------------------------------------------------------------------------------
// Generic refinement region decoding (§6.3)
// ---------------------------------------------------------------------------------------------

/// Refines `reference` (offset `dx`, `dy`) into a `w × h` bitmap (typical prediction off).
fn refine(mq: &mut Mq, cx: &mut [Cx], template: u8, at: &[(i8, i8)], reference: &Bitmap, dx: i64, dy: i64, w: usize, h: usize) -> Option<Bitmap> {
    let mut b = Bitmap::new(w, h, 0)?;
    let a = |i: usize| at.get(i).map_or((-1i64, -1i64), |(x, y)| (i64::from(*x), i64::from(*y)));
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let (rx, ry) = (x - dx, y - dy);
            let ctx = if template == 0 {
                let (a1, a2) = (a(0), a(1));
                usize::from(b.get(x - 1, y))
                    | usize::from(b.get(x + 1, y - 1)) << 1
                    | usize::from(b.get(x, y - 1)) << 2
                    | usize::from(b.get(x + a1.0, y + a1.1)) << 3
                    | usize::from(reference.get(rx + 1, ry + 1)) << 4
                    | usize::from(reference.get(rx, ry + 1)) << 5
                    | usize::from(reference.get(rx - 1, ry + 1)) << 6
                    | usize::from(reference.get(rx + 1, ry)) << 7
                    | usize::from(reference.get(rx, ry)) << 8
                    | usize::from(reference.get(rx - 1, ry)) << 9
                    | usize::from(reference.get(rx + 1, ry - 1)) << 10
                    | usize::from(reference.get(rx, ry - 1)) << 11
                    | usize::from(reference.get(rx + a2.0, ry + a2.1)) << 12
            } else {
                usize::from(b.get(x - 1, y))
                    | usize::from(b.get(x + 1, y - 1)) << 1
                    | usize::from(b.get(x, y - 1)) << 2
                    | usize::from(b.get(x - 1, y - 1)) << 3
                    | usize::from(reference.get(rx + 1, ry + 1)) << 4
                    | usize::from(reference.get(rx, ry + 1)) << 5
                    | usize::from(reference.get(rx + 1, ry)) << 6
                    | usize::from(reference.get(rx, ry)) << 7
                    | usize::from(reference.get(rx - 1, ry)) << 8
                    | usize::from(reference.get(rx, ry - 1)) << 9
            };
            if cx.get_mut(ctx).map_or(0, |c| mq.bit(c)) == 1 {
                b.set(x as usize, y as usize, 1);
            }
        }
    }
    Some(b)
}

// ---------------------------------------------------------------------------------------------
// Text regions (§6.4) and symbol dictionaries (§6.5), arithmetic coding
// ---------------------------------------------------------------------------------------------

/// The integer decoders a text region uses (§6.4.5), kept across aggregated symbols.
struct TextCx {
    iadt: IntCx,
    iafs: IntCx,
    iads: IntCx,
    iait: IntCx,
    iari: IntCx,
    iardw: IntCx,
    iardh: IntCx,
    iardx: IntCx,
    iardy: IntCx,
    iaid: IdCx,
    gr: Vec<Cx>,
}

impl TextCx {
    fn new(symcodelen: u32) -> Self {
        TextCx {
            iadt: IntCx::new(),
            iafs: IntCx::new(),
            iads: IntCx::new(),
            iait: IntCx::new(),
            iari: IntCx::new(),
            iardw: IntCx::new(),
            iardh: IntCx::new(),
            iardx: IntCx::new(),
            iardy: IntCx::new(),
            iaid: IdCx::new(symcodelen),
            gr: vec![Cx::default(); 1 << 13],
        }
    }
}

/// A text region's parameters (§6.4.2).
#[derive(Clone, Debug)]
struct Text {
    w: usize,
    h: usize,
    refine: bool,
    strips: i64,
    instances: u32,
    defpixel: u8,
    combop: u8,
    transposed: bool,
    refcorner: u8,
    dsoffset: i64,
    rtemplate: u8,
    rat: Vec<(i8, i8)>,
}

/// `ceil(log2(n))`.
fn code_len(n: usize) -> u32 {
    let mut len = 0;
    while (1usize << len) < n && len < 24 {
        len += 1;
    }
    len
}

/// Decodes a text region; `symbol(id)` is the region's symbol `id`.
fn decode_text<'s>(mq: &mut Mq, t: &Text, cx: &mut TextCx, symbol: &dyn Fn(usize) -> Option<&'s Bitmap>) -> Option<Bitmap> {
    let mut region = Bitmap::new(t.w, t.h, t.defpixel)?;
    let strips = t.strips.max(1);
    let mut stript = -(cx.iadt.decode(mq)? * strips);
    let mut firsts: i64 = 0;
    let mut n = 0u32;
    let mut guard = 0u64;
    while n < t.instances {
        stript += cx.iadt.decode(mq)? * strips;
        let mut first = true;
        let mut curs: i64 = 0;
        loop {
            guard += 1;
            if guard > u64::from(t.instances) * 2 + 16 {
                return None;
            }
            if first {
                firsts += cx.iafs.decode(mq)?;
                curs = firsts;
                first = false;
            } else {
                let Some(ids) = cx.iads.decode(mq) else { break };
                curs += ids + t.dsoffset;
            }
            let curt = if strips == 1 { 0 } else { cx.iait.decode(mq)? };
            let tt = stript + curt;
            let id = cx.iaid.decode(mq);
            let ri = if t.refine { cx.iari.decode(mq)? } else { 0 };
            let base = symbol(id)?;
            let refined;
            let ib: &Bitmap = if ri == 0 {
                base
            } else {
                let rdw = cx.iardw.decode(mq)?;
                let rdh = cx.iardh.decode(mq)?;
                let rdx = cx.iardx.decode(mq)?;
                let rdy = cx.iardy.decode(mq)?;
                let w = usize::try_from(base.w as i64 + rdw).ok()?;
                let h = usize::try_from(base.h as i64 + rdh).ok()?;
                refined = refine(mq, &mut cx.gr, t.rtemplate, &t.rat, base, rdw.div_euclid(2) + rdx, rdh.div_euclid(2) + rdy, w, h)?;
                &refined
            };
            let (wi, hi) = (ib.w as i64, ib.h as i64);
            // REFCORNER: 0 bottom-left, 1 top-left, 2 bottom-right, 3 top-right
            let (right, bottom) = (t.refcorner & 2 != 0, t.refcorner & 1 == 0);
            if !t.transposed && right {
                curs += wi - 1;
            } else if t.transposed && bottom {
                curs += hi - 1;
            }
            let s = curs;
            let (x, y) = if !t.transposed {
                (if right { s - wi + 1 } else { s }, if bottom { tt - hi + 1 } else { tt })
            } else {
                (if right { tt - wi + 1 } else { tt }, if bottom { s - hi + 1 } else { s })
            };
            region.compose(ib, x, y, t.combop);
            if !t.transposed && !right {
                curs += wi - 1;
            } else if t.transposed && !bottom {
                curs += hi - 1;
            }
            n += 1;
            if n >= t.instances {
                break;
            }
        }
    }
    Some(region)
}

/// A symbol dictionary's parameters (§6.5.2).
#[derive(Clone, Debug)]
struct SymDict {
    refagg: bool,
    template: usize,
    at: Vec<(i8, i8)>,
    rtemplate: u8,
    rat: Vec<(i8, i8)>,
    exported: u32,
    new: u32,
}

/// Decodes a symbol dictionary (arithmetic coding): its exported symbols.
fn decode_symbols(mq: &mut Mq, sd: &SymDict, input: &[Bitmap], depth: usize) -> Option<Vec<Bitmap>> {
    if sd.new > MAX_SYMBOLS || sd.exported > MAX_SYMBOLS.saturating_add(input.len() as u32) {
        return None;
    }
    let generic = Generic { template: sd.template, tpgdon: false, at: sd.at.clone() };
    let mut gb = generic.contexts();
    let (mut iadh, mut iadw, mut iaex, mut iaai) = (IntCx::new(), IntCx::new(), IntCx::new(), IntCx::new());
    let total = input.len() + sd.new as usize;
    if total > 2 * MAX_SYMBOLS as usize {
        return None;
    }
    let symcodelen = code_len(total);
    let mut text = TextCx::new(symcodelen);
    let mut new: Vec<Bitmap> = Vec::new();
    let mut pixels = 0u64;
    let mut height: i64 = 0;
    while (new.len() as u32) < sd.new {
        height += iadh.decode(mq)?;
        let h = usize::try_from(height).ok()?;
        let mut width: i64 = 0;
        loop {
            let Some(dw) = iadw.decode(mq) else { break };
            width += dw;
            let w = usize::try_from(width).ok()?;
            if (new.len() as u32) >= sd.new {
                return None;
            }
            pixels = pixels.checked_add((w as u64).checked_mul(h as u64)?)?;
            if pixels > MAX_SYMBOL_PIXELS {
                return None;
            }
            let b = if !sd.refagg {
                generic.decode(mq, &mut gb, w, h)?
            } else {
                let ninst = iaai.decode(mq)?;
                let known = |id: usize| if id < input.len() { input.get(id) } else { new.get(id - input.len()) };
                if ninst == 1 {
                    let id = text.iaid.decode(mq);
                    let rdx = text.iardx.decode(mq)?;
                    let rdy = text.iardy.decode(mq)?;
                    let reference = known(id)?;
                    refine(mq, &mut text.gr, sd.rtemplate, &sd.rat, reference, rdx, rdy, w, h)?
                } else {
                    if depth >= MAX_AGG_DEPTH || ninst < 1 {
                        return None;
                    }
                    let t = Text {
                        w,
                        h,
                        refine: true,
                        strips: 1,
                        instances: u32::try_from(ninst).ok().filter(|n| *n <= MAX_INSTANCES)?,
                        defpixel: 0,
                        combop: 0,
                        transposed: false,
                        refcorner: 1,
                        dsoffset: 0,
                        rtemplate: sd.rtemplate,
                        rat: sd.rat.clone(),
                    };
                    decode_text(mq, &t, &mut text, &known)?
                }
            };
            new.push(b);
        }
    }
    // the export flags: runs alternating not exported / exported
    let mut flags = Vec::with_capacity(total);
    let mut on = false;
    while flags.len() < total {
        let run = usize::try_from(iaex.decode(mq)?).ok()?;
        if run > total - flags.len() {
            return None;
        }
        flags.extend(std::iter::repeat_n(on, run));
        on = !on;
    }
    let out: Vec<Bitmap> = input.iter().chain(new.iter()).zip(flags).filter(|(_, f)| *f).map(|(b, _)| b.clone()).collect();
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Segments (§7)
// ---------------------------------------------------------------------------------------------

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.d.get(self.p)?;
        self.p += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from(self.u8()?) << 8 | u16::from(self.u8()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from(self.u16()?) << 16 | u32::from(self.u16()?))
    }
    fn i8(&mut self) -> Option<i8> {
        Some(self.u8()? as i8)
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.p.checked_add(n)?;
        let s = self.d.get(self.p..end)?;
        self.p = end;
        Some(s)
    }
    fn rest(&mut self) -> &'a [u8] {
        let s = self.d.get(self.p..).unwrap_or(&[]);
        self.p = self.d.len();
        s
    }
}

/// A segment header (§7.2) and its data.
struct Segment<'a> {
    number: u32,
    kind: u8,
    refers: Vec<u32>,
    data: &'a [u8],
}

fn segments(d: &[u8]) -> Vec<Segment<'_>> {
    let mut r = Reader { d, p: 0 };
    let mut out = Vec::new();
    while r.p < d.len() && out.len() < MAX_SEGMENTS {
        let Some(seg) = segment(&mut r) else { break };
        let end = seg.kind == 51;
        out.push(seg);
        if end {
            break;
        }
    }
    out
}

fn segment<'a>(r: &mut Reader<'a>) -> Option<Segment<'a>> {
    let number = r.u32()?;
    let flags = r.u8()?;
    let kind = flags & 0x3F;
    let first = r.u8()?;
    let mut count = u32::from(first >> 5);
    if count == 7 {
        r.p = r.p.saturating_sub(1);
        count = r.u32()? & 0x1FFF_FFFF;
        if count > 1 << 16 {
            return None;
        }
        r.take((count as usize + 1).div_ceil(8))?;
    }
    let size = if number <= 256 {
        1
    } else if number <= 65536 {
        2
    } else {
        4
    };
    let mut refers = Vec::new();
    for _ in 0..count {
        refers.push(match size {
            1 => u32::from(r.u8()?),
            2 => u32::from(r.u16()?),
            _ => r.u32()?,
        });
    }
    if flags & 0x40 != 0 {
        r.u32()?;
    } else {
        r.u8()?;
    }
    let len = r.u32()?;
    let data = if len == u32::MAX {
        // unknown length (an immediate generic region, §7.2.7): its data ends with an end
        // marker (0xFFAC arithmetic, 0x0000 MMR) and the row count; the marker is looked for
        // past the region's information field and flags
        let rest = r.d.get(r.p..)?;
        let mmr = rest.get(17).is_some_and(|f| f & 1 != 0);
        let marker: [u8; 2] = if mmr { [0x00, 0x00] } else { [0xFF, 0xAC] };
        let from = 18usize.min(rest.len());
        let end = rest.get(from..)?.windows(2).position(|w| w == marker).map_or(rest.len(), |e| (from + e + 6).min(rest.len()));
        r.take(end)?
    } else {
        r.take(len as usize)?
    };
    Some(Segment { number, kind, refers, data })
}

/// A region's information field (§7.4.1): size, place and combination operator.
struct RegionInfo {
    w: usize,
    h: usize,
    x: i64,
    y: i64,
    op: u8,
}

fn region_info(r: &mut Reader) -> Option<RegionInfo> {
    let w = r.u32()? as usize;
    let h = r.u32()? as usize;
    let x = i64::from(r.u32()?);
    let y = i64::from(r.u32()?);
    let op = r.u8()? & 7;
    ((w as u64).checked_mul(h as u64)? <= MAX_PIXELS).then_some(RegionInfo { w, h, x, y, op })
}

fn at_pixels(r: &mut Reader, n: usize) -> Option<Vec<(i8, i8)>> {
    (0..n).map(|_| Some((r.i8()?, r.i8()?))).collect()
}

/// A generic region segment's bitmap (§7.4.6).
fn generic_region(data: &[u8]) -> Option<(RegionInfo, Bitmap)> {
    let mut r = Reader { d: data, p: 0 };
    // an unknown height (0xFFFFFFFF, §7.2.7) is the row count at the data's end
    let info = if data.get(4..8) == Some(&[0xFF; 4]) {
        let tail = data.get(data.len().checked_sub(4)?..)?;
        let rows = u32::from_be_bytes([*tail.first()?, *tail.get(1)?, *tail.get(2)?, *tail.get(3)?]);
        let mut patched = data.get(..17)?.to_vec();
        patched.get_mut(4..8)?.copy_from_slice(&rows.to_be_bytes());
        r.p = 17;
        region_info(&mut Reader { d: &patched, p: 0 })?
    } else {
        region_info(&mut r)?
    };
    let flags = r.u8()?;
    let mmr = flags & 1 != 0;
    let template = usize::from((flags >> 1) & 3);
    let tpgdon = flags & 8 != 0;
    if mmr {
        let b = decode_mmr(r.rest(), info.w, info.h)?;
        return Some((info, b));
    }
    let at = at_pixels(&mut r, if template == 0 { 4 } else { 1 })?;
    let g = Generic { template, tpgdon, at };
    let mut mq = Mq::new(r.rest());
    let mut cx = g.contexts();
    let b = g.decode(&mut mq, &mut cx, info.w, info.h)?;
    Some((info, b))
}

/// A symbol dictionary segment (§7.4.3), given the symbols it refers to.
fn symbol_dictionary(data: &[u8], input: &[Bitmap]) -> Option<Vec<Bitmap>> {
    let mut r = Reader { d: data, p: 0 };
    let flags = r.u16()?;
    if flags & 1 != 0 {
        // Huffman coding: not handled
        return None;
    }
    let refagg = flags & 2 != 0;
    let template = usize::from((flags >> 10) & 3);
    let rtemplate = ((flags >> 12) & 1) as u8;
    let at = at_pixels(&mut r, if template == 0 { 4 } else { 1 })?;
    let rat = if refagg && rtemplate == 0 { at_pixels(&mut r, 2)? } else { Vec::new() };
    let exported = r.u32()?;
    let new = r.u32()?;
    let sd = SymDict { refagg, template, at, rtemplate, rat, exported, new };
    let mut mq = Mq::new(r.rest());
    decode_symbols(&mut mq, &sd, input, 0)
}

/// A text region segment (§7.4.4), given the symbols it refers to.
fn text_region(data: &[u8], symbols: &[Bitmap]) -> Option<(RegionInfo, Bitmap)> {
    let mut r = Reader { d: data, p: 0 };
    let info = region_info(&mut r)?;
    let flags = r.u16()?;
    if flags & 1 != 0 {
        return None;
    }
    let refine = flags & 2 != 0;
    let strips = 1i64 << ((flags >> 2) & 3);
    let refcorner = ((flags >> 4) & 3) as u8;
    let transposed = flags & 0x40 != 0;
    let combop = ((flags >> 7) & 3) as u8;
    let defpixel = ((flags >> 9) & 1) as u8;
    let raw = i64::from((flags >> 10) & 0x1F);
    let dsoffset = if raw >= 16 { raw - 32 } else { raw };
    let rtemplate = ((flags >> 15) & 1) as u8;
    let rat = if refine && rtemplate == 0 { at_pixels(&mut r, 2)? } else { Vec::new() };
    let instances = r.u32()?;
    if instances > MAX_INSTANCES || symbols.len() > MAX_SYMBOLS as usize {
        return None;
    }
    let t = Text { w: info.w, h: info.h, refine, strips, instances, defpixel, combop, transposed, refcorner, dsoffset, rtemplate, rat };
    let mut mq = Mq::new(r.rest());
    let mut cx = TextCx::new(code_len(symbols.len()));
    let b = decode_text(&mut mq, &t, &mut cx, &|id| symbols.get(id))?;
    Some((info, b))
}

/// Decodes an embedded JBIG2 stream (with its globals) to PDF's 1-bit samples: rows padded to
/// bytes, a 0 bit for black (§7.4.7: the filter's output is inverted from JBIG2's). `None` when
/// the page can't be decoded at all.
pub(crate) fn decode(data: &[u8], globals: Option<&[u8]>, w: usize, h: usize) -> Option<Vec<u8>> {
    let page = page(data, globals, w, h)?;
    let rb = w.div_ceil(8);
    let mut out = vec![0xFFu8; rb.checked_mul(h)?];
    for y in 0..h.min(page.h) {
        for x in 0..w.min(page.w) {
            if page.px.get(y * page.w + x).copied() == Some(1)
                && let Some(b) = out.get_mut(y * rb + x / 8)
            {
                *b &= !(0x80 >> (x % 8));
            }
        }
    }
    Some(out)
}

/// The page the segments draw (1 = black).
pub(crate) fn page(data: &[u8], globals: Option<&[u8]>, w: usize, h: usize) -> Option<Bitmap> {
    let mut all: Vec<Segment> = globals.map(segments).unwrap_or_default();
    all.extend(segments(data));
    let mut dicts: std::collections::HashMap<u32, Vec<Bitmap>> = std::collections::HashMap::new();
    let mut page: Option<Bitmap> = None;
    let mut default_op = 0u8;
    let mut drew = false;
    for s in &all {
        match s.kind {
            48 => {
                let mut r = Reader { d: s.data, p: 0 };
                let pw = r.u32()? as usize;
                let ph = r.u32()?;
                r.take(8)?;
                let flags = r.u8()?;
                let fill = (flags >> 2) & 1;
                default_op = (flags >> 3) & 3;
                let pw = if pw == 0 || pw > w.saturating_mul(4) { w } else { pw };
                let ph = if ph == u32::MAX || ph == 0 || ph as usize > h.saturating_mul(4) { h } else { ph as usize };
                page = Some(Bitmap::new(pw, ph, fill)?);
            }
            0 => {
                let input: Vec<Bitmap> = s.refers.iter().filter_map(|n| dicts.get(n)).flatten().cloned().collect();
                if let Some(out) = symbol_dictionary(s.data, &input) {
                    dicts.insert(s.number, out);
                }
            }
            6 | 7 | 38 | 39 => {
                let region = if s.kind >= 38 {
                    generic_region(s.data)
                } else {
                    let symbols: Vec<Bitmap> = s.refers.iter().filter_map(|n| dicts.get(n)).flatten().cloned().collect();
                    text_region(s.data, &symbols)
                };
                let Some((info, b)) = region else { continue };
                let p = page.get_or_insert_with(|| Bitmap::new(w, h, 0).unwrap_or_default());
                let op = if info.op <= 4 { info.op } else { default_op };
                p.compose(&b, info.x, info.y, op);
                drew = true;
            }
            51 => break,
            _ => {}
        }
    }
    page.filter(|_| drew)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The MQ encoder of Annex E (E.2), for tests: what it writes, the decoder must read back.
    pub(crate) struct MqEnc {
        c: u32,
        a: u32,
        ct: i32,
        b: i32,
        /// The byte before the stream (never written).
        first: bool,
        pub out: Vec<u8>,
        cx: Vec<Cx>,
    }

    impl MqEnc {
        pub fn new(contexts: usize) -> Self {
            MqEnc { c: 0, a: 0x8000, ct: 12, b: 0, first: true, out: Vec::new(), cx: vec![Cx::default(); contexts] }
        }

        fn byte_out(&mut self) {
            if self.b == 0xFF {
                self.out_byte();
                self.b = (self.c >> 20) as i32;
                self.c &= 0xFFFFF;
                self.ct = 7;
            } else if self.c < 0x8000000 {
                self.out_byte();
                self.b = (self.c >> 19) as i32;
                self.c &= 0x7FFFF;
                self.ct = 8;
            } else {
                self.b += 1;
                if self.b == 0xFF {
                    self.c &= 0x7FFFFFF;
                    self.out_byte();
                    self.b = (self.c >> 20) as i32;
                    self.c &= 0xFFFFF;
                    self.ct = 7;
                } else {
                    self.out_byte();
                    self.b = (self.c >> 19) as i32;
                    self.c &= 0x7FFFF;
                    self.ct = 8;
                }
            }
        }

        fn out_byte(&mut self) {
            if !self.first {
                self.out.push(self.b as u8);
            }
            self.first = false;
        }

        fn renorm(&mut self) {
            loop {
                self.a <<= 1;
                self.c <<= 1;
                self.ct -= 1;
                if self.ct == 0 {
                    self.byte_out();
                }
                if self.a & 0x8000 != 0 {
                    break;
                }
            }
        }

        pub fn encode(&mut self, cxi: usize, d: u8) {
            let cx = self.cx[cxi];
            let (qe, nmps, nlps, switch) = QE[cx.i as usize];
            if d == cx.mps {
                self.a -= qe;
                if self.a & 0x8000 == 0 {
                    if self.a < qe {
                        self.a = qe;
                    } else {
                        self.c += qe;
                    }
                    self.cx[cxi].i = nmps;
                    self.renorm();
                } else {
                    self.c += qe;
                }
            } else {
                self.a -= qe;
                if self.a < qe {
                    self.c += qe;
                } else {
                    self.a = qe;
                }
                if switch {
                    self.cx[cxi].mps = 1 - cx.mps;
                }
                self.cx[cxi].i = nlps;
                self.renorm();
            }
        }

        pub fn flush(mut self) -> Vec<u8> {
            // SETBITS
            let temp = self.c + self.a;
            self.c |= 0xFFFF;
            if self.c >= temp {
                self.c -= 0x8000;
            }
            self.c <<= self.ct;
            self.byte_out();
            self.c <<= self.ct;
            self.byte_out();
            if self.b != 0xFF {
                self.out_byte();
            }
            self.out.extend_from_slice(&[0xFF, 0xAC]);
            self.out
        }
    }

    /// A generic region coded with template `t` (default AT pixels), as the decoder reads it.
    pub(crate) fn encode_generic(b: &Bitmap, template: usize, tpgdon: bool) -> Vec<u8> {
        let at: Vec<(i8, i8)> = match template {
            0 => vec![(3, -1), (-3, -1), (2, -2), (-2, -2)],
            1 => vec![(3, -1)],
            _ => vec![(2, -1)],
        };
        let g = Generic { template, tpgdon, at: at.clone() };
        let pixels = g.pixels();
        let mut e = MqEnc::new(1 << 16);
        let mut ltp = 0u8;
        for y in 0..b.h {
            if tpgdon {
                let same = y > 0 && (0..b.w).all(|x| b.px[y * b.w + x] == b.px[(y - 1) * b.w + x]);
                let want = u8::from(same);
                e.encode(SLTP_CX[template], want ^ ltp);
                ltp = want;
                if same {
                    continue;
                }
            }
            for x in 0..b.w {
                let mut ctx = 0usize;
                for (k, (dx, dy)) in pixels.iter().enumerate() {
                    ctx |= usize::from(b.get(x as i64 + dx, y as i64 + dy)) << k;
                }
                e.encode(ctx, b.px[y * b.w + x]);
            }
        }
        let mut seg = Vec::new();
        for v in [b.w as u32, b.h as u32, 0, 0] {
            seg.extend_from_slice(&v.to_be_bytes());
        }
        seg.push(0);
        seg.push(((template as u8) << 1) | if tpgdon { 8 } else { 0 });
        for (x, y) in &at {
            seg.push(*x as u8);
            seg.push(*y as u8);
        }
        seg.extend(e.flush());
        seg
    }

    /// An embedded stream: a page information segment and a generic region segment.
    pub(crate) fn embedded_page(b: &Bitmap, template: usize, tpgdon: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut page_info = Vec::new();
        for v in [b.w as u32, b.h as u32, 0, 0] {
            page_info.extend_from_slice(&v.to_be_bytes());
        }
        page_info.extend_from_slice(&[0, 0, 0]);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&[48, 0, 1]);
        out.extend_from_slice(&(page_info.len() as u32).to_be_bytes());
        out.extend(page_info);
        let region = encode_generic(b, template, tpgdon);
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(&[38, 0, 1]);
        out.extend_from_slice(&(region.len() as u32).to_be_bytes());
        out.extend(region);
        out
    }

    pub(crate) fn sample(w: usize, h: usize) -> Bitmap {
        let mut b = Bitmap::new(w, h, 0).expect("size");
        for y in 0..h {
            for x in 0..w {
                let on = y % 23 == 0 || x % 41 == 0 || ((x / 3 + y / 4) % 7 == 0 && y % 23 > 4) || (x * 7 + y * 13) % 97 == 0;
                b.px[y * w + x] = u8::from(on);
            }
        }
        // a run of identical rows for typical prediction
        for y in 30.min(h)..40.min(h) {
            for x in 0..w {
                b.px[y * w + x] = u8::from(x % 5 == 0);
            }
        }
        b
    }

    #[test]
    fn generic_regions_round_trip_every_template() {
        for template in 0..4 {
            for tpgdon in [false, true] {
                let b = sample(173, 61);
                let stream = embedded_page(&b, template, tpgdon);
                let got = page(&stream, None, b.w, b.h).expect("decodes");
                assert_eq!(got, b, "template {template} tpgdon {tpgdon}");
            }
        }
    }

    #[test]
    fn pdf_samples_are_inverted_and_padded() {
        let b = sample(13, 5);
        let stream = embedded_page(&b, 0, false);
        let out = decode(&stream, None, 13, 5).expect("decodes");
        assert_eq!(out.len(), 2 * 5);
        for y in 0..5 {
            for x in 0..13 {
                let bit = (out[y * 2 + x / 8] >> (7 - x % 8)) & 1;
                assert_eq!(bit, 1 - b.px[y * 13 + x], "({x},{y})");
            }
        }
    }

    #[test]
    fn mmr_regions_read_through_the_fax_decoder() {
        let rows = crate::pdf_ccitt::tests::picture(90, 30);
        let data = crate::pdf_ccitt::tests::encode_g4(&rows, 90);
        let b = decode_mmr(&data, 90, 30).expect("decodes");
        for (y, row) in rows.iter().enumerate() {
            for (x, on) in row.iter().enumerate() {
                assert_eq!(b.px[y * 90 + x] == 1, *on);
            }
        }
    }

    #[test]
    fn hostile_streams_never_panic() {
        let b = sample(64, 32);
        let good = embedded_page(&b, 0, true);
        for cut in [0, 1, 5, 11, 19, 30, good.len() / 2, good.len() - 1] {
            let _ = page(&good[..cut], None, 64, 32);
        }
        for seed in 0..300u32 {
            let mut junk: Vec<u8> = (0..400u32).map(|i| (i.wrapping_mul(2_654_435_761).wrapping_add(seed.wrapping_mul(40503)) >> 11) as u8).collect();
            // valid-looking headers with hostile sizes
            if seed % 3 == 0 {
                junk[..good.len().min(40)].copy_from_slice(&good[..good.len().min(40)]);
            }
            let _ = page(&junk, Some(&junk[7..]), 50, 50);
        }
        // a region far larger than allowed
        let mut huge = good.clone();
        huge[30..34].copy_from_slice(&u32::MAX.to_be_bytes());
        let _ = page(&huge, None, 64, 32);
    }
}

#[cfg(test)]
mod probe {
    /// `PROBE_PDF=file PROBE_PAGE=n PROBE_OUT=folder cargo test -p cadaddy-io --lib probe_page -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn probe_page() {
        let (Ok(f), Ok(p), Ok(out)) = (std::env::var("PROBE_PDF"), std::env::var("PROBE_PAGE"), std::env::var("PROBE_OUT")) else { return };
        let bytes = std::fs::read(f).expect("pdf");
        for page in p.split(',') {
            let t = std::time::Instant::now();
            let r = crate::pdf_read::read_json(
                &bytes,
                &serde_json::json!({"page": page.parse::<u32>().expect("page"), "images": true, "imageFolder": out, "imagePrefix": format!("p{page}")}),
            );
            match r {
                Ok((_, v)) => {
                    eprintln!("page {page}: {:?} images {} notes {} in {:?}", v.get("imageFiles"), v["stats"]["images"], v["notes"], t.elapsed())
                }
                Err(e) => eprintln!("page {page}: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod probe2 {
    /// `PROBE_PDF=file cargo test -p cadaddy-io --lib probe_jbig2 -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn probe_jbig2() {
        let Ok(f) = std::env::var("PROBE_PDF") else { return };
        let doc = lopdf::Document::load(f).expect("pdf");
        let mut n = 0;
        for (id, o) in doc.objects.iter() {
            let Ok(st) = o.as_stream() else { continue };
            let filt = format!("{:?}", st.dict.get(b"Filter").ok());
            if !filt.contains("JBIG2") {
                continue;
            }
            n += 1;
            if n > 12 {
                break;
            }
            let w = st.dict.get(b"Width").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0) as usize;
            let h = st.dict.get(b"Height").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0) as usize;
            let parms = format!("{:?}", st.dict.get(b"DecodeParms").ok());
            eprintln!("obj {id:?} {w}x{h} {} bytes, mask {:?} parms {parms}", st.content.len(), st.dict.get(b"ImageMask").ok());
            for s in super::segments(&st.content) {
                let extra = if s.kind == 38 || s.kind == 6 || s.kind == 39 {
                    format!(" region {:?} flags {:02x?}", &s.data.get(..16), s.data.get(16..20))
                } else if s.kind == 0 {
                    format!(" sd flags {:02x?}", s.data.get(..12))
                } else if s.kind == 48 {
                    format!(" page {:02x?}", s.data.get(..19))
                } else {
                    String::new()
                };
                eprintln!("  seg {} kind {} refers {:?} len {}{extra}", s.number, s.kind, s.refers, s.data.len());
            }
            for s in super::segments(&st.content) {
                if s.kind == 38 {
                    let mut r = super::Reader { d: s.data, p: 0 };
                    let info = super::region_info(&mut r).expect("info");
                    let flags = r.u8().expect("f");
                    let template = usize::from((flags >> 1) & 3);
                    let at = super::at_pixels(&mut r, if template == 0 { 4 } else { 1 }).expect("at");
                    let g = super::Generic { template, tpgdon: flags & 8 != 0, at };
                    let rest = r.rest();
                    let mut mq = super::Mq::new(rest);
                    let mut cx = g.contexts();
                    let _ = g.decode(&mut mq, &mut cx, info.w, info.h);
                    eprintln!("  arith used {} of {} bytes, tail {:02x?}", mq.bp, rest.len(), rest.get(rest.len().saturating_sub(4)..));
                }
            }
            let globals = st
                .dict
                .get(b"DecodeParms")
                .ok()
                .and_then(|p| p.as_dict().ok())
                .and_then(|p| p.get(b"JBIG2Globals").ok())
                .and_then(|o| o.as_reference().ok())
                .and_then(|r| doc.get_object(r).ok())
                .and_then(|o| o.as_stream().ok())
                .map(|g| g.content.clone());
            if let Some(g) = &globals {
                for s in super::segments(g) {
                    eprintln!("  global seg {} kind {} len {} {:02x?}", s.number, s.kind, s.data.len(), s.data.get(..12));
                }
            }
            let p = super::page(&st.content, globals.as_deref(), w, h);
            if let Some(p) = p {
                let black = p.px.iter().filter(|v| **v == 1).count();
                eprintln!("  decoded {}x{} black {black}", p.w, p.h);
                if let Ok(dir) = std::env::var("PROBE_OUT") {
                    let mut pbm = format!(
                        "P5 {} {} 255
",
                        p.w, p.h
                    )
                    .into_bytes();
                    pbm.extend(p.px.iter().map(|v| if *v == 1 { 0u8 } else { 255 }));
                    let _ = std::fs::write(format!("{dir}/obj{}.pgm", id.0), pbm);
                }
            } else {
                eprintln!("  not decoded");
            }
        }
    }
}
