//! log-mel을 읽어 40 ms마다 값 한 행을 내는 encoder. 언어마다 구조가 다르다.

use std::sync::atomic::AtomicBool;

use super::{file::File, zapformer::Zapformer, zipformer::Zipformer};
use crate::{Result, kernels::Pool};

pub enum Encoder {
    Zapformer(Box<Zapformer>),
    Zipformer(Box<Zipformer>),
}

impl Encoder {
    /// `language`는 파일에 있는 언어의 순서다.
    pub fn load(file: &File, pool: &mut Pool, language: usize) -> Result<Self> {
        Ok(match file.setting("arch") {
            Some("zapformer") => Self::Zapformer(Box::new(Zapformer::load(file, pool, language)?)),
            None => Self::Zipformer(Box::new(Zipformer::load(file, pool, language)?)),
            Some(other) => return Err(format!("unsupported TinyASR encoder: {other}").into()),
        })
    }

    /// 출력 한 행의 크기.
    pub fn width(&self) -> usize {
        match self {
            Self::Zapformer(encoder) => encoder.width(),
            Self::Zipformer(encoder) => encoder.width(),
        }
    }

    /// 계산에 쓰는 메모리를 돌려준다.
    pub fn trim(&mut self) {
        match self {
            Self::Zapformer(encoder) => encoder.trim(),
            Self::Zipformer(encoder) => encoder.trim(),
        }
    }

    /// 다시 놓은 가중치의 바이트 수.
    pub fn size(&self) -> usize {
        match self {
            Self::Zapformer(encoder) => encoder.size(),
            Self::Zipformer(encoder) => encoder.size(),
        }
    }

    /// log-mel(`[프레임][BINS]`)을 계산해 `[프레임][width]`를 돌려준다. 음성이 너무 짧으면 비어 있다. `stop`이 켜지면 층
    /// 사이에서 멈추고 `None`을 돌려준다.
    pub fn run(&mut self, pool: &mut Pool, mel: &[f32], stop: &AtomicBool) -> Option<&[f32]> {
        match self {
            Self::Zapformer(encoder) => encoder.run(pool, mel, stop),
            Self::Zipformer(encoder) => encoder.run(pool, mel, stop),
        }
    }
}
