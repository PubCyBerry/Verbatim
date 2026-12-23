//! 사전. 받아쓴 글에 다르게 적힌 말을 사전의 단어로 고친다.

use leptos::{html::Div, prelude::*};
use verbatim_core::{dictionary::Entry, ipc::Command};

use crate::{
    bridge,
    motion::on_mount,
    overlay::Sheet,
    reading::follow,
    rows::watch_rows,
    store::store,
    widgets::{Button, IconButton, icon},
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
                fallback=|| view! { <p class="empty">"이름이나 전문 용어를 넣으면"<br />"받아쓴 글에서 바르게 고칩니다"</p> }
            >
                <div class="list words" node_ref=list><For each=move || entries.get() key=|entry| entry.clone() children=row /></div>
            </Show>
            <EntrySheet editing />
        </section>
    }
}

/// 단어 하나를 넣거나 고치거나 뺀다.
#[component]
fn EntrySheet(editing: RwSignal<Option<Entry>>) -> impl IntoView {
    let open = follow(editing);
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
        bridge::send(Command::DeleteWord(original.get_untracked()));
        open.set(false);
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
                    <Button text="저장" class="primary" disabled=blank on_press=save />
                </div>
            </form>
        </Sheet>
    }
}
