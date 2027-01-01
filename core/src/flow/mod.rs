//! 받아쓴 글이 나타나고 바뀌는 움직임.
//!
//! 글이 바뀌면 앞의 글과 비교해 남는 낱말, 빠지는 낱말, 새 낱말을 정하고 저마다 갈 곳을 준다. 어느 시각에 물어도 그때의 모습을
//! 돌려주므로 프레임을 건너뛰어도 어긋나지 않는다. 글자의 폭은 밖에서 받고, 그리는 방법은 모른다.
//!
//! 화면에서 지킬 규칙은 `docs/standards/design.md`의 "자동 포맷"에 있다.

mod layout;
mod story;
mod track;

use std::{
    ops::Range,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use crate::{
    paint::{Face, Letters},
    spring::{FADE_IN, FADE_OUT, GLIDE, INK, SNAP},
    text::needs_space,
    words::{Exit, Token, align, exits, lines},
};
use layout::Layout;
use layout::Size;
pub use story::{Align, Block, Frame, Hit, Story, Tone, View};
pub use track::{Track, Way};

/// 빠지는 말에 줄을 긋는 시간. 그동안 나머지는 멈춰 있고, 다 그으면 한꺼번에 움직인다.
const STRIKE: Duration = Duration::from_millis(150);

/// 접히는 낱말이 흐려지기 시작할 때까지의 시간. 접히는 것이 보여야 한다.
const FOLD_SEEN: Duration = Duration::from_millis(27);

/// 새 낱말들이 모두 나타나기 시작할 때까지의 시간과, 낱말 하나가 앞 낱말보다 늦게 나타나는 시간의 범위(ms).
const FLOW_MS: usize = 360;
const STEP_MS: (usize, usize) = (6, 60);

/// 확정된 글이 앞에서부터 모두 진해지기 시작할 때까지의 시간과, 낱말 하나에 쓰는 시간의 한계(ms).
const INK_MS: usize = 260;
const INK_STEP_MS: usize = 14;

/// 같은 줄에서도 이보다 멀리 가는 낱말은 미끄러지지 않는다(em).
const FAR: f32 = 6.0;

/// 새 낱말이 올라오는 거리와 처음의 크기, 비켜나는 낱말이 올라가는 거리(em).
const RISE: f32 = 0.4;
const SMALL: f32 = 0.84;
const LEAVE: f32 = 0.3;

/// 받아쓴 글의 글자 모양.
const PROSE: Face = Face::new(crate::paint::Style::Prose);

/// 크기 1을 나누는 단계의 수.
const SCALE_STEPS: f32 = 64.0;

/// 고쳐 들은 낱말의 처음 크기. 읽던 자리에서 눈을 옮기지 않도록 거의 제자리에서 나타난다.
const NEARLY: f32 = 0.92;

/// 글 조각의 이름. 구간의 번호와 그 안에서 몇 번째인지.
pub type Key = (i32, usize);

/// 문단에 들어가는 글 조각. 구간 하나의 글이거나, 화자가 바뀌어 나뉜 구간의 일부다.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub key: Key,
    pub tokens: Vec<Token>,
    /// 자동 포맷이 뺀 낱말. 다듬지 않았으면 `None`.
    pub removed: Option<Vec<String>>,
    /// 아직 확정되지 않았는지 여부.
    pub pending: bool,
    /// 방금 말한 글인지 여부. 아니면 처음 보여 줄 때 움직이지 않는다.
    pub fresh: bool,
}

/// 문단 하나의 글.
#[derive(Clone, Debug)]
pub struct Text {
    parts: Vec<Part>,
    /// 조각마다 낱말의 범위. 뒤의 공백은 넣지 않는다.
    spans: Vec<Vec<Range<usize>>>,
    letters: Letters,
}

impl Text {
    pub fn new(mut parts: Vec<Part>) -> Self {
        let mut units: Vec<u16> = Vec::new();
        let mut spans = Vec::with_capacity(parts.len());
        let mut before: Option<usize> = None;
        for i in 0..parts.len() {
            // 띄어 쓰지 않는 언어의 글은 붙여서 잇는다.
            let (head, rest) = parts.split_at_mut(i);
            let end = before.and_then(|last| head[last].tokens.last_mut());
            if let (Some(end), Some(first)) = (end, rest[0].tokens.first())
                && end.text.chars().last().is_some_and(|end| needs_space(end, &first.text))
            {
                end.text.push(' ');
                units.push(0x20);
            }
            before = if parts[i].tokens.is_empty() { before } else { Some(i) };
            let span = |token: &Token| {
                let start = units.len();
                units.extend(token.text.encode_utf16());
                start..start + token.word().encode_utf16().count()
            };
            spans.push(parts[i].tokens.iter().map(span).collect());
        }
        Self { parts, spans, letters: Letters::new(units) }
    }

    /// 보이는 모습이 같은지 여부.
    fn looks_like(&self, other: &Self) -> bool {
        let same = |(a, b): (&Part, &Part)| {
            (a.key, a.pending, &a.tokens, &a.removed) == (b.key, b.pending, &b.tokens, &b.removed)
        };
        self.parts.len() == other.parts.len() && self.parts.iter().zip(&other.parts).all(same)
    }

    /// 재고 그릴 글.
    pub fn letters(&self) -> &Letters {
        &self.letters
    }
}

/// 문단의 글과 글자마다 그 앞까지의 폭.
#[derive(Debug)]
struct Source {
    letters: Letters,
    face: Face,
    sums: Vec<f32>,
}

/// 줄을 나눈 문단의 글.
#[derive(Clone, Debug)]
struct Laid {
    text: Text,
    layout: Layout,
    source: Rc<Source>,
    /// 배치할 때마다 다른 번호.
    version: u64,
}

impl Laid {
    fn new(text: Text, widths: &[f32], size: Size, face: Face) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let tokens: Vec<&Token> = text.parts.iter().flat_map(|part| &part.tokens).collect();
        let layout = Layout::new(text.letters.units(), widths, &tokens, &text.spans.concat(), size);
        let source = Rc::new(Source { letters: text.letters.clone(), face, sums: layout.sums().to_vec() });
        Self { text, layout, source, version: NEXT.fetch_add(1, Ordering::Relaxed) }
    }

    /// 줄의 폭만 달라졌을 때 다시 나눈다. 글자의 폭은 다시 재지 않는다.
    fn fit(&self, size: Size) -> Self {
        let widths: Vec<f32> = self.source.sums.windows(2).map(|pair| pair[1] - pair[0]).collect();
        Self::new(self.text.clone(), &widths, size, self.source.face)
    }
}

impl Source {
    /// `at`에서 새 글자가 시작하는지 여부.
    fn starts(&self, at: usize) -> bool {
        self.sums[at + 1] > self.sums[at]
    }

    fn width(&self, range: &Range<usize>) -> f32 {
        self.sums[range.end] - self.sums[range.start]
    }
}

/// 한 번에 그릴 글.
#[derive(Clone, Debug)]
pub struct Piece<'a> {
    pub letters: &'a Letters,
    pub face: Face,
    /// `letters`에서 그릴 범위.
    pub range: Range<usize>,
    /// 문단의 왼쪽 위에서 잰 자리. `y`는 줄의 위다.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// 줄의 왼쪽 아래를 축으로 한 크기.
    pub scale: f32,
    /// 왼쪽부터 보이는 폭의 비율.
    pub shown: f32,
    pub alpha: f32,
    /// 0이면 흐린 글자색(`--ink-3`), 1이면 본문의 글자색(`--ink`).
    pub ink: f32,
    /// 왼쪽부터 줄이 그어진 폭의 비율.
    pub strike: f32,
    /// 밑에 점선을 그을지 여부.
    pub dotted: bool,
    source: &'a Source,
}

/// 글의 끝에서 듣고 있음을 나타내는 점의 자리. 마지막 글자의 바로 뒤다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub alpha: f32,
}

/// 한 줄에 이어진 글자들. 함께 움직인다.
#[derive(Clone, Debug)]
struct Bit {
    #[cfg(test)]
    id: usize,
    source: Rc<Source>,
    range: Range<usize>,
    x: Track,
    y: Track,
    scale: Track,
    shown: Track,
    alpha: Track,
    ink: Track,
    strike: Track,
    dotted: bool,
}

impl Bit {
    fn rest(source: &Rc<Source>, range: Range<usize>, (x, y): (f32, f32), ink: f32, struck: bool) -> Self {
        let [x, y, ink] = [x, y, ink].map(Track::rest);
        let one = Track::rest(1.0);
        let strike = Track::rest(f32::from(u8::from(struck)));
        Self {
            #[cfg(test)]
            id: tests::next_id(),
            source: source.clone(),
            range,
            x,
            y,
            scale: one,
            shown: one,
            alpha: one,
            ink,
            strike,
            dotted: false,
        }
    }

    fn tracks(&self) -> [&Track; 7] {
        [&self.x, &self.y, &self.scale, &self.shown, &self.alpha, &self.ink, &self.strike]
    }

    fn tracks_mut(&mut self) -> [&mut Track; 7] {
        let Self { x, y, scale, shown, alpha, ink, strike, .. } = self;
        [x, y, scale, shown, alpha, ink, strike]
    }

    fn end(&self) -> Duration {
        self.tracks().map(Track::end).into_iter().max().unwrap_or_default()
    }

    fn target(&self) -> (f32, f32) {
        (self.x.target(), self.y.target())
    }

    fn piece(&self, now: Duration) -> Piece<'_> {
        let at = |track: &Track| track.at(now).at;
        Piece {
            letters: &self.source.letters,
            face: self.source.face,
            source: &self.source,
            range: self.range.clone(),
            x: at(&self.x),
            y: at(&self.y),
            width: self.source.width(&self.range),
            // 시스템은 크기마다 글자의 모양을 새로 만들어 둔다. 단계를 나누면 다시 쓴다.
            scale: (at(&self.scale) * SCALE_STEPS).round() / SCALE_STEPS,
            // 스프링이 지나치면 잠깐 0보다 작아진다.
            shown: at(&self.shown).clamp(0.0, 1.0),
            alpha: at(&self.alpha).clamp(0.0, 1.0),
            ink: at(&self.ink).clamp(0.0, 1.0),
            strike: at(&self.strike).clamp(0.0, 1.0),
            dotted: self.dotted,
        }
    }

    /// 아래에서 커지며 올라온다.
    fn rise(&mut self, em: f32, start: Duration) {
        let y = self.y.target();
        self.y = Track::new(y + RISE * em, y, SNAP_WAY, start);
        self.appear(SMALL, start);
    }

    /// 거의 제자리에서 나타난다.
    fn appear(&mut self, from: f32, start: Duration) {
        self.scale = Track::new(from, 1.0, SNAP_WAY, start);
        self.alpha = Track::new(0.0, 1.0, Way::Ease(FADE_IN), start);
    }

    /// 줄이 그어진 채 펼쳐진다.
    fn unfold(&mut self, start: Duration) {
        self.shown = Track::new(0.0, 1.0, SNAP_WAY, start);
        self.alpha = Track::new(0.0, 1.0, Way::Ease(FADE_IN), start);
    }

    /// 뒤의 글이 다가오는 만큼 왼쪽으로 접힌다.
    fn fold(&mut self, start: Duration, now: Duration) {
        self.shown.go(0.0, SNAP_WAY, start, now);
        self.alpha.go(0.0, Way::Ease(FADE_OUT), start + FOLD_SEEN, now);
    }

    /// 위로 비켜나며 사라진다.
    fn leave(&mut self, em: f32, start: Duration, now: Duration) {
        self.y.go(self.y.target() - LEAVE * em, SNAP_WAY, start, now);
        self.alpha.go(0.0, Way::Ease(FADE_OUT), start, now);
    }
}

const SNAP_WAY: Way = Way::Spring(SNAP);
/// 문단이 옮겨 가는 것과 같다. 문단과 반대로 가는 낱말은 화면에서 제자리에 있다.
const GLIDE_WAY: Way = Way::Spring(GLIDE);

/// 옆으로만 옮겨도 되는지 여부. 문단이나 화면에서 같은 줄에 남고 멀리 가지 않아야 한다.
fn stays((x, y): (f32, f32), (new_x, new_y): (f32, f32), sunk: f32, em: f32) -> bool {
    let same = |a: f32, b: f32| (a - b).abs() < 0.5;
    (same(y, new_y) || same(y - new_y, sunk)) && (x - new_x).abs() < FAR * em
}

/// 낱말 하나. 길어지는 중이거나 두 줄로 나뉘면 조각이 여럿이다.
#[derive(Clone, Debug, Default)]
struct Word {
    /// 문단의 글에서의 자리.
    start: usize,
    bits: Vec<Bit>,
}

#[derive(Clone, Debug)]
struct Shown {
    part: Part,
    words: Vec<Word>,
}

impl Shown {
    /// 방금 말하기 시작한 글의 앞 모습. 앞서 보던 글이면 움직이지 않으므로 없다.
    fn nothing(part: &Part) -> Option<Self> {
        let &Part { key, pending, fresh, .. } = part;
        fresh.then(|| Self { part: Part { key, tokens: Vec::new(), removed: None, pending, fresh }, words: Vec::new() })
    }

    fn bits_mut(&mut self) -> impl Iterator<Item = &mut Bit> {
        self.words.iter_mut().flat_map(|word| &mut word.bits)
    }
}

/// 문단 하나의 글과 그 움직임.
#[derive(Clone, Debug)]
struct Paragraph {
    size: Size,
    source: Rc<Source>,
    lines: usize,
    parts: Vec<Shown>,
    /// 사라지고 있는 낱말.
    leaving: Vec<Bit>,
    /// 듣는 점의 자리.
    caret: Bit,
    /// 줄을 다 긋는 시각. 그 전에 바뀐 것도 이때 함께 출발한다.
    beat: Duration,
    /// 모든 움직임이 끝나는 시각.
    until: Duration,
}

/// 글을 바꾸는 방법.
struct Change {
    /// 새 글의 낱말마다, 남겨 둘 앞 글의 낱말.
    kept: Vec<Option<usize>>,
    exits: Vec<Option<Exit>>,
}

impl Change {
    fn of(old: &Part, new: &Part) -> Self {
        let same = |(a, b): (&Token, &Token)| a.word() == b.word();
        if old.tokens.len() == new.tokens.len() && old.tokens.iter().zip(&new.tokens).all(same) {
            // 줄을 긋거나 없애기만 한 글은 움직이지 않는다.
            let kept = (0..new.tokens.len()).map(Some).collect();
            return Self { kept, exits: vec![None; old.tokens.len()] };
        }
        let kept = align(&old.tokens, &new.tokens);
        let exits = exits(&old.tokens, &new.tokens, &kept, new.removed.as_deref());
        Self { kept, exits }
    }

    fn strikes(&self) -> bool {
        self.exits.contains(&Some(Exit::Struck))
    }
}

/// 문단의 글을 바꾸는 때와 자리.
#[derive(Clone, Copy)]
struct Beat {
    now: Duration,
    /// 움직이는 것들이 함께 출발하는 시각.
    start: Duration,
    /// 화면에서 문단이 내려간 거리. 그만큼 올라간 낱말은 화면에서 같은 줄에 남는다.
    sunk: f32,
}

impl Paragraph {
    /// 처음부터 보여 줄 글. `text`의 글자마다 폭을 `widths`로 준다.
    #[cfg(test)]
    fn new(text: Text, widths: &[f32], size: Size, now: Duration) -> Self {
        Self::at_rest(&Laid::new(text, widths, size, PROSE), size, now)
    }

    fn at_rest(laid: &Laid, size: Size, now: Duration) -> Self {
        let mut new = Self::blank(size, now);
        let nothing = laid.text.parts.iter().map(|_| None).collect();
        new.set(laid, nothing, Beat { now, start: now, sunk: 0.0 });
        new.caret = new.caret_at_rest();
        new.until = new.end();
        new
    }

    fn blank(size: Size, now: Duration) -> Self {
        let source = Rc::new(Source { letters: Letters::new(Vec::new()), face: PROSE, sums: vec![0.0] });
        let caret = Bit::rest(&source, 0..0, (0.0, 0.0), 1.0, false);
        let (parts, leaving) = (Vec::new(), Vec::new());
        Self { size, source, lines: 0, parts, leaving, caret, beat: now, until: now }
    }

    /// 새 글로 바꾼다. 글자의 크기나 줄의 폭이 달라졌으면 움직이지 않고 다시 배치한다.
    #[cfg(test)]
    fn show(&mut self, text: Text, widths: &[f32], size: Size, now: Duration) {
        let laid = Laid::new(text, widths, size, PROSE);
        if self.size != size {
            *self = Self::at_rest(&laid, size, now);
            return;
        }
        let changes: Vec<_> = laid
            .text
            .parts
            .iter()
            .map(|part| {
                let old = self.take(part.key).or_else(|| Shown::nothing(part))?;
                let change = Change::of(&old.part, part);
                Some((old, change))
            })
            .collect();
        let strikes = changes.iter().flatten().any(|(_, change)| change.strikes());
        let start = if strikes { now + STRIKE } else { self.beat.max(now) };
        self.put_off(start, now);
        self.set(&laid, changes, Beat { now, start, sunk: 0.0 });
    }

    /// 앞서 보이던 조각을 꺼낸다.
    fn take(&mut self, key: Key) -> Option<Shown> {
        let index = self.parts.iter().position(|shown| shown.part.key == key)?;
        Some(self.parts.swap_remove(index))
    }

    /// 새 글을 넣는다. `changes`는 조각마다 앞서 보이던 모습과 바꾸는 방법이고, 없으면 움직이지 않는다.
    fn set(&mut self, laid: &Laid, changes: Vec<Option<(Shown, Change)>>, beat: Beat) {
        let Laid { text: Text { parts, spans, .. }, layout, source, .. } = laid;
        let Beat { now, start, .. } = beat;
        self.leaving.retain(|bit| bit.end() > now);
        self.lines = layout.lines;
        self.beat = start;
        // 목록으로 나뉘면 낱말이 새 줄까지 옮겨 가는 것을 보여 준다.
        let unfolding = changes.iter().flatten().zip(parts).any(|((old, _), new)| {
            new.removed.is_some() && lines(&new.tokens).count() > lines(&old.part.tokens).count()
        });
        let mut writer =
            Writer { layout, source: source.clone(), size: self.size, unfolding, beat, leaving: Vec::new() };
        self.parts.clear();
        for ((part, spans), change) in parts.iter().zip(spans).zip(changes) {
            let words = match change {
                Some((old, change)) => writer.write(old, part, spans, change),
                None => writer.lay(part, spans),
            };
            self.parts.push(Shown { part: part.clone(), words });
        }
        let leaving = writer.leaving;
        self.source = source.clone();
        self.strike(leaving, start, now);
        self.move_caret(unfolding, beat);
        self.until = self.end();
    }

    /// 앞서 기다리던 것도 `start`에 함께 출발하게 한다.
    fn put_off(&mut self, start: Duration, now: Duration) {
        // 새 낱말은 차례로 나타나므로 출발이 저마다 다르다. 줄을 긋는 동안 기다리던 것만 미룬다.
        if self.beat <= now {
            return;
        }
        let bits = self.parts.iter_mut().flat_map(|shown| &mut shown.words).flat_map(|word| &mut word.bits);
        for bit in bits.chain(&mut self.leaving).chain([&mut self.caret]) {
            bit.tracks_mut().into_iter().for_each(|track| track.wait_until(start, now));
        }
        self.until = self.end();
    }

    /// 빠지는 낱말을 사라지는 목록에 넣는다. 줄은 앞에서부터 차례로 긋는다.
    fn strike(&mut self, leaving: Vec<(Exit, Bit)>, start: Duration, now: Duration) {
        let count = leaving.iter().filter(|(exit, _)| *exit == Exit::Struck).count() as u32;
        let mut index = 0;
        for (exit, mut bit) in leaving {
            match exit {
                Exit::Plain => continue,
                Exit::Swapped => bit.leave(self.size.em, start, now),
                Exit::Folded => bit.fold(start, now),
                Exit::Struck => {
                    // 여러 낱말에 걸쳐도 줄을 긋는 시간은 같다.
                    let each = STRIKE / count;
                    let begin = now + each * index * 2 / 3;
                    bit.strike = Track::new(0.0, 1.0, Way::Ease(each.max(STRIKE / 3)), begin);
                    bit.ink.go(0.0, Way::Ease(STRIKE), now, now);
                    bit.fold(start, now);
                    index += 1;
                }
            }
            self.leaving.push(bit);
        }
    }

    fn caret_at_rest(&self) -> Bit {
        let last = self.parts.iter().flat_map(|shown| &shown.words).flat_map(|word| &word.bits).last();
        let place = last.map_or((0.0, 0.0), |bit| {
            let (x, y) = bit.target();
            (x + bit.source.width(&bit.range), y)
        });
        Bit::rest(&self.source, 0..0, place, 1.0, false)
    }

    fn move_caret(&mut self, unfolding: bool, Beat { now, start, sunk }: Beat) {
        let mut next = self.caret_at_rest();
        let (old, new) = (self.caret.target(), next.target());
        // 앞으로 갈 때 지나는 자리에는 새 글이 나타난다. 미끄러지면 글자와 겹치므로 바로 옮긴다.
        let ahead = !unfolding && new.0 > old.0 && stays(old, new, sunk, f32::INFINITY);
        if unfolding || ahead || stays(old, new, sunk, self.size.em) {
            if ahead && start <= now {
                self.caret.x = Track::rest(new.0);
            } else {
                self.caret.x.go(new.0, SNAP_WAY, start, now);
            }
            self.caret.y.go(new.1, if unfolding { SNAP_WAY } else { GLIDE_WAY }, start, now);
        } else {
            next.rise(self.size.em, start);
            self.caret = next;
        }
    }

    fn end(&self) -> Duration {
        let words = self.parts.iter().flat_map(|shown| &shown.words).flat_map(|word| &word.bits);
        words.chain(&self.leaving).chain([&self.caret]).map(Bit::end).max().unwrap_or_default()
    }

    /// 아직 움직이는지 여부. 아니면 다시 그리지 않아도 된다.
    fn moves(&self, now: Duration) -> bool {
        now < self.until
    }

    /// 다 배치한 높이(px).
    #[cfg(test)]
    fn height(&self) -> f32 {
        self.lines as f32 * self.size.line
    }

    /// 듣는 점의 자리.
    fn caret(&self, now: Duration) -> Caret {
        let Piece { x, y, scale, alpha, .. } = self.caret.piece(now);
        Caret { x, y, scale, alpha }
    }

    /// `now`에 그릴 조각을 뒤에 있는 것부터 `draw`에 넘긴다. 멈춰 있는 이웃 낱말은 한 조각으로 합친다. 할당하지 않는다.
    fn draw<'a>(&'a self, now: Duration, mut draw: impl FnMut(Piece<'a>)) {
        for bit in self.leaving.iter().filter(|bit| now < bit.end()) {
            draw(bit.piece(now));
        }
        let mut waiting: Option<Piece> = None;
        for bit in self.parts.iter().flat_map(|shown| &shown.words).flat_map(|word| &word.bits) {
            let still = bit.end() <= now;
            let piece = bit.piece(now);
            if let Some(last) = waiting.as_mut().filter(|last| still && last.continues(&piece)) {
                last.range.end = piece.range.end;
                last.width = last.source.width(&last.range);
                continue;
            }
            waiting.take().into_iter().for_each(&mut draw);
            if still { waiting = Some(piece) } else { draw(piece) }
        }
        waiting.into_iter().for_each(draw);
    }
}

impl Piece<'_> {
    /// 멈춰 있는 `next`를 이 조각에 이어 그려도 되는지 여부.
    fn continues(&self, next: &Self) -> bool {
        let gap = self.source.width(&(self.range.start..next.range.start.max(self.range.start)));
        std::ptr::eq(self.source, next.source)
            && self.y == next.y
            && (self.ink, self.strike, self.dotted) == (next.ink, next.strike, next.dotted)
            && (self.x + gap - next.x).abs() < 0.01
    }
}

/// 새 글의 낱말을 만든다.
struct Writer<'a> {
    layout: &'a Layout,
    source: Rc<Source>,
    size: Size,
    unfolding: bool,
    beat: Beat,
    /// 사라지는 낱말과 그 모습.
    leaving: Vec<(Exit, Bit)>,
}

impl Writer<'_> {
    fn place(&self, at: usize) -> (f32, f32) {
        let (line, x) = self.layout.place(at).unwrap_or_default();
        (x, line as f32 * self.size.line)
    }

    /// 멈춰 있는 글자들. 줄마다 하나씩이다.
    fn bits(&self, range: Range<usize>, ink: f32, struck: bool) -> Vec<Bit> {
        let bit = |piece: Range<usize>| {
            let place = self.place(piece.start);
            Bit::rest(&self.source, piece, place, ink, struck)
        };
        self.layout.pieces(range).map(bit).collect()
    }

    /// 움직이지 않는 조각.
    fn lay(&self, part: &Part, spans: &[Range<usize>]) -> Vec<Word> {
        let word = |(token, span): (&Token, &Range<usize>)| Word {
            start: span.start,
            bits: dotted(self.bits(span.clone(), ink(part, token), token.struck), token),
        };
        part.tokens.iter().zip(spans).map(word).collect()
    }

    fn write(&mut self, old: Shown, part: &Part, spans: &[Range<usize>], change: Change) -> Vec<Word> {
        let Change { kept, exits } = change;
        let mut old_words: Vec<Option<Word>> = old.words.into_iter().map(Some).collect();
        let confirmed = old.part.pending && !part.pending;
        let ink_step = Duration::from_millis((INK_MS / part.tokens.len().max(1)).min(INK_STEP_MS) as u64);

        let last_kept = kept.iter().rposition(Option::is_some);
        let added_at_end = part.tokens.len() - last_kept.map_or(0, |i| i + 1);
        let step = Duration::from_millis((FLOW_MS / added_at_end.max(1)).clamp(STEP_MS.0, STEP_MS.1) as u64);
        let mut entered = 0;
        // 앞의 낱말과 지금 낱말 사이에서 없어진 낱말의 수. 그만큼은 고친 낱말로 본다.
        let (mut previous, mut replaced) = (None::<usize>, 0);
        let mut words = Vec::with_capacity(part.tokens.len());
        for (i, (token, span)) in part.tokens.iter().zip(spans).enumerate() {
            let next_kept = kept[i..].iter().flatten().next();
            if i == 0 || kept[i - 1].is_some() {
                replaced = next_kept.copied().unwrap_or(old_words.len()) - previous.map_or(0, |p| p + 1);
            }
            let ink = ink(part, token);
            let mut bits = match kept[i] {
                Some(index) => {
                    previous = Some(index);
                    let word = old_words[index].take().unwrap_or_default();
                    let before = &old.part.tokens[index];
                    let mut bits = dotted(self.keep(word, before.word(), token, span, ink), token);
                    if before.struck != token.struck {
                        for bit in &mut bits {
                            bit.strike = Track::rest(f32::from(u8::from(token.struck)));
                            bit.ink = Track::rest(ink);
                        }
                    }
                    bits
                }
                None => {
                    let mut bits = dotted(self.bits(span.clone(), ink, token.struck), token);
                    for bit in &mut bits {
                        match () {
                            () if token.struck => bit.unfold(self.beat.start),
                            () if replaced > 0 && part.removed.is_some() => bit.rise(self.size.em, self.beat.start),
                            () if replaced > 0 || next_kept.is_some() => bit.appear(NEARLY, self.beat.start),
                            () => bit.rise(self.size.em, self.beat.start + step * entered),
                        }
                    }
                    if token.struck || replaced > 0 || next_kept.is_some() {
                        replaced = replaced.saturating_sub(usize::from(!token.struck));
                    } else {
                        entered += 1;
                    }
                    bits
                }
            };
            for bit in &mut bits {
                let wait = if confirmed { ink_step * i as u32 } else { Duration::ZERO };
                bit.ink.go(ink, Way::Ease(INK), self.beat.now + wait, self.beat.now);
            }
            words.push(Word { start: span.start, bits });
        }
        for (exit, word) in exits.into_iter().zip(old_words) {
            if let (Some(exit), Some(word)) = (exit, word) {
                self.leaving.extend(word.bits.into_iter().map(|bit| (exit, bit)));
            }
        }
        words
    }

    /// 남는 낱말을 새 자리로 보낸다. 글이 길어졌으면 늘어난 글자만 나타난다.
    fn keep(&mut self, word: Word, old: &str, token: &Token, span: &Range<usize>, ink: f32) -> Vec<Bit> {
        let same = |(a, b): &(u16, u16)| a == b;
        let length = old.encode_utf16().count();
        let mut common = old.encode_utf16().zip(token.word().encode_utf16()).take_while(same).count();
        // 여러 부호로 된 글자는 나누지 않는다. 앞부분이 같아도 다른 그림일 수 있다.
        let source = word.bits.first().map(|bit| bit.source.clone());
        let old_ends = |at: usize| at == length || source.as_ref().is_none_or(|source| source.starts(word.start + at));
        let new_ends = |at: usize| span.start + at == span.end || self.source.starts(span.start + at);
        while common > 0 && !(old_ends(common) && new_ends(common)) {
            common -= 1;
        }
        let grown = common == length;
        let mut bits: Vec<Bit> = Vec::with_capacity(word.bits.len() + 1);
        for mut bit in word.bits {
            // 낱말의 처음에서 센 자리는 글이 바뀌어도 같다.
            let (from, to) = (bit.range.start - word.start, (bit.range.end - word.start).min(common));
            if from >= to {
                continue;
            }
            let range = span.start + from..span.start + to;
            let ((x, y), (new_x, new_y)) = (bit.target(), self.place(range.start));
            let near = stays((x, y), (new_x, new_y), self.beat.sunk, self.size.em);
            // 두 줄로 나뉘거나, 다른 줄로 넘어가거나, 멀리 가면 다른 낱말 위를 가로질러 옮기지 않고 새 자리에서 나타난다.
            if self.layout.pieces(range.clone()).count() != 1 || !near && !self.unfolding {
                let gone = Bit { range: bit.range.start..word.start + to, ..bit };
                self.leaving.push((Exit::Swapped, gone));
                // 바뀐 뒷부분도 함께 나타나야 낱말이 갈라져 보이지 않는다.
                let whole = to == common;
                let mut arriving = self.bits(range.start..if whole { span.end } else { range.end }, ink, token.struck);
                arriving.iter_mut().for_each(|bit| bit.rise(self.size.em, self.beat.start));
                bits.extend(arriving);
                if whole {
                    return bits;
                }
                continue;
            }
            (bit.source, bit.range) = (self.source.clone(), range);
            bit.x.go(new_x, SNAP_WAY, self.beat.start, self.beat.now);
            bit.y.go(new_y, if self.unfolding { SNAP_WAY } else { GLIDE_WAY }, self.beat.start, self.beat.now);
            match bits.last_mut().filter(|last| last.joins(&bit, self.beat.now)) {
                Some(last) => last.range.end = bit.range.end,
                None => bits.push(bit),
            }
        }
        // 늘어난 글자는 낱말과 함께 움직이면서 나타난다. 고쳐 쓴 글자는 바로 바꾼다.
        let base = bits.last().map(|bit| (bit.x, bit.y));
        for mut bit in self.bits(span.start + common..span.end, ink, token.struck) {
            let base = base.filter(|(_, y)| y.target() == bit.y.target());
            if let Some((x, _)) = base {
                bit.x = x.shifted(bit.x.target() - x.target());
            }
            match base.filter(|(_, y)| y.end() > self.beat.now) {
                // 낱말이 문단과 반대로 가고 있으면 함께 간다.
                Some((_, y)) => {
                    bit.y = y;
                    if grown {
                        bit.appear(SMALL, self.beat.start);
                    }
                }
                None if grown => bit.rise(self.size.em, self.beat.start),
                None => {}
            }
            bits.push(bit);
        }
        bits
    }
}

impl Bit {
    /// 나란히 멈춰 있는 `next`와 합쳐도 되는지 여부.
    fn joins(&self, next: &Self, now: Duration) -> bool {
        self.range.end == next.range.start
            && self.y.target() == next.y.target()
            && self.end() <= now
            && next.end() <= now
    }
}

/// 사전의 단어로 바꿀 수 있는 말의 글자에 점선을 표시한다.
fn dotted(mut bits: Vec<Bit>, token: &Token) -> Vec<Bit> {
    bits.iter_mut().for_each(|bit| bit.dotted = token.offered);
    bits
}

/// 앱이 바로잡은 말의 글자색. 읽기 쉬우면서 옆의 글과 달라 보인다.
const GUESSED: f32 = 0.4;

/// 다 확정된 뒤의 글자색. 줄이 그어진 말과 확정되지 않은 글은 흐리고, 앱이 바로잡은 말은 옅다.
fn ink(part: &Part, token: &Token) -> f32 {
    match token {
        _ if part.pending || token.struck => 0.0,
        _ if token.guessed => GUESSED,
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests;
