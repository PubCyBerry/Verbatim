//! 모델 목록. 줄을 누르면 그 모델을 받고, 고르고, 지우는 패널이 열린다.

use leptos::prelude::*;
use verbatim_core::{
    catalog::{self, Model, NpuSpec},
    device::Device,
    fmt,
    ipc::Command,
    settings::Change,
    state::{FileState, NpuState},
};

use crate::{
    bridge,
    nav::nav,
    overlay::{Confirm, Sheet},
    reading::follow,
    store::{Store, store},
    widgets::{Button, Fact, Icon, IconButton, Progress, Tag, download_label, icon},
};

/// PC에서 모델의 encoder를 NPU용으로 변환해 기기에 넣는 방법을 적은 문서.
const NPU_GUIDE_URL: &str = "https://github.com/PubCyBerry/Verbatim/blob/main/tools/npu/README.md";

#[component]
pub fn ModelsPage() -> impl IntoView {
    let nav = nav();
    let opened = RwSignal::new(None::<Model>);
    let row = move |model: Model| view! { <ModelRow model opened /> };
    view! {
        <section class="page">
            <header class="bar back">
                <IconButton icon=icon::LEFT label="뒤로" plain=true on_press=move || nav.back() />
                <h1 class="t-head">"모델"</h1>
            </header>
            <div class="list">{catalog::ALL.map(row).collect_view()}</div>
            <section class="section">
                <h2 class="t-caption ink-2">"화자 구분"</h2>
                <div class="list">{row(catalog::DIARIZER)}</div>
            </section>
            <p class="t-caption ink-3">"전사 시간은 Galaxy S25에서 음성 1분을 전사하는 데 걸린 시간입니다."</p>
        </section>
        <ModelSheet opened />
    }
}

/// 이 모델을 열 때 쓰는 장치.
fn device_of(store: Store, model: Model) -> Memo<Device> {
    store.watch(move |s| if s.npu.is_some() && s.model(model).fits_npu() { Device::Npu } else { Device::Cpu })
}

/// 지금 쓰는 모델인지 여부.
fn in_use(store: Store, model: Model) -> Memo<bool> {
    store.watch(move |s| {
        let chosen = if model.is_diarizer() { s.settings.diarize } else { s.settings.model == model };
        chosen && s.model(model).file.installed
    })
}

#[component]
fn ModelRow(model: Model, opened: RwSignal<Option<Model>>) -> impl IntoView {
    let store = store();
    let file = store.watch(move |s| s.model(model).file);
    let device = device_of(store, model);
    let used = in_use(store, model);
    let trailing = move || match file.get() {
        FileState { transfer: Some(_), .. } => ().into_any(),
        FileState { installed: true, .. } => {
            view! { <Show when=move || used.get()><span class="accent"><Icon path=icon::CHECK /></span></Show> }
                .into_any()
        }
        _ => view! { <span class="ink-3"><Icon path=icon::DOWNLOAD /></span> }.into_any(),
    };
    let details = move || match file.get().transfer {
        Some(transfer) => view! { <Progress transfer /> }.into_any(),
        None => view! { <Specs model device /> }.into_any(),
    };
    view! {
        <button on:click=move |_| opened.set(Some(model))>
            <span class="line">
                <span class="meta grow">
                    <span class="t-head">{model.name}</span>
                    <Tag text=model.quant />
                </span>
                {trailing}
            </span>
            {details}
        </button>
    }
}

/// 고를 때 비교하는 값.
#[component]
fn Specs(model: Model, device: Memo<Device>) -> impl IntoView {
    if model.is_diarizer() {
        let people = format!("{}명까지", catalog::DIARIZER_MAX_SPEAKERS);
        return view! {
            <span class="facts">
                <Fact label="구분하는 화자" value=people />
                <Fact label="용량" value=fmt::bytes(model.size_bytes) />
            </span>
        }
        .into_any();
    }
    let seconds = move || {
        model.seconds_per_minute.map_or_else(|| "재지 않음".to_owned(), |s| format!("{:.1}초", s.on(device.get())))
    };
    view! {
        <span class="facts">
            <Fact label=Signal::derive(move || format!("{} 전사 시간", device.get().label())) value=Signal::derive(seconds) />
            <Fact label="글자 오류율" value=format!("{:.2}%", model.error_rate) />
            <Fact label="용량" value=fmt::bytes(model.size_bytes) />
        </span>
    }
    .into_any()
}

/// 모델 하나를 다루는 패널.
#[component]
fn ModelSheet(opened: RwSignal<Option<Model>>) -> impl IntoView {
    let open = follow(opened);
    // 닫히는 동안에도 마지막으로 연 모델을 보여 준다.
    let model = Memo::new(move |last: Option<&Option<Model>>| opened.get().or_else(|| last.copied().flatten()));
    let title = Signal::derive(move || model.get().map(|model| model.title()).unwrap_or_default());
    view! { <Sheet open title>{move || model.get().map(|model| view! { <ModelDetail model open /> })}</Sheet> }
}

#[component]
fn ModelDetail(model: Model, open: RwSignal<bool>) -> impl IntoView {
    let store = store();
    let file = store.watch(move |s| s.model(model).file);
    let device = device_of(store, model);
    let used = in_use(store, model);
    let deleting = RwSignal::new(false);
    let choose = move || {
        bridge::change(if model.is_diarizer() { Change::Diarize(true) } else { Change::Model(model) });
        open.set(false);
    };
    let actions = move || match file.get() {
        FileState { transfer: Some(transfer), .. } => view! {
            <Progress transfer />
            <Button
                text="받기 취소"
                disabled=transfer.verifying
                on_press=move || bridge::send(Command::CancelDownload(model))
            />
        }
        .into_any(),
        FileState { installed: true, .. } => view! {
            <Button
                text=Signal::derive(move || if used.get() { "사용 중" } else { "사용하기" }.to_owned())
                class="primary"
                disabled=used
                on_press=choose
            />
            <Button text="지우기" class="plain" on_press=move || deleting.set(true) />
        }
        .into_any(),
        file => view! {
            <Button
                text=download_label(file, model.size_bytes)
                class="primary"
                on_press=move || bridge::send(Command::Download(model))
            />
        }
        .into_any(),
    };
    let memory =
        (model.memory_bytes > 0).then(|| view! { <Fact label="메모리" value=fmt::bytes(model.memory_bytes) /> });
    let has_npu = store.watch(|s| s.npu.is_some());
    let npu = move || model.npu.filter(|_| has_npu.get()).map(|npu| view! { <NpuDetail model npu /> });
    view! {
        <Specs model device />
        <div class="facts">
            <Fact label="파라미터" value=fmt::params(model.params) />
            {memory}
            <div>
                <button class="link t-label" on:click=move |_| bridge::send(Command::OpenUrl(model.card_url()))>"모델 카드"</button>
                <p class="t-caption ink-3">"Hugging Face"</p>
            </div>
        </div>
        {npu}
        <div class="stack">{actions}</div>
        <Confirm
            open=deleting
            title=format!("{}을 지울까요?", model.title())
            text=format!("파일 {}를 기기에서 지웁니다. 다시 쓰려면 새로 받아야 합니다.", fmt::bytes(model.size_bytes))
            action="지우기"
            on_confirm=move || bridge::send(Command::Delete(model))
        />
    }
}

/// 모델의 encoder를 NPU에서 실행하는 파일의 상태와 조작.
#[component]
fn NpuDetail(model: Model, npu: &'static NpuSpec) -> impl IntoView {
    let state = store().watch(move |s| s.model(model).npu.clone().unwrap_or_default());
    let content = move || {
        let NpuState { file, check } = state.get();
        let failure = check.and_then(|check| check.failure);
        if let Some(transfer) = file.transfer {
            let cancel = move || bridge::send(Command::CancelNpuDownload(model));
            return view! {
                <span class="grow">"NPU용 encoder"<Progress transfer /></span>
                <Button text="취소" class="small" disabled=transfer.verifying on_press=cancel />
            }
            .into_any();
        }
        if let Some(reason) = failure.filter(|_| file.installed) {
            return view! {
                <span class="grow">"NPU 결과 검증 실패"<span class="detail t-caption danger">{reason}</span></span>
                <Button text="다시 검증" class="small" on_press=move || bridge::send(Command::RecheckNpu(model)) />
            }
            .into_any();
        }
        let status = if file.installed { "NPU로 실행합니다" } else { "없어서 CPU로 실행합니다" };
        let action = match &npu.download {
            _ if file.installed => {
                view! { <Button text="지우기" class="small" on_press=move || bridge::send(Command::DeleteNpu(model)) /> }.into_any()
            }
            Some(source) => view! {
                <Button
                    text=download_label(file, source.compressed_bytes)
                    class="small"
                    on_press=move || bridge::send(Command::DownloadNpu(model))
                />
            }
            .into_any(),
            None => view! {
                <Button text="넣는 방법" class="small" on_press=|| bridge::send(Command::OpenUrl(NPU_GUIDE_URL.to_owned())) />
            }
            .into_any(),
        };
        view! { <span class="grow">"NPU용 encoder"<span class="detail t-caption ink-2">{status}</span></span>{action} }
            .into_any()
    };
    view! { <div class="group"><div class="row">{content}</div></div> }
}
