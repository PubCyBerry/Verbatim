//! 언어 모델이 앞의 토큰에서 남겨 두는 것: attention의 key와 value, 합성곱의 입력.
//!
//! 모든 토큰을 읽는 층의 key와 value는 모두 남긴다. 창만 읽는 층의 key와 value, 합성곱의 입력은 마지막 몇 토큰만 읽으므로 그만큼만
//! 남긴다. 남긴 것보다 멀리 되돌릴 때는 [`State::mark`]로 저장해 둔 자리나 처음으로 간다.

use crate::prefix::{Saved, put_floats, put_halves};

/// 언제나 되돌릴 수 있는 토큰의 수.
pub const REWIND: usize = 32;
/// 한 번에 계산하는 토큰의 수.
pub const BATCH: usize = 64;
/// 모두 남기는 key와 value를 늘리는 단위.
const ROOM: usize = 256;

/// 마지막 토큰들의 값만 남기는 배열. `[part][rows][width]`이고 줄은 토큰의 차례다.
///
/// 앞의 `keep`줄은 지금 토큰을 계산할 때 읽는 앞의 토큰이다. 글이 그보다 짧으면 0으로 채워져 있다.
pub struct Recent<T> {
    pub data: Vec<T>,
    parts: usize,
    width: usize,
    keep: usize,
}

impl<T: Copy + Default> Recent<T> {
    fn new(parts: usize, width: usize, keep: usize) -> Self {
        Self { data: Vec::new(), parts, width, keep }
    }

    pub fn rows(&self) -> usize {
        self.keep + REWIND + BATCH
    }

    /// `part`에서 지금 토큰의 값을 쓸 줄. `extra`는 [`State::extra`]다.
    pub fn row(&self, part: usize, extra: usize) -> usize {
        part * self.rows() + self.keep + extra
    }

    /// 마지막 `rows`줄을 맨 앞으로 옮긴다. 채워진 줄은 `filled`개다.
    fn shift(&mut self, filled: usize, rows: usize) {
        let (size, width) = (self.rows() * self.width, self.width);
        for part in self.data.chunks_exact_mut(size) {
            part.copy_within((filled - rows) * width..filled * width, 0);
        }
    }

    /// part마다 마지막 `keep`줄.
    fn tail(&self, extra: usize) -> Vec<T> {
        let range = extra * self.width..(extra + self.keep) * self.width;
        self.data.chunks_exact(self.rows() * self.width).flat_map(|part| &part[range.clone()]).copied().collect()
    }

    /// 앞의 `keep`줄을 `tail`로 채운다. 없으면 0으로 채운다.
    fn restore(&mut self, tail: Option<&[T]>) {
        let (size, keep) = (self.rows() * self.width, self.keep * self.width);
        for (index, part) in self.data.chunks_exact_mut(size).enumerate() {
            match tail {
                Some(tail) => part[..keep].copy_from_slice(&tail[index * keep..][..keep]),
                None => part[..keep].fill(T::default()),
            }
        }
    }

    fn bytes(&self) -> usize {
        size_of_val(&self.data[..])
    }
}

/// 남기는 값의 모양. attention에서 `count`는 (층, kv_head)의 수, `width`는 head의 크기다.
#[derive(Clone, Copy)]
pub struct Part {
    pub count: usize,
    pub width: usize,
}

pub struct State {
    /// 모든 토큰을 읽는 층의 key와 value. `[층][kv_head][room][head_width]`. 메모리를 줄이려고 half로 둔다.
    pub keys: Vec<u16>,
    pub values: Vec<u16>,
    pub room: usize,
    /// 창만 읽는 층의 key와 value. part는 (층, kv_head)다.
    pub recent_keys: Recent<u16>,
    pub recent_values: Recent<u16>,
    /// 합성곱의 입력. part는 층이다.
    pub inputs: Recent<f32>,
    /// `Recent`마다 `keep`줄 뒤에 더 채워진 줄의 수. 모두 같다.
    pub extra: usize,
    pub len: usize,
    mark: Option<Mark>,
    full: Part,
    max_tokens: usize,
}

/// key와 value가 놓인 모양. (층, kv_head)마다 이어져 있다.
#[derive(Clone, Copy)]
pub struct Cache {
    /// (층, kv_head) 하나가 차지하는 줄의 수.
    pub rows: usize,
    /// 그 안에서 지금 토큰의 값을 쓸 줄.
    pub next: usize,
    /// 지금 토큰까지 세어 읽는 토큰의 한도.
    pub reach: usize,
}

/// 저장해 둔 자리. 모두 남기는 key와 value는 그 뒤의 토큰이 덮어쓰지 않으므로 저장하지 않는다.
struct Mark {
    len: usize,
    keys: Vec<u16>,
    values: Vec<u16>,
    inputs: Vec<f32>,
}

impl State {
    /// `full`은 모든 토큰을 읽는 층, `window`는 지금 토큰까지 `reach`개를 읽는 층의 key와 value다. `inputs`는 지금 토큰까지 `taps`개를
    /// 읽는 합성곱의 입력이고, 합성곱이 없으면 `count`가 0이다.
    pub fn new(full: Part, window: Part, reach: usize, inputs: Part, taps: usize, max_tokens: usize) -> Self {
        let recent = || Recent::new(window.count, window.width, reach - 1);
        Self {
            keys: Vec::new(),
            values: Vec::new(),
            room: 0,
            recent_keys: recent(),
            recent_values: recent(),
            inputs: Recent::new(inputs.count, inputs.width, taps - 1),
            extra: 0,
            len: 0,
            mark: None,
            full,
            max_tokens,
        }
    }

    /// `count`개를 더 넣을 자리를 만든다.
    pub fn reserve(&mut self, count: usize) {
        self.reserve_full(self.len + count);
        for recent in [&mut self.recent_keys, &mut self.recent_values] {
            recent.data.resize(recent.parts * recent.rows() * recent.width, 0);
        }
        let inputs = &mut self.inputs;
        inputs.data.resize(inputs.parts * inputs.rows() * inputs.width, 0.0);
        if self.extra + count > REWIND + BATCH {
            let extra = self.extra.min(REWIND);
            for recent in [&mut self.recent_keys, &mut self.recent_values] {
                recent.shift(recent.keep + self.extra, recent.keep + extra);
            }
            self.inputs.shift(self.inputs.keep + self.extra, self.inputs.keep + extra);
            self.extra = extra;
        }
    }

    fn reserve_full(&mut self, len: usize) {
        if len <= self.room {
            return;
        }
        let room = len.next_multiple_of(ROOM).min(self.max_tokens);
        let [old, new, used] = [self.room, room, self.len].map(|tokens| tokens * self.full.width);
        for values in [&mut self.keys, &mut self.values] {
            let mut moved = vec![0; self.full.count * new];
            for part in 0..self.full.count {
                moved[part * new..][..used].copy_from_slice(&values[part * old..][..used]);
            }
            *values = moved;
        }
        self.room = room;
    }

    /// 모든 토큰을 읽는 층과 창만 읽는 층의 key와 value.
    pub fn caches(&self) -> [Cache; 2] {
        let recent = &self.recent_keys;
        [
            Cache { rows: self.room, next: self.len, reach: usize::MAX },
            Cache { rows: recent.rows(), next: recent.row(0, self.extra), reach: recent.keep + 1 },
        ]
    }

    /// 한 번에 읽는 key의 수의 한도.
    pub fn most_keys(&self) -> usize {
        self.room.max(self.recent_keys.keep + 1)
    }

    /// 토큰 `count`개의 값을 모두 썼다.
    pub fn push(&mut self, count: usize) {
        self.len += count;
        self.extra += count;
    }

    /// 지금 자리를 저장한다. 앞서 저장한 자리는 버린다.
    pub fn mark(&mut self) {
        self.mark = Some(Mark {
            len: self.len,
            keys: self.recent_keys.tail(self.extra),
            values: self.recent_values.tail(self.extra),
            inputs: self.inputs.tail(self.extra),
        });
    }

    /// 앞의 토큰 `len`개만 남긴다. 그만큼 되돌리지 못하면 저장해 둔 자리나 처음으로 가고, 남은 토큰 수를 돌려준다.
    pub fn truncate(&mut self, len: usize) -> usize {
        let drop = self.len.saturating_sub(len);
        if drop <= self.extra {
            self.extra -= drop;
            self.len -= drop;
        } else {
            let mark = self.mark.as_ref().filter(|mark| mark.len <= len);
            self.recent_keys.restore(mark.map(|mark| &mark.keys[..]));
            self.recent_values.restore(mark.map(|mark| &mark.values[..]));
            self.inputs.restore(mark.map(|mark| &mark.inputs[..]));
            (self.len, self.extra) = (mark.map_or(0, |mark| mark.len), 0);
        }
        // 저장해 둔 자리 앞으로 갔으면 그 뒤의 key와 value가 바뀌므로 다시 쓸 수 없다.
        self.mark = self.mark.take().filter(|mark| mark.len <= self.len);
        self.len
    }

    /// 방금 [`mark`](Self::mark)한 자리의 상태를 쓴다.
    pub fn save(&self, out: &mut Vec<u8>) {
        let mark = self.mark.as_ref().filter(|mark| mark.len == self.len).expect("the state is marked here");
        for values in [&self.keys, &self.values] {
            for part in values.chunks_exact((self.room * self.full.width).max(1)) {
                put_halves(out, &part[..self.len * self.full.width]);
            }
        }
        put_halves(out, &mark.keys);
        put_halves(out, &mark.values);
        put_floats(out, &mark.inputs);
    }

    /// [`save`](Self::save)가 쓴, 토큰 `len`개를 읽은 상태를 올린다.
    pub fn load(&mut self, len: usize, saved: &mut Saved) -> Option<()> {
        self.clear();
        self.reserve_full(len);
        self.reserve(0);
        for values in [&mut self.keys, &mut self.values] {
            for part in values.chunks_exact_mut((self.room * self.full.width).max(1)) {
                saved.halves(&mut part[..len * self.full.width])?;
            }
        }
        let size = |parts: usize, keep: usize, width: usize| parts * keep * width;
        let (keys, inputs) = (&self.recent_keys, &self.inputs);
        let mut mark = Mark {
            len,
            keys: vec![0; size(keys.parts, keys.keep, keys.width)],
            values: vec![0; size(keys.parts, keys.keep, keys.width)],
            inputs: vec![0.0; size(inputs.parts, inputs.keep, inputs.width)],
        };
        saved.halves(&mut mark.keys)?;
        saved.halves(&mut mark.values)?;
        saved.floats(&mut mark.inputs)?;
        saved.end()?;
        self.recent_keys.restore(Some(&mark.keys));
        self.recent_values.restore(Some(&mark.values));
        self.inputs.restore(Some(&mark.inputs));
        (self.len, self.extra, self.mark) = (len, 0, Some(mark));
        Some(())
    }

    /// 메모리를 돌려주고 처음으로 간다.
    pub fn clear(&mut self) {
        (self.keys, self.values, self.inputs.data) = (Vec::new(), Vec::new(), Vec::new());
        (self.recent_keys.data, self.recent_values.data) = (Vec::new(), Vec::new());
        (self.room, self.len, self.extra, self.mark) = (0, 0, 0, None);
    }

    pub fn bytes(&self) -> usize {
        let mark = self.mark.as_ref().map_or(0, |m| size_of_val(&m.inputs[..]) + 2 * size_of_val(&m.keys[..]));
        2 * (size_of_val(&self.keys[..]) + self.recent_keys.bytes()) + self.inputs.bytes() + mark
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 토큰마다 차례(1부터)를 값으로 쓰는 상태. 합성곱은 앞의 6개, 창은 앞의 9개를 읽는다.
    fn state() -> State {
        State {
            keys: Vec::new(),
            values: Vec::new(),
            room: 0,
            recent_keys: Recent::new(2, 1, 9),
            recent_values: Recent::new(2, 1, 9),
            inputs: Recent::new(1, 1, 6),
            extra: 0,
            len: 0,
            mark: None,
            full: Part { count: 1, width: 1 },
            max_tokens: 1000,
        }
    }

    fn push(s: &mut State, count: usize) {
        s.reserve(count);
        for token in 0..count {
            let value = s.len + token + 1;
            let at = s.inputs.row(0, s.extra + token);
            s.inputs.data[at] = value as f32;
            s.keys[s.len + token] = value as u16;
            for part in 0..2 {
                let at = s.recent_keys.row(part, s.extra + token);
                s.recent_keys.data[at] = value as u16;
                s.recent_values.data[at] = value as u16 + 1;
            }
        }
        s.push(count);
    }

    /// 다음 토큰이 읽을 값이 맞는지 확인한다.
    fn check(s: &State) {
        let before = |count: usize| (0..count).map(move |i| (s.len + i + 1).saturating_sub(count));
        assert_eq!(s.inputs.tail(s.extra), before(6).map(|value| value as f32).collect::<Vec<_>>(), "{}", s.len);
        let keys: Vec<u16> = before(9).map(|value| value as u16).collect();
        assert_eq!(s.recent_keys.tail(s.extra), [&keys[..], &keys].concat(), "{}", s.len);
        assert!(s.keys.iter().take(s.len).zip(1..).all(|(&key, value)| key == value));
    }

    #[test]
    fn the_recent_values_follow_every_rewind() {
        let mut s = state();
        push(&mut s, 3);
        check(&s);
        assert_eq!(s.truncate(1), 1);
        check(&s);
        push(&mut s, 49);
        s.mark();
        for _ in 0..5 {
            push(&mut s, BATCH);
            check(&s);
            let len = s.len - REWIND;
            assert_eq!(s.truncate(len), len);
            check(&s);
        }
        // 멀리 되돌리면 저장해 둔 자리로 간다.
        assert_eq!(s.truncate(60), 50);
        check(&s);
        push(&mut s, BATCH);
        assert_eq!(s.truncate(50), 50);
        check(&s);
        push(&mut s, BATCH);
        push(&mut s, BATCH);
        // 저장해 둔 자리보다 앞이면 처음으로 간다. 그 뒤에는 저장해 둔 자리를 쓰지 않는다.
        assert_eq!(s.truncate(49), 0);
        check(&s);
        for _ in 0..3 {
            push(&mut s, BATCH);
        }
        check(&s);
        assert_eq!(s.truncate(60), 0);
        check(&s);
    }
}
