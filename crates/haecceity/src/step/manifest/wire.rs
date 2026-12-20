//! The wire contract of the locked reader, including its normalization before
//! resolution. Unknown syntax is handed back to the parser for diagnostics.
use super::*;
#[path = "reader_table.rs"]
mod table;
use Value::*;
use table::*;

#[derive(Clone, Copy)]
enum Value {
    Any,
    Text,
    Real,
    Int,
    Measure,
    TextSelect,
    Enum(&'static [&'static str]),
    Ref,
    BareMeasure,
    BareEnum,
}
// Leaf, list depth, $/* flags, inline triple, target codes, typed alternatives.
#[derive(Clone, Copy)]
struct Slot(
    Value,
    u8,
    u8,
    bool,
    &'static [u16],
    &'static [(&'static str, Value)],
);
struct Entity(&'static str, &'static [Slot]);
const EXTRA: Slot = Slot(Any, 0, 3, false, &[], &[]);

fn admits(owner: &[u16], part: u16, i: usize, target: &[u16]) -> bool {
    let fits = |set: &[u16]| target.iter().any(|t| set.binary_search(t).is_ok());
    fits(ENTITIES[part as usize].1[i].4)
        && (part < BASE
            || NARROW
                .iter()
                .all(|&(p, j, by, set)| p != part || j != i || !owner.contains(&by) || fits(set)))
}

struct Lex<'a>(&'a [u8]);
impl<'a> Lex<'a> {
    fn peek(&mut self) -> Option<u8> {
        self.0 = &self.0[p21::skip_blank(self.0, 0)?..];
        self.0.first().copied()
    }
    fn eat(&mut self, c: u8) -> bool {
        if self.0.first() != Some(&c) {
            return false;
        }
        self.0 = &self.0[1..];
        true
    }
    fn take(&mut self, f: impl Fn(&u8) -> bool) -> &'a [u8] {
        let n = self.0.iter().take_while(|b| f(b)).count();
        let (v, rest) = self.0.split_at(n);
        self.0 = rest;
        v
    }
    fn word(&mut self) -> Option<&'a str> {
        let w = self.take(|c| c.is_ascii_alphanumeric() || *c == b'_');
        (!w.is_empty()).then(|| std::str::from_utf8(w).unwrap())
    }
    fn number(&mut self, kind: Value, top: bool) -> Option<bool> {
        let start = self.0;
        if !self.eat(b'-') {
            self.eat(b'+');
        }
        let whole = self.take(u8::is_ascii_digit);
        whole.first()?;
        if !self.eat(b'.') {
            if whole.len() >= 19 {
                std::str::from_utf8(&start[..start.len() - self.0.len()])
                    .ok()?
                    .parse::<i64>()
                    .ok()?;
            }
            return Some(
                matches!(kind, Int | Measure | BareMeasure | Any) || top && matches!(kind, Real),
            );
        }
        let frac = self.take(u8::is_ascii_digit);
        let mut exp = 0;
        if self.eat(b'E') || self.eat(b'e') {
            let neg = self.eat(b'-');
            if !neg {
                self.eat(b'+');
            }
            exp = std::str::from_utf8(self.take(u8::is_ascii_digit))
                .ok()?
                .parse::<i32>()
                .ok()?;
            if neg {
                exp = -exp;
            }
        }
        // Leave overflow and precision-boundary cases to the real reader.
        if whole.len() as i64 + i64::from(exp) > 308 {
            return None;
        }
        let integral = || {
            whole
                .iter()
                .chain(frac)
                .rev()
                .take((frac.len() as i64 - i64::from(exp)).max(0) as usize)
                .all(|&b| b == b'0')
        };
        Some(
            matches!(kind, Real | Measure | BareMeasure | Any)
                || top && matches!(kind, Int) && integral(),
        )
    }

    fn value(
        &mut self,
        slot: Slot,
        top: bool,
        depth: u8,
        check: &mut impl FnMut(u64) -> bool,
    ) -> Option<bool> {
        if depth > 64 {
            return None;
        }
        let Slot(k, levels, unset, limit, _, tags) = slot;
        let c = self.peek()?;
        let any = matches!(k, Any);
        if self.eat(b'$') {
            return Some(any || top && unset & 1 != 0);
        }
        if self.eat(b'(') {
            let mut n = 0;
            let mut ok = any || levels > 0;
            self.peek()?;
            if !self.eat(b')') {
                loop {
                    n += 1;
                    ok &= self.value(
                        Slot(k, levels.saturating_sub(1), 0, limit, slot.4, tags),
                        false,
                        depth + 1,
                        check,
                    )?;
                    self.peek()?;
                    if self.eat(b')') {
                        break;
                    }
                    self.eat(b',').then_some(())?;
                }
            }
            return Some(ok && (!limit || levels != 1 || n <= 3));
        }
        let valid = match c {
            b'#' => {
                self.0 = &self.0[1..];
                let id = std::str::from_utf8(self.take(u8::is_ascii_digit))
                    .ok()?
                    .parse()
                    .ok()?;
                any || matches!(k, Ref | BareEnum | BareMeasure) && check(id)
            }
            b'\'' => {
                self.0 = &self.0[p21::string_end(self.0, 0)?..];
                matches!(k, Text | TextSelect)
            }
            b'*' => {
                self.0 = &self.0[1..];
                return Some(any || top && unset & 2 != 0);
            }
            b'.' => {
                self.0 = &self.0[1..];
                let s = self.word()?;
                self.eat(b'.').then_some(())?;
                let choices = match k {
                    Enum(v) => v,
                    BareEnum => match tags[0].1 {
                        Enum(v) => v,
                        _ => &[],
                    },
                    _ => &[],
                };
                choices.iter().any(|v| v.eq_ignore_ascii_case(s))
            }
            b'+' | b'-' | b'0'..=b'9' => self.number(k, top)?,
            _ => {
                let name = self.word()?;
                self.peek()?;
                self.eat(b'(').then_some(())?;
                let inner = match k {
                    Measure => Some(Measure),
                    TextSelect => Some(Text),
                    _ => tags
                        .iter()
                        .find(|t| t.0.eq_ignore_ascii_case(name))
                        .map(|t| t.1),
                };
                let mut arg = EXTRA;
                arg.0 = inner.unwrap_or(Any);
                arg.1 = u8::from(matches!(inner, Some(Ref)));
                let ok = self.value(arg, false, depth + 1, check)?;
                self.peek()?;
                self.eat(b')').then_some(())?;
                inner.is_some() && ok
            }
        };
        Some(levels == 0 && (any || valid))
    }

    fn record(
        &mut self,
        parts: &[u16],
        mut check: impl FnMut(u16, usize, u64) -> bool,
    ) -> Option<bool> {
        self.peek()?;
        let complex = self.eat(b'(');
        let mut ok = true;
        for &part in parts {
            self.peek()?;
            let name = self.word()?;
            let entity = ENTITIES.get(part as usize);
            ok &= entity.is_some_and(|e| e.0.eq_ignore_ascii_case(name));
            let slots = entity.map_or(&[][..], |e| e.1);
            self.peek()?;
            self.eat(b'(').then_some(())?;
            let mut i = 0;
            self.peek()?;
            if !self.eat(b')') {
                loop {
                    let slot = slots.get(i).copied().unwrap_or(EXTRA);
                    ok &= self.value(slot, true, 0, &mut |id| check(part, i, id))?;
                    i += 1;
                    self.peek()?;
                    if self.eat(b')') {
                        break;
                    }
                    self.eat(b',').then_some(())?;
                }
            }
            ok &= i >= slots.len();
        }
        self.peek()?;
        if complex {
            self.eat(b')').then_some(())?;
        }
        self.peek()?;
        self.eat(b';').then_some(ok)
    }
}

#[cfg(test)]
#[path = "../../../tests/manifest_wire/differential.rs"]
mod differential;
