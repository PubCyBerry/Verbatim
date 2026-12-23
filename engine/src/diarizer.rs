//! 화자 구분 모델(Nemotron 3 Diarization).

use std::{
    path::Path,
    ptr::{self, NonNull},
};

use verbatim_core::{
    audio::{SAMPLE_RATE, samples_to_ms},
    speaker::{SpeakerTurn, clean_turns},
};

use crate::{
    Result,
    cpp::{check, init, init_struct, path_text, sys},
};

/// 구간마다 뒤에 붙이는 침묵. 모델은 encoder 프레임이 다 차야 실행되고 mel 계산은 창의 절반을 남겨 두므로,
/// 침묵이 없으면 구간의 마지막 100 ms가 다음 구간과 함께 처리된다.
const PAD_SAMPLES: usize = SAMPLE_RATE / 5;

/// 구간을 말한 순서대로 넣으면 앞선 구간의 화자를 기억해 같은 사람에게 같은 번호를 준다.
/// 번호는 처음 말한 순서대로 1부터 붙는다.
pub struct Diarizer {
    model: NonNull<sys::transcribe_model>,
    session: NonNull<sys::transcribe_diarize_session>,
    max_speakers: usize,
    /// 스트림에 넣은 샘플 수. 다음 구간이 시작하는 위치다.
    fed: usize,
    scratch: Vec<f32>,
}

// SAFETY: 세션은 한 번에 한 스레드에서만 쓰면 되고, 모든 호출이 &mut self를 거친다.
unsafe impl Send for Diarizer {}

impl Diarizer {
    pub fn open(path: &Path, threads: usize) -> Result<Self> {
        init()?;
        let model = open_model(path).map_err(|e| format!("diarization model load failed: {e}"))?;
        let mut info = init_struct(sys::transcribe_diarize_info_init);
        let mut params = init_struct(sys::transcribe_diarize_session_params_init);
        params.n_threads = threads as i32;
        let mut session = ptr::null_mut();
        // SAFETY: model은 방금 연 모델이고 나머지 인자는 호출이 끝날 때까지 살아 있다.
        let opened = unsafe {
            check(sys::transcribe_diarize_get_info(model.as_ptr(), &mut info))
                .and_then(|()| check(sys::transcribe_diarize_session_init(model.as_ptr(), &params, &mut session)))
        };
        let Some(session) = NonNull::new(session) else {
            // SAFETY: 세션을 만들지 못했으므로 모델을 쓰는 곳이 없다.
            unsafe { sys::transcribe_model_free(model.as_ptr()) };
            return Err(format!("diarization session init failed: {}", opened.err().unwrap_or_default()));
        };
        let mut diarizer =
            Self { model, session, max_speakers: info.max_speakers as usize, fed: 0, scratch: Vec::new() };
        diarizer.reset()?;
        Ok(diarizer)
    }

    /// 모델이 구분할 수 있는 화자 수.
    pub fn max_speakers(&self) -> usize {
        self.max_speakers
    }

    /// 구간 하나에서 누가 말했는지 구한다. 모델이 화자를 정하지 못하면 비어 있다.
    ///
    /// 실패하면 화자 번호가 처음부터 다시 매겨진다.
    pub fn label(&mut self, pcm: &[f32]) -> Result<Vec<SpeakerTurn>> {
        self.scratch.clear();
        self.scratch.extend_from_slice(pcm);
        self.scratch.resize(pcm.len() + PAD_SAMPLES, 0.0);
        let session = self.session.as_ptr();
        // SAFETY: scratch는 호출이 끝날 때까지 바뀌지 않는다.
        let run = unsafe {
            check(sys::transcribe_diarize_stream_feed(session, self.scratch.as_ptr(), self.scratch.len() as i32))
                .and_then(|()| check(sys::transcribe_diarize_stream_sync(session)))
        };
        if let Err(e) = run {
            // 실패한 스트림은 더 쓸 수 없으므로 다음 구간을 위해 새로 시작한다.
            self.reset()?;
            return Err(format!("diarization failed: {e}"));
        }

        let start = samples_to_ms(self.fed) as i64;
        let end = samples_to_ms(self.fed + pcm.len()) as i64;
        self.fed += self.scratch.len();
        // SAFETY: 결과는 다음 실행까지 세션에 남아 있고 여기서 복사한다.
        let turns = unsafe {
            (0..sys::transcribe_diarize_n_segments(session)).filter_map(|index| {
                let mut turn = init_struct(sys::transcribe_speaker_segment_init);
                check(sys::transcribe_diarize_get_segment(session, index, &mut turn)).ok()?;
                let (from, to) = (turn.t0_ms.max(start), turn.t1_ms.min(end));
                (turn.speaker_id > 0 && from < to).then(|| SpeakerTurn {
                    speaker: turn.speaker_id,
                    start_ms: from - start,
                    end_ms: to - start,
                })
            })
        };
        Ok(clean_turns(turns.collect()))
    }

    /// 지금까지의 화자를 잊는다. 다음에 처음 말하는 화자가 다시 1번이 된다.
    pub fn reset(&mut self) -> Result<()> {
        let mut family = init_struct(sys::transcribe_nemotron3_diar_diarize_ext_init);
        // 구간마다 stream_sync로 실행하므로 preset의 조각 길이는 쓰이지 않는다. 화자 정보 옆에 두는 문맥이
        // 가장 짧아 한 번 실행하는 비용이 가장 적은 preset을 고른다.
        family.preset = sys::transcribe_nemotron3_diar_preset::TRANSCRIBE_NEMOTRON3_DIAR_PRESET_VERY_HIGH_LATENCY;
        let mut params = init_struct(sys::transcribe_diarize_params_init);
        params.family = &family.ext;
        self.fed = 0;
        // SAFETY: 인자는 모두 호출이 끝날 때까지 살아 있다.
        check(unsafe { sys::transcribe_diarize_stream_begin(self.session.as_ptr(), &params) })
    }
}

impl Drop for Diarizer {
    fn drop(&mut self) {
        // SAFETY: 둘 다 이 객체만 갖고 있고, 세션을 먼저 닫는다.
        unsafe {
            sys::transcribe_diarize_session_free(self.session.as_ptr());
            sys::transcribe_model_free(self.model.as_ptr());
        }
    }
}

/// 모델을 CPU에 올린다.
fn open_model(path: &Path) -> Result<NonNull<sys::transcribe_model>> {
    let mut params = init_struct(sys::transcribe_model_load_params_init);
    params.backend = sys::transcribe_backend_request::TRANSCRIBE_BACKEND_CPU;
    let path = path_text(path)?;
    let mut model = ptr::null_mut();
    // SAFETY: 인자는 모두 호출이 끝날 때까지 살아 있다.
    check(unsafe { sys::transcribe_model_load_file(path.as_ptr(), &params, &mut model) })?;
    NonNull::new(model).ok_or_else(|| "no model returned".to_owned())
}
