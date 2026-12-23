//! 받아쓴 글을 이어 읽는 문단으로 보여 준다. 받아쓰는 화면과 기록이 함께 쓴다.

use std::{borrow::Cow, collections::HashSet};

use leptos::{html, prelude::*};
use verbatim_core::{
    fmt,
    ipc::Command,
    prose,
    record::speaker_name,
    refine::{Edit, Kind},
    speaker::{Cast, Word},
    spring::{FADE_OUT, GLIDE, SNAP},
    state::{Said, Segment, SegmentState},
};

use web_sys::Element;

use crate::{
    bridge, calendar,
    living::{LivingText, forget},
    meter::Caret,
    motion::{Motion, animate, fade_in, on_mount, slide},
    overlay::Sheet,
    shuffle::follow_text,
    store::Piece,
    widgets::{Button, Fact},
    words::{Token, concat, stem, tokens},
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
    /// 다듬은 글 대신 말한 그대로의 글을 보여 줄지 여부.
    as_it_was: RwSignal<bool>,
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
    /// 다듬은 글 대신 말한 그대로의 글을 보여 줄지 여부.
    as_it_was: RwSignal<bool>,
) -> impl IntoView {
    let cast = Memo::new(move |_| read(pieces, |segments| Cast::of(segments)));
    let opened = RwSignal::new(false);
    request_animation_frame(move || {
        opened.try_set(true);
    });
    let moving = Signal::derive(move || opened.get() && live.get());
    let text = Text { pieces, cast, names, record, inspected: RwSignal::new(None), moving, as_it_was };
    forget();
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
        if let (Some(body), Some(flow)) = (body.get(), flow.get()) {
            follow_text(&body, &flow, follow_end);
        }
    });

    let outline = Memo::new(move |_| {
        let (paragraphs, broken) = read(pieces, |segments| {
            let shown = |segment| if as_it_was.get() { as_said(segment) } else { Cow::Borrowed(segment) };
            let segments: Vec<_> = segments.into_iter().map(shown).collect();
            // 글 다듬기가 앞 구간과 줄을 나눈 구간.
            let broken: HashSet<_> = segments.iter().filter(|s| s.text.starts_with('\n')).map(|s| s.id).collect();
            (cast.with(|cast| prose::paragraphs(segments.iter().map(|segment| &**segment), cast)), broken)
        });
        let mut before = None;
        let outline = |paragraph: prose::Paragraph| {
            let parts: Vec<_> = paragraph.parts.iter().map(|part| (part.segment, part.run)).collect();
            let speaker = paragraph.speaker.filter(|&speaker| before != Some(speaker));
            before = paragraph.speaker;
            let (id, run) = parts[0];
            // 빈 줄 없이 나눈 줄은 목록처럼 이어진 글이다.
            let close = !paragraph.blank && run == 0 && broken.contains(&id);
            Outline { key: parts[0], speaker, close, parts }
        };
        paragraphs.into_iter().map(outline).collect::<Vec<_>>()
    });
    let paragraph = move |Outline { key, .. }: Outline| {
        // 문단에 글이 이어지거나 화자를 알게 되어도 문단은 그대로 두고 바뀐 것만 고친다.
        let this = Memo::new(move |_| outline.with(|all| all.iter().find(|o| o.key == key).cloned()));
        let speaker = Memo::new(move |_| this.with(|o| o.as_ref().and_then(|o| o.speaker)));
        let close = move || this.with(|o| o.as_ref().is_some_and(|o| o.close));
        let parts = move || this.with(|o| o.as_ref().map(|o| o.parts.clone())).unwrap_or_default();
        let last = Memo::new(move |_| live.get() && outline.with(|all| all.last().is_some_and(|o| o.key == key)));
        view! {
            <div class="para" class:close=close>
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

/// 다듬기 전의 글로 되돌린 구간. 고친 곳이 없으면 그대로다.
fn as_said(segment: &Segment) -> Cow<'_, Segment> {
    match &segment.said {
        Some(said) => Cow::Owned(Segment { text: said.text.clone(), words: said.words.clone(), ..segment.clone() }),
        None => Cow::Borrowed(segment),
    }
}

/// 구간의 `run`번째 조각. `as_it_was`면 말한 그대로의 글이고, 글 다듬기가 뺀 말에 줄을 긋는다. 말한 그대로 쓰기로 한 구간은
/// 뺀 말이 없으므로 긋지 않는다.
fn part_text(segment: &Segment, cast: &Cast, run: usize, as_it_was: bool) -> Vec<Token> {
    let shown = if as_it_was { as_said(segment) } else { Cow::Borrowed(segment) };
    let mut runs = prose::runs(&shown, cast);
    if run >= runs.len() {
        return Vec::new();
    }
    let said = segment.said.as_ref().filter(|said| as_it_was && !said.kept);
    // 조각이 시작하는 자리는 앞 조각부터 차례로 찾는다. 되풀이한 말이 있으면 글만으로는 어느 것인지 알 수 없다.
    let place = said.and_then(|said| {
        runs[..=run].iter().try_fold(0..0, |before, (_, text)| {
            let start = before.end + said.text[before.end..].find(text.as_str())?;
            Some(start..start + text.len())
        })
    });
    let text = runs.swap_remove(run).1;
    let struck: Vec<_> = said.zip(place).map_or_else(Vec::new, |(said, place)| {
        let within = |edit: &&Edit| is_removed(edit.kind) && edit.start < place.end && edit.end > place.start;
        let range = |edit: &Edit| edit.start.max(place.start) - place.start..edit.end.min(place.end) - place.start;
        said.edits.iter().filter(within).map(range).collect()
    });
    tokens(&text, &struck)
}

/// 글을 뺀 문단의 구성. 글은 조각마다 따로 읽으므로 중간 결과가 바뀌어도 문단을 다시 만들지 않는다.
#[derive(Clone, PartialEq)]
struct Outline {
    /// 첫 조각.
    key: (i32, usize),
    /// 이름을 보여 줄 화자. 앞 문단과 같은 사람이면 보여 주지 않는다.
    speaker: Option<i32>,
    /// 앞 문단에 바짝 붙일지 여부.
    close: bool,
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
    let removed = {
        let segment = segment.clone();
        Signal::derive(move || segment.with(removed_words))
    };
    let content = Memo::new(move |_| {
        segment.with(|segment| text.cast.with(|cast| part_text(segment, cast, run, text.as_it_was.get())))
    });
    // 화자를 알게 되어 구간을 나눠 생긴 조각은 이미 읽은 글이다.
    let fresh = run == 0 && text.moving.get_untracked();
    let press = move |_| {
        if !pending.get_untracked() {
            text.inspected.set(Some(id));
        }
    };
    view! { <span on:click=press><LivingText name=format!("{id}-{run}") text=content pending removed fresh /></span> }
}

/// 글 다듬기가 뺀 낱말. 다듬지 않았으면 `None`.
fn removed_words(segment: &Segment) -> Option<Vec<String>> {
    let said = segment.said.as_ref()?;
    let removed = said.edits.iter().filter(|edit| is_removed(edit.kind));
    let words = removed.flat_map(|edit| tokens(&said.text[edit.start..edit.end], &[]));
    Some(words.map(|word| stem(&word.text).to_owned()).collect())
}

/// 말을 뺀 것인지 여부. 아니면 표기나 줄을 바꾼 것이다.
fn is_removed(kind: Kind) -> bool {
    matches!(kind, Kind::Filler | Kind::Repeat | Kind::Repair)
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
    let said = Memo::new(move |_| segment.with(|s| s.as_ref().and_then(|s| Some((s.id, s.said.clone()?)))));
    let said = move || said.get().map(|(id, said)| view! { <AsSaid id said record=text.record open /> });
    view! {
        <Sheet open title=value(|s| calendar::time(s.started_at))>
            {said}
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

/// 다듬기 전에 말한 그대로의 글과, 이 구간에 어느 글을 쓸지 바꾸는 버튼. 뺀 말에는 줄을 긋는다.
#[component]
fn AsSaid(id: i32, said: Said, record: Signal<u64>, open: RwSignal<bool>) -> impl IntoView {
    let struck: Vec<_> = said.edits.iter().filter(|e| is_removed(e.kind)).map(|e| e.start..e.end).collect();
    let part = |same: &[Token]| {
        let text = concat(same);
        if same[0].struck { view! { <s>{text}</s> }.into_any() } else { text.into_any() }
    };
    let parts = tokens(&said.text, &struck).chunk_by(|a, b| a.struck == b.struck).map(part).collect_view();
    let kept = said.kept;
    let switch = move || {
        bridge::send(Command::UseSaid { record: record.get_untracked(), segment: id, said: !kept });
        // 바뀌는 글이 보이도록 패널을 닫는다.
        open.set(false);
    };
    view! {
        <p class="said">{parts}</p>
        <Button text=if kept { "다듬은 글 쓰기" } else { "말한 그대로 쓰기" } class="small" on_press=switch />
    }
}

/// 글 다듬기가 고친 곳의 수. 말한 그대로 쓰기로 한 구간은 세지 않는다.
pub fn edit_count(pieces: Signal<Vec<Piece>>) -> usize {
    read(pieces, count_edits)
}

fn count_edits(segments: Vec<&Segment>) -> usize {
    let said = segments.into_iter().filter_map(|segment| segment.said.as_ref());
    said.filter(|said| !said.kept).map(|said| said.edits.len()).sum()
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

#[cfg(test)]
mod tests {
    use verbatim_core::{
        refine::{Rules, refine},
        speaker::SpeakerTurn,
    };

    use super::*;

    /// 줄이 그어진 말은 대괄호로 묶어 적는다.
    fn marked(tokens: &[Token]) -> String {
        let mark = |same: &[Token]| {
            let text = concat(same);
            if same[0].struck { format!("[{}] ", text.trim_end()) } else { text }
        };
        tokens.chunk_by(|a, b| a.struck == b.struck).map(mark).collect()
    }

    fn refined(said: &str, words: &[Word], turns: &[SpeakerTurn]) -> Segment {
        let mut segment = Segment {
            state: SegmentState::Done,
            text: said.to_owned(),
            words: words.to_vec(),
            turns: turns.to_vec(),
            ..Segment::default()
        };
        segment.set_refined(refine(said, words, Some("ko"), Rules::ALL));
        segment
    }

    #[test]
    fn what_was_taken_out_is_struck_in_place() {
        let segment = refined("음, 내일 제가 제가 갈게요.", &[], &[]);
        let text = |as_it_was| marked(&part_text(&segment, &Cast::default(), 0, as_it_was));
        assert_eq!(text(false), "내일 제가 갈게요.");
        assert_eq!(text(true), "[음,] 내일 [제가] 제가 갈게요.");
        assert_eq!(removed_words(&segment), Some(vec!["음".to_owned(), "제가".to_owned()]));
    }

    #[test]
    fn only_the_edits_in_use_are_counted() {
        let (mut first, second) = (refined("음, 내일 제가 제가 갈게요.", &[], &[]), refined("음, 네.", &[], &[]));
        let plain = refined("좋아요.", &[], &[]);
        assert_eq!(count_edits(vec![&first, &second, &plain]), 3);
        first.said.as_mut().unwrap().kept = true;
        assert_eq!(count_edits(vec![&first, &second, &plain]), 1);
        assert_eq!(count_edits(vec![&first, &plain]), 0);
    }

    #[test]
    fn a_segment_used_as_said_has_nothing_struck() {
        let said = "내일 세 시, 아니 네 시에 만나요.";
        let mut segment = refined(said, &[], &[]);
        let text = |segment: &Segment, as_it_was| marked(&part_text(segment, &Cast::default(), 0, as_it_was));
        let (before, struck) = (text(&segment, false), text(&segment, true));
        assert!(struck.contains('['), "{struck}");

        segment.use_said(true);
        assert_eq!((text(&segment, false), text(&segment, true)), (said.to_owned(), said.to_owned()));

        segment.use_said(false);
        assert_eq!((text(&segment, false), text(&segment, true)), (before, struck));
    }

    #[test]
    fn each_speaker_keeps_what_they_said() {
        let word = |text: &str, i: i64| Word { text: text.to_owned(), start_ms: i * 1000, end_ms: i * 1000 + 900 };
        let words = [word("음,", 0), word("네.", 1), word("음,", 2), word("좋아요.", 3)];
        let turn = |speaker, i: i64| SpeakerTurn { speaker, start_ms: i * 1000, end_ms: i * 1000 + 1900 };
        let segment = refined("음, 네. 음, 좋아요.", &words, &[turn(1, 0), turn(2, 2)]);
        let cast = Cast::of([&segment]);
        let part = |run, as_it_was| marked(&part_text(&segment, &cast, run, as_it_was));
        assert_eq!((part(0, false), part(1, false)), ("네.".to_owned(), "좋아요.".to_owned()));
        assert_eq!((part(0, true), part(1, true)), ("[음,] 네.".to_owned(), "[음,] 좋아요.".to_owned()));
    }
}
