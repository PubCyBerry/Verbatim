//! 화면 아래의 입력 크기 표시와 녹음 버튼.

use std::{collections::VecDeque, fmt::Write};

use js_sys::Date;
use leptos::{
    ev::{MouseEvent, PointerEvent},
    prelude::*,
};
use verbatim_core::ipc::Command;
use wasm_bindgen::JsCast;
use web_sys::Element;

use crate::{
    bridge,
    store::{LEVELS, store},
    widgets::{Icon, IconButton, icon},
};

/// 이보다 오래 누르고 있으면 push-to-talk로 보고 손을 떼는 순간 멈춘다.
const HOLD_MS: f64 = 400.0;

/// 입력 크기 막대를 그리는 높이. style.css의 `.levels`와 같아야 한다.
const HEIGHT: f32 = 44.0;

#[component]
pub fn Recorder() -> impl IntoView {
    let messages = store().messages;
    view! {
        <footer>
            <InputMeter />
            <div class="controls">
                <IconButton
                    icon=icon::DELETE
                    label="지우기"
                    disabled=Signal::derive(move || messages.with(Vec::is_empty))
                    on_press=|| bridge::send(Command::Clear)
                />
                <MicButton />
            </div>
        </footer>
    }
}

/// 듣는 동안 입력 크기를 수치와 막대로 보여 준다.
#[component]
fn InputMeter() -> impl IntoView {
    let store = store();
    let (meter, levels) = (store.meter, store.levels);
    let recording = store.watch(|s| s.recording);
    let activity = store.watch(|s| (s.replaying, s.recording, s.pending_finals));
    let speaking = Memo::new(move |_| recording.get() && meter.with(|m| m.in_speech));
    let status = move || match activity.get() {
        (true, ..) => "샘플 재생 중".to_owned(),
        (_, true, _) if speaking.get() => "음성 감지".to_owned(),
        (_, true, _) => "듣는 중".to_owned(),
        (_, _, 0) => "대기".to_owned(),
        (_, _, pending) => format!("전사 중 ({pending})"),
    };
    let numbers = move || {
        let meter = meter.get();
        let mut text = match meter.channel_db {
            Some([left, right]) => format!("L {left:.0}, R {right:.0} dB"),
            None => format!("입력 {:.0} dB", meter.input_db),
        };
        if meter.gain_db >= 0.5 {
            let _ = write!(text, ", 증폭 +{:.0} dB", meter.gain_db);
        }
        let _ = write!(text, ", 음성 확률 {:.2}", meter.prob);
        text
    };
    let bars = move |kind: Bar| move || levels.with(|levels| draw(levels, kind));
    view! {
        <div class="meter label-medium">
            <span class="status" class:speaking=speaking>{status}</span>
            <Show when=move || recording.get()><span class="numbers">{numbers}</span></Show>
        </div>
        <svg class="levels" viewBox=format!("0 0 {LEVELS} {HEIGHT}") preserveAspectRatio="none" role="img" aria-label="입력 크기">
            <path class="unused" d=bars(Bar::Unused) />
            <path class="quiet" d=bars(Bar::Quiet) />
            <path class="speech" d=bars(Bar::Speech) />
        </svg>
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Bar {
    /// 아직 값이 없는 칸.
    Unused,
    Quiet,
    /// VAD가 음성으로 본 구간.
    Speech,
}

/// 막대 가운데 `kind`에 해당하는 것만 이은 SVG 경로. 오른쪽 끝이 지금이다.
fn draw(levels: &VecDeque<(f32, bool)>, kind: Bar) -> String {
    let unused = LEVELS - levels.len();
    let mut path = String::new();
    let mut bar = |slot: usize, level: f32| {
        let half = level * HEIGHT / 2.0;
        let _ = write!(path, "M{slot}.5 {:.1}V{:.1}", HEIGHT / 2.0 - half, HEIGHT / 2.0 + half);
    };
    if kind == Bar::Unused {
        (0..unused).for_each(|slot| bar(slot, 0.0));
    } else {
        let wanted = levels.iter().enumerate().filter(|(_, (_, speech))| *speech == (kind == Bar::Speech));
        wanted.for_each(|(index, (level, _))| bar(unused + index, *level));
    }
    path
}

/// 짧게 누르면 계속 듣기(다시 누르면 멈춤), 길게 누르면 누르는 동안만 듣기.
#[component]
fn MicButton() -> impl IntoView {
    let store = store();
    let meter = store.meter;
    let recording = store.watch(|s| s.recording);
    let ready = store.watch(|s| s.ready().is_some());
    let speaking = move || recording.get() && meter.with(|m| m.in_speech);

    /// 버튼을 누르기 시작했을 때의 상태.
    #[derive(Clone, Copy)]
    struct Press {
        at: f64,
        was_recording: bool,
    }
    let press = StoredValue::new(None::<Press>);
    let down = move |event: PointerEvent| {
        if let Some(button) = event.current_target().and_then(|target| target.dyn_into::<Element>().ok()) {
            // 손가락이 버튼 밖으로 나가도 손을 떼는 것을 알 수 있게 한다.
            let _ = button.set_pointer_capture(event.pointer_id());
        }
        let was_recording = recording.get_untracked();
        press.set_value(Some(Press { at: Date::now(), was_recording }));
        if !was_recording {
            bridge::send(Command::Start);
        }
    };
    let up = move |canceled: bool| {
        let Some(Press { at, was_recording }) = press.get_value() else { return };
        press.set_value(None);
        let held = Date::now() - at >= HOLD_MS;
        if if was_recording { !canceled } else { canceled || held } {
            bridge::send(Command::Stop);
        }
    };
    // 화면 낭독기나 키보드로 누르면 pointer 이벤트 없이 click만 온다.
    let click = move |event: MouseEvent| {
        if event.detail() == 0 {
            bridge::send(if recording.get_untracked() { Command::Stop } else { Command::Start });
        }
    };
    view! {
        <button
            class="mic"
            class:recording=recording
            class:speaking=speaking
            disabled=move || !ready.get()
            aria-label=move || if recording.get() { "받아쓰기 멈춤" } else { "받아쓰기 시작" }
            on:pointerdown=down
            on:pointerup=move |_| up(false)
            on:pointercancel=move |_| up(true)
            on:click=click
            on:contextmenu=|event| event.prevent_default()
        >
            <span><Icon path=Signal::derive(move || if recording.get() { icon::STOP } else { icon::MIC }) /></span>
        </button>
    }
}
