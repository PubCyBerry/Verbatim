//! 모델 목록. 줄을 누르면 그 모델을 받고, 고르고, 지우는 패널이 열린다.

use leptos::prelude::*;
use verbatim_core::{
    catalog::{self, Model, NpuSpec, WriterSpec},
    device::Device,
    fmt,
    ipc::Command,
    settings::Change,
    state::{NpuState, Transfer},
};

use crate::{
    bridge,
    nav::nav,
    overlay::{Confirm, Sheet},
    reading::follow,
    store::{Store, store},
    widgets::{
        Button, Fact, Icon, IconButton, Phase, Progress, SwitchRow, Tag, download_label, icon, phase_of, verifying,
    },
};

/// PC에서 모델의 encoder를 NPU용으로 변환해 기기에 넣는 방법을 적은 문서.
const NPU_GUIDE_URL: &str = "https://github.com/PubCyBerry/Verbatim/blob/main/tools/npu/README.md";

/// 받아쓴 글을 저절로 다듬는 모델의 줄.
pub const TIDIER: &str = "tidier";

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
            <section class="section">
                <h2 class="t-caption ink-2">"음성 인식"</h2>
                <div class="list">{catalog::ALL.map(row).collect_view()}</div>
            </section>
            <section class="section">
                <h2 class="t-caption ink-2">"화자 구분"</h2>
                <div class="list">{row(catalog::DIARIZER)}</div>
            </section>
            <section class="section">
                <h2 class="t-caption ink-2">"글 고치기"</h2>
                <div class="list">{catalog::WRITERS.map(row).collect_view()}</div>
            </section>
            <p class="t-caption ink-3">"전사 시간은 Galaxy S25에서 음성 1분을 전사하는 데 걸린 시간입니다."</p>
        </section>
        <ModelSheet opened />
    }
}

/// 이 모델을 열 때 쓰는 장치.
fn device_of(store: Store, model: Model) -> Memo<Device> {
    store.watch(move |s| match s.ready().filter(|ready| ready.model == model) {
        // 열려 있는 모델은 도중에 NPU가 실패해 CPU로 바뀌었을 수 있다.
        Some(ready) => ready.device,
        None if s.npu.is_some() && s.model(model).fits_npu() => Device::Npu,
        None => Device::Cpu,
    })
}

/// 지금 쓰는 모델인지 여부.
fn in_use(store: Store, model: Model) -> Memo<bool> {
    store.watch(move |s| {
        let chosen = match model.writer {
            Some(_) => s.settings.writer == model,
            None if model.is_diarizer() => s.settings.diarize,
            None => s.settings.model == model,
        };
        chosen && s.model(model).file.installed
    })
}

#[component]
fn ModelRow(model: Model, opened: RwSignal<Option<Model>>) -> impl IntoView {
    let store = store();
    let file = store.watch(move |s| s.model(model).file);
    let device = device_of(store, model);
    let used = in_use(store, model);
    let phase = phase_of(file);
    let trailing = move || match phase.get() {
        Phase::Moving => ().into_any(),
        Phase::Installed => {
            view! { <Show when=move || used.get()><span class="accent pop"><Icon path=icon::CHECK /></span></Show> }
                .into_any()
        }
        Phase::Missing => view! { <span class="ink-3"><Icon path=icon::DOWNLOAD /></span> }.into_any(),
    };
    let details = move || match phase.get() {
        Phase::Moving => view! { <Progress transfer=Signal::derive(move || file.get().transfer) /> }.into_any(),
        _ => view! { <Specs model device /> }.into_any(),
    };
    view! {
        <button id=(model == Model::tidier()).then_some(TIDIER) on:click=move |_| opened.set(Some(model))>
            <span class="line">
                <span class="meta grow">
                    <span class="t-head">{model.name}</span>
                    <Tag text=model.quant />
                    {(model == catalog::DEFAULT_WRITER).then(|| view! { <Tag text="추천" on=true /> })}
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
    let stored = store().watch(move |s| s.storage_text(model));
    if let Some(writer) = model.writer {
        return view! {
            <span class="facts">
                <Fact label="라이선스" value=writer.license.name.to_owned() />
                <Fact label="용량" value=stored />
            </span>
        }
        .into_any();
    }
    if model.is_diarizer() {
        let people = format!("{}명까지", catalog::DIARIZER_MAX_SPEAKERS);
        return view! {
            <span class="facts">
                <Fact label="구분하는 화자" value=people />
                <Fact label="용량" value=stored />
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
            <Fact label="용량" value=stored />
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
    let delete_note = store.watch(move |s| s.delete_note(model));
    let choose = move || {
        bridge::change(match model.writer {
            Some(_) => Change::Writer(model),
            None if model.is_diarizer() => Change::Diarize(true),
            None => Change::Model(model),
        });
        open.set(false);
    };
    let phase = phase_of(file);
    let actions = move || match phase.get() {
        Phase::Moving => view! {
            <Progress transfer=Signal::derive(move || file.get().transfer) />
            <Button
                text="받기 취소"
                disabled=Signal::derive(move || verifying(file.get()))
                on_press=move || bridge::send(Command::CancelDownload(model))
            />
        }
        .into_any(),
        Phase::Installed => view! {
            <Button
                text=Signal::derive(move || if used.get() { "사용 중" } else { "사용하기" }.to_owned())
                class="primary"
                disabled=used
                on_press=choose
            />
            <Button text="지우기" class="plain" on_press=move || deleting.set(true) />
        }
        .into_any(),
        Phase::Missing => view! {
            <Button
                text=Signal::derive(move || download_label(file.get(), model.size_bytes))
                class="primary"
                on_press=move || bridge::send(Command::Download(model))
            />
        }
        .into_any(),
    };
    let memory =
        (model.memory_bytes > 0).then(|| view! { <Fact label="메모리" value=fmt::bytes(model.memory_bytes) /> });
    // NPU를 쓰지 않아도 기기에 있는 파일은 지울 수 있게 한다.
    let has_npu = store.watch(move |s| s.npu.is_some() || s.npu_file_note(model).is_some());
    let npu = move || model.npu.filter(|_| has_npu.get()).map(|npu| view! { <NpuDetail model npu /> });
    let file_note = store.watch(move |s| s.file_note(model));
    view! {
        <Specs model device />
        {move || file_note.get().map(|note| view! { <p class="t-caption ink-2">{note}</p> })}
        <div class="facts">
            <Fact label="파라미터" value=fmt::params(model.params) />
            {memory}
            <div>
                <button class="link t-label" on:click=move |_| bridge::send(Command::OpenUrl(model.card_url()))>"모델 카드"</button>
                <p class="t-caption ink-3">"Hugging Face"</p>
            </div>
        </div>
        {npu}
        <SpareFile
            name=catalog::PART_NAME
            note=catalog::PART_NOTE
            bytes=store.watch(move |s| s.part_bytes(model))
            delete=move || Command::DeletePart(model)
        />
        <SpareFile
            name=catalog::PACKED_NAME
            note=catalog::PACKED_NOTE
            bytes=store.watch(move |s| s.spare_bytes(model))
            delete=move || Command::DeletePacked(model)
        />
        {model.writer.map(|writer| view! { <WriterDetail model writer /> })}
        <div class="stack">{actions}</div>
        <Confirm
            open=deleting
            title=format!("{}을 지울까요?", model.title())
            text=delete_note
            action="지우기"
            on_confirm=move || bridge::send(Command::Delete(model))
        />
    }
}

/// 모델은 두고 따로 지울 수 있는 파일.
#[component]
fn SpareFile(
    name: &'static str,
    note: &'static str,
    /// 지울 것이 없으면 `None`.
    bytes: Memo<Option<u64>>,
    delete: impl Fn() -> Command + Copy + Send + 'static,
) -> impl IntoView {
    move || {
        bytes.get().map(|bytes| {
            view! {
                <div class="group">
                    <div class="row">
                        <span class="grow">
                            {name}<span class="detail t-caption ink-2">{note}</span>
                        </span>
                        <Button
                            text=format!("지우기 {}", fmt::bytes(bytes))
                            class="small"
                            on_press=move || bridge::send(delete())
                        />
                    </div>
                </div>
            }
        })
    }
}

/// 언어 모델에만 있는 설정과, 받기 전에 알아야 할 라이선스의 조건.
#[component]
fn WriterDetail(model: Model, writer: &'static WriterSpec) -> impl IntoView {
    let thinks = store().settings(move |s| s.thinks(model));
    let license = &writer.license;
    view! {
        <div class="group">
            <SwitchRow
                title="답하기 전에 생각하기"
                detail=writer.thinking_note()
                checked=thinks
                on_change=move |on| bridge::change(Change::Thinks(model, on))
            />
        </div>
        <p class="terms t-caption ink-2">
            {license.terms}" "
            <button class="link t-caption" on:click=move |_| bridge::send(Command::OpenUrl(license.url.to_owned()))>
                "라이선스 전문"
            </button>
        </p>
    }
}

/// 모델의 encoder를 NPU에서 실행하는 파일의 상태와 조작.
#[component]
fn NpuDetail(model: Model, npu: &'static NpuSpec) -> impl IntoView {
    let state = store().watch(move |s| s.model(model).npu.clone().unwrap_or_default());
    let note = store().watch(move |s| s.npu_file_note(model));
    let uses_npu = store().watch(|s| s.npu.is_some());
    let delete_note = store().watch(move |s| s.delete_npu_note(model));
    let deleting = RwSignal::new(false);
    let file = Memo::new(move |_| state.with(|npu| npu.file));
    // 받는 동안에는 진행 상황만 바뀌므로 줄을 새로 만들지 않는다.
    let settled = Memo::new(move |_| {
        let mut state = state.get();
        state.file.transfer = state.file.transfer.map(|_| Transfer::default());
        state
    });
    let content = move || {
        let NpuState { file: settled, check, .. } = settled.get();
        if let Some(note) = note.get() {
            let failure = check.and_then(|check| check.failure).filter(|_| uses_npu.get());
            let failed = failure.map(|reason| {
                view! {
                    <div class="row">
                        <span class="grow">"NPU 결과 검증 실패"<span class="detail t-caption danger">{reason}</span></span>
                        <Button text="다시 검증" class="small" on_press=move || bridge::send(Command::RecheckNpu(model)) />
                    </div>
                }
            });
            return view! {
                {failed}
                <div class="row">
                    <span class="grow">"NPU용 encoder"<span class="detail t-caption ink-2">{note}</span></span>
                    <Button text="지우기" class="small" on_press=move || deleting.set(true) />
                </div>
            }
            .into_any();
        }
        if settled.transfer.is_some() {
            let cancel = move || bridge::send(Command::CancelNpuDownload(model));
            return view! {
                <div class="row">
                    <span class="grow">"NPU용 encoder"<Progress transfer=Signal::derive(move || file.get().transfer) /></span>
                    <Button text="취소" class="small" disabled=Signal::derive(move || verifying(file.get())) on_press=cancel />
                </div>
            }
            .into_any();
        }
        let action = match &npu.download {
            Some(source) => view! {
                <Button
                    text=Signal::derive(move || download_label(file.get(), source.compressed_bytes))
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
        view! {
            <div class="row">
                <span class="grow">"NPU용 encoder"<span class="detail t-caption ink-2">"없어서 CPU로 실행합니다"</span></span>
                {action}
            </div>
        }
        .into_any()
    };
    view! {
        <div class="group">{content}</div>
        <Confirm
            open=deleting
            title="NPU용 encoder를 지울까요?"
            text=delete_note
            action="지우기"
            on_confirm=move || bridge::send(Command::DeleteNpu(model))
        />
    }
}
