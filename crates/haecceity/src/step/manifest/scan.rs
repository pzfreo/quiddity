use super::*;
use std::collections::VecDeque;
const NONE: u32 = 0;
const COMMON: u32 = 1;
const MULTI: u32 = 1 << 31;

// Private entities use an inline product tag. Only genuinely shared ownership uses the
// pooled links and membership table, so adding thousands of products to a standard frame
// neither allocates a Vec per entity nor materializes quadratic prefix sets.
struct Group {
    head: u32,
    len: u32,
    sealed: bool,
}
struct Member {
    product: u32,
    next: u32,
}
#[derive(Default)]
struct Owners {
    labels: Vec<u32>,
    groups: Vec<Group>,
    links: Vec<Member>,
    membership: HashSet<(u32, u32)>,
}
impl Owners {
    fn new(n: usize) -> Self {
        Self {
            labels: vec![0; n],
            ..Self::default()
        }
    }
    fn product(p: usize) -> u32 {
        p as u32 + 2
    }
    fn each(&self, tag: u32, mut f: impl FnMut(usize)) {
        if tag & MULTI == 0 {
            if tag >= 2 {
                f((tag - 2) as usize);
            }
            return;
        }
        let mut link = self.groups[(tag & !MULTI) as usize].head;
        while link != u32::MAX {
            let m = &self.links[link as usize];
            f(m.product as usize);
            link = m.next;
        }
    }
    fn members(&self, tag: u32) -> Vec<usize> {
        let mut out = Vec::new();
        self.each(tag, |p| out.push(p));
        out.sort_unstable();
        out
    }
    fn insert(&mut self, group: u32, p: u32) {
        if self.membership.insert((group, p)) {
            let g = &mut self.groups[group as usize];
            let link = self.links.len() as u32;
            self.links.push(Member {
                product: p,
                next: g.head,
            });
            g.head = link;
            g.len += 1;
        }
    }
    fn new_group(&mut self, tag: u32) -> u32 {
        let g = self.groups.len() as u32;
        self.groups.push(Group {
            head: u32::MAX,
            len: 0,
            sealed: false,
        });
        if tag & MULTI == 0 {
            if tag >= 2 {
                self.insert(g, tag - 2);
            }
        } else {
            let mut link = self.groups[(tag & !MULTI) as usize].head;
            while link != u32::MAX {
                let m = &self.links[link as usize];
                let (p, next) = (m.product, m.next);
                self.insert(g, p);
                link = next;
            }
        }
        g
    }
    fn combine(&mut self, a: u32, b: u32) -> u32 {
        if a == COMMON || b == COMMON {
            return COMMON;
        }
        if a == b || b == NONE {
            return a;
        }
        if a == NONE {
            return if b & MULTI == 0 {
                b
            } else {
                MULTI | self.new_group(b)
            };
        }
        let mut target = if a & MULTI == 0 {
            None
        } else {
            Some(a & !MULTI)
        };
        let mut link = if b & MULTI != 0 {
            self.groups[(b & !MULTI) as usize].head
        } else {
            u32::MAX
        };
        let mut single = (b & MULTI == 0).then_some(b - 2);
        loop {
            let p = if let Some(p) = single.take() {
                p
            } else if link != u32::MAX {
                let m = &self.links[link as usize];
                link = m.next;
                m.product
            } else {
                break;
            };
            if target.is_some_and(|g| self.membership.contains(&(g, p)))
                || (target.is_none() && a - 2 == p)
            {
                continue;
            }
            let g = match target {
                Some(g) if !self.groups[g as usize].sealed => g,
                _ => self.new_group(a),
            };
            target = Some(g);
            self.insert(g, p);
        }
        target.map_or(a, |g| MULTI | g)
    }
    fn add(&mut self, slot: u32, tag: u32) -> bool {
        let old = self.labels[slot as usize];
        let len = if old & MULTI != 0 {
            self.groups[(old & !MULTI) as usize].len
        } else {
            0
        };
        let new = self.combine(old, tag);
        self.labels[slot as usize] = new;
        old != new || (new & MULTI != 0 && self.groups[(new & !MULTI) as usize].len != len)
    }
}
struct Queue {
    nodes: VecDeque<u32>,
    queued: Vec<u64>,
}
impl Queue {
    fn new(n: usize) -> Self {
        Self {
            nodes: VecDeque::new(),
            queued: vec![0; n.div_ceil(64)],
        }
    }
    fn push_back(&mut self, n: u32) {
        let word = &mut self.queued[n as usize / 64];
        let mask = 1u64 << (n % 64);
        if *word & mask == 0 {
            *word |= mask;
            self.nodes.push_back(n);
        }
    }
    fn pop_front(&mut self) -> Option<u32> {
        let n = self.nodes.pop_front()?;
        self.queued[n as usize / 64] &= !(1u64 << (n % 64));
        Some(n)
    }
}
pub(super) fn outgoing(edges: &[(u32, u32)], slot: u32) -> &[(u32, u32)] {
    let a = edges.partition_point(|e| e.0 < slot);
    let b = edges.partition_point(|e| e.0 <= slot);
    &edges[a..b]
}
fn ids_of_kind(
    index: &Index,
    ids: impl IntoIterator<Item = u64>,
    accept: impl Fn(Kind) -> bool,
) -> Vec<u32> {
    ids.into_iter()
        .filter_map(|id| index.lookup(id))
        .filter(|&slot| accept(index.kind(slot)))
        .collect()
}

struct Plan {
    product: Product,
    plain_void: bool,
    sdrs: Vec<u64>,
    representations: Vec<u64>,
    /// Every representation reached from `representations` through shape-representation
    /// relationships, in ascending id order.
    visited: Vec<u64>,
    /// The product's own definition chain: its `sdrs` and the assembly-kind entities (shape
    /// definition, product definition, formation, product) they reach, in ascending id order.
    skeleton: Vec<u64>,
}
/// What `plans` found besides the products.
struct Chains {
    /// Representations whose contexts stay in `common`: those of a file's only product.
    common_reps: HashSet<u64>,
    /// Definition-chain entities whose contexts stay in `common`: those of a file's only
    /// product, which has nothing to be shared with.
    common_skeleton: HashSet<u64>,
    /// Representations of products without bodies and of the placement relationships. Their
    /// contexts are read for the placement document only.
    assembly_reps: HashSet<u64>,
}
fn plans(
    graph: &BTreeMap<u64, RawEntity>,
    index: &Index,
    check: &mut HashSet<u32>,
    verify_build: &mut bool,
) -> Result<(Vec<Plan>, Chains), StepError> {
    let mut unowned: HashSet<_> = graph
        .iter()
        .filter_map(|(&id, e)| (name(e) == "SHELL_BASED_SURFACE_MODEL").then_some(id))
        .collect();
    let mut pd_to_pds: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    let mut pds_to_sdr: HashMap<u64, Vec<(u64, u64)>> = HashMap::new();
    let dependent: HashSet<_> = graph
        .values()
        .filter(|e| name(e) == "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION")
        .filter_map(|e| reference(attributes(e).first()))
        .collect();
    let mut bridges: HashMap<u64, Vec<(u64, u64)>> = HashMap::new();
    for (&id, e) in graph {
        let a = attributes(e);
        match name(e) {
            "PRODUCT_DEFINITION_SHAPE" => {
                if let Some(pd) = reference(a.get(2)) {
                    pd_to_pds.entry(pd).or_default().push(id);
                }
            }
            "SHAPE_DEFINITION_REPRESENTATION" => {
                if let (Some(pds), Some(rep)) = (reference(a.first()), reference(a.get(1))) {
                    pds_to_sdr.entry(pds).or_default().push((id, rep));
                }
            }
            "SHAPE_REPRESENTATION_RELATIONSHIP" if !dependent.contains(&id) => {
                if let (Some(left), Some(right)) = (reference(a.get(2)), reference(a.get(3))) {
                    bridges.entry(left).or_default().push((id, right));
                    bridges.entry(right).or_default().push((id, left));
                }
            }
            _ => {}
        }
    }
    let mut result = Vec::new();
    // Representations of the assembly chain. A product with bodies keeps its own
    // representations out of this set: their contexts travel with the product unless several
    // products reach the same one. The assembly chain's own contexts are not read by
    // `read_product`, so they are not in `common` either (the writer gives every assembly
    // product its own); only the placement document needs them.
    let mut assembly_chain = HashSet::new();
    let mut product_reps = HashSet::new();
    for (pd, shapes) in pd_to_pds {
        if !graph.get(&pd).is_some_and(|e| {
            matches!(
                name(e),
                "PRODUCT_DEFINITION" | "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS"
            )
        }) {
            continue;
        }
        let represented: Vec<_> = shapes
            .into_iter()
            .filter(|s| pds_to_sdr.contains_key(s))
            .collect();
        let mut roots = Vec::new();
        let mut sdrs = Vec::new();
        for shape in &represented {
            if let Some(sdr) = pds_to_sdr.get(shape) {
                for &(id, rep) in sdr {
                    sdrs.push(id);
                    roots.push(rep);
                }
            }
        }
        let mut visited = HashSet::new();
        let mut items = Vec::new();
        let mut stack: Vec<_> = roots.iter().rev().copied().collect();
        while let Some(rep) = stack.pop() {
            if !visited.insert(rep) {
                continue;
            }
            if let Some(e) = graph.get(&rep) {
                items.extend(list(attributes(e).get(1)));
            }
            if let Some(next) = bridges.get(&rep) {
                stack.extend(next.iter().rev().map(|&(_, rep)| rep));
            }
        }
        let mut seen = HashSet::new();
        let mut solids: Vec<_> = items
            .iter()
            .copied()
            .filter(|id| {
                index
                    .lookup(*id)
                    .is_some_and(|s| matches!(index.kind(s), Kind::Solid | Kind::Voids))
            })
            .filter(|id| seen.insert(*id))
            .collect();
        let mut surfaces: Vec<_> = items
            .into_iter()
            .filter(|id| {
                index
                    .lookup(*id)
                    .is_some_and(|s| index.kind(s) == Kind::SurfaceModel)
            })
            .collect();
        surfaces.sort_unstable();
        surfaces.dedup();
        for id in &surfaces {
            unowned.remove(id);
        }
        solids.extend(surfaces);
        if solids.is_empty() {
            assembly_chain.extend(visited);
            continue;
        }
        let [shape] = represented.as_slice() else {
            return Err(failure(format!(
                "part #{pd}: not exactly one represented product definition shape"
            )));
        };
        let (faces, plain_void) = match face_list(graph, index, &solids) {
            // Let the reader diagnose the invalid shell reference before
            // treating its target as a missing topology root.
            Err(_)
                if solids.iter().any(|id| {
                    index
                        .lookup(*id)
                        .is_some_and(|s| check.contains(&index.root_read(s)))
                }) =>
            {
                (Vec::new(), false)
            }
            other => other?,
        };
        let mut visited: Vec<_> = visited.into_iter().collect();
        visited.sort_unstable();
        let mut skeleton = HashSet::new();
        let mut stack = sdrs.clone();
        while let Some(id) = stack.pop() {
            if !skeleton.insert(id) {
                continue;
            }
            if let Some(e) = graph.get(&id) {
                stack.extend(references(e).into_iter().filter(|id| {
                    index
                        .lookup(*id)
                        .is_some_and(|slot| index.kind(slot) == Kind::Assembly)
                }));
            }
        }
        let mut skeleton: Vec<_> = skeleton.into_iter().collect();
        skeleton.sort_unstable();
        product_reps.extend(visited.iter().copied());
        let p = result.len();
        result.push(Plan {
            plain_void,
            product: Product {
                id: format!("p{p}"),
                product_definition: pd,
                shape: *shape,
                name: super::super::product_name(graph, pd),
                product_id: super::super::product_id(graph, pd),
                ranges: Vec::new(),
                entities: 0,
                bytes: 0,
                sha256: None,
                refused: false,
                faces,
                edge_count: 0,
            },
            sdrs,
            representations: roots,
            visited,
            skeleton,
        });
    }
    // An SDR may be for a property rather than a product. The scene
    // distinguishes unplaced surface models from unrelated ones.
    if !unowned.is_empty() {
        *verify_build = true;
        check.extend(
            ids_of_kind(index, pds_to_sdr.keys().copied(), Kind::geometry)
                .into_iter()
                .map(|s| index.root_read(s)),
        );
    }
    check.extend(
        unowned
            .into_iter()
            .filter_map(|id| index.lookup(id))
            .map(|s| index.root_read(s)),
    );
    // A lone product has nothing to be shared with: its contexts stay in common, as for any
    // single-part file, and the assembly chain sees all its representations.
    let mut common_reps = HashSet::new();
    let mut common_skeleton = HashSet::new();
    if result.len() < 2 {
        for plan in &mut result {
            common_reps.extend(plan.visited.drain(..));
            common_skeleton.extend(plan.skeleton.drain(..));
        }
        product_reps.clear();
    }
    // CDSR relationships can use an occurrence representation which is not itself the
    // SDR of a product. Its context still belongs to the assembly chain, and must be
    // available to the unchanged placement reader. Ignore unrelated representations.
    let mut assembly_reps = Vec::new();
    for e in graph
        .values()
        .filter(|e| name(e) == "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION")
    {
        let a = attributes(e);
        let linked = reference(a.get(1))
            .and_then(|pds| graph.get(&pds))
            .and_then(|pds| reference(attributes(pds).get(2)))
            .and_then(|occurrence| graph.get(&occurrence))
            .is_some_and(|e| name(e) == "NEXT_ASSEMBLY_USAGE_OCCURRENCE");
        if linked && let Some(relation) = reference(a.first()) {
            assembly_reps.push(relation);
        }
    }
    let mut seen = HashSet::new();
    while let Some(id) = assembly_reps.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(slot) = index.lookup(id) else {
            continue;
        };
        if index.kind(slot) == Kind::Representation {
            if !product_reps.contains(&id) && !common_reps.contains(&id) {
                assembly_chain.insert(id);
            }
            if let Some(next) = bridges.get(&id) {
                assembly_reps.extend(next.iter().map(|&(_, rep)| rep));
            }
        } else if index.kind(slot) == Kind::Assembly
            && let Some(e) = graph.get(&id)
        {
            assembly_reps.extend(references(e).into_iter().filter(|id| {
                index.lookup(*id).is_some_and(|slot| {
                    matches!(index.kind(slot), Kind::Assembly | Kind::Representation)
                })
            }));
        }
    }
    Ok((
        result,
        Chains {
            common_reps,
            common_skeleton,
            assembly_reps: assembly_chain,
        },
    ))
}
fn face_list(
    graph: &BTreeMap<u64, RawEntity>,
    index: &Index,
    solids: &[u64],
) -> Result<(Vec<u64>, bool), StepError> {
    let get = |id| {
        graph
            .get(&id)
            .ok_or_else(|| failure(format!("missing topology root #{id}")))
    };
    let mut shells = Vec::new();
    let mut plain_void = false;
    for &id in solids {
        let e = get(id)?;
        let a = attributes(e);
        if name(e) == "SHELL_BASED_SURFACE_MODEL" {
            shells.extend(
                list(a.get(1))
                    .into_iter()
                    .filter(|&id| !index.faceless_shell(id)),
            );
        } else {
            if let Some(shell) = reference(a.get(1)) {
                shells.push(shell);
            }
            for void in list(a.get(2)) {
                shells.push(void);
                if name(e) == "BREP_WITH_VOIDS" && leniency::plain_shell(graph, void) {
                    plain_void = true;
                }
            }
        }
    }
    let mut faces = Vec::new();
    for shell in shells {
        let mut record = get(shell)?;
        for _ in 0..limits::SHELL_WRAPPERS {
            if name(record) != "ORIENTED_CLOSED_SHELL" {
                break;
            }
            record = get(reference(attributes(record).get(2)).ok_or_else(dangling)?)?;
        }
        if name(record) == "ORIENTED_CLOSED_SHELL" {
            return Err(unresolved_shell());
        }
        faces.extend(list(attributes(record).get(1)));
    }
    Ok((faces, plain_void))
}
struct Hashed<R> {
    inner: R,
    hash: Sha256,
    hash_end: u64,
    size: u64,
}
impl<R: Read> Read for Hashed<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(b)?;
        let hashed = self.hash_end.saturating_sub(self.size).min(n as u64);
        self.hash.update(&b[..hashed as usize]);
        self.size += n as u64;
        Ok(n)
    }
}
fn compressed<R: Read + Seek>(reader: &mut R) -> Result<bool, StepError> {
    reader.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut b = [0; 2];
    let mut n = 0;
    while n < 2 {
        let k = reader.read(&mut b[n..]).map_err(io)?;
        if k == 0 {
            break;
        }
        n += k;
    }
    reader.seek(SeekFrom::Start(0)).map_err(io)?;
    Ok(n == 2 && b == [31, 139])
}
fn decoded<'a, R: Read + 'a>(reader: &'a mut R, gzip: bool) -> Box<dyn Read + 'a> {
    if gzip {
        Box::new(flate2::read::MultiGzDecoder::new(reader))
    } else {
        Box::new(reader)
    }
}

#[cfg(test)]
use super::wire::ordinary_coordinates;

#[test]
fn quoted_coordinate_labels_stay_on_fast_path() {
    assert!(ordinary_coordinates(
        b"#41=CARTESIAN_POINT('a,b',(-20.,-13.,10.));"
    ));
    assert!(ordinary_coordinates(
        b"#42=DIRECTION( 'a'',b''c' , (0.,0.,1.) );"
    ));
    assert!(!ordinary_coordinates(
        b"#43=CARTESIAN_POINT('a,b',(0.,'x',1.));"
    ));
    assert!(!ordinary_coordinates(
        b"#44=CARTESIAN_POINT('a,b,(0.,0.,1.));"
    ));
}

// A representation need not belong to a product (e.g. an assembly frame).
// Find the geometry components that might depend on a suspect record. Within
// geometry the index already joins dependencies. Across its boundary follow
// the directed links backwards, so sharing a frame doesn't join two products.
fn suspect_shapes(
    index: &Index,
    graph: &BTreeMap<u64, RawEntity>,
    mut suspect: Vec<u32>,
) -> HashSet<u32> {
    if suspect.is_empty() {
        return HashSet::new();
    }
    let mut incoming: Vec<_> = index
        .boundary
        .iter()
        .chain(&index.presentation)
        .filter(|&&(from, to)| !index.kind(from).geometry() || !index.kind(to).geometry())
        // Representation contexts are already in the placement document.
        // A bad unit shared by every representation must not fetch every body.
        .filter(|&&(from, to)| {
            !(index.kind(from) == Kind::Representation && index.kind(to).context())
        })
        .map(|&(from, to)| (index.root_read(to), index.root_read(from)))
        .collect();
    incoming.sort_unstable();
    let mut reached = HashSet::new();
    while let Some(slot) = suspect.pop() {
        let root = index.root_read(slot);
        if reached.insert(root) {
            suspect.extend(outgoing(&incoming, root).iter().map(|e| e.1));
        }
    }
    ids_of_kind(index, graph.keys().copied(), |k| k == Kind::Representation)
        .into_iter()
        .map(|s| index.root_read(s))
        .filter(|root| reached.contains(root))
        .collect()
}

/// Products whose own geometry holds records the reader may lose, with what is needed to read
/// each of them alone.
struct Doubtful {
    gzip: bool,
    header: ByteRange,
    common: Vec<ByteRange>,
    products: Vec<Product>,
    /// How many products the file has.
    all: usize,
}
/// Why a product is refused, by its product definition: the record at fault and the reason.
type Damaged = BTreeMap<u64, (u64, String)>;

/// Two forward passes separated by one rewind. `Read + Seek` is needed only to replay the
/// original source; gzip is decoded exactly once per pass, with no backwards decoded seeks.
///
/// Where the file can't be read because the geometry of some products is damaged, those products
/// are refused and the others listed. That takes three more passes, however many are damaged.
pub fn scan<R: Read + Seek>(mut reader: R, options: &ScanOptions) -> Result<Manifest, StepError> {
    let mut doubtful = None;
    let error = match attempt(&mut reader, options, &Damaged::new(), &mut doubtful) {
        Ok(manifest) => return Ok(manifest),
        Err(e) => e,
    };
    let Some(doubtful) = doubtful else {
        return Err(error);
    };
    let damaged = read_doubtful(&mut reader, &doubtful)?;
    if damaged.len() == doubtful.all {
        // A file of one product is refused as the whole read refuses it.
        return Err(match doubtful.products.as_slice() {
            [first, _, ..] => {
                let (_, reason) = &damaged[&first.product_definition];
                StepError::Incomplete(format!(
                    "every product is damaged; the first is #{} {}: {reason}",
                    first.product_definition, first.name
                ))
            }
            _ => match (error, damaged.into_values().next()) {
                (StepError::Unsupported(why), Some((_, reason))) => StepError::Unsupported(
                    reason
                        .strip_prefix("unsupported STEP content: ")
                        .map_or(why, String::from),
                ),
                (error, _) => error,
            },
        });
    }
    if damaged.is_empty() {
        return Err(error);
    }
    // Anything still lost without the damaged products isn't theirs alone.
    attempt(&mut reader, options, &damaged, &mut None).map_err(|_| error)
}

/// Reads each doubtful product alone, from one forward pass over the source, and returns those
/// that can't be read or don't agree with the scan.
fn read_doubtful<R: Read + Seek>(reader: &mut R, d: &Doubtful) -> Result<Damaged, StepError> {
    // Group 0 is the header with the common records, then one per product.
    let mut events: Vec<(u64, bool, usize)> = Vec::new();
    let groups = std::iter::once(&d.common).chain(d.products.iter().map(|p| &p.ranges));
    for (group, ranges) in groups.enumerate() {
        for r in ranges.iter().chain((group == 0).then_some(&d.header)) {
            events.push((r[0], true, group));
            events.push((r[1], false, group));
        }
    }
    // Where one range ends and another starts, the end comes first.
    events.sort_unstable();
    let mut pieces: Vec<Vec<(u64, Vec<u8>)>> = Vec::new();
    pieces.resize_with(d.products.len() + 1, Vec::new);
    reader.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut source = decoded(reader, d.gzip);
    let mut active = HashSet::new();
    let mut buffer = vec![0; CHUNK];
    let mut at = 0;
    for (offset, starts, group) in events {
        while at < offset {
            let n = buffer.len().min((offset - at) as usize);
            source.read_exact(&mut buffer[..n]).map_err(io)?;
            for &g in &active {
                let pieces: &mut Vec<(u64, Vec<u8>)> = &mut pieces[g];
                if let Some((_, bytes)) = pieces.last_mut() {
                    bytes.extend_from_slice(&buffer[..n]);
                }
            }
            at += n as u64;
        }
        if starts {
            active.insert(group);
            pieces[group].push((offset, Vec::new()));
        } else {
            active.remove(&group);
        }
    }
    let mut damaged = Damaged::new();
    let mut pieces = pieces.into_iter();
    let common = pieces.next().unwrap_or_default();
    for (p, own) in d.products.iter().zip(pieces) {
        // In file order, as `Manifest::read_product` cuts it.
        let mut parts: Vec<_> = common.iter().chain(&own).collect();
        parts.sort_unstable_by_key(|(start, _)| *start);
        let mut bytes = Vec::new();
        for (start, piece) in parts {
            bytes.extend_from_slice(piece);
            bytes.extend_from_slice(if *start == 0 { b"\nDATA;\n" } else { b"\n" });
        }
        bytes.extend_from_slice(END);
        if let Err(reason) = read_alone(&bytes, p) {
            let entity = first_record(&reason).unwrap_or(p.product_definition);
            damaged.insert(p.product_definition, (entity, reason));
        }
    }
    Ok(damaged)
}
/// The first `#N` a reason names.
fn first_record(reason: &str) -> Option<u64> {
    reason.split('#').skip(1).find_map(|s| {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        s[..end].parse().ok()
    })
}

/// One scan. The products in `damaged` are listed as refused and their geometry is left out.
/// `doubtful` is set, whatever the result, if products' own geometry may lose records.
fn attempt<R: Read + Seek>(
    mut reader: &mut R,
    options: &ScanOptions,
    damaged: &Damaged,
    doubtful: &mut Option<Doubtful>,
) -> Result<Manifest, StepError> {
    let gzip = compressed(&mut reader)?;
    let mut index = Index::new(options)?;
    let mut graph = BTreeMap::new();
    let mut findings = wire::Findings::default();
    let mut unresolved = false;
    let mut header_end = 0;
    let mut prelude_end = None;
    let mut data = Vec::new();
    let (size, sha256, first_pass) = {
        let mut checks = wire::Checks::default();
        let mut source = Hashed {
            inner: decoded(&mut reader, gzip),
            hash: Sha256::new(),
            hash_end: u64::MAX,
            size: 0,
        };
        let result = streaming::scan_structure(&mut source, options.chunk_size, |event| {
            match event {
                streaming::Event::Instance(i, b) => {
                    let parse_error = |e: StepError| p21::P21Error::Parse(e.to_string());
                    prelude_end.get_or_insert(i.gap_start);
                    let slot = index.add(i).map_err(parse_error)?;
                    let kind = index.kind(slot);
                    let retained = kind
                        .retained()
                        .then(|| record(b, i.id))
                        .transpose()
                        .map_err(parse_error)?;
                    checks.push(&index, slot, i, b).map_err(parse_error)?;
                    if let Some(e) = retained {
                        graph.insert(i.id, e);
                    }
                }
                streaming::Event::HeaderEnd(end) => header_end = end,
                streaming::Event::Data(start, end) => {
                    prelude_end.get_or_insert(end);
                    data.push([start, end]);
                }
                streaming::Event::Header(..) => {}
            }
            Ok(())
        });
        let result = result.and_then(|_| {
            unresolved = index
                .finish()
                .map_err(|e| p21::P21Error::Parse(e.to_string()))?;
            findings = checks
                .finish(&index)
                .map_err(|e| p21::P21Error::Parse(e.to_string()))?;
            Ok(())
        });
        (source.size, digest(source.hash), result)
    };
    if let Err(e) = first_pass {
        // Get the original line, column and snippet, even for an unowned record.
        reader.seek(SeekFrom::Start(0)).map_err(io)?;
        step_io::parser::stream(decoded(&mut reader, gzip))
            .and_then(|mut s| s.try_for_each(|r| r.map(drop)))
            .map_err(|e| StepError::Parse(e.to_string()))?;
        return Err(StepError::Parse(e.to_string()));
    }
    if unresolved {
        for record in graph.values() {
            check_assembly_links(record, |id| index.lookup(id).is_some())?;
        }
    }
    let mut check = suspect_shapes(&index, &graph, findings.suspect);
    check.extend(findings.deep_curves);
    let (mut plans, chains) = plans(&graph, &index, &mut check, &mut findings.verify_build)?;
    for plan in &mut plans {
        if damaged.contains_key(&plan.product.product_definition) {
            plan.product.refused = true;
            plan.product.faces.clear();
            plan.plain_void = false;
        }
    }
    // Without placed shapes the scene falls back to standalone solids. Let
    // part_definitions distinguish an orphan body from genuinely empty data.
    if plans.is_empty() {
        check.extend(
            ids_of_kind(&index, graph.keys().copied(), |k| {
                matches!(k, Kind::Solid | Kind::Voids)
            })
            .into_iter()
            .map(|s| index.root_read(s)),
        );
    }
    if plans.len() >= (MULTI - 2) as usize {
        return Err(StepError::Limit(
            "manifest has too many distinct products".into(),
        ));
    }
    let mut owners = Owners::new(index.len());
    // Common is a forward closure of the contexts reached by a lone product's definition
    // chain and representations, or reached from several products' definition chains or shape
    // representations. A context (and its units) reached by one product alone is that
    // product's, as per-pcurve contexts are: it follows the product through the ordinary
    // ownership pass below. One reached only by assembly entities and relationships is read
    // for the placement document alone (`own_contexts`, below) and stays unowned, as those
    // entities do. Neither grows `common` with the number of products.
    let mut queue = Queue::new(index.len());
    let mut own_contexts = HashSet::new();
    let skeletons: HashSet<u64> = plans
        .iter()
        .flat_map(|p| p.skeleton.iter().copied())
        .collect();
    for (&id, e) in &graph {
        let lone = chains.common_reps.contains(&id) || chains.common_skeleton.contains(&id);
        let assembly = chains.assembly_reps.contains(&id)
            || (!skeletons.contains(&id)
                && index
                    .lookup(id)
                    .is_some_and(|slot| index.kind(slot) == Kind::Assembly));
        if !lone && !assembly && !name(e).ends_with("SHAPE_REPRESENTATION") {
            continue;
        }
        for slot in ids_of_kind(&index, references(e), Kind::context) {
            if lone {
                if owners.add(slot, COMMON) {
                    queue.push_back(slot);
                }
            } else {
                own_contexts.insert(slot);
            }
        }
    }
    let mut reached: HashMap<u32, usize> = HashMap::new();
    for (p, plan) in plans.iter().enumerate() {
        let mut stack: Vec<_> = plan
            .visited
            .iter()
            .chain(&plan.skeleton)
            .filter_map(|id| graph.get(id))
            .flat_map(|e| ids_of_kind(&index, references(e), Kind::context))
            .collect();
        while let Some(slot) = stack.pop() {
            match reached.get(&slot) {
                None => {
                    reached.insert(slot, p);
                    stack.extend(
                        outgoing(&index.boundary, slot)
                            .iter()
                            .map(|e| e.1)
                            .filter(|&t| index.kind(t).context()),
                    );
                }
                // Reached by another product too; its closure follows it into common below.
                Some(&first) if first != p => {
                    if owners.add(slot, COMMON) {
                        queue.push_back(slot);
                    }
                }
                Some(_) => {}
            }
        }
    }
    own_contexts.extend(reached.into_keys());
    while let Some(slot) = queue.pop_front() {
        for &(_, target) in outgoing(&index.boundary, slot) {
            if index.kind(target).context() && owners.add(target, COMMON) {
                queue.push_back(target);
            }
        }
    }
    // Protocol declarations point to the application context, rather than vice versa.
    for &(from, to) in &index.boundary {
        if index.kind(from) == Kind::Protocol && owners.labels[to as usize] == COMMON {
            owners.add(from, COMMON);
        }
    }
    let mut roots: HashMap<u32, u32> = HashMap::new();
    for (p, plan) in plans.iter().enumerate() {
        for &rep in &plan.representations {
            let slot = index.lookup(rep).ok_or_else(dangling)?;
            let root = index.root(slot);
            let tag = owners.combine(
                roots.get(&root).copied().unwrap_or_default(),
                Owners::product(p),
            );
            roots.insert(root, tag);
        }
    }
    for group in &mut owners.groups {
        group.sealed = true;
    }
    for i in 0..index.len() as u32 {
        if index.kind(i).geometry() {
            let root = index.root(i);
            owners.labels[i as usize] = roots.get(&root).copied().unwrap_or_default();
        }
    }
    for (p, plan) in plans.iter().enumerate() {
        for &id in &plan.sdrs {
            let slot = index.lookup(id).ok_or_else(dangling)?;
            if owners.add(slot, Owners::product(p)) {
                queue.push_back(slot);
            }
        }
    }
    // Every geometry-to-boundary dependency is one flat pair. Copying a frame's point does
    // not claim the geometry component that might also happen to use that point.
    for &(from, to) in &index.boundary {
        let tag = owners.labels[from as usize];
        if tag != NONE && owners.add(to, tag) {
            queue.push_back(to);
        }
    }
    while let Some(slot) = queue.pop_front() {
        let tag = owners.labels[slot as usize];
        for &(_, target) in outgoing(&index.boundary, slot) {
            if owners.add(target, tag) {
                queue.push_back(target);
            }
        }
    }
    let mut products: Vec<_> = plans.iter().map(|p| p.product.clone()).collect();
    // The product that alone owns a geometry component, if one does.
    let sole_owner = |root: u32| {
        let tag = roots.get(&root).copied().unwrap_or_default();
        (tag >= 2 && tag & MULTI == 0).then(|| (tag - 2) as usize)
    };
    if !damaged.is_empty() {
        let refused = |root| sole_owner(root).is_some_and(|p: usize| products[p].refused);
        check.retain(|&root| !refused(root));
        graph.retain(|&id, _| {
            index.lookup(id).is_none_or(|slot| {
                !matches!(
                    index.kind(slot),
                    Kind::Solid
                        | Kind::Voids
                        | Kind::SurfaceModel
                        | Kind::Shell
                        | Kind::OrientedShell
                ) || !refused(index.root_read(slot))
            })
        });
    }
    let mut suspects: std::collections::BTreeSet<usize> =
        check.iter().filter_map(|&root| sole_owner(root)).collect();
    let mut common = Common::default();
    let mut unowned = Unowned::default();
    let mut previous = vec![usize::MAX; products.len() + 3];
    for (ordinal, slot) in index.file_slots().enumerate() {
        let tag = owners.labels[slot as usize];
        let range = index.range(slot);
        let adjacent = index.adjacent(slot);
        if tag == COMMON {
            push_range(
                &mut common.ranges,
                range,
                ordinal,
                adjacent,
                &mut previous[0],
            );
            common.entities += 1;
        } else if tag == NONE {
            let (group, out) = if index.kind(slot) == Kind::Presentation {
                (products.len() + 1, &mut unowned.presentation)
            } else {
                (products.len() + 2, &mut unowned.other)
            };
            push_range(
                &mut out.ranges,
                range,
                ordinal,
                adjacent,
                &mut previous[group],
            );
            out.entities += 1;
        } else if tag & MULTI == 0 {
            let p = (tag - 2) as usize;
            push_range(
                &mut products[p].ranges,
                range,
                ordinal,
                adjacent,
                &mut previous[p + 1],
            );
            products[p].entities += 1;
        } else {
            owners.each(tag, |p| {
                push_range(
                    &mut products[p].ranges,
                    range,
                    ordinal,
                    adjacent,
                    &mut previous[p + 1],
                );
                products[p].entities += 1;
            });
        }
    }
    let mut unresolved_edge = None;
    for (i, p) in products.iter_mut().enumerate() {
        p.bytes = p.ranges.iter().map(|r| r[1] - r[0]).sum();
        let mut stack: Vec<_> = p.faces.iter().filter_map(|id| index.lookup(*id)).collect();
        let mut seen = HashSet::new();
        while let Some(slot) = stack.pop() {
            if !seen.insert(slot) {
                continue;
            }
            if index.kind(slot) == Kind::Edge {
                if let Some(kind) = findings.unresolved.get(&slot) {
                    let root = index.root_read(slot);
                    if !check.contains(&root) {
                        if unresolved_edge.is_none() {
                            let id = index.id(slot).ok_or_else(dangling)?;
                            unresolved_edge =
                                Some(on_edge(id, unresolved_closed_curve(kind, true)));
                        }
                        if sole_owner(root) == Some(i) {
                            suspects.insert(i);
                        }
                    }
                    // A malformed wrapper may have no 3D reference. Let the
                    // component read diagnose dropped records before curves.
                    findings.verify_build = true;
                }
                p.edge_count += 1;
            } else if index.kind(slot) == Kind::Topology {
                stack.extend(outgoing(&index.boundary, slot).iter().map(|e| e.1));
            }
        }
    }
    // A product's ranges have no presentation, so one whose geometry needs some can't be judged
    // by reading it alone.
    for &(from, _) in &index.presentation {
        let tag = owners.labels[from as usize];
        if index.kind(from).geometry() && tag >= 2 && tag & MULTI == 0 {
            suspects.remove(&((tag - 2) as usize));
        }
    }
    if !suspects.is_empty() {
        *doubtful = Some(Doubtful {
            gzip,
            header: [0, header_end],
            common: common.ranges.clone(),
            products: suspects.iter().map(|&p| products[p].clone()).collect(),
            all: products.len(),
        });
    }
    if let Some(e) = unresolved_edge {
        return Err(e);
    }
    // Only the skeleton's placement frames (not all geometric surface frames), and common
    // contexts/units, need bytes for the small placement document.
    let mut fetch_set = HashSet::new();
    for (slot, &tag) in owners.labels.iter().enumerate() {
        if tag == COMMON {
            fetch_set.insert(slot as u32);
        }
    }
    // The placement document reads every representation with its context, whoever owns it.
    for &slot in &own_contexts {
        if fetch_set.insert(slot) {
            queue.push_back(slot);
        }
    }
    for e in graph.values() {
        let seeds = if name(e) == "ITEM_DEFINED_TRANSFORMATION" {
            references(e)
        } else {
            Vec::new()
        };
        for slot in ids_of_kind(&index, seeds, |k| k == Kind::Frame) {
            if fetch_set.insert(slot) {
                queue.push_back(slot);
            }
        }
    }
    // Fetch the boundary dependencies of suspect components, just as for
    // placement frames. Only the whole reader decides whether a loss matters.
    if !check.is_empty() {
        // Ownership is complete. Include presentation in the reader's
        // dependency closure without assigning it to any product.
        if !index.presentation.is_empty() {
            index.boundary.append(&mut index.presentation);
            index.boundary.sort_unstable();
        }
        for &(from, to) in &index.boundary {
            if !index.kind(to).geometry()
                && check.contains(&index.root_read(from))
                && fetch_set.insert(to)
            {
                queue.push_back(to);
            }
        }
    }
    // A style can point into another product. Its item must survive the
    // reader's drop pass, and the topology links alone omit surfaces and
    // vertices. Fetch the entire component and follow its boundary too.
    let mut component_links = None;
    while let Some(slot) = queue.pop_front() {
        let mut enqueue = |to| {
            if fetch_set.insert(to) {
                queue.push_back(to);
            }
        };
        for &(_, to) in outgoing(&index.boundary, slot) {
            if index.kind(slot) != Kind::Presentation || !index.kind(to).geometry() {
                enqueue(to);
                continue;
            }
            let root = index.root_read(to);
            if sole_owner(root).is_some_and(|p| products[p].refused) {
                continue;
            }
            if check.insert(root) {
                // Index once, only if presentation crosses a component.
                let links = component_links.get_or_insert_with(|| {
                    let mut links: Vec<_> = index
                        .boundary
                        .iter()
                        .filter(|&&(a, b)| index.kind(a).geometry() && !index.kind(b).geometry())
                        .map(|&(a, b)| (index.root_read(a), b))
                        .collect();
                    links.sort_unstable();
                    links.dedup();
                    links
                });
                for &(_, dependency) in outgoing(links, root) {
                    enqueue(dependency);
                }
            }
        }
    }
    drop(component_links);
    // A protocol declaration follows the application context the placement document reads.
    for &(from, to) in &index.boundary {
        if index.kind(from) == Kind::Protocol && fetch_set.contains(&to) {
            fetch_set.insert(from);
        }
    }
    let shared: HashMap<_, _> = roots
        .iter()
        .filter(|(_, t)| **t & MULTI != 0)
        .map(|(&root, &tag)| (root, tag))
        .collect();
    let mut fetches = Vec::new();
    let plain_void = plans.iter().any(|p| p.plain_void);
    let mut keep_items = HashSet::new();
    for slot in index.file_slots() {
        let kind = index.kind(slot);
        let mut full =
            !check.is_empty() && kind.geometry() && check.contains(&index.root_read(slot));
        if plain_void {
            owners.each(owners.labels[slot as usize], |p| {
                full |= plans[p].plain_void;
            });
        }
        if full
            && matches!(
                kind,
                Kind::Shell | Kind::SurfaceModel | Kind::Representation
            )
        {
            keep_items.insert(slot);
        }
        let for_assembly = !kind.retained() && (full || fetch_set.contains(&slot));
        let for_shared = kind.geometry() && shared.contains_key(&index.root_read(slot));
        if for_assembly || for_shared {
            fetches.push(Fetch {
                range: index.range(slot),
                slot,
                assembly: for_assembly,
                shared: for_shared,
            });
        }
    }
    // Release the per-entity ownership and boundary data before the byte/hash walk.
    let shared_sets = shared
        .iter()
        .map(|(&root, &tag)| (root, owners.members(tag)))
        .collect::<Vec<_>>();
    drop(owners);
    drop(queue);
    index.boundary = Vec::new();
    index.presentation = Vec::new();
    reader.seek(SeekFrom::Start(0)).map_err(io)?;
    let Fetched {
        placement_bytes: extra,
        shared_edges,
    } = second_pass(
        decoded(&mut reader, gzip),
        [
            header_end,
            prelude_end.ok_or_else(|| failure("missing DATA section"))?,
        ],
        &mut common,
        &mut products,
        &fetches,
        &index,
        options.no_product_hashes,
    )?;
    let assemblies = super::super::assemblies(&graph)?;
    let bytes = placement_document(&graph, &index, &extra, &fetch_set, &keep_items)?;
    drop(extra);
    let (model, report) = step_io::read(bytes.as_slice()).map_err(failure)?;
    let PlacedProducts {
        products,
        instances,
        renumber: old_to_new,
    } = if plain_void
        || !check.is_empty()
        || !report.dropped.is_empty()
        || (!products.is_empty() && products.iter().all(|p| p.faces.is_empty() && !p.refused))
    {
        // A dropped placement frame can silently turn into identity. Share the
        // whole reader's retry, reserving ids even for records omitted here.
        let parsed = Parsed::from_model(
            &bytes,
            model,
            report,
            None,
            Some((index.max_id, index.first_reserved)),
        )?;
        drop(bytes);
        // The damage must not reach where the products are placed: a frame still lost after the
        // repairs would read as none.
        if !damaged.is_empty()
            && parsed.report.dropped.iter().any(|(id, _)| {
                index.lookup(*id).is_none_or(|slot| {
                    matches!(
                        index.kind(slot),
                        Kind::Assembly
                            | Kind::Representation
                            | Kind::Relation
                            | Kind::Frame
                            | Kind::Context
                            | Kind::Protocol
                    )
                })
            })
        {
            return Err(failure("the assembly structure lost records"));
        }
        if plain_void || products.iter().any(|p| p.faces.is_empty() && !p.refused) {
            build(&parsed, Scope::Placed)?;
        } else if (products.is_empty() || findings.verify_build)
            && !check.is_empty()
            && let Some(read) = build_any(&parsed, Scope::Placed)?
        {
            // Only checked shells retain their face lists. Use the scene's
            // ownership checks and compare just those faces, never replacing
            // a complete product with the partial placement document.
            let parts = part_definitions(read, &assemblies, &parsed.declared_units)?;
            for part in parts {
                if let Some(product) = products
                    .binary_search_by_key(&part.product_definition, |p| p.product_definition)
                    .ok()
                    .map(|i| &products[i])
                    && !product
                        .faces
                        .iter()
                        .copied()
                        .filter(|&id| {
                            index
                                .lookup(id)
                                .is_some_and(|s| check.contains(&index.root_read(s)))
                        })
                        .eq(part.faces)
                {
                    return Err(StepError::Incomplete(format!(
                        "face list disagrees for product #{}",
                        part.product_definition
                    )));
                }
            }
        }
        place_products(
            &parsed.model,
            &parsed.graph,
            &parsed.report,
            products,
            options,
        )?
    } else {
        let graph = step_io::parser::parse(bytes.as_slice()).map_err(failure)?;
        place_products(&model, &graph, &report, products, options)?
    };
    if products.is_empty()
        && let Some((slot, detail)) = findings.defect
    {
        let id = index.id(slot).ok_or_else(dangling)?;
        return Err(StepError::Incomplete(format!("#{id} {detail}")));
    }
    let mut refusals = refusals(&mut index, &plans, &shared_sets, &shared_edges, &old_to_new)?;
    // Before the shared geometry: a product with both is refused for its damage.
    refusals.splice(
        0..0,
        products.iter().filter_map(|p| {
            let (entity, reason) = damaged.get(&p.product_definition)?;
            Some(Refusal {
                products: vec![p.id.clone()],
                entity: *entity,
                reason: reason.clone(),
                damaged: true,
            })
        }),
    );
    let mut manifest = Manifest {
        product_index: HashMap::new(),
        format: FORMAT.into(),
        source: Source {
            size,
            sha256,
            header: [0, header_end],
            data,
            compressed: gzip,
        },
        reader: ReaderVersion::default(),
        common,
        products,
        assemblies,
        instances,
        unowned,
        refusals,
    };
    manifest.reindex_products()?;
    Ok(manifest)
}
fn push_range(
    ranges: &mut Vec<ByteRange>,
    range: ByteRange,
    ordinal: usize,
    adjacent: bool,
    previous: &mut usize,
) {
    if adjacent
        && previous.checked_add(1) == Some(ordinal)
        && let Some(last) = ranges.last_mut()
    {
        last[1] = range[1];
    } else {
        ranges.push(range);
    }
    *previous = ordinal;
}

struct Fetch {
    range: ByteRange,
    slot: u32,
    assembly: bool,
    shared: bool,
}
#[derive(Clone, Copy)]
enum Action {
    Hash(u32, bool),
    Fetch(usize, bool),
}
struct Fetched {
    placement_bytes: Vec<u8>,
    shared_edges: Vec<(u32, u32)>,
}
fn second_pass(
    mut reader: impl Read,
    [header_end, prelude_end]: [u64; 2],
    common: &mut Common,
    products: &mut [Product],
    fetches: &[Fetch],
    index: &Index,
    no_hashes: bool,
) -> Result<Fetched, StepError> {
    let mut events = Vec::new();
    if !no_hashes {
        for r in &common.ranges {
            events.push((r[0], Action::Hash(0, true)));
            events.push((r[1], Action::Hash(0, false)));
        }
        for (p, product) in products.iter().enumerate() {
            for r in &product.ranges {
                events.push((r[0], Action::Hash(p as u32 + 1, true)));
                events.push((r[1], Action::Hash(p as u32 + 1, false)));
            }
        }
    }
    for (i, f) in fetches.iter().enumerate() {
        events.push((f.range[0], Action::Fetch(i, true)));
        events.push((f.range[1], Action::Fetch(i, false)));
    }
    events.sort_by_key(|e| e.0);
    let mut hashes = if no_hashes {
        Vec::new()
    } else {
        vec![Sha256::new(); products.len() + 1]
    };
    let mut active = HashSet::new();
    let mut current_fetch = None;
    let mut text = Vec::new();
    let mut extra = Vec::new();
    let mut edges = Vec::new();
    // Stream through DATA, hashing only the header, even when the parser
    // reads ahead into ANCHOR or REFERENCE.
    let mut prefix = Hashed {
        inner: reader.by_ref().take(prelude_end),
        hash: Sha256::new(),
        hash_end: if no_hashes { 0 } else { header_end },
        size: 0,
    };
    let prelude =
        step_io::parser::stream(&mut prefix).map_err(|e| StepError::Parse(e.to_string()))?;
    check_prelude(prelude.warnings(), None)?;
    drop(prelude);
    std::io::copy(&mut prefix, &mut std::io::sink()).map_err(io)?;
    if !no_hashes {
        hashes[0] = prefix.hash;
    }
    let mut at = prelude_end;
    let mut buffer = vec![0; CHUNK];
    for (end, action) in events {
        let mut left = end - at;
        if active.is_empty() && current_fetch.is_none() {
            let copied =
                std::io::copy(&mut reader.by_ref().take(left), &mut std::io::sink()).map_err(io)?;
            if copied != left {
                return Err(failure("source truncated in forward hash/fetch pass"));
            }
        } else {
            while left > 0 {
                let n = buffer.len().min(left as usize);
                reader.read_exact(&mut buffer[..n]).map_err(io)?;
                for &h in &active {
                    hashes[h as usize].update(&buffer[..n]);
                }
                if current_fetch.is_some() {
                    text.extend_from_slice(&buffer[..n]);
                }
                left -= n as u64;
            }
        }
        at = end;
        match action {
            Action::Hash(h, true) => {
                active.insert(h);
            }
            Action::Hash(h, false) => {
                active.remove(&h);
            }
            Action::Fetch(i, true) => {
                current_fetch = Some(i);
                text.clear();
            }
            Action::Fetch(i, false) => {
                let f = &fetches[i];
                if f.assembly {
                    extra.extend_from_slice(&text);
                    extra.push(b'\n');
                }
                if f.shared {
                    let end = text[1..]
                        .iter()
                        .position(|b| !b.is_ascii_digit())
                        .map_or(text.len(), |p| p + 1);
                    let id = std::str::from_utf8(&text[1..end])
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(dangling)?;
                    for reference in references(&record(&text, id)?) {
                        if let Some(to) = index.lookup(reference)
                            && index.kind(to).geometry()
                        {
                            edges.push((f.slot, to));
                        }
                    }
                }
                current_fetch = None;
            }
        }
    }
    if !no_hashes {
        let mut h = hashes.into_iter();
        common.sha256 = h.next().map(digest);
        for (p, h) in products.iter_mut().zip(h) {
            p.sha256 = Some(digest(h));
        }
    }
    edges.sort_unstable();
    Ok(Fetched {
        placement_bytes: extra,
        shared_edges: edges,
    })
}

struct PlacementWalk<'a, 'b, G: RecordGraph> {
    ids: &'a FileIds<'b, G>,
    product_index: HashMap<u64, usize>,
    seen: Vec<bool>,
    /// Products whose geometry was left out, so the scene shows no body for them.
    refused: Vec<bool>,
    /// Refuse a placement that has no matrix, instead of taking it for none.
    certain: bool,
    order: Vec<usize>,
    instances: Vec<Instance>,
    visited: usize,
    solids: usize,
    limit: usize,
    to_mm: f64,
}
impl<G: RecordGraph> PlacementWalk<'_, '_, G> {
    fn visit(
        &mut self,
        def: step_io::scene::ProductDef<'_>,
        placement: Placement,
        path: &mut Vec<u64>,
    ) -> Result<(), StepError> {
        if path.len() > limits::ASSEMBLY_DEPTH {
            return Err(StepError::Limit(
                "manifest assembly depth (or cycle)".into(),
            ));
        }
        self.visited += 1;
        let solids = def.solids().count();
        self.solids += solids;
        if self.visited > self.limit || self.solids > self.limit {
            return Err(StepError::Limit(format!(
                "manifest instance limit {}",
                self.limit
            )));
        }
        let definition = self.ids.id(def.key())?;
        if solids > 0
            || def.surface_models().next().is_some()
            || self
                .product_index
                .get(&definition)
                .is_some_and(|&p| self.refused[p])
        {
            let &p = self
                .product_index
                .get(&definition)
                .ok_or_else(|| failure(format!("product #{definition} has no topology roots")))?;
            if !self.seen[p] {
                self.seen[p] = true;
                self.order.push(p);
            }
            self.instances.push(Instance {
                product: format!("p{p}"),
                path: path.clone(),
                placement,
            });
        }
        for occurrence in def.occurrences() {
            let Some(child) = occurrence.definition() else {
                continue;
            };
            let transform = occurrence.transform();
            let matrix = transform.as_ref().and_then(|t| t.matrix());
            if self.certain && transform.is_some() && matrix.is_none() {
                return Err(failure("an occurrence has no usable placement"));
            }
            let local = matrix.map_or(IDENTITY, |m| {
                [0, 1, 2].map(|i| [m[i][0], m[i][1], m[i][2], m[i][3] * self.to_mm])
            });
            path.push(key_id(self.ids, occurrence.key())?);
            self.visit(child, compose(&placement, &local), path)?;
            path.pop();
        }
        Ok(())
    }
}
/// Whether every transformation goes from one 3D frame to another, and every 3D frame has three
/// coordinates in its point and directions. The reader takes a missing coordinate for zero and
/// any other transformation for none, which would move what they place.
fn certain_placements(graph: &impl RecordGraph) -> bool {
    let has = |record: &RawEntity, wanted: &str| match record {
        RawEntity::Simple { name, .. } => name == wanted,
        RawEntity::Complex { parts, .. } => parts.iter().any(|p| p.name == wanted),
    };
    // The scene doesn't resolve a frame written as a complex record.
    let frame = |id| {
        graph.record(id).is_some_and(
            |r| matches!(r.as_ref(), RawEntity::Simple { name, .. } if name == "AXIS2_PLACEMENT_3D"),
        )
    };
    let three = |id| {
        graph.record(id).is_some_and(|r| match r.as_ref() {
            RawEntity::Simple { attributes, .. } => {
                matches!(attributes.get(1), Some(Attribute::List(c)) if c.len() == 3)
            }
            RawEntity::Complex { .. } => false,
        })
    };
    graph.ids().all(|id| {
        let Some(record) = graph.record(id) else {
            return true;
        };
        if has(&record, "ITEM_DEFINED_TRANSFORMATION") {
            let items = references(&record);
            items.len() == 2 && items.into_iter().all(frame)
        } else {
            !has(&record, "AXIS2_PLACEMENT_3D") || references(&record).into_iter().all(three)
        }
    })
}
struct PlacedProducts {
    products: Vec<Product>,
    instances: Vec<Instance>,
    renumber: Vec<String>,
}
fn place_products(
    model: &m::StepModel,
    graph: &impl RecordGraph,
    report: &step_io::Report,
    products: Vec<Product>,
    options: &ScanOptions,
) -> Result<PlacedProducts, StepError> {
    // With a product refused, nothing else may be read as repaired in silence: where the others
    // are placed must be certain.
    let certain = products.iter().any(|p| p.refused);
    if certain && !certain_placements(graph) {
        return Err(failure("a placement is incomplete"));
    }
    let mut ids = FileIds::new(graph, model, report);
    let dropped: HashSet<_> = report.dropped.iter().map(|(id, _)| *id).collect();
    ids.by_type.insert(
        "NEXT_ASSEMBLY_USAGE_OCCURRENCE",
        graph
            .ids()
            .filter(|&id| {
                graph.kind(id) == Some("NEXT_ASSEMBLY_USAGE_OCCURRENCE") && !dropped.contains(&id)
            })
            .collect(),
    );
    let scene = model.scene();
    let units = scene.units();
    let mut walk = PlacementWalk {
        ids: &ids,
        product_index: products
            .iter()
            .enumerate()
            .map(|(i, p)| (p.product_definition, i))
            .collect(),
        seen: vec![false; products.len()],
        refused: products.iter().map(|p| p.refused).collect(),
        certain,
        order: Vec::new(),
        instances: Vec::new(),
        visited: 0,
        limit: options.instance_limit.min(INSTANCE_LIMIT),
        solids: 0,
        to_mm: units.length.as_ref().map_or(1.0, |u| u.to_si * 1000.0),
    };
    for root in scene.root_definitions() {
        walk.visit(root, IDENTITY, &mut Vec::new())?;
    }
    if walk.order.len() != products.len() {
        let missing = walk.seen.iter().position(|seen| !*seen).unwrap_or_default();
        return Err(failure(format!(
            "product #{} is not reachable from an assembly root (or has dropped dependencies)",
            products[missing].product_definition
        )));
    }
    let assemblies = super::super::assemblies(graph)?;
    let mut wrapper_names = HashMap::new();
    for a in assemblies {
        if let [c] = a.components.as_slice()
            && !a.name.is_empty()
        {
            wrapper_names.entry(c.definition).or_insert(a.name);
        }
    }
    let mut renumber = vec![String::new(); products.len()];
    for (next, &old) in walk.order.iter().enumerate() {
        renumber[old] = format!("p{next}");
    }
    // IDs in instances are provisional only until the retained hierarchy gives the existing
    // reader's visit order. Hashes and ranges move with the product, without rescanning.
    let provisional: HashMap<_, _> = renumber
        .iter()
        .enumerate()
        .map(|(old, new)| (format!("p{old}"), new.clone()))
        .collect();
    for instance in &mut walk.instances {
        if let Some(new) = provisional.get(&instance.product) {
            instance.product = new.clone();
        }
    }
    let mut products: Vec<_> = products.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(products.len());
    for old in walk.order {
        let mut p = products[old].take().ok_or_else(dangling)?;
        p.id = renumber[old].clone();
        if let Some(name) = wrapper_names.get(&p.product_definition) {
            p.name = name.clone();
        }
        out.push(p);
    }
    Ok(PlacedProducts {
        products: out,
        instances: walk.instances,
        renumber,
    })
}
fn refusals(
    index: &mut Index,
    plans: &[Plan],
    shared: &[(u32, Vec<usize>)],
    edges: &[(u32, u32)],
    renumber: &[String],
) -> Result<Vec<Refusal>, StepError> {
    let mut out = Vec::new();
    for (root, products) in shared {
        let mut reached = HashMap::new();
        let mut witness = None;
        for &p in products {
            let mut stack = ids_of_kind(
                index,
                plans[p].representations.iter().copied(),
                Kind::geometry,
            );
            let mut seen = HashSet::new();
            while let Some(slot) = stack.pop() {
                if !seen.insert(slot) {
                    continue;
                }
                if reached
                    .insert(slot, p)
                    .is_some_and(|previous| previous != p)
                {
                    witness = Some(slot);
                    break;
                }
                stack.extend(outgoing(edges, slot).iter().map(|e| e.1));
            }
            if witness.is_some() {
                break;
            }
        }
        let entity = index.id(witness.unwrap_or(*root)).ok_or_else(dangling)?;
        out.push(Refusal {
            products: products.iter().map(|&p| renumber[p].clone()).collect(),
            entity,
            reason: format!("shared geometry entity #{entity}; use the whole-file reader"),
            damaged: false,
        });
    }
    out.sort_by_key(|r| r.entity);
    Ok(out)
}

pub(super) fn verify<R: Read + Seek>(m: &Manifest, mut reader: R) -> Result<(), StepError> {
    let gzip = compressed(&mut reader)?;
    let mut reader = decoded(&mut reader, gzip);
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut b = vec![0; CHUNK];
    loop {
        let n = reader.read(&mut b).map_err(io)?;
        if n == 0 {
            break;
        }
        hash.update(&b[..n]);
        size += n as u64;
    }
    if size != m.source.size || digest(hash) != m.source.sha256 {
        return Err(failure("manifest source size or sha256 mismatch"));
    }
    Ok(())
}
