/// 스트림 시작부터 센 절대 샘플 위치로 읽는 오디오 버퍼.
///
/// 뒤에 계속 붙이고([`append`](Self::append)) 앞쪽은 필요 없어지면 버린다([`drop_before`](Self::drop_before)).
#[derive(Debug, Default)]
pub struct AudioBuffer {
    data: Vec<f32>,
    start: u64,
}

impl AudioBuffer {
    /// 버퍼가 가지고 있는 첫 샘플의 절대 위치.
    pub fn start_sample(&self) -> u64 {
        self.start
    }

    /// 마지막 샘플 다음 위치. 지금까지 받은 전체 샘플 수와 같다.
    pub fn end_sample(&self) -> u64 {
        self.start + self.data.len() as u64
    }

    pub fn append(&mut self, samples: &[f32]) {
        self.data.extend_from_slice(samples);
    }

    /// `from`부터 `to` 앞까지 복사한다. 버퍼에 없는 부분은 잘라 낸다.
    pub fn copy_range(&self, from: u64, to: u64) -> Vec<f32> {
        let from = from.clamp(self.start, self.end_sample());
        let to = to.clamp(from, self.end_sample());
        self.data[(from - self.start) as usize..(to - self.start) as usize].to_vec()
    }

    /// `sample` 이전 샘플을 버린다.
    pub fn drop_before(&mut self, sample: u64) {
        let drop = sample.min(self.end_sample()).saturating_sub(self.start);
        self.data.drain(..drop as usize);
        self.start += drop;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(from: usize, n: usize) -> Vec<f32> {
        (from..from + n).map(|v| v as f32).collect()
    }

    #[test]
    fn reads_by_absolute_position() {
        let mut b = AudioBuffer::default();
        b.append(&ramp(0, 10));
        b.append(&ramp(10, 10));
        assert_eq!(b.end_sample(), 20);
        assert_eq!(b.copy_range(5, 15), ramp(5, 10));
    }

    #[test]
    fn dropped_samples_keep_later_positions_stable() {
        let mut b = AudioBuffer::default();
        b.append(&ramp(0, 20));
        b.drop_before(8);
        assert_eq!(b.start_sample(), 8);
        assert_eq!(b.end_sample(), 20);
        assert_eq!(b.copy_range(10, 15), ramp(10, 5));
        b.append(&ramp(20, 5));
        assert_eq!(b.copy_range(18, 25), ramp(18, 7));
    }

    #[test]
    fn range_outside_the_buffer_is_clipped() {
        let mut b = AudioBuffer::default();
        b.append(&ramp(0, 10));
        b.drop_before(4);
        assert_eq!(b.copy_range(0, 100), ramp(4, 6));
        assert!(b.copy_range(50, 60).is_empty());
        b.drop_before(1000);
        assert_eq!(b.start_sample(), 10);
        assert!(b.copy_range(0, 100).is_empty());
    }
}
