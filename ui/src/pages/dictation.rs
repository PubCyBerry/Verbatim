//! 받아쓰는 화면과, 목록에서 연 기록.

use leptos::prelude::*;
use verbatim_core::{
    catalog::{self, LANGUAGES},
    fmt,
    haptic::Haptic,
    ipc::Command,
    record::{Source, Summary},
    settings::Change,
    state::State,
};

use crate::{
    bridge, calendar,
    nav::{Page, nav},
    overlay::Choices,
    reading::{Reading, edit_count, totals},
    store::{Piece, Toast, store},
    widgets::{Icon, IconButton, icon},
};

/// 지금 받아쓰고 있거나 방금 받아쓴 글.
#[component]
pub fn DictationPage() -> impl IntoView {
    let (store, nav) = (store(), nav());
    let recording = store.watch(State::dictating);
    let working = store.watch(|s| s.dictating() || s.transcribing());
    let session = store.watch(|s| s.session.clone().unwrap_or_default());
    let record = Memo::new(move |_| session.with(|s| s.record));
    let as_it_was = RwSignal::new(false);

    // 들린 말 없이 끝났으면 보여 줄 것이 없다.
    Effect::new(move |before: Option<bool>| {
        let working = working.get();
        if before == Some(true) && !working && store.pieces.with_untracked(Vec::is_empty) {
            store.toast.set(Some(Toast { text: "들린 말이 없습니다".to_owned(), undo: false }));
            nav.back();
        }
        working
    });
    view! {
        <section class="page dictation">
            <header class="bar">
                <Show
                    when=move || recording.get()
                    fallback=move || view! { <IconButton icon=icon::LEFT label="뒤로" on_press=move || nav.back() /> }
                >
                    <IconButton icon=icon::DOWN label="접기" on_press=move || nav.back() />
                </Show>
                <Measured at=record pieces=store.pieces live=recording as_it_was />
                <Show when=move || recording.get() fallback=move || view! { <DeleteRecord record /> }><LanguageChip /></Show>
            </header>
            <Reading
                pieces=store.pieces
                names=Signal::derive(move || session.with(|s| s.names.clone()))
                record
                live=recording
                follow_end=true
                as_it_was
            />
        </section>
    }
}

/// 목록에서 연 기록.
#[component]
pub fn RecordPage() -> impl IntoView {
    let (store, nav) = (store(), nav());
    let record = Memo::new(move |_| store.record.with(|r| r.as_ref().map(|r| r.id).unwrap_or_default()));
    let names = Signal::derive(move || store.record.with(|r| r.as_ref().map(|r| r.names.clone()).unwrap_or_default()));
    let pieces = Memo::new(move |_| {
        record.track();
        // 이름만 바뀌었을 때는 글을 다시 만들지 않는다.
        let segments = store.record.with_untracked(|r| r.as_ref().map(|r| r.segments.clone()).unwrap_or_default());
        Pieces(segments.into_iter().map(Piece::from).collect())
    });
    let pieces = Signal::derive(move || pieces.get().0);
    let as_it_was = RwSignal::new(false);
    // 같은 기록이 다시 오면 달라진 구간의 글만 바꾼다.
    Effect::new(move || {
        store.record.with(|record| {
            let segments = record.iter().flat_map(|record| &record.segments);
            for (segment, piece) in segments.zip(pieces.get_untracked()) {
                if piece.id == segment.id && piece.segment.with_untracked(|shown| shown != segment) {
                    piece.segment.set(segment.clone());
                }
            }
        });
    });
    view! {
        <section class="page record">
            <header class="bar">
                <IconButton icon=icon::LEFT label="뒤로" on_press=move || nav.back() />
                <Measured at=record pieces as_it_was />
                <DeleteRecord record />
            </header>
            <Reading pieces names record as_it_was />
        </section>
    }
}

/// 같은 기록에서 만든 것이면 같은 것으로 본다.
#[derive(Clone)]
struct Pieces(Vec<Piece>);

impl PartialEq for Pieces {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

/// 듣는 동안에는 실행 장치를, 그 뒤에는 받아쓴 시각과 길이를 평균 RTFx와 함께 보여 준다.
#[component]
fn Measured(
    at: Memo<u64>,
    #[prop(into)] pieces: Signal<Vec<Piece>>,
    #[prop(optional, into)] live: Signal<bool>,
    /// 다듬은 글 대신 말한 그대로의 글을 보여 줄지 여부. 고친 곳이 있으면 측정값을 눌러 바꾼다.
    as_it_was: RwSignal<bool>,
) -> impl IntoView {
    let edits = Memo::new(move |_| if live.get() { 0 } else { edit_count(pieces) });
    // 조작이 사라지면 다듬은 글로 돌아간다. 받아쓰는 동안에도 다듬은 글만 보여 준다.
    Effect::new(move || {
        if edits.get() == 0 {
            as_it_was.set(false);
        }
    });
    let switch = move |_| {
        bridge::feel(Haptic::Tick);
        as_it_was.update(|on| *on = !*on);
    };
    let label = move || if as_it_was.get() { "다듬은 글 보기" } else { "말한 그대로 보기" };
    let device = store().watch(|s| s.ready().map(|ready| ready.device.label()));
    let totals = Memo::new(move |_| totals(pieces));
    let context = move || {
        let at = at.get();
        if live.get() {
            view! { <span>{device.get()}</span> }.into_any()
        } else {
            let when = (at > 0).then(|| format!("{} {}", calendar::day_name(at), calendar::time(at)));
            let length = move || fmt::duration(totals.get().0);
            view! { <span>{when}</span> <span>{length}</span> }.into_any()
        }
    };
    let rtfx = move || {
        let (audio_ms, wall_ms) = totals.get();
        (audio_ms > 0).then(|| view! { <span>{format!("RTFx {}", fmt::speed(audio_ms, wall_ms))}</span> })
    };
    let measured = move || view! { <span class="meta t-caption ink-2 num">{context} {rtfx}</span> };
    view! {
        <Show when=move || { edits.get() > 0 } fallback=measured>
            <button class="versions press" on:click=switch>
                {measured}
                <span class="meta t-caption ink-2 num">
                    <span>"다듬음 "{edits}</span>
                    <span class="link">{label}</span>
                </span>
            </button>
        </Show>
    }
}

#[component]
fn DeleteRecord(record: Memo<u64>) -> impl IntoView {
    let (store, nav) = (store(), nav());
    let delete = move || {
        bridge::send(Command::DeleteRecord(record.get_untracked()));
        store.toast.set(Some(Toast { text: "기록을 지웠습니다".to_owned(), undo: true }));
        bridge::feel(Haptic::Discard);
        nav.drop_back();
    };
    view! { <IconButton icon=icon::TRASH label="기록 지우기" on_press=delete /> }
}

/// 받아쓰는 언어. 다음 구간부터 적용된다.
#[component]
fn LanguageChip() -> impl IntoView {
    let chosen = store().settings(|s| s.language.clone());
    let open = RwSignal::new(false);
    view! {
        <button class="chip t-label press" aria-haspopup="dialog" on:click=move |_| open.set(true)>
            {move || catalog::language_label(chosen.get().as_deref())}
            <Icon path=icon::DOWN small=true />
        </button>
        <LanguageSheet open />
    }
}

#[component]
pub fn LanguageSheet(open: RwSignal<bool>) -> impl IntoView {
    let chosen = store().settings(|s| s.language.clone());
    let options = LANGUAGES.iter().map(|language| (language.code.map(str::to_owned), language.label)).collect();
    let detail = store().watch(|s| {
        let names: Vec<_> = s.heard_languages().iter().map(|code| catalog::language_label(Some(code))).collect();
        names.join(", ")
    });
    view! {
        <Choices open title="언어" options chosen detail on_choose=|code| bridge::change(Change::Language(code)) />
    }
}

/// 목록의 기록 하나. 방금 받아쓴 기록을 누르면 이어서 말할 수 있는 화면으로 연다.
#[component]
pub fn RecordRow(summary: Summary) -> impl IntoView {
    let (store, nav) = (store(), nav());
    let Summary { id, source, preview, audio_ms, speakers, .. } = summary;
    let current = store.watch(move |s| s.session.as_ref().is_some_and(|session| session.record == id));
    let open = move |_| {
        if current.get_untracked() {
            nav.unfold(Page::Dictation, id);
        } else {
            store.record.set(None);
            bridge::send(Command::OpenRecord(id));
            nav.unfold(Page::Record, id);
        }
    };
    view! {
        <button data-record=id.to_string() on:click=open>
            <p class="clamp">{preview}</p>
            <p class="meta t-caption ink-3 num">
                <span>{calendar::time(id)}</span>
                <span>{fmt::duration(audio_ms)}</span>
                {(speakers > 1).then(|| view! { <span>{format!("화자 {speakers}명")}</span> })}
                {(source == Source::Keyboard).then(|| view! { <span>"키보드"</span> })}
            </p>
        </button>
    }
}
