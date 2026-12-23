//! 설정 패널.

use leptos::prelude::*;
use verbatim_core::{
    audio::{MAX_GAIN_DB, SAMPLE_RATE},
    catalog, fmt,
    ipc::Command,
    partial,
    settings::Change,
    state::{FileState, Transfer, WordSource},
    vad::VadConfig,
};

use crate::{
    bridge,
    overlay::{Confirm, Sheet},
    store::store,
    widgets::TextButton,
};

#[component]
pub fn SettingsSheet(open: RwSignal<bool>) -> impl IntoView {
    view! {
        <Sheet open title="설정">
            <Dictation />
            <hr />
            <h3 class="title-medium">"VAD 구간 분할"</h3>
            <Vad />
            <hr />
            <h3 class="title-medium">"추론"</h3>
            <Threads />
            <NpuBlocked />
            <Versions />
        </Sheet>
    }
}

#[component]
fn Dictation() -> impl IntoView {
    let store = store();
    let aligner_missing = store.watch(|s| s.ready().is_some_and(|ready| ready.words == WordSource::AlignerMissing));
    let diarize = store.settings(|s| s.diarize);
    let diarizer = store.watch(|s| s.model(catalog::DIARIZER).file);
    let shows_diarizer = move || diarize.get() || diarizer.get().installed || diarizer.get().transfer.is_some();
    view! {
        <Switch
            title="중간 결과 표시"
            description=format!(
                "말하는 중인 구간 하나를 그 구간의 처음부터 지금까지 약 {:.1}초마다 다시 전사해 미리 보여 줍니다. \
                 침묵으로 닫혀 확정된 앞 구간들은 다시 전사하지 않습니다. \
                 전사 한 번이 {:.1}초보다 오래 걸리고 음성 길이의 절반도 넘으면 최종 결과가 늦어지므로 건너뜁니다.",
                fmt::secs(partial::INTERVAL_MS.into()),
                fmt::secs(partial::BUDGET_MS),
            )
            checked=store.settings(|s| s.partials)
            change=Change::Partials
        />
        <Switch
            title="작은 소리 증폭"
            description=format!("입력이 작으면 최대 {MAX_GAIN_DB:.0} dB까지 키운 뒤 음성 판정과 전사에 넣습니다.")
            checked=store.settings(|s| s.auto_gain)
            change=Change::AutoGain
        />
        <Switch
            title="스테레오 마이크 입력"
            description="마이크 두 개로 녹음하고, 두 마이크에 소리가 닿는 시간차를 맞춰 더한 뒤 음성 판정과 전사에 넣습니다."
            checked=store.settings(|s| s.stereo)
            change=Change::Stereo
        />
        <Switch
            title="단어 타임스탬프"
            description=format!(
                "확정된 구간의 단어마다 발화가 시작한 시각과 끝난 시각을 구합니다. 메시지를 누르면 펼쳐집니다. \
                 Cohere Transcribe 2 계열이 아닌 모델에서는 정렬 모델({})이 전사 결과를 음성에 맞춰 단어 시각을 구합니다.",
                catalog::ALIGNER.name,
            )
            checked=store.settings(|s| s.word_timestamps)
            change=Change::WordTimestamps
        />
        <Show when=move || aligner_missing.get()><AlignerMissing /></Show>
        <Switch
            title="화자 구분"
            description=format!(
                "확정된 구간마다 누가 말했는지 구해 메시지에 화자 번호를 붙입니다. \
                 번호는 처음 말한 순서대로 붙고, 메시지를 모두 지우면 1번부터 다시 시작합니다. \
                 단어 타임스탬프가 있으면 메시지 안에서 화자가 바뀌는 곳도 나눕니다. \
                 화자 구분 모델({})은 {}명까지 구분합니다.",
                catalog::DIARIZER.name,
                catalog::DIARIZER_MAX_SPEAKERS,
            )
            checked=diarize
            change=Change::Diarize
        />
        <Show when=shows_diarizer><DiarizerFile file=diarizer /></Show>
    }
}

/// 줄 전체를 눌러 켜고 끄는 스위치.
#[component]
fn Switch(
    title: &'static str,
    #[prop(into)] description: String,
    checked: Memo<bool>,
    change: fn(bool) -> Change,
) -> impl IntoView {
    view! {
        <button
            class="switch"
            role="switch"
            aria-checked=move || checked.get().to_string()
            on:click=move |_| bridge::change(change(!checked.get_untracked()))
        >
            <span>
                <span class="body-large">{title}</span>
                <span class="body-small muted">{description}</span>
            </span>
            <i />
        </button>
    }
}

/// 정렬 모델이 기기에 없을 때 받도록 안내한다.
#[component]
fn AlignerMissing() -> impl IntoView {
    let aligner = catalog::ALIGNER;
    let transfer = store().watch(move |s| s.model(aligner).file.transfer);
    let text = move || match transfer.get() {
        None => format!(
            "지금 고른 모델은 정렬 모델이 있어야 단어 타임스탬프를 구합니다. {} ({})",
            aligner.title(),
            fmt::bytes(aligner.size_bytes)
        ),
        Some(transfer) if transfer.verifying => "정렬 모델 파일 검증 중".to_owned(),
        Some(transfer) => format!("정렬 모델 받는 중: {}", received(transfer)),
    };
    view! {
        <div class="file body-small accent">
            <p>{text}</p>
            <Show when=move || transfer.get().is_none()>
                <TextButton text="받기" on_press=move || bridge::send(Command::Download(aligner)) />
            </Show>
        </div>
    }
}

/// 화자 구분 모델 파일의 상태와 조작(받기, 취소, 삭제).
#[component]
fn DiarizerFile(file: Memo<FileState>) -> impl IntoView {
    let model = catalog::DIARIZER;
    let (title, size) = (model.title(), fmt::bytes(model.size_bytes));
    let question = format!("{title} 파일({size})을 기기에서 삭제합니다.");
    let deleting = RwSignal::new(false);
    let text = move || match file.get() {
        FileState { transfer: Some(transfer), .. } if transfer.verifying => "화자 구분 모델 파일 검증 중".to_owned(),
        FileState { transfer: Some(transfer), .. } => format!("화자 구분 모델 받는 중: {}", received(transfer)),
        FileState { installed: true, .. } => format!("화자 구분 모델: {title} ({size})"),
        FileState { partial_bytes: 0, .. } => format!("화자 구분 모델을 받아야 화자를 구분합니다. {title} ({size})"),
        FileState { partial_bytes, .. } => {
            let left = fmt::bytes(model.size_bytes.saturating_sub(partial_bytes));
            format!("화자 구분 모델을 받다 만 파일이 있습니다. {left} 남음")
        }
    };
    let action = move || match file.get() {
        FileState { transfer: Some(transfer), .. } => {
            let cancel = move || bridge::send(Command::CancelDownload(model));
            view! { <TextButton text="취소" disabled=transfer.verifying on_press=cancel /> }.into_any()
        }
        FileState { installed: true, .. } => {
            view! { <TextButton text="삭제" on_press=move || deleting.set(true) /> }.into_any()
        }
        FileState { partial_bytes, .. } => {
            let text = if partial_bytes > 0 { "이어 받기" } else { "받기" };
            view! { <TextButton text on_press=move || bridge::send(Command::Download(model)) /> }.into_any()
        }
    };
    view! {
        <div class="file body-small" class:accent=move || !file.get().installed class:muted=move || file.get().installed>
            <p>{text}</p>
            {action}
        </div>
        <Confirm
            open=deleting
            title="화자 구분 모델 삭제"
            text=question
            action="삭제"
            on_confirm=move || bridge::send(Command::Delete(model))
        />
    }
}

fn received(transfer: Transfer) -> String {
    format!("{} / {}", fmt::bytes(transfer.done_bytes), fmt::bytes(transfer.total_bytes))
}

#[component]
fn Vad() -> impl IntoView {
    let store = store();
    let frame_ms = VadConfig::default().frame_samples * 1000 / SAMPLE_RATE;
    view! {
        <Slider
            title="음성 판정 임계값"
            description=format!(
                "VAD가 {frame_ms} ms마다 계산하는 음성 확률(0~1, 단위 없음)이 이 값 이상이면 음성으로 판정합니다.",
            )
            // 0.05 단위로 고른다.
            value=store.settings(|s| (s.vad_threshold * 20.0).round() as u32)
            range=(2, 18, 1)
            show=|steps| format!("{:.2}", steps as f32 / 20.0)
            change=|steps| Change::VadThreshold(steps as f32 / 20.0)
        />
        <Slider
            title="구간을 닫는 침묵 길이"
            value=store.settings(|s| s.min_silence_ms)
            range=(200, 1500, 100)
            show=|ms| format!("{ms} ms")
            change=Change::MinSilenceMs
        />
    }
}

#[component]
fn Threads() -> impl IntoView {
    let store = store();
    let most = store.watch(|s| s.max_threads as u32);
    move || {
        view! {
            <Slider
                title="CPU 스레드 수"
                description="전사 연산을 나눠 맡는 CPU 코어 수입니다. 늘리면 전사가 빨라집니다."
                value=store.settings(|s| s.threads as u32)
                range=(1, most.get(), 1)
                show=|threads| threads.to_string()
                change=|threads| Change::Threads(threads as usize)
            />
        }
    }
}

/// 손을 뗄 때 한 번만 적용하는 슬라이더. `range`는 최솟값, 최댓값, 단위.
#[component]
fn Slider(
    title: &'static str,
    #[prop(optional, into)] description: Option<String>,
    value: Memo<u32>,
    range: (u32, u32, u32),
    show: fn(u32) -> String,
    change: fn(u32) -> Change,
) -> impl IntoView {
    let (min, max, step) = range;
    let draft = RwSignal::new(value.get_untracked());
    Effect::new(move || draft.set(value.get()));
    let filled = move || f64::from(draft.get().saturating_sub(min)) / f64::from((max - min).max(1)) * 100.0;
    let read = |event: &leptos::ev::Event| event_target_value(event).parse().ok();
    view! {
        <label class="slider">
            <span class="body-large">{title}<b>{move || show(draft.get())}</b></span>
            {description.map(|text| view! { <span class="body-small muted">{text}</span> })}
            <input
                type="range"
                min=min
                max=max
                step=step
                prop:value=move || draft.get().to_string()
                style=move || format!("--filled: {:.1}%", filled())
                on:input=move |event| {
                    if let Some(value) = read(&event) {
                        draft.set(value);
                    }
                }
                on:change=move |event| {
                    if let Some(value) = read(&event).filter(|&v| v != value.get_untracked()) {
                        bridge::change(change(value));
                    }
                }
            />
        </label>
    }
}

/// NPU를 찾던 중 앱이 종료된 적이 있을 때, 다시 찾게 하는 버튼과 함께 알린다.
#[component]
fn NpuBlocked() -> impl IntoView {
    let blocked = store().watch(|s| s.npu_blocked);
    view! {
        <Show when=move || blocked.get()>
            <div class="file body-small failed">
                <p>"NPU를 찾던 중 앱이 종료된 적이 있어 NPU를 쓰지 않습니다."</p>
                <TextButton text="다시 찾기" on_press=|| bridge::send(Command::UnblockNpu) />
            </div>
        </Show>
    }
}

/// 런타임과 열려 있는 모델의 설명.
#[component]
fn Versions() -> impl IntoView {
    let store = store();
    let runtime = store.watch(|s| s.runtime_version.clone());
    let model = store.watch(|s| s.ready().map(|ready| ready.description.clone()));
    view! {
        <div class="versions body-small muted">
            <p>{move || format!("런타임: transcribe.cpp {}", runtime.get())}</p>
            {move || model.get().map(|text| view! { <p>{format!("모델: {text}")}</p> })}
        </div>
    }
}
