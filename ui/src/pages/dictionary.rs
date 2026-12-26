//! 사전. 받아쓴 글에 다르게 적힌 말을 사전의 단어로 고친다. 부르는 말로 넣을 자주 쓰는 글도 여기에 둔다.

use leptos::{html::Div, prelude::*};
use verbatim_core::{
    dictionary::Entry,
    ipc::Command,
    phrases::{self, Phrase},
};

use crate::{
    bridge,
    motion::on_mount,
    overlay::Sheet,
    reading::follow,
    rows::watch_rows,
    store::{Toast, store},
    widgets::{Button, IconButton, Submit, icon},
};

#[component]
pub fn DictionaryPage() -> impl IntoView {
    let entries = store().dictionary;
    // 고치고 있는 단어. 새로 넣는 단어면 비어 있다.
    let editing = RwSignal::new(None::<Entry>);
    let row = move |entry: Entry| {
        let heard = (!entry.heard.is_empty()).then(|| view! { <p class="t-label ink-2">{entry.heard.join(", ")}</p> });
        let word = entry.word.clone();
        view! {
            <button on:click=move |_| editing.set(Some(entry.clone()))><p class="t-head">{word}</p>{heard}</button>
        }
    };
    let list = NodeRef::<Div>::new();
    on_mount(list, |list| watch_rows(&list));
    view! {
        <section class="page">
            <header class="bar">
                <h1 class="t-title">"사전"</h1>
                <IconButton icon=icon::PLUS label="단어 넣기" on_press=move || editing.set(Some(Entry::default())) />
            </header>
            <Show
                when=move || entries.with(|entries| !entries.is_empty())
                fallback=|| view! { <p class="t-label ink-2">"이름이나 전문 용어를 넣으면 받아쓴 글에서 바르게 고칩니다"</p> }
            >
                <div class="list words" node_ref=list><For each=move || entries.get() key=|entry| entry.clone() children=row /></div>
            </Show>
            <Phrases />
            <EntrySheet editing />
        </section>
    }
}

/// 자주 쓰는 글의 묶음.
#[component]
fn Phrases() -> impl IntoView {
    let phrases = store().phrases;
    // 고치고 있는 글. 새로 넣는 글이면 비어 있다.
    let editing = RwSignal::new(None::<Phrase>);
    let row = move |phrase: Phrase| {
        let (call, text) = (phrase.call.clone(), phrase.text.clone());
        view! {
            <button on:click=move |_| editing.set(Some(phrase.clone()))>
                <p class="t-head">{call}</p>
                <p class="t-label ink-2 one-line">{text}</p>
            </button>
        }
    };
    let list = NodeRef::<Div>::new();
    on_mount(list, |list| watch_rows(&list));
    view! {
        <section class="phrases">
            <header class="bar">
                <h2 class="t-head">"자주 쓰는 글"</h2>
                <IconButton icon=icon::PLUS label="자주 쓰는 글 넣기" on_press=move || editing.set(Some(Phrase::default())) />
            </header>
            <Show
                when=move || phrases.with(|phrases| !phrases.is_empty())
                fallback=|| view! { <p class="t-label ink-2">"부르는 말만 말하면 글을 넣습니다"</p> }
            >
                <div class="list words" node_ref=list>
                    <For each=move || phrases.get() key=|phrase| phrase.clone() children=row />
                </div>
            </Show>
            <PhraseSheet editing />
        </section>
    }
}

/// 자주 쓰는 글 하나를 넣거나 고치거나 뺀다.
#[component]
fn PhraseSheet(editing: RwSignal<Option<Phrase>>) -> impl IntoView {
    let open = follow(editing);
    let (known, toast) = (store().phrases, store().toast);
    let (call, text) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    // 원래 부르는 말. 새로 넣는 글이면 비어 있다.
    let original = RwSignal::new(String::new());
    Effect::new(move || {
        if let Some(phrase) = editing.get() {
            text.set(phrase.text);
            call.set(phrase.call.clone());
            original.set(phrase.call);
        }
    });
    let is_new = Memo::new(move |_| original.with(String::is_empty));
    let original = move || Some(original.get()).filter(|call| !call.is_empty());
    let problem =
        Memo::new(move |_| known.with(|known| call.with(|call| phrases::check(known, original().as_deref(), call))));
    let blank = Memo::new(move |_| problem.get().is_some() || text.with(|text| text.trim().is_empty()));
    let note =
        move || problem.get().filter(|problem| text.with(|text| problem.shown(text))).map(phrases::Problem::note);
    let save = move || {
        if blank.get_untracked() {
            return;
        }
        let phrase = Phrase { call: call.get_untracked().trim().to_owned(), text: text.get_untracked() };
        bridge::send(Command::SavePhrase { call: untrack(original), phrase });
        open.set(false);
    };
    let delete = move || {
        let Some(phrase) = editing.get_untracked() else { return };
        bridge::send(Command::DeletePhrase(phrase.call.clone()));
        open.set(false);
        let undo = Some(Command::SavePhrase { call: None, phrase });
        toast.set(Some(Toast { text: "자주 쓰는 글을 뺐습니다".to_owned(), undo }));
    };
    view! {
        <Sheet
            open
            title=Signal::derive(move || {
                if is_new.get() { "자주 쓰는 글 넣기" } else { "자주 쓰는 글 고치기" }.to_owned()
            })
        >
            <form
                class="form"
                on:submit=move |event| {
                    event.prevent_default();
                    save();
                }
            >
                <label class="labeled">
                    <span class="t-caption ink-2">"부르는 말"</span>
                    <span class="field">
                        <input
                            type="text"
                            autofocus=is_new
                            placeholder="예: 집 주소"
                            autocomplete="off"
                            prop:value=call
                            on:input=move |event| call.set(event_target_value(&event))
                        />
                    </span>
                    <span class="t-caption danger" role="status">{note}</span>
                </label>
                <label class="labeled">
                    <span class="t-caption ink-2">"넣을 글"</span>
                    <span class="field lines">
                        <textarea
                            rows="4"
                            autocomplete="off"
                            prop:value=text
                            on:input=move |event| text.set(event_target_value(&event))
                        />
                    </span>
                </label>
                <div class="actions">
                    <Show when=move || !is_new.get()><Button text="빼기" on_press=delete /></Show>
                    <Submit text="저장" disabled=blank />
                </div>
            </form>
        </Sheet>
    }
}

/// 단어 하나를 넣거나 고치거나 뺀다.
#[component]
fn EntrySheet(editing: RwSignal<Option<Entry>>) -> impl IntoView {
    let open = follow(editing);
    let toast = store().toast;
    let (word, heard) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    // 원래 단어. 새로 넣는 단어면 비어 있다.
    let original = RwSignal::new(String::new());
    Effect::new(move || {
        if let Some(entry) = editing.get() {
            heard.set(entry.heard.join(", "));
            word.set(entry.word.clone());
            original.set(entry.word);
        }
    });
    let is_new = Memo::new(move |_| original.with(String::is_empty));
    let blank = Memo::new(move |_| word.with(|word| word.trim().is_empty()));
    let save = move || {
        if blank.get_untracked() {
            return;
        }
        let forms = heard.get_untracked();
        let forms = forms.split(',').map(str::trim).filter(|form| !form.is_empty()).map(str::to_owned).collect();
        let entry = Entry { word: word.get_untracked().trim().to_owned(), heard: forms };
        let word = Some(original.get_untracked()).filter(|word| !word.is_empty());
        bridge::send(Command::SaveWord { word, entry });
        open.set(false);
    };
    let delete = move || {
        let Some(entry) = editing.get_untracked() else { return };
        bridge::send(Command::DeleteWord(entry.word.clone()));
        open.set(false);
        let undo = Some(Command::SaveWord { word: None, entry });
        toast.set(Some(Toast { text: "단어를 뺐습니다".to_owned(), undo }));
    };
    let input = |label: &'static str, placeholder: &'static str, value: RwSignal<String>, first: Signal<bool>| {
        view! {
            <label class="labeled">
                <span class="t-caption ink-2">{label}</span>
                <span class="field">
                    <input
                        type="text"
                        autofocus=first
                        placeholder=placeholder
                        prop:value=value
                        on:input=move |event| value.set(event_target_value(&event))
                    />
                </span>
            </label>
        }
    };
    view! {
        <Sheet open title=Signal::derive(move || if is_new.get() { "단어 넣기" } else { "단어 고치기" }.to_owned())>
            <form
                class="form"
                on:submit=move |event| {
                    event.prevent_default();
                    save();
                }
            >
                {input("단어", "예: Hexagon", word, is_new.into())}
                {input("다르게 적히는 말", "예: 헥사곤, 핵사곤", heard, false.into())}
                <div class="actions">
                    <Show when=move || !is_new.get()><Button text="빼기" on_press=delete /></Show>
                    <Submit text="저장" disabled=blank />
                </div>
            </form>
        </Sheet>
    }
}
