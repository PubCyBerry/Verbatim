//! 앞의 토큰에서 남겨 두는 것: 선형 attention의 상태와 합성곱의 입력, attention의 압축한 key.
//!
//! 압축한 key는 버리지 않으므로 어디로든 되돌릴 수 있다. 선형 attention의 상태는 되돌릴 수 없어서 [`REWIND`]토큰 앞의
//! 상태를 하나 더 두고, 그 뒤의 갱신을 남겨 두었다가 다시 한다. 그보다 멀리 되돌릴 때는 [`State::mark`]로 저장해 둔
//! 자리나 처음으로 간다.

use super::{config::Config, linear::Update};
use crate::prefix::{Saved, put_floats, put_halves};

/// 언제나 되돌릴 수 있는 토큰의 수.
pub const REWIND: usize = 16;
/// 한 번에 계산하는 토큰의 수.
pub const BATCH: usize = 32;
/// 압축한 key를 늘리는 단위.
const ROOM: usize = 256;

pub struct State {
    /// 선형 attention의 지금 상태. `[선형 층][head][value][key]`
    pub live: Vec<f32>,
    /// 토큰 `base_len`개를 읽은 상태.
    pub base: Vec<f32>,
    pub base_len: usize,
    /// `live`가 지금 자리의 상태가 아니어서 `base`에서 다시 만들어야 하는지 여부.
    pub is_stale: bool,
    /// 최근 토큰의 갱신. `[선형 층][REWIND][head][갱신]`이고 `t`번째 토큰은 `t % REWIND`번째 줄에 있다.
    pub updates: Vec<f32>,
    /// 최근 토큰의 합성곱 입력. `[선형 층][inputs_kept][3 * linear_size]`이고 줄을 고르는 방법은 같다.
    pub inputs: Vec<f32>,
    pub inputs_kept: usize,
    /// 압축한 key. `[attention 층][room][kept_width]`. 메모리를 줄이려고 half로 둔다.
    pub keys: Vec<u16>,
    pub room: usize,
    pub len: usize,
    mark: Option<Mark>,
    sizes: Sizes,
}

#[derive(Clone, Copy)]
struct Sizes {
    linear_layers: usize,
    layers: usize,
    heads: usize,
    /// head 하나의 key와 value의 크기.
    width: usize,
    /// 합성곱 한 번이 읽는, 지금 토큰 앞의 입력 수.
    before: usize,
    kept: usize,
    max_tokens: usize,
}

/// 저장해 둔 자리. 압축한 key는 그 뒤의 토큰이 덮어쓰지 않으므로 저장하지 않는다.
struct Mark {
    len: usize,
    live: Vec<f32>,
    /// `[선형 층][before][3 * linear_size]`. 글의 앞보다 앞인 줄은 0이다.
    inputs: Vec<f32>,
}

impl State {
    pub fn new(c: &Config) -> Self {
        let linear_layers = c.linear.iter().filter(|linear| **linear).count();
        Self {
            live: Vec::new(),
            base: Vec::new(),
            base_len: 0,
            is_stale: false,
            updates: Vec::new(),
            inputs: Vec::new(),
            inputs_kept: REWIND + c.taps - 1,
            keys: Vec::new(),
            room: 0,
            len: 0,
            mark: None,
            sizes: Sizes {
                linear_layers,
                layers: c.linear.len() - linear_layers,
                heads: c.linear_heads,
                width: c.linear_width,
                before: c.taps - 1,
                kept: c.kept_width(),
                max_tokens: c.max_tokens,
            },
        }
    }

    /// `count`개를 더 넣을 자리를 만든다.
    pub fn reserve(&mut self, count: usize) {
        let s = self.sizes;
        self.live.resize(s.linear_layers * s.state(), 0.0);
        self.base.resize(self.live.len(), 0.0);
        self.updates.resize(s.linear_layers * REWIND * s.update(), 0.0);
        self.inputs.resize(s.linear_layers * self.inputs_kept * s.input(), 0.0);
        let len = self.len + count;
        if len <= self.room {
            return;
        }
        let room = len.next_multiple_of(ROOM).min(s.max_tokens);
        let mut keys = vec![0; s.layers * room * s.kept];
        let used = self.len * s.kept;
        for (new, old) in keys.chunks_exact_mut(room * s.kept).zip(self.keys.chunks_exact((self.room * s.kept).max(1)))
        {
            new[..used].copy_from_slice(&old[..used]);
        }
        (self.keys, self.room) = (keys, room);
    }

    /// 토큰 `count`개를 더 넣은 뒤에 `base`가 가 있을 자리.
    pub fn next_base(&self, count: usize) -> usize {
        self.base_len.max((self.len + count).saturating_sub(REWIND))
    }

    /// 토큰 `count`개를 계산해 넣었다.
    pub fn follow(&mut self, count: usize) {
        self.base_len = self.next_base(count);
        self.len += count;
        self.is_stale = false;
    }

    /// 지금 자리를 저장한다. 앞서 저장한 자리는 버린다.
    pub fn mark(&mut self) {
        self.reserve(0);
        self.settle();
        let s = self.sizes;
        let mut inputs = vec![0.0; s.linear_layers * s.before * s.input()];
        for (layer, out) in inputs.chunks_exact_mut((s.before * s.input()).max(1)).enumerate() {
            for (index, out) in out.chunks_exact_mut(s.input()).enumerate() {
                if let Some(token) = (self.len + index).checked_sub(s.before) {
                    out.copy_from_slice(&self.inputs[self.input_at(layer, token)]);
                }
            }
        }
        self.mark = Some(Mark { len: self.len, live: self.live.clone(), inputs });
    }

    /// 앞의 토큰 `len`개만 남긴다. 그만큼 되돌리지 못하면 저장해 둔 자리나 처음으로 가고, 남은 토큰 수를 돌려준다.
    pub fn truncate(&mut self, len: usize) -> usize {
        if len >= self.len {
            return self.len;
        }
        if len >= self.base_len {
            self.len = len;
            self.is_stale = true;
        } else if self.mark.as_ref().is_some_and(|mark| mark.len <= len) {
            self.restore();
        } else {
            self.live.fill(0.0);
            self.base.fill(0.0);
            (self.len, self.base_len, self.is_stale) = (0, 0, false);
        }
        // 저장해 둔 자리 뒤의 key가 바뀌면 그 자리로 갈 수 없다.
        self.mark = self.mark.take().filter(|mark| mark.len <= self.len);
        self.len
    }

    fn restore(&mut self) {
        let Some(mark) = self.mark.take() else { return };
        let s = self.sizes;
        self.live.copy_from_slice(&mark.live);
        self.base.copy_from_slice(&mark.live);
        for (layer, saved) in mark.inputs.chunks_exact((s.before * s.input()).max(1)).enumerate() {
            for (index, saved) in saved.chunks_exact(s.input()).enumerate() {
                if let Some(token) = (mark.len + index).checked_sub(s.before) {
                    let at = self.input_at(layer, token);
                    self.inputs[at].copy_from_slice(saved);
                }
            }
        }
        (self.len, self.base_len, self.is_stale) = (mark.len, mark.len, false);
        self.mark = Some(mark);
    }

    /// `live`를 지금 자리의 상태로 만든다.
    fn settle(&mut self) {
        if !self.is_stale {
            return;
        }
        self.live.copy_from_slice(&self.base);
        let s = self.sizes;
        let size = Update::size(s.width);
        for (part, state) in self.live.chunks_exact_mut(s.width * s.width).enumerate() {
            let (layer, head) = (part / s.heads, part % s.heads);
            for token in self.base_len..self.len {
                let at = (layer * REWIND + token % REWIND) * s.update() + head * size;
                Update::of(&self.updates[at..at + size], s.width).apply(state);
            }
        }
        self.is_stale = false;
    }

    fn input_at(&self, layer: usize, token: usize) -> std::ops::Range<usize> {
        let (row, size) = (layer * self.inputs_kept + token % self.inputs_kept, self.sizes.input());
        row * size..(row + 1) * size
    }

    /// 방금 [`mark`](Self::mark)한 자리의 상태를 쓴다.
    pub fn save(&self, out: &mut Vec<u8>) {
        let mark = self.mark.as_ref().filter(|mark| mark.len == self.len).expect("the state is marked here");
        for layer in self.keys.chunks_exact((self.room * self.sizes.kept).max(1)) {
            put_halves(out, &layer[..self.len * self.sizes.kept]);
        }
        put_floats(out, &mark.live);
        put_floats(out, &mark.inputs);
    }

    /// [`save`](Self::save)가 쓴, 토큰 `len`개를 읽은 상태를 올린다.
    pub fn load(&mut self, len: usize, saved: &mut Saved) -> Option<()> {
        self.clear();
        self.reserve(len);
        let s = self.sizes;
        for layer in self.keys.chunks_exact_mut((self.room * s.kept).max(1)) {
            saved.halves(&mut layer[..len * s.kept])?;
        }
        let mut mark =
            Mark { len, live: vec![0.0; self.live.len()], inputs: vec![0.0; s.linear_layers * s.before * s.input()] };
        saved.floats(&mut mark.live)?;
        saved.floats(&mut mark.inputs)?;
        saved.end()?;
        self.mark = Some(mark);
        self.restore();
        Some(())
    }

    /// 메모리를 돌려주고 처음으로 간다.
    pub fn clear(&mut self) {
        (self.live, self.base, self.updates, self.inputs) = Default::default();
        (self.keys, self.room, self.mark) = Default::default();
        (self.len, self.base_len, self.is_stale) = (0, 0, false);
    }

    pub fn bytes(&self) -> usize {
        let mark = self.mark.as_ref().map_or(0, |mark| mark.live.len() + mark.inputs.len());
        let floats = [&self.live, &self.base, &self.updates, &self.inputs].map(Vec::len).iter().sum::<usize>() + mark;
        floats * size_of::<f32>() + size_of_val(&self.keys[..])
    }
}

impl Sizes {
    /// 선형 attention 층 하나의 상태.
    fn state(self) -> usize {
        self.heads * self.width * self.width
    }

    /// 토큰 하나가 층 하나의 상태를 바꾸는 갱신.
    fn update(self) -> usize {
        self.heads * Update::size(self.width)
    }

    /// 토큰 하나가 층 하나의 합성곱에 넣는 입력: query, key, value.
    fn input(self) -> usize {
        3 * self.heads * self.width
    }
}
