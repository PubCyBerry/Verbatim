//! 메시지 목록. VAD가 나눈 구간 하나가 메시지 하나이고, 가장 새 메시지가 아래에 온다.

use js_sys::Date;
use leptos::{html, prelude::*};
use verbatim_core::{
    fmt,
    speaker::{self, SpeakerRun, Word},
    state::{Segment, SegmentState},
};
use wasm_bindgen::JsValue;
use web_sys::{ScrollBehavior, ScrollIntoViewOptions, ScrollLogicalPosition};

use crate::{
    store::{Message, store},
    widgets::{Icon, icon},
};

/// 화자 번호를 구별하는 색. 번호가 색의 수를 넘으면 처음 색부터 다시 쓴다. 색각 이상에서도 구별되는 Okabe-Ito 색이다.
const SPEAKER_COLORS: [&str; 8] =
    ["#e69f00", "#56b4e9", "#009e73", "#f0e442", "#0072b2", "#d55e00", "#cc79a7", "#999999"];

/// 목록은 아래에서 위로 쌓이므로(style.css의 column-reverse) 맨 아래를 보고 있으면 새 메시지를 따라가고,
/// 지난 메시지를 읽고 있으면 브라우저가 보던 곳에 머물게 한다(scroll anchoring).
#[component]
pub fn MessageList() -> impl IntoView {
    let messages = store().messages;
    let expanded = RwSignal::new(None);
    let list = NodeRef::<html::Section>::new();
    let at_end = RwSignal::new(true);
    let scrolled = move |_| {
        // 손으로 맨 아래까지 내리면 위치가 0이 아니라 1px보다 작은 값에서 멈추기도 한다. scroll_top은 소수를 버린다.
        let end = list.get_untracked().is_none_or(|list| list.scroll_top() == 0);
        if end != at_end.get_untracked() {
            at_end.set(end);
        }
    };
    let newest_first = move || {
        let mut messages = messages.get();
        messages.reverse();
        messages
    };
    let item = move |message| view! { <MessageItem message expanded /> };
    view! {
        <section class="messages" class:at-end=at_end aria-label="받아쓴 메시지" node_ref=list on:scroll=scrolled>
            <For each=newest_first key=|message| message.id children=item />
        </section>
    }
}

#[component]
fn MessageItem(message: Message, expanded: RwSignal<Option<i32>>) -> impl IntoView {
    let Message { id, segment } = message;
    let segment = RwSignal::from(segment);
    let state = Memo::new(move |_| segment.with(|s| s.state));
    move || match state.get() {
        SegmentState::Empty => {
            let text = segment.with(|s| join([clock(s.started_at), Some(audio(s)), Some("인식된 말 없음".to_owned())]));
            view! { <p class="notice-line label-medium">{text}</p> }.into_any()
        }
        SegmentState::Failed => {
            let reason = segment.with(|s| s.note.as_ref().map(|note| format!(": {note}")));
            view! { <p class="notice-line label-medium failed">"전사 실패" {reason}</p> }.into_any()
        }
        _ => view! { <Bubble id segment expanded /> }.into_any(),
    }
}

/// 말풍선에 적는 것.
#[derive(Clone, PartialEq)]
enum Content {
    /// 아직 글자가 없음.
    Waiting,
    Text(String),
    /// 화자별로 나눈 글.
    Speakers(Vec<SpeakerRun>),
}

/// 전사 한 번의 결과. 단어 타임스탬프가 있으면 누를 때 단어별 시각을 펼치고, 화자를 구했으면 화자별로 글을 나눈다.
#[component]
fn Bubble(id: i32, segment: RwSignal<Segment>, expanded: RwSignal<Option<i32>>) -> impl IntoView {
    let pending = Memo::new(move |_| segment.with(Segment::pending));
    let words = Memo::new(move |_| segment.with(|s| s.words.clone()));
    let has_words = Memo::new(move |_| words.with(|words| !words.is_empty()));
    let content = Memo::new(move |_| segment.with(content_of));
    let open = Memo::new(move |_| expanded.get() == Some(id) && has_words.get());

    let item = NodeRef::<html::Div>::new();
    let toggle = move |_| {
        if !has_words.get_untracked() {
            return;
        }
        let opening = !open.get_untracked();
        expanded.set(opening.then_some(id));
        if opening {
            // 펼친 메시지의 아래 끝을 목록의 아래 끝에 맞춘다.
            request_animation_frame(move || {
                if let Some(item) = item.get_untracked() {
                    let options = ScrollIntoViewOptions::new();
                    options.set_behavior(ScrollBehavior::Smooth);
                    options.set_block(ScrollLogicalPosition::End);
                    item.scroll_into_view_with_scroll_into_view_options(&options);
                }
            });
        }
    };
    view! {
        <div class="message-item" node_ref=item>
            <div class="bubble" class:pending=pending class:pressable=has_words on:click=toggle>
                {move || match content.get() {
                    Content::Waiting => view! { <div class="dots"><i /><i /><i /></div> }.into_any(),
                    Content::Text(text) => view! { <p class="text body-large">{text}</p> }.into_any(),
                    Content::Speakers(runs) => runs.into_iter().map(speaker_run).collect_view().into_any(),
                }}
                <Show when=move || open.get()>
                    <WordTimes words=words.get() />
                </Show>
            </div>
            <div class="meta label-small">
                <Show when=move || has_words.get()>
                    <button class="words" class:open=open aria-expanded=move || open.get().to_string() on:click=toggle>
                        {move || format!("단어 {}개", words.with(Vec::len))}
                        <Icon path=icon::EXPAND_MORE />
                    </button>
                </Show>
                <span class="muted">{move || segment.with(meta)}</span>
            </div>
        </div>
    }
}

fn content_of(segment: &Segment) -> Content {
    if segment.text.is_empty() {
        return Content::Waiting;
    }
    let runs = speaker::split(&segment.text, &segment.words, &segment.turns);
    if segment.pending() || runs.is_empty() { Content::Text(segment.text.clone()) } else { Content::Speakers(runs) }
}

fn speaker_run(run: SpeakerRun) -> impl IntoView {
    let color = SPEAKER_COLORS[(run.speaker - 1).rem_euclid(SPEAKER_COLORS.len() as i32) as usize];
    view! {
        <div class="speaker">
            <span class="label-medium"><i style:background=color />{format!("화자 {}", run.speaker)}</span>
            <p class="text body-large">{run.text}</p>
        </div>
    }
}

/// 단어마다 발화가 시작한 시각과 끝난 시각.
#[component]
fn WordTimes(words: Vec<Word>) -> impl IntoView {
    let word = |word: Word| {
        let times = format!("{:.2}~{:.2}", word.start_ms as f64 / 1e3, word.end_ms as f64 / 1e3);
        view! { <li><span class="body-medium">{word.text}</span><span class="label-small muted">{times}</span></li> }
    };
    view! {
        <div class="word-times">
            <p class="label-small">"단어가 발화된 시각 (구간의 시작부터 센 초)"</p>
            <ul>{words.into_iter().map(word).collect_view()}</ul>
        </div>
    }
}

/// 말풍선 아래에 적는 시각과 측정값.
fn meta(segment: &Segment) -> String {
    let said = |shown: bool, text: &str| shown.then(|| text.to_owned());
    let time = clock(segment.started_at);
    match segment.state {
        SegmentState::Listening => join([time, said(true, "말하는 중")]),
        SegmentState::Queued => join([time, Some(audio(segment)), said(true, "전사 중")]),
        _ => join([
            time,
            Some(audio(segment)),
            Some(format!("RTF {:.2}", segment.rtf())),
            said(segment.aligning, "단어 정렬 중"),
            said(segment.labeling, "화자 구분 중"),
            said(segment.speaker_unknown, "화자 미확인"),
            segment.note.clone(),
        ]),
    }
}

fn audio(segment: &Segment) -> String {
    format!("음성 {}", fmt::seconds(segment.audio_ms))
}

fn join<const N: usize>(parts: [Option<String>; N]) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// epoch ms를 이 기기의 시:분:초로 적는다. 시각을 모르면 `None`.
fn clock(epoch_ms: u64) -> Option<String> {
    let date = Date::new(&JsValue::from_f64(epoch_ms as f64));
    let time = format!("{:02}:{:02}:{:02}", date.get_hours(), date.get_minutes(), date.get_seconds());
    (epoch_ms > 0).then_some(time)
}
