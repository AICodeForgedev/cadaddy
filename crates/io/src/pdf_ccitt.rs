//! CCITT fax images (the PDF `CCITTFaxDecode` filter, PDF 1.7 §7.4.6): the 1-D modified Huffman
//! coding of ITU-T Recommendation T.4 (Group 3), its mixed 1-D/2-D form (`K > 0`) and the pure
//! 2-D coding of ITU-T Recommendation T.6 (Group 4, `K < 0`), the codings scanned sheets and
//! black-and-white pictures of tables are stored in. Written from the public recommendations;
//! the code tables are T.4's tables 2 and 3 (terminating, make-up and extended make-up codes)
//! and table 4 (the 2-D mode codes).
//!
//! The result is the filter's output: rows of 1-bit samples padded to whole bytes, a 0 bit for
//! black unless `BlackIs1`. Damaged data ends the image: the rows decoded so far are kept and
//! the rest left white, as a reader of a damaged fax sees it. Every count is bounded by the
//! image's size.

use std::sync::OnceLock;

/// The `CCITTFaxDecode` parameters (§7.4.6, table 11).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FaxParams {
    /// `< 0` pure 2-D (Group 4); `0` pure 1-D (Group 3); `> 0` mixed 1-D and 2-D lines.
    pub k: i64,
    pub columns: usize,
    /// `0` = until the data ends (or the end-of-block code).
    pub rows: usize,
    pub encoded_byte_align: bool,
    pub black_is_1: bool,
}

impl Default for FaxParams {
    fn default() -> Self {
        FaxParams { k: 0, columns: 1728, rows: 0, encoded_byte_align: false, black_is_1: false }
    }
}

/// Most columns a fax line may have (a 1200 dpi scan of a 60-inch roll is 72 000).
const MAX_COLUMNS: usize = 1 << 17;

/// A code word: its length in bits and value, and what it stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Code {
    /// A run of this many pixels: terminating (`< 64`) or make-up (`>= 64`).
    Run(u16),
    /// The end-of-line code (`000000000001`).
    Eol,
}

/// The 2-D mode codes (T.4 table 4).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Pass,
    Horizontal,
    /// Vertical: `a1 = b1 + d`, `-3..=3`.
    Vertical(i8),
    /// An uncompressed-mode or other extension: not handled, the image ends.
    Extension,
    Eol,
}

/// T.4 table 2: white terminating codes, runs 0–63 (code, length).
const WHITE_TERM: [(u16, u8); 64] = [
    (0b00110101, 8),
    (0b000111, 6),
    (0b0111, 4),
    (0b1000, 4),
    (0b1011, 4),
    (0b1100, 4),
    (0b1110, 4),
    (0b1111, 4),
    (0b10011, 5),
    (0b10100, 5),
    (0b00111, 5),
    (0b01000, 5),
    (0b001000, 6),
    (0b000011, 6),
    (0b110100, 6),
    (0b110101, 6),
    (0b101010, 6),
    (0b101011, 6),
    (0b0100111, 7),
    (0b0001100, 7),
    (0b0001000, 7),
    (0b0010111, 7),
    (0b0000011, 7),
    (0b0000100, 7),
    (0b0101000, 7),
    (0b0101011, 7),
    (0b0010011, 7),
    (0b0100100, 7),
    (0b0011000, 7),
    (0b00000010, 8),
    (0b00000011, 8),
    (0b00011010, 8),
    (0b00011011, 8),
    (0b00010010, 8),
    (0b00010011, 8),
    (0b00010100, 8),
    (0b00010101, 8),
    (0b00010110, 8),
    (0b00010111, 8),
    (0b00101000, 8),
    (0b00101001, 8),
    (0b00101010, 8),
    (0b00101011, 8),
    (0b00101100, 8),
    (0b00101101, 8),
    (0b00000100, 8),
    (0b00000101, 8),
    (0b00001010, 8),
    (0b00001011, 8),
    (0b01010010, 8),
    (0b01010011, 8),
    (0b01010100, 8),
    (0b01010101, 8),
    (0b00100100, 8),
    (0b00100101, 8),
    (0b01011000, 8),
    (0b01011001, 8),
    (0b01011010, 8),
    (0b01011011, 8),
    (0b01001010, 8),
    (0b01001011, 8),
    (0b00110010, 8),
    (0b00110011, 8),
    (0b00110100, 8),
];

/// T.4 table 3: white make-up codes, runs 64–1728 in steps of 64.
const WHITE_MAKEUP: [(u16, u8); 27] = [
    (0b11011, 5),
    (0b10010, 5),
    (0b010111, 6),
    (0b0110111, 7),
    (0b00110110, 8),
    (0b00110111, 8),
    (0b01100100, 8),
    (0b01100101, 8),
    (0b01101000, 8),
    (0b01100111, 8),
    (0b011001100, 9),
    (0b011001101, 9),
    (0b011010010, 9),
    (0b011010011, 9),
    (0b011010100, 9),
    (0b011010101, 9),
    (0b011010110, 9),
    (0b011010111, 9),
    (0b011011000, 9),
    (0b011011001, 9),
    (0b011011010, 9),
    (0b011011011, 9),
    (0b010011000, 9),
    (0b010011001, 9),
    (0b010011010, 9),
    (0b011000, 6),
    (0b010011011, 9),
];

/// T.4 table 2: black terminating codes, runs 0–63.
const BLACK_TERM: [(u16, u8); 64] = [
    (0b0000110111, 10),
    (0b010, 3),
    (0b11, 2),
    (0b10, 2),
    (0b011, 3),
    (0b0011, 4),
    (0b0010, 4),
    (0b00011, 5),
    (0b000101, 6),
    (0b000100, 6),
    (0b0000100, 7),
    (0b0000101, 7),
    (0b0000111, 7),
    (0b00000100, 8),
    (0b00000111, 8),
    (0b000011000, 9),
    (0b0000010111, 10),
    (0b0000011000, 10),
    (0b0000001000, 10),
    (0b00001100111, 11),
    (0b00001101000, 11),
    (0b00001101100, 11),
    (0b00000110111, 11),
    (0b00000101000, 11),
    (0b00000010111, 11),
    (0b00000011000, 11),
    (0b000011001010, 12),
    (0b000011001011, 12),
    (0b000011001100, 12),
    (0b000011001101, 12),
    (0b000001101000, 12),
    (0b000001101001, 12),
    (0b000001101010, 12),
    (0b000001101011, 12),
    (0b000011010010, 12),
    (0b000011010011, 12),
    (0b000011010100, 12),
    (0b000011010101, 12),
    (0b000011010110, 12),
    (0b000011010111, 12),
    (0b000001101100, 12),
    (0b000001101101, 12),
    (0b000011011010, 12),
    (0b000011011011, 12),
    (0b000001010100, 12),
    (0b000001010101, 12),
    (0b000001010110, 12),
    (0b000001010111, 12),
    (0b000001100100, 12),
    (0b000001100101, 12),
    (0b000001010010, 12),
    (0b000001010011, 12),
    (0b000000100100, 12),
    (0b000000110111, 12),
    (0b000000111000, 12),
    (0b000000100111, 12),
    (0b000000101000, 12),
    (0b000001011000, 12),
    (0b000001011001, 12),
    (0b000000101011, 12),
    (0b000000101100, 12),
    (0b000001011010, 12),
    (0b000001100110, 12),
    (0b000001100111, 12),
];

/// T.4 table 3: black make-up codes, runs 64–1728.
const BLACK_MAKEUP: [(u16, u8); 27] = [
    (0b0000001111, 10),
    (0b000011001000, 12),
    (0b000011001001, 12),
    (0b000001011011, 12),
    (0b000000110011, 12),
    (0b000000110100, 12),
    (0b000000110101, 12),
    (0b0000001101100, 13),
    (0b0000001101101, 13),
    (0b0000001001010, 13),
    (0b0000001001011, 13),
    (0b0000001001100, 13),
    (0b0000001001101, 13),
    (0b0000001110010, 13),
    (0b0000001110011, 13),
    (0b0000001110100, 13),
    (0b0000001110101, 13),
    (0b0000001110110, 13),
    (0b0000001110111, 13),
    (0b0000001010010, 13),
    (0b0000001010011, 13),
    (0b0000001010100, 13),
    (0b0000001010101, 13),
    (0b0000001011010, 13),
    (0b0000001011011, 13),
    (0b0000001100100, 13),
    (0b0000001100101, 13),
];

/// T.4 table 3 (continued): extended make-up codes, runs 1792–2560, both colours.
const EXTENDED_MAKEUP: [(u16, u8); 13] = [
    (0b00000001000, 11),
    (0b00000001100, 11),
    (0b00000001101, 11),
    (0b000000010010, 12),
    (0b000000010011, 12),
    (0b000000010100, 12),
    (0b000000010101, 12),
    (0b000000010110, 12),
    (0b000000010111, 12),
    (0b000000011100, 12),
    (0b000000011101, 12),
    (0b000000011110, 12),
    (0b000000011111, 12),
];

/// The end-of-line code.
const EOL: (u16, u8) = (0b000000000001, 12);

/// A binary decoding tree: each node's two children (`>= 0` a node, `< 0` a leaf `-1 - i`).
#[derive(Debug, Default)]
struct Tree<T> {
    nodes: Vec<[i32; 2]>,
    leaves: Vec<T>,
}

impl<T: Copy> Tree<T> {
    fn new() -> Self {
        Tree { nodes: vec![[0, 0]], leaves: Vec::new() }
    }

    /// Adds a code; `false` when it clashes with one already there (not prefix-free).
    fn add(&mut self, code: u16, len: u8, v: T) -> bool {
        let mut n = 0usize;
        for i in (0..len).rev() {
            let bit = usize::from((code >> i) & 1 == 1);
            let last = i == 0;
            let Some(child) = self.nodes.get(n).and_then(|c| c.get(bit)).copied() else { return false };
            if last {
                if child != 0 {
                    return false;
                }
                let leaf = -1 - self.leaves.len() as i32;
                self.leaves.push(v);
                if let Some(c) = self.nodes.get_mut(n).and_then(|c| c.get_mut(bit)) {
                    *c = leaf;
                }
                return true;
            }
            if child < 0 {
                return false;
            }
            if child == 0 {
                let new = self.nodes.len() as i32;
                self.nodes.push([0, 0]);
                if let Some(c) = self.nodes.get_mut(n).and_then(|c| c.get_mut(bit)) {
                    *c = new;
                }
                n = new as usize;
            } else {
                n = child as usize;
            }
        }
        false
    }

    /// The next code's value, or `None` for bits that aren't a code (or the data's end).
    fn read(&self, bits: &mut Bits) -> Option<T> {
        let mut n = 0usize;
        for _ in 0..16 {
            let b = bits.bit()?;
            let child = *self.nodes.get(n)?.get(usize::from(b))?;
            if child < 0 {
                return self.leaves.get((-1 - child) as usize).copied();
            }
            if child == 0 {
                return None;
            }
            n = child as usize;
        }
        None
    }
}

struct Tables {
    white: Tree<Code>,
    black: Tree<Code>,
    modes: Tree<Mode>,
    /// Whether every table was prefix-free when built (a test checks it).
    sound: bool,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut sound = true;
        let mut colour = |term: &[(u16, u8)], makeup: &[(u16, u8)]| {
            let mut t = Tree::new();
            for (run, (c, l)) in term.iter().enumerate() {
                sound &= t.add(*c, *l, Code::Run(run as u16));
            }
            for (i, (c, l)) in makeup.iter().enumerate() {
                sound &= t.add(*c, *l, Code::Run(64 * (i as u16 + 1)));
            }
            for (i, (c, l)) in EXTENDED_MAKEUP.iter().enumerate() {
                sound &= t.add(*c, *l, Code::Run(1792 + 64 * i as u16));
            }
            sound &= t.add(EOL.0, EOL.1, Code::Eol);
            t
        };
        let white = colour(&WHITE_TERM, &WHITE_MAKEUP);
        let black = colour(&BLACK_TERM, &BLACK_MAKEUP);
        let mut modes = Tree::new();
        for (c, l, m) in [
            (0b0001, 4, Mode::Pass),
            (0b001, 3, Mode::Horizontal),
            (0b1, 1, Mode::Vertical(0)),
            (0b011, 3, Mode::Vertical(1)),
            (0b000011, 6, Mode::Vertical(2)),
            (0b0000011, 7, Mode::Vertical(3)),
            (0b010, 3, Mode::Vertical(-1)),
            (0b000010, 6, Mode::Vertical(-2)),
            (0b0000010, 7, Mode::Vertical(-3)),
            (0b0000001, 7, Mode::Extension),
            (0b000000000001, 12, Mode::Eol),
        ] {
            sound &= modes.add(c, l, m);
        }
        Tables { white, black, modes, sound }
    })
}

/// The data read a bit at a time, most significant bit first.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u8> {
        let byte = *self.data.get(self.pos / 8)?;
        let b = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(b)
    }

    fn peek(&self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for i in 0..n {
            let p = self.pos + i;
            let byte = *self.data.get(p / 8)?;
            v = (v << 1) | u32::from((byte >> (7 - p % 8)) & 1);
        }
        Some(v)
    }

    fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }

    fn done(&self) -> bool {
        self.pos >= self.data.len() * 8
    }

    /// Skips fill bits and end-of-line codes before a line; whether one was found.
    fn skip_eols(&mut self) -> bool {
        let mut found = false;
        loop {
            // fill: zeros before an EOL's 1
            let start = self.pos;
            let mut zeros = 0usize;
            while self.peek(1) == Some(0) && zeros < 64 {
                self.pos += 1;
                zeros += 1;
            }
            if zeros >= 11 && self.peek(1) == Some(1) {
                self.pos += 1;
                found = true;
                continue;
            }
            self.pos = start;
            return found;
        }
    }
}

/// One run of a colour: make-up codes then a terminating code.
fn run(bits: &mut Bits, tree: &Tree<Code>, max: usize) -> Option<usize> {
    let mut total = 0usize;
    for _ in 0..64 {
        match tree.read(bits)? {
            Code::Run(r) => {
                total = total.checked_add(usize::from(r))?;
                if r < 64 {
                    return (total <= max).then_some(total);
                }
            }
            Code::Eol => return None,
        }
    }
    None
}

/// Appends a colour change at `x` to a line's changes (two changes at one spot cancel).
fn change(line: &mut Vec<usize>, x: usize) {
    if line.last() == Some(&x) {
        line.pop();
    } else {
        line.push(x);
    }
}

/// A 1-D (modified Huffman) line: runs alternating white and black, from white.
fn line_1d(bits: &mut Bits, columns: usize) -> Option<Vec<usize>> {
    let t = tables();
    let mut line = Vec::new();
    let (mut x, mut white) = (0usize, true);
    while x < columns {
        let r = run(bits, if white { &t.white } else { &t.black }, columns)?;
        x = (x + r).min(columns);
        if x < columns || !white {
            change(&mut line, x);
        }
        white = !white;
    }
    // a line ending in black closes at the edge: drop that change (nothing follows it)
    if line.last() == Some(&columns) {
        line.pop();
    }
    Some(line)
}

/// A 2-D line coded against `reference` (both as the positions where the colour changes,
/// white first).
fn line_2d(bits: &mut Bits, reference: &[usize], columns: usize) -> Option<Vec<usize>> {
    let t = tables();
    let mut line: Vec<usize> = Vec::new();
    // a0 before the line's start is -1; positions as i64 here
    let (mut a0, mut white) = (-1i64, true);
    let cols = columns as i64;
    let mut guard = 0usize;
    while a0 < cols {
        guard += 1;
        if guard > 4 * columns + 16 {
            return None;
        }
        // b1: the first change on the reference line right of a0 to the colour opposite a0's;
        // a change at index i turns to black when i is even
        let mut i = reference.partition_point(|&r| (r as i64) <= a0);
        if a0 < 0 {
            i = 0;
        }
        if let Some(&r) = reference.get(i)
            && (i % 2 == 0) != white
            && (r as i64) > a0
        {
            i += 1;
        }
        let b1 = reference.get(i).map_or(cols, |&r| r as i64);
        let b2 = reference.get(i + 1).map_or(cols, |&r| r as i64);
        match t.modes.read(bits)? {
            Mode::Pass => {
                a0 = b2;
            }
            Mode::Horizontal => {
                let start = a0.max(0);
                let (first, second) = if white { (&t.white, &t.black) } else { (&t.black, &t.white) };
                let r1 = run(bits, first, columns)? as i64;
                let r2 = run(bits, second, columns)? as i64;
                let a1 = (start + r1).min(cols);
                let a2 = (a1 + r2).min(cols);
                change(&mut line, a1 as usize);
                change(&mut line, a2 as usize);
                a0 = a2;
            }
            Mode::Vertical(d) => {
                let a1 = b1 + i64::from(d);
                if a1 < 0 || a1 > cols || a1 < a0 {
                    return None;
                }
                change(&mut line, a1 as usize);
                a0 = a1;
                white = !white;
            }
            Mode::Extension | Mode::Eol => return None,
        }
    }
    while line.last().is_some_and(|&x| x >= columns) {
        line.pop();
    }
    Some(line)
}

/// Decodes CCITT fax data. `None` only when nothing decodes at all.
pub(crate) fn decode(data: &[u8], p: &FaxParams, max_rows: usize) -> Option<Vec<u8>> {
    let columns = p.columns;
    if columns == 0 || columns > MAX_COLUMNS || !tables().sound {
        return None;
    }
    let row_bytes = columns.div_ceil(8);
    let limit = if p.rows > 0 { p.rows.min(max_rows) } else { max_rows };
    let mut bits = Bits { data, pos: 0 };
    let mut out: Vec<u8> = Vec::new();
    let mut reference: Vec<usize> = Vec::new();
    let mut rows = 0usize;
    while rows < limit && !bits.done() {
        if p.encoded_byte_align && p.k >= 0 {
            bits.align();
        }
        let eol = if p.k >= 0 { bits.skip_eols() } else { false };
        let two_d = match p.k {
            k if k < 0 => true,
            0 => false,
            _ => bits.bit() == Some(0),
        };
        if p.k < 0 && bits.peek(12) == Some(1) {
            // end of facsimile block
            break;
        }
        let at = bits.pos;
        let line = if two_d { line_2d(&mut bits, &reference, columns) } else { line_1d(&mut bits, columns) };
        let Some(line) = line else {
            // a run of EOLs at the end (return to control), or damage: what decoded stays
            let _ = (eol, at);
            break;
        };
        // pack: white = 1 unless BlackIs1
        let (white_bit, black_bit) = if p.black_is_1 { (0u8, 1u8) } else { (1u8, 0u8) };
        let mut row = vec![if white_bit == 1 { 0xFFu8 } else { 0 }; row_bytes];
        let mut x = 0usize;
        let mut black = false;
        for &c in line.iter().chain(std::iter::once(&columns)) {
            let c = c.min(columns);
            if black {
                for px in x..c {
                    if let Some(byte) = row.get_mut(px / 8) {
                        let m = 0x80u8 >> (px % 8);
                        if black_bit == 1 {
                            *byte |= m;
                        } else {
                            *byte &= !m;
                        }
                    }
                }
            }
            x = c;
            black = !black;
        }
        out.extend_from_slice(&row);
        reference = line;
        rows += 1;
        if p.encoded_byte_align && p.k < 0 {
            bits.align();
        }
    }
    if rows == 0 {
        return None;
    }
    // rows the data didn't reach are left white
    if p.rows > 0 && rows < limit {
        let fill = if p.black_is_1 { 0u8 } else { 0xFF };
        out.resize(limit * row_bytes, fill);
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes codes MSB first (a test encoder: the decoder's tables read back what it wrote).
    #[derive(Default)]
    pub(crate) struct Writer {
        pub bytes: Vec<u8>,
        n: usize,
    }

    impl Writer {
        pub fn put(&mut self, code: u16, len: u8) {
            for i in (0..len).rev() {
                if self.n.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                if (code >> i) & 1 == 1 {
                    let last = self.bytes.len() - 1;
                    self.bytes[last] |= 0x80 >> (self.n % 8);
                }
                self.n += 1;
            }
        }

        fn run(&mut self, mut r: usize, white: bool) {
            let (term, makeup) = if white { (&WHITE_TERM, &WHITE_MAKEUP) } else { (&BLACK_TERM, &BLACK_MAKEUP) };
            while r >= 2560 + 64 {
                let (c, l) = EXTENDED_MAKEUP[12];
                self.put(c, l);
                r -= 2560;
            }
            if r >= 1792 {
                let (c, l) = EXTENDED_MAKEUP[(r - 1792) / 64];
                self.put(c, l);
                r -= 1792 + 64 * ((r - 1792) / 64);
            } else if r >= 64 {
                let (c, l) = makeup[r / 64 - 1];
                self.put(c, l);
                r %= 64;
            }
            let (c, l) = term[r];
            self.put(c, l);
        }
    }

    fn changes(row: &[bool]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut black = false;
        for (x, &b) in row.iter().enumerate() {
            if b != black {
                out.push(x);
                black = b;
            }
        }
        out
    }

    /// T.6 (Group 4) coding of `rows` (true = black), the reference encoder of T.4 §4.2.1.3.
    pub(crate) fn encode_g4(rows: &[Vec<bool>], columns: usize) -> Vec<u8> {
        let mut w = Writer::default();
        let mut reference: Vec<usize> = Vec::new();
        for row in rows {
            let line = changes(row);
            let cols = columns as i64;
            let at = |v: &[usize], i: usize| v.get(i).map_or(cols, |&x| x as i64);
            let (mut a0, mut white) = (-1i64, true);
            while a0 < cols {
                // a1, a2: the next changes on the coding line right of a0
                let mut j = line.partition_point(|&x| (x as i64) <= a0);
                if a0 < 0 {
                    j = 0;
                }
                let a1 = at(&line, j);
                let a2 = at(&line, j + 1);
                let mut i = reference.partition_point(|&r| (r as i64) <= a0);
                if a0 < 0 {
                    i = 0;
                }
                if i < reference.len() && (i % 2 == 0) != white && at(&reference, i) > a0 {
                    i += 1;
                }
                let b1 = at(&reference, i);
                let b2 = at(&reference, i + 1);
                if b2 < a1 {
                    w.put(0b0001, 4);
                    a0 = b2;
                } else if (a1 - b1).abs() <= 3 {
                    let (c, l) = match a1 - b1 {
                        0 => (0b1, 1),
                        1 => (0b011, 3),
                        2 => (0b000011, 6),
                        3 => (0b0000011, 7),
                        -1 => (0b010, 3),
                        -2 => (0b000010, 6),
                        _ => (0b0000010, 7),
                    };
                    w.put(c, l);
                    a0 = a1;
                    white = !white;
                } else {
                    w.put(0b001, 3);
                    let start = a0.max(0);
                    w.run((a1 - start) as usize, white);
                    w.run((a2 - a1) as usize, !white);
                    a0 = a2;
                }
            }
            reference = line;
        }
        // end of facsimile block
        w.put(EOL.0, EOL.1);
        w.put(EOL.0, EOL.1);
        w.bytes
    }

    /// T.4 1-D coding, with an EOL before each line when `eols`.
    fn encode_mh(rows: &[Vec<bool>], eols: bool) -> Vec<u8> {
        let mut w = Writer::default();
        for row in rows {
            if eols {
                w.put(EOL.0, EOL.1);
            }
            let (mut white, mut x) = (true, 0);
            for c in changes(row).into_iter().chain(std::iter::once(row.len())) {
                w.run(c - x, white);
                x = c;
                white = !white;
            }
        }
        w.bytes
    }

    fn unpack(data: &[u8], columns: usize, black_is_1: bool) -> Vec<Vec<bool>> {
        let rb = columns.div_ceil(8);
        data.chunks(rb).map(|r| (0..columns).map(|x| ((r[x / 8] >> (7 - x % 8)) & 1 == 1) == black_is_1).collect()).collect()
    }

    /// A test picture: a ruled table with some letters' worth of blobs, `w × h`.
    pub(crate) fn picture(w: usize, h: usize) -> Vec<Vec<bool>> {
        (0..h)
            .map(|y| {
                (0..w)
                    .map(|x| {
                        y % 37 == 0
                            || x % 91 == 0
                            || (x / 7 + y / 5) % 9 == 0 && (y % 37) > 6 && (x % 91) > 10
                            || x > w - 3
                            || (x * 31 + y * 17) % 211 == 0
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn code_tables_are_prefix_free() {
        assert!(tables().sound);
    }

    #[test]
    fn group_4_round_trips() {
        for (w, h) in [(1, 1), (8, 3), (300, 120), (2700, 9), (5000, 4)] {
            let pic = picture(w, h);
            let data = encode_g4(&pic, w);
            let out = decode(&data, &FaxParams { k: -1, columns: w, rows: h, ..FaxParams::default() }, 1 << 20).expect("decodes");
            assert_eq!(unpack(&out, w, false), pic, "{w}x{h}");
            let out = decode(&data, &FaxParams { k: -1, columns: w, rows: 0, black_is_1: true, ..FaxParams::default() }, 1 << 20).expect("decodes");
            assert_eq!(unpack(&out, w, true), pic, "{w}x{h} black is 1, rows from the data");
        }
    }

    #[test]
    fn group_3_one_dimensional_round_trips() {
        for eols in [false, true] {
            let pic = picture(300, 50);
            let data = encode_mh(&pic, eols);
            let out = decode(&data, &FaxParams { k: 0, columns: 300, rows: 50, ..FaxParams::default() }, 1 << 20).expect("decodes");
            assert_eq!(unpack(&out, 300, false), pic, "eols {eols}");
        }
    }

    #[test]
    fn damaged_and_hostile_data_never_panics() {
        let pic = picture(200, 40);
        let data = encode_g4(&pic, 200);
        // cut short: the rows decoded stay, the rest white
        let out = decode(&data[..data.len() / 2], &FaxParams { k: -1, columns: 200, rows: 40, ..FaxParams::default() }, 1 << 20).expect("part");
        assert_eq!(out.len(), 40 * 25);
        for seed in 0..200u32 {
            let junk: Vec<u8> = (0..300u32).map(|i| (i.wrapping_mul(2_654_435_761).wrapping_add(seed * 97) >> 13) as u8).collect();
            for k in [-1, 0, 4] {
                let _ = decode(&junk, &FaxParams { k, columns: 1 + seed as usize * 13, rows: 0, ..FaxParams::default() }, 500);
            }
        }
        assert!(decode(&[], &FaxParams::default(), 10).is_none());
        assert!(decode(&[0xFF; 8], &FaxParams { columns: 0, ..FaxParams::default() }, 10).is_none());
        assert!(decode(&[0xFF; 8], &FaxParams { columns: usize::MAX, ..FaxParams::default() }, 10).is_none());
    }
}
