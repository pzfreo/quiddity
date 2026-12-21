//! Resumable Part 21 statement lexer. `scan` captures extents only; `scan_structure` also
//! captures borrowed type keywords and references. One statement and reusable token scratch
//! are buffered, with no allocation for each ordinary instance.
use super::{P21Error, Section, Statement};
use std::io::{BufRead, BufReader, Read};
use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub struct Types<'a> {
    /// The right-hand side of the assignment when capturing structure.
    pub(crate) bytes: &'a [u8],
    spans: &'a [Range<usize>],
}
impl Types<'_> {
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.spans.iter().map(|r| {
            // Keyword spans contain ASCII letters, digits and underscores only.
            std::str::from_utf8(&self.bytes[r.clone()]).unwrap_or_default()
        })
    }
}
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Instance<'a> {
    pub id: u64,
    pub offset: u64,
    pub length: u32,
    pub gap_start: u64,
    pub types: Types<'a>,
    pub references: &'a [u64],
}
#[non_exhaustive]
pub enum Event<'a> {
    Instance(Instance<'a>, &'a [u8]),
    Header(&'a str, u64, &'a [u8]),
    HeaderEnd(u64),
    Data(u64, u64),
}
fn error(line: u64, message: &str) -> P21Error {
    P21Error::Parse(format!("line {line}: {message}"))
}
struct Input<R> {
    reader: BufReader<R>,
    at: u64,
    line: u64,
}
impl<R: Read> Input<R> {
    fn peek(&mut self) -> Result<Option<u8>, P21Error> {
        self.reader
            .fill_buf()
            .map(|b| b.first().copied())
            .map_err(|e| error(self.line, &e.to_string()))
    }
    fn next(&mut self) -> Result<Option<u8>, P21Error> {
        let b = self.peek()?;
        if let Some(b) = b {
            self.reader.consume(1);
            self.at += 1;
            self.line += u64::from(b == b'\n');
        }
        Ok(b)
    }
    fn comment(
        &mut self,
        mut text: Option<&mut Vec<u8>>,
        line: u64,
        message: &str,
    ) -> Result<(), P21Error> {
        let mut star = false;
        loop {
            let b = self.next()?.ok_or_else(|| error(line, message))?;
            if let Some(text) = &mut text {
                text.push(b);
            }
            if star && b == b'/' {
                return Ok(());
            }
            star = b == b'*';
        }
    }
}
/// Capture extents without parsing instance parameters (including without requiring `=`).
pub fn scan<R: Read>(
    reader: R,
    chunk_size: usize,
    visit: impl FnMut(Event<'_>) -> Result<(), P21Error>,
) -> Result<(), P21Error> {
    scan_inner(reader, chunk_size, false, false, visit)
}
/// Capture types and references outside strings, binaries and comments. Borrowed tokens are
/// valid only during `visit`; the next statement reuses their buffers.
pub fn scan_structure<R: Read>(
    reader: R,
    chunk_size: usize,
    visit: impl FnMut(Event<'_>) -> Result<(), P21Error>,
) -> Result<(), P21Error> {
    scan_inner(reader, chunk_size, true, false, visit)
}
// A skipped ANCHOR entry may simply bind a non-entity value. Recheck
// the prelude only, using the same statement boundaries as the manifest.
pub(crate) fn check_anchors(bytes: &[u8]) -> Result<(), P21Error> {
    scan_inner(bytes, 8192, false, true, |_| Ok(()))
}

fn scan_inner<R: Read>(
    reader: R,
    chunk_size: usize,
    capture: bool,
    prelude_only: bool,
    mut visit: impl FnMut(Event<'_>) -> Result<(), P21Error>,
) -> Result<(), P21Error> {
    if chunk_size == 0 {
        return Err(error(1, "zero scanner chunk size"));
    }
    let mut input = Input {
        reader: BufReader::with_capacity(chunk_size, reader),
        at: 0,
        line: 1,
    };
    let mut section = Section::Start;
    let mut data_start = 0;
    let mut header_seen = false;
    let mut anchor = false;
    let mut previous_end = 0;
    let mut text = Vec::with_capacity(1024);
    let mut type_spans = Vec::new();
    let mut refs = Vec::new();
    loop {
        text.clear();
        let blank_line = input.line;
        let (start, first) = loop {
            let at = input.at;
            let Some(b) = input.next()? else {
                return if section == Section::End {
                    Ok(())
                } else {
                    Err(error(input.line, "missing END-ISO-10303-21;"))
                };
            };
            if super::blank(b) {
                continue;
            }
            if b == b'/' && input.peek()? == Some(b'*') {
                input.next()?;
                input.comment(None, blank_line, "unterminated comment")?;
                continue;
            }
            break (at, b);
        };
        let line = input.line;
        if section == Section::End {
            return Err(error(line, "text after END-ISO-10303-21"));
        }
        text.push(first);
        let first = if first == b'#' {
            while input.peek()?.is_some_and(|b| b.is_ascii_digit()) {
                if let Some(b) = input.next()? {
                    text.push(b);
                }
            }
            let id = std::str::from_utf8(&text[1..])
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| error(line, "malformed instance id"))?;
            Statement::Instance(id)
        } else if matches!(first, b'<' | b'\'' | b'"') && section == Section::Ed3 {
            Statement::Anchor
        } else {
            if !first.is_ascii_alphanumeric() && !b"_-".contains(&first) {
                return Err(error(
                    line,
                    if anchor {
                        "malformed ANCHOR entry"
                    } else {
                        "expected a keyword or #N"
                    },
                ));
            }
            while input
                .peek()?
                .is_some_and(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                if let Some(b) = input.next()? {
                    text.push(b);
                }
            }
            Statement::Word(String::from_utf8_lossy(&text).to_ascii_uppercase())
        };
        let parameters = text.len();
        let unfinished = "statement without its terminating ';'";
        if matches!(first, Statement::Anchor) {
            let delimiter = match text[0] {
                b'<' => b'>',
                quote => quote,
            };
            loop {
                let b = input.next()?.ok_or_else(|| error(line, unfinished))?;
                text.push(b);
                if b == delimiter {
                    break;
                }
            }
        }
        loop {
            // Copy runs of ordinary parameter bytes directly from the input
            // buffer. Only delimiters need lookahead across chunk boundaries.
            let buf = input
                .reader
                .fill_buf()
                .map_err(|e| error(input.line, &e.to_string()))?;
            if buf.is_empty() {
                return Err(error(line, unfinished));
            }
            let mut n = 0;
            for &c in buf {
                n += 1;
                input.line += u64::from(c == b'\n');
                if matches!(c, b';' | b'\'' | b'"' | b'/' | b'<') {
                    break;
                }
            }
            let b = buf[n - 1];
            if text.len().saturating_add(n) > u32::MAX as usize {
                return Err(error(line, "statement exceeds u32 byte length"));
            }
            text.extend_from_slice(&buf[..n]);
            input.reader.consume(n);
            input.at += n as u64;
            match b {
                b';' => break,
                b'\'' | b'"' => loop {
                    let c = input.next()?.ok_or_else(|| error(line, unfinished))?;
                    text.push(c);
                    if c == b {
                        if b == b'\'' && input.peek()? == Some(b'\'') {
                            input.next()?;
                            text.push(b'\'');
                        } else {
                            break;
                        }
                    }
                },
                b'<' if section == Section::Ed3 => loop {
                    let c = input.next()?.ok_or_else(|| error(line, unfinished))?;
                    text.push(c);
                    if c == b'>' {
                        break;
                    }
                },
                b'/' if input.peek()? == Some(b'*') => {
                    input.next()?;
                    text.push(b'*');
                    input.comment(Some(&mut text), line, unfinished)?;
                }
                _ => {}
            }
            if text.len() > u32::MAX as usize {
                return Err(error(line, "statement exceeds u32 byte length"));
            }
        }
        let word = match &first {
            Statement::Word(w) => w.as_str(),
            _ => "",
        };
        if anchor && word != "ENDSEC" {
            let equals = text
                .iter()
                .position(|&c| c == b'>')
                .and_then(|i| super::skip_blank(&text, i + 1))
                .and_then(|i| text.get(i));
            if text[0] != b'<' || equals != Some(&b'=') {
                return Err(error(line, "malformed ANCHOR entry"));
            }
        }
        match (section, &first) {
            (Section::Start, _) if word == "ISO-10303-21" => section = Section::Top,
            (Section::Start, _) => return Err(error(line, "expected ISO-10303-21;")),
            (Section::Top, _) => match word {
                "HEADER" if data_start == 0 && !header_seen => {
                    header_seen = true;
                    section = Section::Header;
                }
                "DATA" if prelude_only => return Ok(()),
                "DATA" if data_start == 0 => {
                    section = Section::Data;
                    data_start = start;
                }
                // Edition 3 anchors and external references precede DATA.
                "ANCHOR" | "REFERENCE" if data_start == 0 => {
                    anchor = word == "ANCHOR";
                    section = Section::Ed3;
                }
                "END-ISO-10303-21" => section = Section::End,
                "SIGNATURE" if header_seen && data_start == 0 => section = Section::Ed3,
                "SIGNATURE" => return Err(error(line, "SIGNATURE sections are not supported")),
                _ => return Err(error(line, "expected a section")),
            },
            (Section::Header | Section::Data | Section::Ed3, _) if word == "ENDSEC" => {
                if section == Section::Data {
                    visit(Event::Data(data_start, start))?;
                }
                if section == Section::Header {
                    visit(Event::HeaderEnd(input.at))?;
                }
                section = Section::Top;
            }
            (Section::Header, Statement::Word(w)) => {
                visit(Event::Header(w, start, &text))?;
                if super::ends_section(&text) {
                    visit(Event::HeaderEnd(input.at))?;
                    section = Section::Top;
                }
            }
            (Section::Data, Statement::Instance(id)) => {
                type_spans.clear();
                refs.clear();
                let rhs = if capture {
                    structure(&text, parameters, &mut type_spans, &mut refs)
                        .map_err(|e| error(line, &e.to_string()))?
                } else {
                    parameters
                };
                visit(Event::Instance(
                    Instance {
                        id: *id,
                        offset: start,
                        length: text.len() as u32,
                        gap_start: previous_end,
                        types: Types {
                            bytes: &text[rhs..],
                            spans: &type_spans,
                        },
                        references: &refs,
                    },
                    &text,
                ))?;
            }
            (Section::Ed3, _) if super::ends_section(&text) => section = Section::Top,
            (Section::Ed3, _) => {}
            _ => return Err(error(line, "unexpected statement")),
        }
        anchor &= section == Section::Ed3;
        previous_end = input.at;
    }
}
/// Read the decimal digits after '#', returning the ID and number of bytes
/// consumed. Both the structural index and the wire lexer need this token.
#[inline]
pub(crate) fn reference_id(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut id = 0u64;
    let mut n = 0;
    for &c in bytes {
        if !c.is_ascii_digit() {
            break;
        }
        id = id.checked_mul(10)?.checked_add(u64::from(c - b'0'))?;
        n += 1;
    }
    (n != 0).then_some((id, n))
}

#[test]
fn reference_id_checks_the_entire_digit_run() {
    assert_eq!(reference_id(b"00042,#7"), Some((42, 5)));
    assert_eq!(reference_id(b"18446744073709551615)"), Some((u64::MAX, 20)));
    assert_eq!(reference_id(b"18446744073709551616"), None);
    assert_eq!(reference_id(b"+42"), None);
    assert_eq!(reference_id(b""), None);
}

fn structure(
    b: &[u8],
    from: usize,
    types: &mut Vec<Range<usize>>,
    refs: &mut Vec<u64>,
) -> Result<usize, P21Error> {
    let mut pos = super::skip_blank(b, from).ok_or_else(|| error(1, "comment"))?;
    if b.get(pos) != Some(&b'=') {
        return Err(P21Error::Parse("instance without '='".into()));
    }
    pos = super::skip_blank(b, pos + 1).ok_or_else(|| error(1, "comment"))?;
    let complex = b.get(pos) == Some(&b'(');
    let rhs = pos;
    let mut depth = 0usize;
    while pos < b.len() {
        match b[pos] {
            b'\'' | b'"' => {
                let quote = b[pos];
                pos += 1;
                while pos < b.len() {
                    if b[pos] == quote {
                        pos += 1;
                        if quote == b'\'' && b.get(pos) == Some(&quote) {
                            pos += 1;
                        } else {
                            break;
                        }
                    } else {
                        pos += 1;
                    }
                }
            }
            b'/' if b.get(pos + 1) == Some(&b'*') => {
                pos = super::comment_end(b, pos + 2).ok_or_else(|| error(1, "comment"))?
            }
            b'(' => {
                depth += 1;
                pos += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                pos += 1;
            }
            b'#' => {
                let (id, n) = reference_id(&b[pos + 1..])
                    .ok_or_else(|| P21Error::Parse("malformed reference".into()))?;
                refs.push(id);
                pos += n + 1;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = pos;
                pos += 1;
                while b
                    .get(pos)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                {
                    pos += 1;
                }
                if depth == usize::from(complex) {
                    types.push(start - rhs..pos - rhs);
                }
            }
            _ => pos += 1,
        }
    }
    Ok(rhs)
}
