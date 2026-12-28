//! The wire contract of the locked reader, including its normalization before
//! resolution. Unknown syntax is handed back to the parser for diagnostics.
use super::*;
use crate::step::leniency;
#[path = "reader_table.rs"]
mod table;
use Value::*;
use table::*;

#[derive(Clone, Copy)]
enum Value {
    Any,
    Ignored,
    OptionalDerived,
    TypedRef(&'static [u16]),
    Text,
    Real,
    Int,
    Measure,
    Number,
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

#[derive(Clone, Copy)]
struct Reference {
    part: u16,
    i: usize,
    leaf: &'static [u16],
}

impl Reference {
    fn normalized(self) -> bool {
        ENTITIES
            .get(self.part as usize)
            .and_then(|e| e.1.get(self.i))
            .is_some_and(|s| matches!(s.0, Ignored | OptionalDerived))
    }
}

fn admits(owner: &[u16], Reference { part, i, leaf }: Reference, target: &[u16]) -> bool {
    let Some(entity) = ENTITIES.get(part as usize) else {
        return false;
    };
    // Bool and extra arguments have no ref_slots constraint. Their targets
    // must still survive the reader's drop pass, even inside lists or tags.
    let slot = entity.1.get(i).unwrap_or(&EXTRA);
    if target.contains(&u16::MAX) {
        return false;
    }
    if matches!(slot.0, Any | Ignored | OptionalDerived) {
        return true;
    }
    let fits = |set: &[u16]| target.iter().any(|t| set.binary_search(t).is_ok());
    fits(slot.4)
        && (leaf.is_empty() || fits(leaf))
        && (part < BASE
            || NARROW
                .iter()
                .all(|&(p, j, by, set)| p != part || j != i || !owner.contains(&by) || fits(set)))
}

// Consult EXPRESS only when a REAL list actually contains an integer.
static REAL_LISTS: std::sync::LazyLock<Vec<Vec<Option<usize>>>> = std::sync::LazyLock::new(|| {
    ENTITIES
        .iter()
        .enumerate()
        .map(|(n, e)| leniency::real_lists(e.0, n >= BASE as usize))
        .collect()
});

struct Lex<'a> {
    bytes: &'a [u8],
    promoted: bool,
    unusual_bool: bool,
    empty_list: bool,
    ratios_left: u8,
    nonzero: bool,
    extreme: bool,
}
impl<'a> Lex<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            promoted: false,
            unusual_bool: false,
            empty_list: false,
            ratios_left: 0,
            nonzero: false,
            extreme: false,
        }
    }
    fn peek(&mut self) -> Option<u8> {
        let first = *self.bytes.first()?;
        if first > b' ' && first != b'/' {
            return Some(first);
        }
        self.bytes = &self.bytes[p21::skip_blank(self.bytes, 0)?..];
        self.bytes.first().copied()
    }
    fn eat(&mut self, c: u8) -> bool {
        if self.bytes.first() != Some(&c) {
            return false;
        }
        self.bytes = &self.bytes[1..];
        true
    }
    fn take(&mut self, f: impl Fn(&u8) -> bool) -> &'a [u8] {
        let n = self.bytes.iter().take_while(|b| f(b)).count();
        let (v, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        v
    }
    fn word(&mut self) -> Option<&'a str> {
        if self.bytes.first()?.is_ascii_digit() {
            return None;
        }
        let w = self.take(|c| c.is_ascii_alphanumeric() || *c == b'_');
        w.first()?;
        std::str::from_utf8(w).ok()
    }
    fn keyword(&mut self) -> Option<&'a str> {
        let w = self.word()?;
        (!["DATA", "HEADER", "ENDSEC"]
            .iter()
            .any(|s| w.eq_ignore_ascii_case(s)))
        .then_some(w)
    }
    fn number(&mut self, kind: Value, top: bool) -> Option<bool> {
        let start = self.bytes;
        if !self.eat(b'-') {
            self.eat(b'+');
        }
        let whole = self.take(u8::is_ascii_digit);
        whole.first()?;
        if !self.eat(b'.') {
            if self.ratios_left > 0 {
                self.ratios_left -= 1;
                self.nonzero |= whole.iter().any(|&c| c != b'0');
            }
            let promote = !top && matches!(kind, Real);
            self.promoted |= promote;
            // Every integer with at most 15 digits fits exactly in binary64.
            if whole.len() >= 19 || promote && whole.len() >= 16 {
                let n = std::str::from_utf8(&start[..start.len() - self.bytes.len()])
                    .ok()?
                    .parse::<i64>()
                    .ok()?;
                if promote && !leniency::exact_real(n) {
                    return Some(false);
                }
            }
            return Some(
                matches!(kind, Int | Measure | Number | BareMeasure | Any) || matches!(kind, Real),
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
        if self.ratios_left > 0 {
            self.ratios_left -= 1;
            // A nonzero component in these conservative bounds has a
            // representable square. Leave extremes to Reader::frame3.
            self.extreme |= whole.len() + frac.len() > 50 || !(-100..=100).contains(&exp);
            self.nonzero |= whole.iter().chain(frac).any(|&c| c != b'0');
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
            matches!(kind, Real | Measure | Number | BareMeasure | Any)
                || top && matches!(kind, Int) && integral(),
        )
    }

    fn value(
        &mut self,
        slot: Slot,
        top: bool,
        depth: u8,
        check: &mut impl FnMut(u64, &'static [u16]) -> bool,
    ) -> Option<bool> {
        if usize::from(depth) >= step_io::parser::MAX_NESTING_DEPTH {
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
                    // Numeric arrays dominate tessellations. Consume their
                    // leaves directly, retaining the normal path for other tokens.
                    ok &= if levels == 1
                        && usize::from(depth) + 1 < step_io::parser::MAX_NESTING_DEPTH
                        && matches!(k, Int | Real)
                        && matches!(self.peek()?, b'+' | b'-' | b'0'..=b'9')
                    {
                        self.number(k, false)?
                    } else {
                        self.value(
                            Slot(k, levels.saturating_sub(1), 0, limit, slot.4, tags),
                            false,
                            depth + 1,
                            check,
                        )?
                    };
                    self.peek()?;
                    if self.eat(b')') {
                        break;
                    }
                    self.eat(b',').then_some(())?;
                }
            }
            self.empty_list |= top && n == 0 && levels > 0;
            return Some(ok && (!limit || levels != 1 || n <= 3));
        }
        let valid = match c {
            b'#' => {
                let (id, n) = streaming::reference_id(&self.bytes[1..])?;
                self.bytes = &self.bytes[n + 1..];
                let leaf = if let TypedRef(set) = k { set } else { &[][..] };
                return Some(
                    levels == 0
                        && matches!(k, Any | Ref | BareEnum | BareMeasure | TypedRef(_))
                        && check(id, leaf),
                );
            }
            b'\'' => {
                self.bytes = &self.bytes[p21::string_end(self.bytes, 0)?..];
                matches!(k, Text | TextSelect)
            }
            b'*' => {
                self.bytes = &self.bytes[1..];
                return Some(any || top && unset & 2 != 0);
            }
            b'.' => {
                self.bytes = &self.bytes[1..];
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
                choices.contains(&s)
            }
            b'+' | b'-' | b'0'..=b'9' => self.number(k, top)?,
            _ => {
                let name = self.keyword()?;
                self.peek()?;
                self.eat(b'(').then_some(())?;
                let inner = match k {
                    Measure => Some(Number),
                    TextSelect => Some(Text),
                    _ => tags.iter().find(|t| t.0 == name).map(|t| t.1),
                };
                let mut arg = EXTRA;
                arg.0 = match inner {
                    Some(Measure) => Number,
                    other => other.unwrap_or(Any),
                };
                arg.1 = u8::from(matches!(inner, Some(TypedRef(_))));
                let ok = self.value(arg, false, depth + 1, check)?;
                self.peek()?;
                self.eat(b')').then_some(())?;
                return Some(levels == 0 && (any || inner.is_some()) && ok);
            }
        };
        Some(levels == 0 && (any || valid))
    }

    fn record<const REPAIR: bool>(
        &mut self,
        parts: &[u16],
        mut check: impl FnMut(Reference, u64) -> bool,
    ) -> Option<bool> {
        self.peek()?;
        let complex = self.eat(b'(');
        let mut ok = true;
        for &part in parts {
            self.peek()?;
            let entity = ENTITIES.get(part as usize);
            // The index already identified the keyword. Match its complete
            // spelling and '(' together on the ordinary path.
            if let Some(args) = entity
                .and_then(|e| self.bytes.strip_prefix(e.0.as_bytes()))
                .and_then(|rest| rest.strip_prefix(b"("))
            {
                self.bytes = args;
            } else {
                let name = self.keyword()?;
                ok &= entity.is_some_and(|e| e.0.eq_ignore_ascii_case(name));
                self.peek()?;
                self.eat(b'(').then_some(())?;
            }
            let slots = entity.map_or(&[][..], |e| e.1);
            let direction = REPAIR && entity.is_some_and(|e| e.0 == "DIRECTION");
            let mut i = 0;
            let mut repair_arity = None;
            self.peek()?;
            if !self.eat(b')') {
                loop {
                    let slot = slots.get(i).copied().unwrap_or(EXTRA);
                    // Reader::raw_direction uses only the first three components.
                    self.ratios_left = if direction && i == 1 { 3 } else { 0 };
                    // step-io accepts any value for BOOLEAN. FileIds also
                    // compares the written sense of edges and faces to the model.
                    if REPAIR && i < slots.len() && matches!(slot.0, Any) {
                        self.peek()?;
                        self.unusual_bool |= !matches!(self.bytes.get(..3), Some(b".T." | b".F."));
                    }
                    // step-io overwrites derived values, but the whole reader
                    // checks complex references against the original EXPRESS slot.
                    let ignored = matches!(slot.0, Ignored | OptionalDerived);
                    let value = if ignored { EXTRA } else { slot };
                    ok &= self.value(value, true, 0, &mut |id, leaf| {
                        (!REPAIR && ignored) || check(Reference { part, i, leaf }, id)
                    })?;
                    if std::mem::take(&mut self.promoted) {
                        if REPAIR {
                            let depths = &REAL_LISTS[part as usize];
                            ok &= depths.get(i) == Some(&Some(slot.1 as usize));
                            repair_arity = Some(depths.len());
                        } else {
                            ok = false;
                        }
                    }
                    i += 1;
                    self.peek()?;
                    if self.eat(b')') {
                        break;
                    }
                    self.eat(b',').then_some(())?;
                }
            }
            ok &= repair_arity.is_none_or(|arity| i == arity);
            ok &= i >= slots.len() || matches!(slots[i].0, OptionalDerived);
        }
        self.peek()?;
        if complex {
            self.eat(b')').then_some(())?;
        }
        self.peek()?;
        self.eat(b';').then_some(ok)
    }
}

// Type codes share the extent index's slots. Keep only one bounded batch of
// wire text and references crossing a forward batch boundary.
#[derive(Default)]
pub(super) struct Checks {
    closed: Vec<(u32, u64)>,
    batch_closed: usize,
    splines: HashMap<u64, (std::ops::Range<usize>, Option<bool>)>,
    wrappers: HashMap<u64, u64>,
    codes: Vec<u16>,
    complex: HashMap<u32, Vec<u16>>,
    bytes: Vec<u8>,
    rows: Vec<(u32, u32, usize)>,
    pending: Vec<(u32, u64, Reference)>,
    findings: Findings,
}

// An unimplemented extension (and a reference to one) needs a dependency
// check if it touches a shape, but does not prove the file is malformed.
#[derive(Default)]
pub(super) struct Findings {
    weak_directions: HashSet<u32>,
    pub unresolved: HashMap<u32, &'static str>,
    pub verify_build: bool,
    pub deep_curves: HashSet<u32>,
    pub suspect: Vec<u32>,
    pub defect: Option<(u32, String)>,
}

// A simple spline with Cartesian poles and valid knots converts without
// consulting the vertex. Bound expansion even on hostile multiplicities.
fn spline_resolves(index: &Index, id: u64, bytes: &[u8]) -> Option<bool> {
    use Attribute::*;
    let entity = record(bytes, id).ok()?;
    let a = attributes(&entity);
    let (Integer(d), List(poles), List(mults), List(values)) =
        (a.get(1)?, a.get(2)?, a.get(6)?, a.get(7)?)
    else {
        return None;
    };
    let degree = usize::try_from(*d).ok()?;
    let n = poles.len();
    (degree > 0 && degree < n).then_some(())?;
    for p in poles {
        let s = index.lookup(reference(Some(p))?)?;
        (index.kind(s) == Kind::Point).then_some(())?;
    }
    let mut knots = Vec::new();
    for (mult, value) in mults.iter().zip(values) {
        let (Integer(m), Real(k)) = (mult, value) else {
            return None;
        };
        let end = knots.len().checked_add(usize::try_from(*m).ok()?)?;
        if end > n + degree + 1 {
            return None;
        }
        knots.resize(end, *k);
    }
    // Where a knot breaks the curve its poles decide, and those aren't read here.
    Some(
        crate::nurbs::well_formed(degree, n, n, &knots)
            && crate::nurbs::gaps(degree, n, &knots).next().is_none(),
    )
}

impl Checks {
    fn types(&self, slot: u32) -> &[u16] {
        let ty = &self.codes[slot as usize];
        if *ty < BASE || *ty == u16::MAX {
            std::slice::from_ref(ty)
        } else {
            &self.complex[&slot]
        }
    }

    // The whole reader additionally checks AP242 redeclarations on complex
    // targets. Cache by type sequence, never by record or parameter text.
    fn validator(&self) -> impl FnMut(u32, u32, Reference) -> bool + '_ {
        let mut cache = HashMap::new();
        move |from, to, reference: Reference| {
            let Reference { part: p, i, .. } = reference;
            let (owner, target) = (self.types(from), self.types(to));
            if target[0] == u16::MAX && reference.normalized() {
                return true;
            }
            if !admits(owner, reference, target) {
                return false;
            }
            if target[0] < BASE || i >= ENTITIES[p as usize].1.len() {
                return true;
            }
            if target.contains(&u16::MAX) || owner.contains(&u16::MAX) {
                return false;
            }
            *cache.entry((owner, p, i, target)).or_insert_with(|| {
                let name = |&n: &u16| ENTITIES[n as usize].0;
                crate::express::complex_slot_fits(
                    (p >= BASE).then(|| owner.iter().map(name).collect()),
                    name(&p),
                    i,
                    target.iter().map(name).map(str::to_owned).collect(),
                )
            })
        }
    }

    pub(super) fn push(
        &mut self,
        index: &Index,
        slot: u32,
        i: streaming::Instance<'_>,
        b: &[u8],
    ) -> Result<(), StepError> {
        let complex = i.types.bytes.first() == Some(&b'(');
        let mut names = i.types.iter().map(|n| {
            let ty = code(complex, n);
            if ty == u16::MAX && n.bytes().any(|c| c.is_ascii_lowercase()) {
                code(complex, &n.to_ascii_uppercase())
            } else {
                ty
            }
        });
        self.codes.resize(index.len(), u16::MAX);
        let first = names.next().ok_or_else(dangling)?;
        // Complex instances use the side table even for an unknown first part.
        self.codes[slot as usize] = if complex { BASE } else { first };
        if complex {
            self.complex
                .insert(slot, std::iter::once(first).chain(names).collect());
        } else if let Some(entity) = ENTITIES.get(first as usize) {
            match (entity.0, i.references) {
                ("EDGE_CURVE", &[start, end, curve, ..]) if start == end => {
                    self.closed.push((slot, curve));
                }
                ("B_SPLINE_CURVE_WITH_KNOTS", _) => {
                    let start = self.bytes.len();
                    self.splines.insert(i.id, (start..start + b.len(), None));
                }
                ("EDGE_LOOP", refs) if refs.len() > limits::LOOP_EDGES => {
                    self.findings.verify_build = true;
                    self.findings.suspect.push(slot);
                }
                (
                    "SURFACE_CURVE" | "SEAM_CURVE" | "BOUNDED_SURFACE_CURVE" | "INTERSECTION_CURVE",
                    &[curve, ..],
                ) => {
                    self.wrappers.insert(i.id, curve);
                }
                _ => {}
            }
        }
        self.rows.push((
            slot,
            (b.len() - i.types.bytes.len()) as u32,
            self.bytes.len(),
        ));
        self.bytes.extend_from_slice(b);
        if self.bytes.len() >= 2 * 1024 * 1024 {
            self.flush(index)?;
        }
        Ok(())
    }

    fn flush(&mut self, index: &Index) -> Result<(), StepError> {
        use std::thread;
        if self.rows.is_empty() {
            return Ok(());
        }
        let threads = std::env::var("HAECCEITY_THREADS")
            .ok()
            .and_then(|x| x.parse::<std::num::NonZeroUsize>().ok())
            .or_else(|| thread::available_parallelism().ok())
            .map_or(1, |x| x.get());
        let run = |rows: &[(u32, u32, usize)]| {
            let mut validate = self.validator();
            let mut pending = Vec::new();
            let mut found = Findings::default();
            for &(from, offset, start) in rows {
                let r = index.range(from);
                let bytes = &self.bytes[start..start + (r[1] - r[0]) as usize];
                let owner = self.types(from);
                let mut lex = Lex::new(&bytes[offset as usize..]);
                let valid = lex.record::<true>(owner, |reference, id| {
                    // Classify failed and forward references together once all
                    // target types are known. Check value kinds independently.
                    if !index
                        .lookup(id)
                        .is_some_and(|to| index.present(to) && validate(from, to, reference))
                    {
                        pending.push((from, id, reference));
                    }
                    true
                });
                if valid.is_none() {
                    // Recover the parser's diagnostic, including in unowned records.
                    let digits = Lex::new(&bytes[1..]).take(u8::is_ascii_digit);
                    let id = std::str::from_utf8(digits)
                        .ok()
                        .and_then(|s| s.parse().ok());
                    record(bytes, id.ok_or_else(dangling)?)?;
                }
                // An extension can point into a shape without the shape
                // depending on it. Check references *to* unsupported types in
                // finish; their outgoing edges alone do not imply shape loss.
                let complex = owner[0] >= BASE;
                let verify = match index.kind(from) {
                    Kind::Direction if !lex.nonzero || lex.extreme => {
                        found.weak_directions.insert(from);
                        false
                    }
                    Kind::Topology | Kind::Edge => {
                        complex || lex.unusual_bool || lex.empty_list || valid.is_none()
                    }
                    Kind::Frame => complex,
                    Kind::Shell => lex.empty_list,
                    Kind::Geometry => {
                        matches!(
                            ENTITIES.get(owner[0] as usize).map(|e| e.0),
                            Some("FACE" | "EDGE" | "LOOP" | "POLY_LOOP" | "POINT" | "VERTEX")
                        ) || complex
                            && (owner.contains(&code(true, "VERTEX_POINT"))
                                || owner.contains(&code(true, "FACE"))
                                || owner.contains(&code(true, "AXIS1_PLACEMENT")))
                    }
                    _ => false,
                };
                if valid == Some(true) && !verify || owner.contains(&u16::MAX) {
                    continue;
                }
                found.verify_build |= verify;
                found.suspect.push(from);
                if valid == Some(false) {
                    let name = ENTITIES[owner[0] as usize].0;
                    found
                        .defect
                        .get_or_insert_with(|| (from, format!("{name} has invalid attributes")));
                }
            }
            Ok::<_, StepError>((pending, found))
        };
        let results = thread::scope(|scope| {
            let mut chunks = self
                .rows
                .chunks(self.rows.len().div_ceil(threads).max(1024));
            let first = chunks.next().ok_or_else(dangling)?;
            let jobs: Vec<_> = chunks
                .map(|chunk| scope.spawn(move || run(chunk)))
                .collect();
            std::iter::once(run(first))
                .chain(
                    jobs.into_iter()
                        .map(|j| j.join().unwrap_or_else(|e| std::panic::resume_unwind(e))),
                )
                .collect::<Result<Vec<_>, _>>()
        })?;
        for (pending, found) in results {
            self.findings.weak_directions.extend(found.weak_directions);
            self.findings.verify_build |= found.verify_build;
            self.pending.extend(pending);
            self.findings.suspect.extend(found.suspect);
            self.findings.defect = self.findings.defect.take().or(found.defect);
        }
        // Only parse splines actually used by closed edges in this batch.
        // Cross-batch cases still go through the component check.
        if !self.splines.is_empty() {
            self.closed
                .extract_if(self.batch_closed.., |&mut (_, mut id)| {
                    // The edge may name a surface/seam wrapper. Check its 3D
                    // basis once, even when multiple edges share that spline.
                    for _ in 0..limits::CURVE_WRAPPERS {
                        let Some(&basis) = self.wrappers.get(&id) else {
                            break;
                        };
                        id = basis;
                    }
                    self.splines.get_mut(&id).is_some_and(|(range, resolved)| {
                        *resolved.get_or_insert_with(|| {
                            spline_resolves(index, id, &self.bytes[range.clone()]) == Some(true)
                        })
                    })
                })
                .for_each(drop);
        }
        self.splines.clear();
        self.batch_closed = self.closed.len();
        self.rows.clear();
        self.bytes.clear();
        Ok(())
    }

    pub(super) fn finish(mut self, index: &Index) -> Result<Findings, StepError> {
        self.flush(index)?;
        let mut found = std::mem::take(&mut self.findings);
        let mut validate = self.validator();
        for &(from, id, reference) in &self.pending {
            let Reference { part, i, .. } = reference;
            let to = index.lookup(id).filter(|&s| index.present(s));
            if to.is_none() && reference.normalized() {
                continue;
            }
            if to.is_some_and(|s| validate(from, s, reference)) {
                continue;
            }
            if self.types(from).contains(&u16::MAX) {
                continue;
            }
            found.suspect.push(from);
            if found.defect.is_some() {
                continue;
            }
            let name = ENTITIES[part as usize].0;
            let target = match to.map(|s| self.types(s)) {
                Some(types) if types.contains(&u16::MAX) => continue,
                Some(types) => types
                    .iter()
                    .map(|t| ENTITIES[*t as usize].0)
                    .collect::<Vec<_>>()
                    .join("+"),
                None => "missing entity".into(),
            };
            let pos = i + 1;
            let detail = format!("{name} attribute {pos} references incompatible #{id} ({target})");
            found.defect = Some((from, detail));
        }
        // Even unused chains are subject to the reader's depth limit.
        // A dropped wrapper breaks a chain, so let the model decide at the bound.
        for (&start, &inner) in &self.wrappers {
            if std::iter::successors(Some(inner), |id| self.wrappers.get(id).copied())
                .nth(limits::CURVE_WRAPPERS)
                .is_some()
                && let Some(slot) = index.lookup(start)
            {
                found.deep_curves.insert(index.root_read(slot));
            }
        }
        // step-io's scene resolves only one ORIENTED_EDGE layer.
        let oriented = code(false, "ORIENTED_EDGE");
        for &(from, to) in &index.boundary {
            if self.codes[from as usize] == oriented && self.codes[to as usize] == oriented {
                found.suspect.push(from);
                found.verify_build = true;
            }
        }
        for &(edge, curve) in &self.closed {
            match self.closed_curve(index, curve, &found.weak_directions) {
                Some(Closed::Resolved) => {}
                Some(Closed::Unresolved(name)) => {
                    found.unresolved.insert(edge, name);
                }
                None => {
                    found.suspect.push(edge);
                    found.verify_build = true;
                }
            }
        }
        Ok(found)
    }

    // Only the ordinary analytic cases can bypass Reader::edge. The frame
    // and its dependencies already have links in the sorted boundary index.
    fn closed_curve(&self, index: &Index, mut curve: u64, weak: &HashSet<u32>) -> Option<Closed> {
        let name = |s: u32| ENTITIES.get(self.codes[s as usize] as usize).map(|e| e.0);
        let links = |s| super::scan::outgoing(&index.boundary, s);
        let mut reported = None;
        for depth in 0..=limits::CURVE_WRAPPERS {
            let slot = index.lookup(curve)?;
            let kind = match name(slot)? {
                wrapper @ ("SURFACE_CURVE" | "SEAM_CURVE") => {
                    // Reader::edge names the curve one level below the wrapper.
                    if depth == 1 {
                        reported = Some(if wrapper == "SURFACE_CURVE" {
                            "SurfaceCurve"
                        } else {
                            "SeamCurve"
                        });
                    }
                    curve = *self.wrappers.get(&curve)?;
                    continue;
                }
                "HYPERBOLA" => "Hyperbola",
                "PARABOLA" => "Parabola",
                "PCURVE" => "Pcurve",
                "B_SPLINE_CURVE" => "BSplineCurve",
                "RATIONAL_B_SPLINE_CURVE" => "RationalBSplineCurve",
                "CIRCLE" | "ELLIPSE" => {
                    let &[(_, frame)] = links(slot) else {
                        return None;
                    };
                    if name(frame)? != "AXIS2_PLACEMENT_3D" {
                        return None;
                    }
                    let mut origin = false;
                    for &(_, dep) in links(frame) {
                        match name(dep)? {
                            "CARTESIAN_POINT" => origin = true,
                            "DIRECTION" if !weak.contains(&dep) => {}
                            _ => return None,
                        }
                    }
                    return origin.then_some(Closed::Resolved);
                }
                _ => return None,
            };
            return Some(Closed::Unresolved(reported.unwrap_or(kind)));
        }
        None
    }
}

enum Closed {
    Resolved,
    Unresolved(&'static str),
}

#[cfg(test)]
pub(super) fn ordinary_coordinates(bytes: &[u8]) -> bool {
    bytes.splitn(2, |&c| c == b'=').nth(1).and_then(|b| {
        let b = b.trim_ascii_start();
        let ty = code(false, Lex::new(b).word()?);
        Lex::new(b).record::<true>(&[ty], |_, _| false)
    }) == Some(true)
}

#[cfg(test)]
#[path = "../../../tests/manifest_wire/differential.rs"]
mod differential;
