//! 모델 목록. 모델과 NPU용 encoder를 받고, 고르고, 지운다.

use leptos::prelude::*;
use verbatim_core::{
    catalog::{self, Model, ModelSpec, NpuSpec},
    fmt,
    ipc::Command,
    settings::Change,
    state::FileState,
};

use crate::{
    bridge,
    overlay::{Confirm, Sheet},
    store::store,
    widgets::{IconButton, Metric, Progress, Tag, TextButton, icon},
};

/// PC에서 모델의 encoder를 NPU용으로 변환해 기기에 넣는 방법을 적은 문서.
const NPU_GUIDE_URL: &str = "https://github.com/PubCyBerry/Verbatim/blob/main/tools/npu/README.md";

#[component]
pub fn ModelSheet(open: RwSignal<bool>) -> impl IntoView {
    let store = store();
    let dir = store.watch(|s| s.models_dir.clone());
    let word_models = {
        let mut names: Vec<&str> = catalog::ALL.iter().filter(|m| m.word_timestamps).map(|m| m.name).collect();
        names.dedup();
        names.join(", ")
    };
    view! {
        <Sheet open title="모델">
            <p class="body-small muted path">{move || format!("모델 저장 위치: {}", dir.get())}</p>
            <p class="body-small muted">
                {format!(
                    "단어 타임스탬프를 직접 내는 모델: {word_models}. 다른 모델은 {}를 정렬 모델로 씁니다.",
                    catalog::ALIGNER.name,
                )}
            </p>
            {catalog::ALL.map(|model| view! { <ModelRow model /> }).collect_view()}
        </Sheet>
    }
}

/// 모델 하나. 첫 줄에 조작(받기, 선택, 취소)과 이름, 둘째 줄에 사양과 모델 카드 링크, 삭제를 둔다.
/// 받은 모델은 줄 전체를 눌러 선택한다. NPU가 있는 기기에서는 NPU용 encoder 파일의 상태를 셋째 줄에 둔다.
#[component]
fn ModelRow(model: Model) -> impl IntoView {
    let store = store();
    let title = model.title();
    let file = store.watch(move |s| s.model(model).file);
    let transfer = Memo::new(move |_| file.get().transfer);
    let selectable = Memo::new(move |_| file.get().installed && transfer.get().is_none());
    let chosen = store.settings(move |s| s.model == model);
    let selected = Memo::new(move |_| chosen.get() && file.get().installed);
    let choose = move || {
        if selectable.get_untracked() && !selected.get_untracked() {
            bridge::change(Change::Model(model));
        }
    };
    let deleting = RwSignal::new(false);

    let named = StoredValue::new(title.clone());
    let name = move |action: &str| named.with_value(|title| format!("{title} {action}"));
    let leading = move || {
        if let Some(transfer) = transfer.get() {
            let cancel = move || bridge::send(Command::CancelDownload(model));
            view! { <IconButton icon=icon::CLOSE label=name("받기 취소") disabled=transfer.verifying on_press=cancel /> }.into_any()
        } else if file.get().installed {
            view! {
                <button
                    class="radio"
                    role="radio"
                    aria-label=name("선택")
                    aria-checked=move || selected.get().to_string()
                    on:click=move |event| {
                        event.stop_propagation();
                        choose();
                    }
                />
            }
            .into_any()
        } else {
            let label = name(if file.get().partial_bytes > 0 { "이어 받기" } else { "받기" });
            let download = move || bridge::send(Command::Download(model));
            view! { <IconButton class="tonal" icon=icon::DOWNLOAD label on_press=download /> }.into_any()
        }
    };
    let below = move || {
        let FileState { installed, partial_bytes, transfer } = file.get();
        if let Some(transfer) = transfer {
            return Some(view! { <Progress transfer verifying="파일 검증 중 (SHA-256)" /> }.into_any());
        }
        (!installed && partial_bytes > 0).then(|| {
            let left = fmt::bytes(model.size_bytes.saturating_sub(partial_bytes));
            view! { <p class="body-small muted">{format!("받다 만 파일이 있습니다. {left} 남음")}</p> }.into_any()
        })
    };
    // NPU가 없는 기기에서는 NPU용 encoder 파일을 보여 주지 않는다.
    let has_npu = store.watch(|s| s.npu.is_some());
    let npu = move || model.npu.filter(|_| has_npu.get()).map(|npu| view! { <NpuRow model npu /> });
    view! {
        <article class="card model" class:selected=selected class:pressable=selectable on:click=move |_| choose()>
            <div class="leading">{leading}</div>
            <div class="name">
                <span class="title-small">{model.name}</span>
                <Tag text=model.quant />
                <Tag text=ModelSpec::FORMAT />
            </div>
            <div class="details">
                <Metric label="모델 크기" value=fmt::params(model.params) />
                <Metric label="모델 용량" value=fmt::bytes(model.size_bytes) />
                <Metric label="메모리 사용량" value=fmt::bytes(model.memory_bytes) />
                <IconButton
                    class="accent"
                    icon=icon::OPEN_IN_NEW
                    label=format!("{} 모델 카드 열기", model.name)
                    on_press=move || bridge::send(Command::OpenUrl(model.card_url()))
                />
                <Show when=move || selectable.get()>
                    <IconButton icon=icon::DELETE label=name("삭제") on_press=move || deleting.set(true) />
                </Show>
            </div>
            <div class="below">{below} {npu}</div>
        </article>
        <Confirm
            open=deleting
            title="모델 삭제"
            text=format!("{title} 파일({})을 기기에서 삭제합니다.", fmt::bytes(model.size_bytes))
            action="삭제"
            on_confirm=move || bridge::send(Command::Delete(model))
        />
    }
}

/// 모델의 encoder를 NPU에서 실행하는 파일의 상태와 조작(받기, 취소, 삭제), NPU 결과 검증에 실패했으면 그 이유.
#[component]
fn NpuRow(model: Model, npu: &'static NpuSpec) -> impl IntoView {
    let state = store().watch(move |s| s.model(model).npu.clone().unwrap_or_default());
    let file = Memo::new(move |_| state.with(|npu| npu.file));
    let failure = move || state.with(|npu| npu.check.as_ref().and_then(|check| check.failure.clone()));
    let deleting = RwSignal::new(false);
    let text = move || {
        let FileState { installed, partial_bytes, transfer } = file.get();
        match &npu.download {
            _ if installed => "NPU용 encoder 있음".to_owned(),
            _ if transfer.is_some() => "NPU용 encoder 받는 중".to_owned(),
            None => "NPU용 encoder 없음".to_owned(),
            Some(source) if partial_bytes > 0 => {
                format!("NPU용 encoder {} 남음", fmt::bytes(source.compressed_bytes.saturating_sub(partial_bytes)))
            }
            Some(source) => format!("NPU용 encoder {}", fmt::bytes(source.compressed_bytes)),
        }
    };
    let action = move || {
        let FileState { installed, partial_bytes, transfer } = file.get();
        let label = |action: &str| format!("{} NPU용 encoder {action}", model.name);
        if let Some(transfer) = transfer {
            let cancel = move || bridge::send(Command::CancelNpuDownload(model));
            view! { <IconButton icon=icon::CLOSE label=label("받기 취소") disabled=transfer.verifying on_press=cancel /> }.into_any()
        } else if installed {
            view! { <IconButton icon=icon::DELETE label=label("삭제") on_press=move || deleting.set(true) /> }
                .into_any()
        } else if npu.download.is_some() {
            let text = if partial_bytes > 0 { "이어 받기" } else { "받기" };
            view! { <TextButton text on_press=move || bridge::send(Command::DownloadNpu(model)) /> }.into_any()
        } else {
            let open = || bridge::send(Command::OpenUrl(NPU_GUIDE_URL.to_owned()));
            view! { <TextButton text="변환 방법" on_press=open /> }.into_any()
        }
    };
    let progress = move || {
        let verifying = "압축을 풀고 파일 검증 중 (SHA-256)";
        file.get().transfer.map(|transfer| view! { <Progress transfer verifying /> })
    };
    view! {
        <div class="npu">
            <Tag text="NPU" highlighted=Signal::derive(move || file.get().installed) />
            <span class="body-small muted">{text}</span>
            {action}
        </div>
        {progress}
        {move || failure().map(|reason| view! {
            <div class="npu">
                <span class="body-small failed">{format!("검증 실패: {reason}. CPU로 엽니다.")}</span>
                <TextButton text="다시 검증" on_press=move || bridge::send(Command::RecheckNpu(model)) />
            </div>
        })}
        <Confirm
            open=deleting
            title="NPU용 encoder 삭제"
            text=format!("{}의 NPU용 encoder 파일을 기기에서 삭제합니다.", model.name)
            action="삭제"
            on_confirm=move || bridge::send(Command::DeleteNpu(model))
        />
    }
}
