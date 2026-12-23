//! 받아쓴 글을 이어 읽는 문단으로 보여 준다. 받아쓰는 화면과 기록이 함께 쓴다.

use std::collections::HashSet;

use leptos::{html, prelude::*};
use verbatim_core::{
    fmt,
    ipc::Command,
    prose,
    record::speaker_name,
    speaker::{Cast, Word},
    spring::{FADE_OUT, GLIDE, SNAP},
    state::{Segment, SegmentState},
};

use web_sys::Element;

use crate::{
    bridge, calendar,
    living::{LivingText, follow_growth},
    meter::Caret,
    motion::{Motion, animate, fade_in, on_mount, slide},
    overlay::Sheet,
    store::Piece,
    widgets::{Button, Fact},
};

/// 화자의 색은 여덟 가지다(style.css의 `--speaker-*`). 화자 구분 모델도 여덟 명까지 구분한다.
const SPEAKER_COLORS: i32 = 8;

/// 화면에 보여 주는 글. `record`는 이 글이 있는 기록의 번호.
#[derive(Clone, Copy)]
struct Text {
    pieces: Signal<Vec<Piece>>,
    cast: Memo<Cast>,
    names: Signal<Vec<(i32, String)>>,
    record: Signal<u64>,
    /// 자세히 보고 있는 구간의 번호.
    inspected: RwSignal<Option<i32>>,
    /// 새로 생긴 것이 자리를 벌리며 나타나는지 여부. 이미 있던 글을 열 때는 움직이지 않는다.
    moving: Signal<bool>,
    /// 한 번이라도 보여 준 구간. 화자를 알게 되어 문단을 다시 나눠도 읽은 글이 다시 나타나지 않게 한다.
    seen: StoredValue<HashSet<i32>>,
}

impl Text {
    fn piece(self, id: i32) -> Option<Piece> {
        self.pieces.with_untracked(|pieces| pieces.iter().find(|p| p.id == id).cloned())
    }
}

#[component]
pub fn Reading(
    #[prop(into)] pieces: Signal<Vec<Piece>>,
    #[prop(into)] names: Signal<Vec<(i32, String)>>,
    #[prop(into)] record: Signal<u64>,
    /// 듣고 있는지 여부. 글의 끝에 점을 둔다.
    #[prop(optional, into)]
    live: Signal<bool>,
    /// 새 글이 이어지는 맨 끝을 보여 줄지 여부. 아니면 처음부터 보여 준다.
    #[prop(optional)]
    follow_end: bool,
) -> impl IntoView {
    let cast = Memo::new(move |_| read(pieces, |segments| Cast::of(segments)));
    let opened = RwSignal::new(false);
    request_animation_frame(move || {
        opened.try_set(true);
    });
    let moving = Signal::derive(move || opened.get() && live.get());
    let text =
        Text { pieces, cast, names, record, inspected: RwSignal::new(None), moving, seen: StoredValue::default() };
    let (flow, body) = (NodeRef::<html::Div>::new(), NodeRef::<html::Div>::new());
    let at_end = RwSignal::new(true);
    let scrolled = move |_| {
        // 손으로 맨 아래까지 내리면 위치가 0이 아니라 1px보다 작은 값에서 멈추기도 한다. scroll_top은 소수를 버린다.
        let end = flow.get_untracked().is_none_or(|flow| flow.scroll_top() == 0);
        if end != at_end.get_untracked() {
            at_end.set(end);
        }
    };
    Effect::new(move || {
        if let (true, Some(body), Some(flow)) = (follow_end, body.get(), flow.get()) {
            follow_growth(&body, &flow);
        }
    });

    let outline = Memo::new(move |_| {
        let paragraphs = read(pieces, |segments| cast.with(|cast| prose::paragraphs(segments, cast)));
        let mut before = None;
        let outline = |paragraph: prose::Paragraph| {
            let parts: Vec<_> = paragraph.parts.iter().map(|part| (part.segment, part.run)).collect();
            let speaker = paragraph.speaker.filter(|&speaker| before != Some(speaker));
            before = paragraph.speaker;
            Outline { key: parts[0], speaker, parts }
        };
        paragraphs.into_iter().map(outline).collect::<Vec<_>>()
    });
    let paragraph = move |Outline { key, .. }: Outline| {
        // 문단에 글이 이어지거나 화자를 알게 되어도 문단은 그대로 두고 바뀐 것만 고친다.
        let this = Memo::new(move |_| outline.with(|all| all.iter().find(|o| o.key == key).cloned()));
        let speaker = Memo::new(move |_| this.with(|o| o.as_ref().and_then(|o| o.speaker)));
        let parts = move || this.with(|o| o.as_ref().map(|o| o.parts.clone())).unwrap_or_default();
        let last = Memo::new(move |_| live.get() && outline.with(|all| all.last().is_some_and(|o| o.key == key)));
        view! {
            <div class="para">
                {move || speaker.get().map(|speaker| view! { <Speaker speaker text /> })}
                <p>
                    <For each=parts key=|part| *part children=move |part| view! { <Part text part /> " " } />
                    <Show when=move || last.get()><Caret /></Show>
                </p>
            </div>
        }
    };
    let silent = move || live.get() && outline.with(Vec::is_empty);
    view! {
        <Speakers text />
        <div class="paper">
            <div class="flow" class:follow-end=follow_end class:at-end=at_end node_ref=flow on:scroll=scrolled>
                <div class="prose" node_ref=body>
                    <For each=move || outline.get() key=|o| o.key children=paragraph />
                    <Show when=silent>
                        <div class="para appear"><p><span class="part pending">"듣고 있습니다"</span><Caret /></p></div>
                    </Show>
                </div>
            </div>
        </div>
        <Inspector text />
    }
}

/// 구간들을 한꺼번에 읽는다. 구간 하나라도 바뀌면 다시 계산하게 된다.
fn read<R>(pieces: Signal<Vec<Piece>>, read: impl FnOnce(Vec<&Segment>) -> R) -> R {
    pieces.with(|pieces| {
        let segments: Vec<_> = pieces.iter().map(|piece| piece.segment.read()).collect();
        read(segments.iter().map(|segment| &**segment).collect())
    })
}

/// 글을 뺀 문단의 구성. 글은 조각마다 따로 읽으므로 중간 결과가 바뀌어도 문단을 다시 만들지 않는다.
#[derive(Clone, PartialEq)]
struct Outline {
    /// 첫 조각.
    key: (i32, usize),
    /// 이름을 보여 줄 화자. 앞 문단과 같은 사람이면 보여 주지 않는다.
    speaker: Option<i32>,
    /// 구간의 번호와 그 구간 안에서 몇 번째 조각인지.
    parts: Vec<(i32, usize)>,
}

/// 구간 하나의 글. 누르면 그 구간을 자세히 본다.
#[component]
fn Part(text: Text, part: (i32, usize)) -> impl IntoView {
    let (id, run) = part;
    let segment = text.piece(id).map(|piece| piece.segment).unwrap_or_default();
    let pending = {
        let segment = segment.clone();
        Memo::new(move |_| segment.with(Segment::pending))
    };
    let content = Memo::new(move |_| {
        let mut runs = segment.with(|segment| text.cast.with(|cast| prose::runs(segment, cast)));
        if run < runs.len() { runs.swap_remove(run).1 } else { String::new() }
    });
    let first = text.seen.try_update_value(|seen| seen.insert(id)).unwrap_or_default();
    let fresh = first && text.moving.get_untracked();
    let press = move |_| {
        if !pending.get_untracked() {
            text.inspected.set(Some(id));
        }
    };
    view! { <span on:click=press><LivingText text=content pending fresh /></span> }
}

fn color(speaker: i32) -> String {
    format!("--color: var(--speaker-{})", (speaker - 1).rem_euclid(SPEAKER_COLORS) + 1)
}

#[component]
fn Speaker(speaker: i32, text: Text) -> impl IntoView {
    let node = NodeRef::<html::Span>::new();
    on_mount(node, move |name| {
        if text.moving.get_untracked() {
            show_up(&name);
            // 이름이 차지한 자리만큼 그 아래의 글이 밀려 내려간다.
            let height = name.offset_height();
            let mut below = name.next_element_sibling();
            let mut paragraph = name.parent_element();
            while let Some(element) = below {
                slide(&element, 0, -height, GLIDE);
                below = paragraph.and_then(|p| p.next_element_sibling());
                paragraph = below.clone();
            }
        }
    });
    view! {
        <span class="speaker t-label" style=color(speaker) node_ref=node>
            <i />{move || text.names.with(|names| speaker_name(names, speaker))}
        </span>
    }
}

fn show_up(element: &Element) {
    // 있던 글이 비켜난 자리에 나타나야 글과 겹치지 않는다.
    fade_in(element, FADE_OUT);
    animate(element, "transform", "scale(0.9)", "none", Motion::spring(SNAP).after(FADE_OUT));
}

/// 대화에 참여한 화자와 각자 말한 비율. 화자가 한 명이면 보여 주지 않는다. 화자를 누르면 이름을 붙인다.
#[component]
fn Speakers(text: Text) -> impl IntoView {
    let naming = RwSignal::new(None::<i32>);
    let several = Memo::new(move |_| text.cast.with(|cast| !cast.is_empty()));
    let speakers =
        Memo::new(move |_| text.cast.with(Cast::shares).iter().map(|(speaker, _)| *speaker).collect::<Vec<_>>());
    let share = move |speaker: i32| {
        text.cast.with(|cast| cast.shares().iter().find(|(s, _)| *s == speaker).map_or(0, |(_, share)| *share))
    };
    let legend = move |speaker: i32| {
        view! {
            <button class="speaker t-label press" style=color(speaker) on:click=move |_| naming.set(Some(speaker))>
                <i />
                {move || text.names.with(|names| speaker_name(names, speaker))}
                <span class="t-caption ink-3 num">{move || share(speaker)}"%"</span>
            </button>
        }
    };
    // 앞의 화자들이 말한 비율의 합에서 시작한다. 막대 사이에는 0.6%를 비운다.
    let from = move |speaker: i32| {
        text.cast
            .with(|cast| cast.shares().iter().take_while(|(s, _)| *s != speaker).map(|(_, share)| *share).sum::<u32>())
    };
    let bar = move |speaker: i32| {
        let style = move || {
            let (from, share) = (f64::from(from(speaker)) / 100.0, f64::from(share(speaker)) / 100.0);
            format!("--from:{from:.2};--share:{:.3};{}", (share - 0.006).max(0.004), color(speaker))
        };
        view! { <i style=style /> }
    };
    let node = NodeRef::<html::Div>::new();
    on_mount(node, move |cast| {
        if text.moving.get_untracked() {
            show_up(&cast);
            // 글이 화면보다 길면 아래 끝에 맞춰져 있어 밀려 내려가지 않는다.
            let paper = cast.next_element_sibling();
            let flow = paper.as_ref().and_then(|paper| paper.query_selector(".flow").ok().flatten());
            let hidden = flow.map_or(0, |flow| flow.scroll_height() - flow.client_height());
            if let Some(paper) = paper {
                slide(&paper, 0, -(cast.offset_height() - hidden).max(0), GLIDE);
            }
        }
    });
    view! {
        <Show when=move || several.get()>
            <div class="cast" node_ref=node>
                <div class="speakers"><For each=move || speakers.get() key=|s| *s children=legend /></div>
                <div class="shares"><For each=move || speakers.get() key=|s| *s children=bar /></div>
            </div>
        </Show>
        <NameSheet text naming />
    }
}

/// 화자에게 이름을 붙이는 패널.
#[component]
fn NameSheet(text: Text, naming: RwSignal<Option<i32>>) -> impl IntoView {
    let open = follow(naming);
    let draft = RwSignal::new(String::new());
    Effect::new(move || {
        if let Some(speaker) = naming.get() {
            let given =
                text.names.with_untracked(|n| n.iter().find(|(s, _)| *s == speaker).map(|(_, name)| name.clone()));
            draft.set(given.unwrap_or_default());
        }
    });
    let save = move || {
        if let Some(speaker) = naming.get_untracked() {
            let record = text.record.get_untracked();
            bridge::send(Command::NameSpeaker { record, speaker, name: draft.get_untracked() });
        }
        open.set(false);
    };
    view! {
        <Sheet open title="화자의 이름">
            <form
                class="form"
                on:submit=move |event| {
                    event.prevent_default();
                    save();
                }
            >
                <label class="field">
                    <input
                        type="text"
                        autofocus
                        placeholder=move || naming.get().map(|speaker| speaker_name(&[], speaker))
                        prop:value=draft
                        on:input=move |event| draft.set(event_target_value(&event))
                    />
                </label>
                <Button text="저장" class="primary" on_press=save />
            </form>
        </Sheet>
    }
}

/// 구간 하나의 측정값과 단어 타임스탬프.
#[component]
fn Inspector(text: Text) -> impl IntoView {
    let open = follow(text.inspected);
    // 닫히는 동안에도 마지막으로 본 구간을 보여 준다.
    let segment = Memo::new(move |previous: Option<&Option<Segment>>| {
        let piece = text.inspected.get().and_then(|id| text.piece(id));
        piece.map(|p| p.segment.get()).or_else(|| previous.cloned().flatten())
    });
    let value = move |read: fn(&Segment) -> String| {
        Signal::derive(move || segment.with(|s| s.as_ref().map(read).unwrap_or_default()))
    };
    let words = move || segment.with(|s| s.as_ref().map(|s| s.words.clone()).unwrap_or_default());
    let word = |word: Word| {
        view! {
            <li><span class="t-label">{word.text}</span><span class="t-caption ink-3 num">{format!("{:.2}", word.start_ms as f64 / 1e3)}</span></li>
        }
    };
    view! {
        <Sheet open title=value(|s| calendar::time(s.started_at))>
            <div class="facts">
                <Fact label="음성" value=value(|s| fmt::seconds(s.audio_ms)) />
                <Fact label="전사" value=value(|s| format!("{:.2}초", fmt::secs(s.wall_ms))) />
                <Fact label="RTFx" value=value(|s| fmt::speed(s.audio_ms, s.wall_ms)) />
            </div>
            <Show when=move || !words().is_empty()>
                <ul class="word-times">{words().into_iter().map(word).collect_view()}</ul>
            </Show>
        </Sheet>
    }
}

/// `target`에 값이 있는 동안 열려 있는 창. 창을 닫으면 값도 없앤다.
pub fn follow<T: Clone + Send + Sync + 'static>(target: RwSignal<Option<T>>) -> RwSignal<bool> {
    let open = RwSignal::new(false);
    Effect::new(move || {
        if target.with(Option::is_some) {
            open.set(true);
        }
    });
    Effect::new(move || {
        if !open.get() {
            target.set(None);
        }
    });
    open
}

/// 확정된 글이 있는 구간의 음성 길이와 전사 시간의 합(ms).
pub fn totals(pieces: Signal<Vec<Piece>>) -> (u64, u64) {
    read(pieces, |segments| {
        let done = segments.into_iter().filter(|s| s.state == SegmentState::Done);
        done.fold((0, 0), |(audio, wall), s| (audio + s.audio_ms, wall + s.wall_ms))
    })
}
