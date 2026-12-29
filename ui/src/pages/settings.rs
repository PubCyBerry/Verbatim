//! 설정과, 그 안의 "제스처 및 피드백"과 "고급".

use leptos::prelude::*;
use verbatim_core::{
    catalog::{self, Model},
    haptic::Haptic,
    ipc::Command,
    keyboard::Setup,
    keys::{Gestures, Hangul, Pace, Switch, lexicon},
    record::{Keep, describe_tape},
    screenshot,
    settings::Change,
    state::TidyNeed,
};

use crate::{
    bridge, calendar,
    nav::{Page, nav},
    overlay::{Choices, Confirm, Sheet},
    pages::{dictation::LanguageSheet, models::TIDIER},
    store::store,
    widgets::{
        Button, IconButton, Phase, Progress, Row, Section, SwitchRow, download_label, icon, phase_of, verifying,
    },
};

#[component]
pub fn SettingsPage() -> impl IntoView {
    let (store, nav) = (store(), nav());
    let model = store.settings(|s| s.model.name.to_owned());
    let language = store.settings(|s| catalog::language_label(s.language.as_deref()).to_owned());
    let keep = store.settings(|s| s.keep);
    let need = store.watch(|s| s.tidy_need());
    let hangul = store.settings(|s| s.hangul);
    let keyboard = store.watch(|s| s.keyboard);
    let learned = store.watch(|s| s.learned);
    let (sees_images, screenshots) = (store.watch(|s| s.sees_images), store.settings(|s| s.screenshots));
    let (choosing_language, choosing_keep) = (RwSignal::new(false), RwSignal::new(false));
    let choosing_hangul = RwSignal::new(false);
    let (seconds, second) = (store.watch(|s| s.second_choices()), store.watch(|s| s.second_model()));
    let (second_note, choosing_second) = (store.watch(|s| s.second.note()), RwSignal::new(false));
    let (clearing, forgetting) = (RwSignal::new(false), RwSignal::new(false));
    // 바꾸면 지난 기록이 지워지는 기간과, 그 전에 묻는 말.
    let (shortening, shorter) = (RwSignal::new(false), RwSignal::new((Keep::default(), String::new(), String::new())));
    let choose_keep = move |keep: Keep| {
        let learned = store.read(|s| s.learned);
        let known = !store.read(|s| s.reading_records);
        let asking = store
            .records
            .with_untracked(|records| keep.asking(known.then_some(records.as_slice()), learned, calendar::now()));
        let Some((title, text)) = asking else { return bridge::change(Change::Keep(keep)) };
        shorter.set((keep, title, text));
        shortening.set(true);
    };
    let keeps = Keep::ALL.map(|keep| (keep, keep.label().to_owned())).to_vec();
    let boards = Hangul::ALL.map(|hangul| (hangul, hangul.label().to_owned())).to_vec();
    view! {
        <section class="page">
            <header class="bar"><h1 class="t-title">"설정"</h1></header>
            <Section title="받아쓰기">
                <Row title="모델" value=model on_press=move || nav.open(Page::Models) />
                // 고를 모델이 없으면 두지 않는다.
                <Show when=move || !seconds.with(Vec::is_empty)>
                    <Row
                        title="말이 끝나면 다시 받아쓰기"
                        detail=Signal::derive(move || second_note.get().to_owned())
                        value=Signal::derive(move || {
                            second.get().map_or("하지 않음", |model: Model| model.name).to_owned()
                        })
                        on_press=move || choosing_second.set(true)
                    />
                </Show>
                <Row title="언어" value=language on_press=move || choosing_language.set(true) />
                <SwitchRow
                    title="자동 포맷"
                    checked=store.settings(|s| s.clean)
                    on_change=|on| bridge::change(Change::Clean(on))
                />
                // 켜 두었지만 언어 모델로는 정리하지 못하면, 할 수 있게 하는 곳을 연다.
                <Show when=move || need.get().is_some()>
                    <Row
                        title=TidyNeed::TITLE
                        detail=TidyNeed::DETAIL
                        value=Signal::derive(move || need.get().map(TidyNeed::label).unwrap_or_default().to_owned())
                        on_press=move || nav.open_at(Page::Models, TIDIER)
                    />
                </Show>
                <SwitchRow
                    title="화자 구분"
                    detail="두 명 이상 말하면 화자를 표시합니다"
                    checked=store.settings(|s| s.diarize)
                    on_change=|on| bridge::change(Change::Diarize(on))
                />
            </Section>
            <Show when=move || keyboard.get() != Setup::Unsupported>
                <Section title="다른 앱">
                    <Row
                        title="음성 키보드"
                        detail="입력란에 말로 적습니다"
                        value=Signal::derive(move || {
                            match keyboard.get() {
                                Setup::Chosen => "사용 중",
                                Setup::On => "켜짐",
                                Setup::Off | Setup::Unsupported => "꺼짐",
                            }
                            .to_owned()
                        })
                        on_press=|| bridge::send(Command::SetUpKeyboard)
                    />
                    <Row
                        title="한글 자판"
                        value=Signal::derive(move || hangul.get().label().to_owned())
                        on_press=move || choosing_hangul.set(true)
                    />
                    <SwitchRow
                        title="숫자 줄"
                        detail="자판의 맨 위에 숫자를 둡니다"
                        checked=store.settings(|s| s.number_row)
                        on_change=|on| bridge::change(Change::NumberRow(on))
                    />
                    <SwitchRow
                        title="이모지 버튼"
                        detail="키보드의 위쪽 줄에 둡니다"
                        checked=store.settings(|s| s.emojis)
                        on_change=|on| bridge::change(Change::Emojis(on))
                    />
                    <SwitchRow
                        title="자동 대문자"
                        detail="영어 문장의 첫 글자를 대문자로 적습니다"
                        checked=store.settings(|s| s.capitals)
                        on_change=|on| bridge::change(Change::Capitals(on))
                    />
                    <SwitchRow
                        title="띄어쓰기 두 번으로 마침표"
                        detail="띄어쓰기를 두 번 누르면 마침표를 적습니다"
                        checked=store.settings(|s| s.double_space)
                        on_change=|on| bridge::change(Change::DoubleSpace(on))
                    />
                    <Row title="제스처 및 피드백" on_press=move || nav.open(Page::Gestures) />
                    <SwitchRow
                        title="문장 끝 부호 빼기"
                        detail="말한 글의 끝에 마침표와 느낌표를 넣지 않습니다"
                        checked=store.settings(|s| s.drop_stop)
                        on_change=|on| bridge::change(Change::DropStop(on))
                    />
                    {move || {
                        let sees = sees_images.get();
                        view! {
                            <SwitchRow
                                title="스크린샷을 클립보드에 저장"
                                detail=screenshot::describe(sees)
                                checked=Memo::new(move |_| screenshots.get() && sees)
                                on_change=move |on| {
                                    if sees {
                                        bridge::change(Change::Screenshots(on));
                                    } else {
                                        bridge::send(Command::AllowImages);
                                    }
                                }
                            />
                        }
                    }}
                    <Show when=move || learned.get()>
                        <Row title="배운 낱말 지우기" on_press=move || forgetting.set(true) />
                    </Show>
                </Section>
            </Show>
            <Section title="기록">
                {move || {
                    let detail = describe_tape(keep.get());
                    if keep.get() == Keep::Never {
                        view! { <Row title="녹음도 저장" detail=detail on_press=move || choosing_keep.set(true) /> }.into_any()
                    } else {
                        view! {
                            <SwitchRow
                                title="녹음도 저장"
                                detail=detail
                                checked=store.settings(|s| s.tape)
                                on_change=|on| bridge::change(Change::Tape(on))
                            />
                        }
                            .into_any()
                    }
                }}
                <Row
                    title="이 기기에 두는 기간"
                    value=Signal::derive(move || keep.get().label().to_owned())
                    on_press=move || choosing_keep.set(true)
                />
                <Row title="모두 지우기" on_press=move || clearing.set(true) />
            </Section>
            <Section><Row title="고급" on_press=move || nav.open(Page::Tuning) /></Section>
        </section>
        <LanguageSheet open=choosing_language />
        // 모델을 받거나 지우면 고를 수 있는 것도 달라진다.
        {move || {
            let models = seconds.get().into_iter().map(|model| (Some(model), model.title()));
            let options = [(None, "하지 않음".to_owned())].into_iter().chain(models).collect::<Vec<_>>();
            view! {
                <Choices
                    open=choosing_second
                    title="말이 끝나면 다시 받아쓰기"
                    options
                    chosen=second
                    on_choose=|model| bridge::change(Change::Second(model))
                />
            }
        }}
        <Choices
            open=choosing_keep
            title="기록을 두는 기간"
            options=keeps
            chosen=keep
            on_choose=choose_keep
        />
        <Confirm
            open=shortening
            title=Signal::derive(move || shorter.with(|(_, title, _)| title.clone()))
            text=Signal::derive(move || shorter.with(|(.., text)| text.clone()))
            action="지우기"
            on_confirm=move || bridge::change(Change::Keep(shorter.with_untracked(|(keep, ..)| *keep)))
        />
        <Choices
            open=choosing_hangul
            title="한글 자판"
            options=boards
            chosen=hangul
            on_choose=|hangul| bridge::change(Change::Hangul(hangul))
        />
        <Confirm
            open=clearing
            title="기록을 모두 지울까요?"
            text="받아쓴 글과 녹음, 사용량, 배운 낱말을 모두 지웁니다. 되돌릴 수 없습니다."
            action="모두 지우기"
            on_confirm=|| bridge::send(Command::ClearRecords)
        />
        <Confirm
            open=forgetting
            title="배운 낱말을 지울까요?"
            text="음성 키보드가 제안하려고 배운 낱말을 모두 지웁니다. 되돌릴 수 없습니다."
            action="지우기"
            on_confirm=|| bridge::send(Command::ForgetWords)
        />
    }
}

/// 음성 키보드의 키를 밀거나 길게 누를 때의 동작과 진동.
#[component]
pub fn GesturesPage() -> impl IntoView {
    let (store, nav) = (store(), nav());
    let gestures = store.settings(|s| s.gestures);
    let change = move |change: fn(&mut Gestures, u32), value: u32| {
        let mut gestures = gestures.get_untracked();
        change(&mut gestures, value);
        Change::Gestures(gestures)
    };
    let slide = Memo::new(move |_| gestures.get().slide);
    let space = Memo::new(move |_| gestures.get().space);
    let erase = Memo::new(move |_| gestures.get().erase);
    let cursor = |on: Memo<bool>| Signal::derive(move || Gestures::cursor_label(on.get()).to_owned());
    let (choosing_erase, choosing_switch) = (RwSignal::new(false), RwSignal::new(false));
    let switch = Memo::new(move |_| gestures.get().switch);
    let switches = Switch::ALL.map(|switch| (switch, switch.label().to_owned())).to_vec();
    let paces = Pace::ALL.map(|pace| (pace, pace.label().to_owned())).to_vec();
    view! {
        <section class="page">
            <header class="bar back">
                <IconButton icon=icon::LEFT label="뒤로" plain=true on_press=move || nav.back() />
                <h1 class="t-head">"제스처 및 피드백"</h1>
            </header>
            <Section title="키보드의 키">
                <Row
                    title="언어 변경 방법"
                    detail=Signal::derive(move || switch.get().label().to_owned())
                    on_press=move || choosing_switch.set(true)
                />
                <SwitchRow
                    title="키 위에서 밀기"
                    detail=cursor(slide)
                    checked=slide
                    on_change=move |on| bridge::change(change(|g, on| g.slide = on != 0, on.into()))
                />
                <SwitchRow
                    title="띄어쓰기 키를 길게 누르기"
                    detail=cursor(space)
                    checked=space
                    on_change=move |on| bridge::change(change(|g, on| g.space = on != 0, on.into()))
                />
                <Slider
                    title="길게 누르기 반응 시간"
                    below=true
                    value=Memo::new(move |_| gestures.get().hold_ms)
                    range=(*Gestures::HOLDS.start(), *Gestures::HOLDS.end(), Gestures::HOLD_STEP)
                    show=Gestures::hold_label
                    change=move |ms| change(|g, ms| g.hold_ms = ms, ms)
                />
                <Row
                    title="지우기 속도"
                    detail=Signal::derive(move || erase.get().label().to_owned())
                    on_press=move || choosing_erase.set(true)
                />
            </Section>
            <p class="t-caption ink-3">"띄어쓰기와 한/영 키는 0.3초보다 짧아지지 않습니다"</p>
            {move || switch.get().note().map(|note| view! { <p class="t-caption ink-3">{note}</p> })}
            <Section>
                <Slider
                    title="진동"
                    below=true
                    feels_buzz=true
                    value=Memo::new(move |_| gestures.get().buzz.into())
                    range=(0, Gestures::STRONGEST.into(), 1)
                    show=Gestures::buzz_label
                    change=move |level| change(|g, level| g.buzz = level as u8, level)
                />
            </Section>
        </section>
        <Choices
            open=choosing_switch
            title="언어 변경 방법"
            options=switches
            chosen=switch
            on_choose=move |switch| bridge::change(Change::Gestures(Gestures { switch, ..gestures.get_untracked() }))
        />
        <Choices
            open=choosing_erase
            title="지우기 속도"
            options=paces
            chosen=erase
            on_choose=move |pace| bridge::change(Change::Gestures(Gestures { erase: pace, ..gestures.get_untracked() }))
        />
    }
}

#[component]
pub fn TuningPage() -> impl IntoView {
    let (store, nav) = (store(), nav());
    let aligner = catalog::ALIGNER;
    let needs_aligner = store.watch(|s| s.needs_aligner());
    let file = store.watch(move |s| s.model(aligner).file);
    let phase = phase_of(file);
    let aligner_row = move || match phase.get() {
        Phase::Moving => view! {
            <span class="grow">
                "지금 모델은 정렬 모델이 필요합니다"
                <Progress transfer=Signal::derive(move || file.get().transfer) />
            </span>
            <Button
                text="취소"
                class="small"
                disabled=Signal::derive(move || verifying(file.get()))
                on_press=move || bridge::send(Command::CancelDownload(aligner))
            />
        }
        .into_any(),
        _ => view! {
            <span class="grow">
                "지금 모델은 정렬 모델이 필요합니다"
                <span class="detail t-caption ink-2">{aligner.title()}</span>
            </span>
            <Button
                text=Signal::derive(move || download_label(file.get(), aligner.size_bytes))
                class="small"
                on_press=move || bridge::send(Command::Download(aligner))
            />
        }
        .into_any(),
    };
    let threads = store.watch(|s| s.max_threads as u32);
    let blocked = store.watch(|s| s.npu_blocked);
    let reading = RwSignal::new(false);
    let npu = store.watch(|s| s.npu.clone());
    let new_screen = store.watch(|s| s.new_screen);
    view! {
        <section class="page">
            <header class="bar back">
                <IconButton icon=icon::LEFT label="뒤로" plain=true on_press=move || nav.back() />
                <h1 class="t-head">"고급"</h1>
            </header>
            <Section title="글">
                <SwitchRow
                    title="말하는 동안 보여 주기"
                    detail="끄면 말이 끊길 때마다 한 번에 보여 줍니다"
                    checked=store.settings(|s| s.partials)
                    on_change=|on| bridge::change(Change::Partials(on))
                />
                <SwitchRow
                    title="단어 타임스탬프"
                    detail="글을 누르면 단어마다 말한 시각이 보입니다"
                    checked=store.settings(|s| s.word_timestamps)
                    on_change=|on| bridge::change(Change::WordTimestamps(on))
                />
                <Show when=move || needs_aligner.get()>
                    <div class="row">{aligner_row}</div>
                </Show>
            </Section>
            <Section title="음성 판정">
                <Slider
                    title="음성 판정 임계값"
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
                    show=|ms| format!("{:.1}초", f64::from(ms) / 1000.0)
                    change=Change::MinSilenceMs
                />
            </Section>
            <Section title="실행">
                {move || view! {
                    <Slider
                        title="CPU 스레드 수"
                        value=store.settings(|s| s.threads as u32)
                        range=(1, threads.get().max(2), 1)
                        show=|threads| threads.to_string()
                        change=|threads| Change::Threads(threads as usize)
                    />
                }}
                <Show when=move || blocked.get()>
                    <div class="row">
                        <span class="grow">"NPU를 쓰지 않는 중"<span class="detail t-caption ink-2">"NPU를 찾던 중 앱이 종료된 적이 있습니다"</span></span>
                        <Button text="다시 찾기" class="small" on_press=|| bridge::send(Command::UnblockNpu) />
                    </div>
                </Show>
            </Section>
            <Section>
                <SwitchRow
                    title="새 화면"
                    detail="바꾸면 앱이 닫힙니다"
                    checked=new_screen
                    on_change=|on| bridge::send(Command::UseNewScreen(on))
                />
            </Section>
            <p class="about t-caption ink-3">
                {move || npu.get().unwrap_or_else(|| "이 기기에서 쓸 수 있는 NPU가 없습니다".to_owned())}<br />
                {lexicon::CREDIT}" "
                <button class="link t-caption" on:click=move |_| reading.set(true)>"라이선스 전문"</button>
            </p>
        </section>
        <Sheet open=reading title=Signal::derive(|| "Apache License 2.0".to_owned())>
            {lexicon::license()
                .map(|paragraph| view! { <p class="terms t-caption ink-2">{paragraph}</p> })
                .collect_view()}
        </Sheet>
    }
}

/// 손을 뗄 때 한 번만 적용하는 슬라이더. `range`는 최솟값, 최댓값, 단위. `below`면 값을 제목 아래에 작게 적고, `feels_buzz`면
/// 고르는 값이 음성 키보드의 진동 세기라 단계마다 그 세기로 울린다.
#[component]
fn Slider(
    title: &'static str,
    value: Memo<u32>,
    range: (u32, u32, u32),
    show: fn(u32) -> String,
    change: impl Fn(u32) -> Change + 'static,
    #[prop(optional)] below: bool,
    #[prop(optional)] feels_buzz: bool,
) -> impl IntoView {
    let (min, max, step) = range;
    let draft = RwSignal::new(value.get_untracked());
    Effect::new(move || draft.set(value.get()));
    let done =
        move || format!("--done:{:.3}", f64::from(draft.get().saturating_sub(min)) / f64::from((max - min).max(1)));
    let shown = move || show(draft.get());
    let read = |event: &leptos::ev::Event| event_target_value(event).parse().ok();
    view! {
        <label class="slider">
            <span class="line">
                <span class="grow">
                    {title}
                    {below.then(|| view! { <span class="detail t-caption ink-2 num">{shown}</span> })}
                </span>
                {(!below).then(|| view! { <span class="ink-2 num">{shown}</span> })}
            </span>
            <span class="rail" style=done>
                <input
                    type="range"
                    min=min
                    max=max
                    step=step
                    prop:value=move || draft.get().to_string()
                    on:input=move |event| {
                        if let Some(value) = read(&event).filter(|&v| v != draft.get_untracked()) {
                            draft.set(value);
                            if feels_buzz {
                                bridge::send(Command::TryBuzz(value as u8));
                            } else {
                                bridge::feel(Haptic::Tick);
                            }
                        }
                    }
                    on:change=move |event| {
                        if let Some(value) = read(&event).filter(|&v| v != value.get_untracked()) {
                            bridge::change(change(value));
                        }
                    }
                />
                <i class="track"><i /></i>
                <i class="knob" />
            </span>
        </label>
    }
}
