//! Single-line Unicode 15.1 bidirectional layout (UAX #9 through L2).
//! Keep logical UTF-8 offsets. Only the painting order changes.
mod properties;
use Class::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    L,
    R,
    Al,
    En,
    An,
    Es,
    Et,
    Cs,
    Nsm,
    Bn,
    B,
    S,
    Ws,
    On,
    Lre,
    Lro,
    Rle,
    Rlo,
    Pdf,
    Lri,
    Rli,
    Fsi,
    Pdi,
}

impl Class {
    fn of(ch: char) -> Self {
        let table = properties::CLASSES;
        table[table.partition_point(|&(end, _)| end < ch as u32)].1
    }

    fn isolate(self) -> bool {
        matches!(self, Lri | Rli | Fsi)
    }

    fn removed(self) -> bool {
        matches!(self, Lre | Lro | Rle | Rlo | Pdf | Bn)
    }

    fn strong(self) -> Option<Self> {
        match self {
            L => Some(L),
            R | En | An => Some(R),
            _ => None,
        }
    }
}

fn direction(level: u8) -> Class {
    if level % 2 == 0 {
        L
    } else {
        R
    }
}

#[derive(Debug)]
struct Char {
    ch: char,
    source: Class,
    kind: Class,
    level: u8,
    mate: Option<usize>,
}

impl Char {
    fn new(ch: char) -> Self {
        let source = Class::of(ch);
        Self {
            ch,
            source,
            kind: source,
            level: 0,
            mate: None,
        }
    }
}

// BD9 and P2–P3. Skip each nested isolate in one step, including when
// determining the direction of an FSI. An unmatched initiator hides the rest.
fn pair_isolates(chars: &mut [Char]) {
    let mut stack = Vec::new();
    for i in 0..chars.len() {
        if chars[i].source.isolate() {
            stack.push(i);
        } else if chars[i].source == Pdi {
            if let Some(start) = stack.pop() {
                chars[start].mate = Some(i);
                chars[i].mate = Some(start);
            }
        }
    }
}

fn first_strong(chars: &[Char], mut i: usize) -> u8 {
    while i < chars.len() {
        match chars[i].source {
            R | Al => return 1,
            L | B => break,
            Pdi if chars[i].mate.is_some() => break,
            Lri | Rli | Fsi => match chars[i].mate {
                Some(end) => i = end,
                None => break,
            },
            _ => {}
        }
        i += 1;
    }
    0
}

#[derive(Clone, Copy)]
struct Status {
    level: u8,
    force: Option<Class>,
    isolate: bool,
}

// X1–X8. Embeddings and isolates have different overflow rules. Neither
// PDF nor PDI is allowed to pop the base paragraph entry.
fn explicit(chars: &mut [Char], base: u8) {
    let mut stack = vec![Status {
        level: base,
        force: None,
        isolate: false,
    }];
    let mut overflow = 0;
    let mut isolates = 0;
    let mut skipped = 0;
    for i in 0..chars.len() {
        let current = *stack.last().unwrap();
        let class = chars[i].source;
        chars[i].level = current.level;
        match class {
            Rle | Rlo | Lre | Lro | Rli | Lri | Fsi => {
                let isolate = class.isolate();
                let right = matches!(class, Rle | Rlo | Rli)
                    || class == Fsi && first_strong(chars, i + 1) == 1;
                if isolate {
                    chars[i].kind = current.force.unwrap_or(class);
                }
                let level = if right {
                    (current.level + 1) | 1
                } else {
                    (current.level + 2) & !1
                };
                if level <= 125 && skipped == 0 && overflow == 0 {
                    let force = match class {
                        Rlo => Some(R),
                        Lro => Some(L),
                        _ => None,
                    };
                    stack.push(Status {
                        level,
                        force,
                        isolate,
                    });
                    isolates += usize::from(isolate);
                } else if isolate {
                    skipped += 1;
                } else if skipped == 0 {
                    overflow += 1;
                }
            }
            Pdi => {
                if skipped > 0 {
                    skipped -= 1;
                } else if isolates > 0 {
                    overflow = 0;
                    while !stack.pop().unwrap().isolate {}
                    isolates -= 1;
                }
                let outer = stack.last().unwrap();
                chars[i].level = outer.level;
                chars[i].kind = outer.force.unwrap_or(Pdi);
            }
            Pdf => {
                if skipped == 0 {
                    if overflow > 0 {
                        overflow -= 1;
                    } else if stack.len() > 1 && !current.isolate {
                        stack.pop();
                    }
                }
            }
            B => chars[i].level = base,
            Bn => {}
            _ => chars[i].kind = current.force.unwrap_or(class),
        }
    }
}

struct Sequence {
    order: Vec<usize>,
    sos: Class,
    eos: Class,
}

// X9–X10. Join a run ending with an isolate initiator to the run
// beginning with its PDI. Compute both boundaries before implicit
// resolution can change a neighbouring run's level.
fn sequences(chars: &[Char], base: u8) -> Vec<Sequence> {
    let active: Vec<_> = (0..chars.len())
        .filter(|&i| !chars[i].source.removed())
        .collect();
    let mut links = vec![None; chars.len()];
    let mut result = Vec::new();
    let mut start = 0;
    while start < active.len() {
        let first = active[start];
        let level = chars[first].level;
        let mut end = start + 1;
        while end < active.len() && chars[active[end]].level == level {
            end += 1;
        }
        let before = if start == 0 {
            base
        } else {
            chars[active[start - 1]].level
        };
        let last = active[end - 1];
        let after = if end == active.len() || chars[last].source.isolate() {
            base
        } else {
            chars[active[end]].level
        };
        let eos = direction(level.max(after));
        let current = links[first].unwrap_or_else(|| {
            result.push(Sequence {
                order: Vec::new(),
                sos: direction(level.max(before)),
                eos,
            });
            result.len() - 1
        });
        result[current].order.extend_from_slice(&active[start..end]);
        result[current].eos = eos;
        if chars[last].source.isolate() {
            if let Some(mate) = chars[last].mate {
                links[mate] = Some(current);
            }
        }
        start = end;
    }
    result
}

// W1–W7. Number and separator handling precedes neutral resolution.
fn weak(chars: &mut [Char], seq: &Sequence) {
    let mut previous = seq.sos;
    let mut strong = seq.sos;
    for &i in &seq.order {
        let value = &mut chars[i];
        if value.kind == Nsm {
            value.kind = previous;
        }
        previous = if value.kind.isolate() || value.kind == Pdi {
            On
        } else {
            value.kind
        };
        match value.kind {
            L | R | Al => strong = value.kind,
            En if strong == Al => value.kind = An,
            _ => {}
        }
        if value.kind == Al {
            value.kind = R;
        }
    }
    for group in seq.order.windows(3) {
        let (a, b, c) = (group[0], group[1], group[2]);
        match (chars[a].kind, chars[b].kind, chars[c].kind) {
            (En, Es | Cs, En) => chars[b].kind = En,
            (An, Cs, An) => chars[b].kind = An,
            _ => {}
        }
    }
    let order = &seq.order;
    let mut start = 0;
    while start < order.len() {
        if chars[order[start]].kind != Et {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < order.len() && chars[order[end]].kind == Et {
            end += 1;
        }
        if start > 0 && chars[order[start - 1]].kind == En
            || end < order.len() && chars[order[end]].kind == En
        {
            for &i in &order[start..end] {
                chars[i].kind = En;
            }
        }
        start = end;
    }
    let mut strong = seq.sos;
    for &i in order {
        let value = &mut chars[i].kind;
        match *value {
            L | R => strong = *value,
            Et | Es | Cs => *value = On,
            En if strong == L => *value = L,
            _ => {}
        }
    }
}

// BD16. Store closing positions by opening index so nested pairs are
// processed from outside in. The limit also bounds the work per scalar.
fn brackets(chars: &mut [Char], seq: &Sequence, embedding: Class) {
    use properties::BRACKETS;
    let order = &seq.order;
    let mut stack = Vec::new();
    let mut ends = Vec::new();
    for (at, &i) in order.iter().enumerate() {
        if chars[i].kind != On {
            continue;
        }
        let code = chars[i].ch as u32;
        let Ok(index) = BRACKETS.binary_search_by_key(&code, |p| p.0) else {
            continue;
        };
        let (_, key, open) = BRACKETS[index];
        if open {
            if stack.len() == 63 {
                break;
            }
            stack.push((key, at));
        } else if let Some(n) = stack.iter().rposition(|&(k, _)| k == key) {
            let start = stack[n].1;
            stack.truncate(n);
            if ends.is_empty() {
                ends.resize(order.len(), None);
            }
            ends[start] = Some(at);
        }
    }

    // N0. Track the preceding strong type incrementally. Updating a
    // bracket also changes the original nonspacing marks following it.
    let mut previous = seq.sos;
    for (start, end) in ends.into_iter().enumerate() {
        let i = order[start];
        if let Some(end) = end {
            let mut inside = None;
            for &n in &order[start + 1..end] {
                if let Some(strong) = chars[n].kind.strong() {
                    inside = Some(strong);
                    if strong == embedding {
                        break;
                    }
                }
            }
            if let Some(strong) = inside {
                let found = if previous == strong {
                    strong
                } else {
                    embedding
                };
                for index in [start, end] {
                    chars[order[index]].kind = found;
                    for &n in &order[index + 1..] {
                        if chars[n].source != Nsm {
                            break;
                        }
                        chars[n].kind = found;
                    }
                }
            }
        }
        if let Some(strong) = chars[i].kind.strong() {
            previous = strong;
        }
    }
}

// N1–N2 and I1–I2. Each isolating run sequence has one embedding
// direction, even if another sequence separates its pieces on screen.
fn implicit(chars: &mut [Char], seq: &Sequence) {
    let order = &seq.order;
    let embedding = direction(chars[order[0]].level);
    weak(chars, seq);
    brackets(chars, seq, embedding);
    let mut before = seq.sos;
    let mut start = 0;
    for end in 0..=order.len() {
        let after = if end == order.len() {
            seq.eos
        } else if let Some(c) = chars[order[end]].kind.strong() {
            c
        } else {
            continue;
        };
        for &i in &order[start..end] {
            chars[i].kind = if before == after { before } else { embedding };
        }
        before = after;
        start = end + 1;
    }
    for &i in order {
        let value = &mut chars[i];
        value.level += match (embedding, value.kind) {
            (L, R) | (R, L | En | An) => 1,
            (L, En | An) => 2,
            _ => 0,
        };
    }
}

fn resolve(chars: &mut [Char], forced: Option<u8>) -> u8 {
    pair_isolates(chars);
    let base = forced.unwrap_or_else(|| first_strong(chars, 0));
    explicit(chars, base);
    for seq in sequences(chars, base) {
        implicit(chars, &seq);
    }
    // L1. Ignore X9 controls when locating trailing whitespace. Retain
    // joiners for shaping by assigning them the adjacent character's level.
    let mut trailing = true;
    for value in chars.iter_mut().rev() {
        if value.source.removed() {
            continue;
        }
        match value.source {
            S | B => trailing = true,
            Ws | Pdi | Fsi | Rli | Lri => {}
            _ => trailing = false,
        }
        if trailing {
            value.level = base;
        }
    }
    let mut last = base;
    for value in chars {
        if value.source.removed() {
            value.level = last;
        }
        last = value.level;
    }
    base
}

// L2. Work on whole directional runs for rendering, or on individual
// scalars when checking the Unicode visual ordering.
fn reorder<T>(items: &mut [T], level: impl Fn(&T) -> u8) {
    let max = items.iter().map(&level).max().unwrap_or(0);
    for threshold in (1..=max).rev() {
        for part in items.split_mut(|entry| level(entry) < threshold) {
            part.reverse();
        }
    }
}

pub(crate) struct Span {
    pub bytes: std::ops::Range<usize>,
    pub level: u8,
}

pub(crate) struct Layout {
    pub spans: Vec<Span>,
    pub rtl: bool,
}

/// Ordinary left-to-right labels keep the existing single-buffer path.
/// For a mixed line, group complete graphemes into shaping runs, leaving
/// UTF-8 storage untouched. Rustybuzz handles their internal order and
/// glyph mirroring. Never move text across a paragraph separator.
pub(crate) fn layout(text: &str) -> Option<Layout> {
    if text.is_ascii()
        || !text.chars().any(|ch| {
            ch >= '\u{590}'
                && matches!(
                    Class::of(ch),
                    R | Al | An | Rle | Lre | Rlo | Lro | Pdf | Lri | Rli | Fsi | Pdi
                )
        })
    {
        return None;
    }
    let mut spans: Vec<Span> = Vec::new();
    let mut rtl = false;
    let mut offset = 0;
    for part in text.split_inclusive(|ch| Class::of(ch) == B) {
        let mut chars: Vec<_> = part.chars().map(Char::new).collect();
        let base = resolve(&mut chars, None);
        if offset == 0 {
            rtl = base == 1;
        }
        let first = spans.len();
        let mut boundaries = crate::grapheme::boundaries(part).skip(1);
        let mut next = 0;
        for ((at, _), value) in part.char_indices().zip(chars) {
            if at < next {
                continue;
            }
            next = boundaries.next().unwrap_or(part.len());
            if spans.len() > first && spans.last().unwrap().level == value.level {
                spans.last_mut().unwrap().bytes.end = offset + next;
            } else {
                spans.push(Span {
                    bytes: offset + at..offset + next,
                    level: value.level,
                });
            }
        }
        reorder(&mut spans[first..], |span| span.level);
        offset += part.len();
    }
    Some(Layout { spans, rtl })
}

#[cfg(test)]
mod tests;
