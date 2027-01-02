//! Public-domain Hershey Futura Light lettering (A. V. Hershey / James Hurt; acknowledgements
//! and the original ASCII font data are in `crate::stroke_font`). ISO notation symbols use
//! the same explicit characteristic geometry as the shared control frames.
use super::gdt;
pub type P = [f64; 2];
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Laid {
    pub lines: Vec<Vec<P>>,
    pub min: P,
    pub max: P,
    pub missing: Vec<char>,
}
// A unit struct callers use as a value (`Font.supports`); it has no fields to add.
#[allow(clippy::exhaustive_structs)]
pub struct Font;

#[derive(Clone, Copy)]
enum Mark {
    Grave,
    Acute,
    Circumflex,
    Tilde,
    Diaeresis,
    Ring,
    Cedilla,
}

fn dot(c: P) -> Vec<P> {
    vec![
        [c[0] - 1., c[1]],
        [c[0], c[1] - 1.],
        [c[0] + 1., c[1]],
        [c[0], c[1] + 1.],
        [c[0] - 1., c[1]],
    ]
}

fn composed(c: char) -> Option<(char, Mark)> {
    Some(match c {
        'À' => ('A', Mark::Grave),
        'Á' => ('A', Mark::Acute),
        'Â' => ('A', Mark::Circumflex),
        'Ã' => ('A', Mark::Tilde),
        'Ä' => ('A', Mark::Diaeresis),
        'Å' => ('A', Mark::Ring),
        'Ç' => ('C', Mark::Cedilla),
        'È' => ('E', Mark::Grave),
        'É' => ('E', Mark::Acute),
        'Ê' => ('E', Mark::Circumflex),
        'Ë' => ('E', Mark::Diaeresis),
        'Ì' => ('I', Mark::Grave),
        'Í' => ('I', Mark::Acute),
        'Î' => ('I', Mark::Circumflex),
        'Ï' => ('I', Mark::Diaeresis),
        'Ñ' => ('N', Mark::Tilde),
        'Ò' => ('O', Mark::Grave),
        'Ó' => ('O', Mark::Acute),
        'Ô' => ('O', Mark::Circumflex),
        'Õ' => ('O', Mark::Tilde),
        'Ö' => ('O', Mark::Diaeresis),
        'Ù' => ('U', Mark::Grave),
        'Ú' => ('U', Mark::Acute),
        'Û' => ('U', Mark::Circumflex),
        'Ü' => ('U', Mark::Diaeresis),
        'Ý' => ('Y', Mark::Acute),
        'à' => ('a', Mark::Grave),
        'á' => ('a', Mark::Acute),
        'â' => ('a', Mark::Circumflex),
        'ã' => ('a', Mark::Tilde),
        'ä' => ('a', Mark::Diaeresis),
        'å' => ('a', Mark::Ring),
        'ç' => ('c', Mark::Cedilla),
        'è' => ('e', Mark::Grave),
        'é' => ('e', Mark::Acute),
        'ê' => ('e', Mark::Circumflex),
        'ë' => ('e', Mark::Diaeresis),
        'ì' => ('i', Mark::Grave),
        'í' => ('i', Mark::Acute),
        'î' => ('i', Mark::Circumflex),
        'ï' => ('i', Mark::Diaeresis),
        'ñ' => ('n', Mark::Tilde),
        'ò' => ('o', Mark::Grave),
        'ó' => ('o', Mark::Acute),
        'ô' => ('o', Mark::Circumflex),
        'õ' => ('o', Mark::Tilde),
        'ö' => ('o', Mark::Diaeresis),
        'ù' => ('u', Mark::Grave),
        'ú' => ('u', Mark::Acute),
        'û' => ('u', Mark::Circumflex),
        'ü' => ('u', Mark::Diaeresis),
        'ý' => ('y', Mark::Acute),
        'ÿ' => ('y', Mark::Diaeresis),
        _ => return None,
    })
}

fn add_mark(ink: &mut Vec<Vec<P>>, mark: Mark) {
    let (mut min_x, mut max_x, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in ink.iter().flatten() {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        max_y = max_y.max(p[1]);
    }
    let mid = (min_x + max_x) / 2.;
    let y = max_y + 3.;
    match mark {
        Mark::Acute => ink.push(vec![[mid - 2., y], [mid + 3., y + 5.]]),
        Mark::Grave => ink.push(vec![[mid - 3., y + 5.], [mid + 2., y]]),
        Mark::Circumflex => ink.push(vec![[mid - 4., y], [mid, y + 4.5], [mid + 4., y]]),
        Mark::Tilde => ink.push(vec![
            [mid - 4.5, y + 1.5],
            [mid - 3.2, y + 3.0],
            [mid - 1.8, y + 3.5],
            [mid, y + 2.0],
            [mid + 1.8, y + 0.5],
            [mid + 3.2, y + 1.0],
            [mid + 4.5, y + 2.5],
        ]),
        Mark::Diaeresis => {
            ink.push(dot([mid - 3., y + 2.]));
            ink.push(dot([mid + 3., y + 2.]));
        }
        Mark::Ring => ink.push(ring([mid, y + 2.], 2.)),
        Mark::Cedilla => ink.push(vec![
            [mid, 0.],
            [mid - 0.5, -2.5],
            [mid + 1.5, -2.5],
            [mid + 2.5, -3.5],
            [mid + 2.5, -5.],
            [mid + 1.5, -6.],
            [mid - 1., -6.],
        ]),
    }
}

fn ring(c: P, r: f64) -> Vec<P> {
    (0..=32)
        .map(|i| {
            let t = (i as f64 * 360. / 32.).to_radians();
            [c[0] + r * libm::cos(t), c[1] + r * libm::sin(t)]
        })
        .collect()
}
/// A glyph at capital height 21. Unsupported characters are explicit, never substituted.
pub fn glyph(c: char) -> Option<(f64, Vec<Vec<P>>)> {
    if c.is_whitespace() && c != '\n' {
        return Some((if c == '\t' { 64. } else { 16. }, Vec::new()));
    }
    if let Some((advance, lines)) = crate::stroke_font::glyph(c) {
        return Some((
            advance,
            lines
                .into_iter()
                .map(|s| s.into_iter().map(|(x, y)| [x, y]).collect())
                .collect(),
        ));
    }
    // Accented Latin-1 lettering used by editable notes (e.g. “café”, “prüfen”).
    // Keep the base Hershey strokes and draw the mark, never transliterate the stored text.
    if let Some((base, mark)) = composed(c) {
        let (advance, mut ink) = glyph(base)?;
        if base == 'i' {
            // Drop the dot's stroke so ì, í, î, ï carry only their mark above the stem.
            ink.retain(|s| s.iter().all(|p| p[1] <= 15.));
        }
        add_mark(&mut ink, mark);
        return Some((advance, ink));
    }
    match c {
        'Æ' => {
            let (e_advance, mut ink) = glyph('E')?;
            let shift = 7.;
            for p in ink.iter_mut().flatten() {
                p[0] += shift;
            }
            ink.push(vec![[11., 21.], [2., 0.]]);
            ink.push(vec![[5., 7.], [11., 7.]]);
            return Some((e_advance + shift, ink));
        }
        'æ' => {
            let (_, a_ink) = glyph('a')?;
            let (e_advance, mut e_ink) = glyph('e')?;
            let shift = 12.;
            for p in e_ink.iter_mut().flatten() {
                p[0] += shift;
            }
            let mut ink = Vec::new();
            if let Some(bowl) = a_ink.get(1) {
                ink.push(bowl.clone());
            }
            ink.push(vec![[15., 11.], [15., 3.]]);
            ink.extend(e_ink);
            return Some((e_advance + shift, ink));
        }
        'Ð' => {
            let (advance, mut ink) = glyph('D')?;
            ink.push(vec![[1., 11.], [10., 11.]]);
            return Some((advance, ink));
        }
        'ð' => {
            let (advance, mut ink) = glyph('o')?;
            ink.push(vec![
                [15., 11.],
                [14., 15.],
                [12., 18.],
                [9., 20.],
                [5., 21.],
            ]);
            ink.push(vec![[8., 16.], [16., 21.]]);
            return Some((advance, ink));
        }
        'Þ' => {
            let (advance, mut ink) = glyph('P')?;
            if let Some(bowl) = ink.get_mut(1) {
                for p in bowl {
                    p[1] -= 5.;
                }
            }
            return Some((advance, ink));
        }
        'þ' => {
            let (advance, mut ink) = glyph('p')?;
            if let Some(top) = ink.first_mut().and_then(|s| s.first_mut()) {
                top[1] = 21.;
            }
            return Some((advance, ink));
        }
        'ß' => {
            return Some((
                20.,
                vec![vec![
                    [4., 0.],
                    [4., 16.],
                    [5., 19.],
                    [7., 20.5],
                    [9.5, 21.],
                    [12., 20.5],
                    [14., 19.],
                    [15., 17.],
                    [15., 15.5],
                    [14., 13.5],
                    [12., 12.5],
                    [10., 12.],
                    [13., 11.5],
                    [15., 10.],
                    [16., 8.],
                    [16., 5.],
                    [15., 2.5],
                    [13., 0.5],
                    [10.5, 0.],
                    [8., 0.5],
                    [7., 1.5],
                ]],
            ));
        }
        _ => {}
    }
    if matches!(c, 'µ' | 'μ') {
        let (advance, mut ink) = glyph('u')?;
        ink.push(vec![[2., 14.], [2., -7.]]);
        return Some((advance, ink));
    }
    if c == '…' {
        // One Unicode glyph, composed from the font's three baseline dots.
        // Keep the authored character in semantic text and text placements.
        let (advance, dot) = glyph('.')?;
        let mut ink = Vec::new();
        for i in 0..3 {
            ink.extend(dot.iter().map(|line| {
                line.iter()
                    .map(|p| [p[0] + i as f64 * advance, p[1]])
                    .collect()
            }));
        }
        return Some((3. * advance, ink));
    }
    let mut lines = Vec::new();
    match c {
        '⌀' | 'ø' | 'Ø' => {
            lines.push(ring([10.5, 10.5], 9.));
            lines.push(vec![[0., 0.], [21., 21.]]);
        }
        '±' => {
            lines.push(vec![[1., 14.], [20., 14.]]);
            lines.push(vec![[10.5, 5.], [10.5, 23.]]);
            lines.push(vec![[1., 0.], [20., 0.]]);
        }
        '°' => lines.push(ring([8., 19.], 4.)),
        'Ⓜ' | 'Ⓛ' | 'Ⓕ' | 'Ⓟ' => {
            let letter = match c {
                'Ⓜ' => 'M',
                'Ⓛ' => 'L',
                'Ⓕ' => 'F',
                _ => 'P',
            };
            let (advance, ink) = glyph(letter)?;
            lines.push(ring([10.5, 10.5], 10.5));
            lines.extend(ink.into_iter().map(|l| {
                l.into_iter()
                    .map(|p| {
                        [
                            10.5 + (p[0] - advance / 2.) * 0.65,
                            10.5 + (p[1] - 10.5) * 0.65,
                        ]
                    })
                    .collect()
            }));
        }
        '↧' => {
            lines.push(vec![[10.5, 23.], [10.5, 0.]]);
            lines.push(vec![[2., 8.5], [10.5, 0.], [19., 8.5]]);
            lines.push(vec![[1., 23.], [20., 23.]]);
        }
        '−' => lines.push(vec![[1., 10.5], [20., 10.5]]),
        // ASME Y14.5 "between": a shaft with a closed arrowhead at each end.
        '↔' => {
            lines.push(vec![[1., 10.5], [20., 10.5]]);
            lines.push(vec![[1., 10.5], [7., 13.5], [7., 7.5], [1., 10.5]]);
            lines.push(vec![[20., 10.5], [14., 13.5], [14., 7.5], [20., 10.5]]);
        }
        '×' => {
            lines.push(vec![[2., 2.], [19., 19.]]);
            lines.push(vec![[2., 19.], [19., 2.]]);
        }
        '÷' => {
            lines.push(vec![[1., 10.5], [20., 10.5]]);
            lines.push(ring([10.5, 16.5], 1.2));
            lines.push(ring([10.5, 4.5], 1.2));
        }
        _ => return gdt::glyph(c),
    }
    Some((24., lines))
}
impl Font {
    pub fn supports(&self, c: char) -> bool {
        c == '\n' || glyph(c).is_some()
    }
    /// Tight cells for nonblank physical lines, in the same centred coordinates
    /// as `text`. Strip counts preserve the font's actual multiline placement.
    pub(crate) fn text_cells(&self, s: &str, size: f64) -> Vec<[P; 2]> {
        let ink = self.text(s, size);
        let mut first = 0;
        let mut cells = Vec::new();
        for row in s.split('\n') {
            let count: usize = row
                .chars()
                .filter_map(glyph)
                .map(|(_, lines)| lines.len())
                .sum();
            let mut bounds = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
            for p in ink.lines[first..first + count].iter().flatten() {
                for k in 0..2 {
                    bounds[0][k] = bounds[0][k].min(p[k]);
                    bounds[1][k] = bounds[1][k].max(p[k]);
                }
            }
            if bounds[0][0].is_finite() {
                cells.push(bounds);
            }
            first += count;
        }
        cells
    }
    /// Single-stroke ink centred on its bounds. Missing characters are recorded for validation.
    pub fn text(&self, s: &str, size: f64) -> Laid {
        let mut lines = Vec::new();
        let mut missing = Vec::new();
        let scale = size / 21.;
        for (row, text) in s.split('\n').enumerate() {
            let mut pen = 0.;
            for c in text.chars() {
                if let Some((advance, ink)) = glyph(c) {
                    lines.extend(ink.into_iter().map(|l| {
                        l.into_iter()
                            .map(|p| [(p[0] + pen) * scale, p[1] * scale - row as f64 * 1.6 * size])
                            .collect::<Vec<_>>()
                    }));
                    pen += advance;
                } else {
                    missing.push(c);
                }
            }
        }
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in lines.iter().flatten() {
            for k in 0..2 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        if lines.is_empty() {
            min = [0.; 2];
            max = [0.; 2];
        }
        let centre = [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.];
        for p in lines.iter_mut().flatten() {
            for k in 0..2 {
                p[k] -= centre[k];
            }
        }
        for k in 0..2 {
            min[k] -= centre[k];
            max[k] -= centre[k];
        }
        Laid {
            lines,
            min,
            max,
            missing,
        }
    }
}
