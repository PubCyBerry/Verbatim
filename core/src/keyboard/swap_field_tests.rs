//! 확정된 글을 바꾸는 길([`Swap`])에 앱이 할 수 있는 일을 모두 끼워 보는 시험.
//!
//! 키보드의 키와 언어 모델의 답은 [`Swap::put`]과 같은 스레드에서 처리되므로, 그 사이에 끼어들 수 있는 것은 앱과 화면을 누르는 손가락뿐이다.

use std::{convert::Infallible, ops::Range};

use super::swap::{Paper, Place, Put, Seen, Swap};

/// 입력란을 가진 앱의 성격.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum App {
    Plain,
    /// 줄바꿈 하나만 넣으면 엔터 키로 알고 글을 보낸다.
    EnterSends,
    /// 원래의 글보다 이만큼까지만 더 적을 수 있다.
    Limited(usize),
    /// 줄바꿈을 공백으로 바꾼다.
    OneLine,
    /// 줄바꿈을 버린다.
    NoBreaks,
    /// 커서 앞뒤로 이만큼만 알려 준다.
    Partial(usize),
    /// 글이 바뀌면 입력란을 다시 연다. 그 뒤로 이 연결로 한 일은 버려진다.
    Restless,
    /// 줄바꿈이 든 글을 거절하고 원래의 글을 지킨다.
    Keeps,
    /// 커서가 바뀌면 입력란을 다시 연다.
    Jumpy,
    /// 고르라는 말을 듣지 않는다.
    Deaf,
    /// 넣은 글의 줄마다 문단으로 나누고, 문단 사이를 줄바꿈 둘로 알려 준다.
    Paragraphs,
    /// 글이 바뀌면 끝에 줄바꿈을 하나 더 알려 준다.
    Trailing,
    /// 줄의 맨 앞에 둔 커서와 고른 범위의 처음을 앞줄의 끝으로 알려 준다.
    LineEnds,
    /// 묶은 일을 묶음이 끝날 때 몰아서 하고, 그 전에 읽으면 하기 전의 것을 알려 준다. Jetpack Compose의 입력란이 이렇다.
    Batched,
    /// 묶지 않은 일도 늦게 하고, 바꾸는 동안에는 하기 전의 것을 알려 준다.
    Late,
}

/// 바꾸는 사이에 일어나는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Nothing,
    /// 앱이 글을 보내고 칸을 비운다.
    Send,
    /// 손가락으로 커서를 처음, 가운데, 끝으로 옮긴다.
    Touch(usize),
    /// 앱이 입력란을 다시 연다.
    Reopen,
}

#[derive(Clone, Debug)]
enum Work {
    Select([i32; 2]),
    Commit(String),
}

#[derive(Clone, Debug)]
struct Page {
    app: App,
    text: Vec<u16>,
    selected: Range<usize>,
    limit: usize,
    cut: bool,
    sent: Vec<String>,
    /// 묶음을 시작했는지 여부와, 아직 하지 않은 일.
    held: bool,
    queue: Vec<Work>,
    /// 이만큼 더 부르면 일이 일어난다.
    until: usize,
    event: Event,
    calls: usize,
    /// 일이 글을 넣기 직전에 일어났는지 여부. 고른 자리를 다시 볼 틈이 없다.
    pressed: bool,
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

impl Page {
    fn new(app: App, text: &str, cursor: usize, event: Event, until: usize) -> Self {
        let text = units(text);
        let limit = if let App::Limited(more) = app { text.len() + more } else { usize::MAX };
        let selected = cursor..cursor;
        Self {
            app,
            text,
            selected,
            limit,
            cut: false,
            sent: Vec::new(),
            held: false,
            queue: Vec::new(),
            until,
            event,
            calls: 0,
            pressed: false,
        }
    }

    fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    fn send(&mut self) {
        self.sent.push(self.text());
        (self.text, self.selected) = (Vec::new(), 0..0);
    }

    /// 연결로 무엇을 부를 때마다 먼저 부른다.
    fn call(&mut self) {
        if self.calls == self.until {
            match self.event {
                Event::Nothing => {}
                Event::Send => self.send(),
                Event::Touch(part) => {
                    let at = self.text.len() * part / 2;
                    self.selected = at..at;
                }
                Event::Reopen => self.cut = true,
            }
        }
        self.calls += 1;
    }

    fn read(&mut self) -> Option<Seen> {
        self.call();
        if self.cut {
            return None;
        }
        let around = if let App::Partial(around) = self.app { around } else { self.text.len() };
        let range = self.selected.start.saturating_sub(around)..(self.selected.end + around).min(self.text.len());
        let text = String::from_utf16_lossy(&self.text[range.clone()]);
        let told = |at: usize| match self.app {
            App::LineEnds => {
                self.text[..at].iter().rposition(|unit| *unit != u16::from(b'\n')).map_or(0, |last| last + 1)
            }
            _ => at,
        };
        let [start, end] = [self.selected.start, self.selected.end].map(|at| (told(at) - range.start) as i32);
        Seen::new(&text, range.start as i32, start, end)
    }

    fn choose(&mut self, [start, end]: [i32; 2]) {
        self.call();
        let length = self.text.len();
        // `EditText`와 웹은 글의 밖을 고르라는 말을 듣지 않는다.
        let (start, end) = (start as usize, end as usize);
        if !self.cut && self.app != App::Deaf && start <= length && end <= length {
            self.cut |= self.app == App::Jumpy && self.selected != (start..end);
            self.selected = start..end;
        }
    }

    /// 연결이 끊겼으면 입력란이 다시 열리고, 키보드가 두고 온 것을 마저 한다. 글을 바꾸면 또 끊길 수 있다.
    fn open_again(&mut self, mut done: Put) -> Put {
        for _ in 0..10 {
            let Put::Unsure(_, left) = &done else { return done };
            if !self.cut {
                return done;
            }
            self.cut = false;
            // 끼워 넣은 일은 이미 일어났다.
            (self.event, self.until) = (Event::Nothing, usize::MAX);
            let left = left.clone();
            let Some(seen) = self.read() else { return done };
            let Ok((_, next)) = left.settle(self, &seen);
            self.work_off();
            match (next, &mut done) {
                (Some(next), Put::Unsure(_, left)) => **left = next,
                _ => return done,
            }
        }
        panic!("the field is opened forever: {self:?}");
    }

    fn write(&mut self, text: &str) {
        self.pressed |= self.calls == self.until;
        self.call();
        if self.cut {
            return;
        }
        if self.app == App::EnterSends && text == "\n" {
            return self.send();
        }
        if self.app == App::Keeps && text.contains('\n') {
            return;
        }
        let text = match self.app {
            App::OneLine => text.replace('\n', " "),
            App::NoBreaks => text.replace('\n', ""),
            App::Paragraphs => text.replace('\n', "\n\n"),
            _ => text.to_owned(),
        };
        let room = self.limit.saturating_sub(self.text.len() - self.selected.len());
        let new: Vec<u16> = units(&text).into_iter().take(room).collect();
        let changes = self.text[self.selected.clone()] != new[..];
        let end = self.selected.start + new.len();
        self.text.splice(self.selected.clone(), new);
        self.selected = end..end;
        if self.app == App::Trailing && !self.text.ends_with(&[u16::from(b'\n')]) {
            self.text.push(b'\n'.into());
        }
        self.cut |= self.app == App::Restless && changes;
    }
}

impl Paper for Page {
    type Error = Infallible;

    fn seen(&mut self) -> Result<Option<Seen>, Infallible> {
        Ok(self.read())
    }

    fn select(&mut self, range: [i32; 2]) -> Result<(), Infallible> {
        self.work(Work::Select(range));
        Ok(())
    }

    fn commit(&mut self, text: &str) -> Result<(), Infallible> {
        self.work(Work::Commit(text.to_owned()));
        Ok(())
    }

    fn underline(&mut self, _: [i32; 2]) -> Result<(), Infallible> {
        unreachable!("only settled text is changed")
    }

    fn begin(&mut self) -> Result<(), Infallible> {
        self.held = true;
        Ok(())
    }

    fn end(&mut self) -> Result<(), Infallible> {
        self.held = false;
        if self.app != App::Late {
            self.work_off();
        }
        Ok(())
    }
}

impl Page {
    fn work(&mut self, work: Work) {
        self.queue.push(work);
        if self.app != App::Late && !(self.app == App::Batched && self.held) {
            self.work_off();
        }
    }

    fn work_off(&mut self) {
        for work in std::mem::take(&mut self.queue) {
            match work {
                Work::Select(range) => self.choose(range),
                Work::Commit(text) => self.write(&text),
            }
        }
    }
}

fn run(page: &mut Page, swap: &Swap) -> Put {
    let Ok(done) = swap.put(page);
    page.work_off();
    done
}

/// 바꿀 글과 새 글. 되돌리는 것은 거꾸로 바꾸는 것이다.
const TEXTS: [(&str, &str); 14] = [
    ("음 내일 봐요", "내일 봐요"),
    ("내일 목요일에 봐요", "내일 금요일에 봐요"),
    ("세 시에 봐요", "네 시에 만나요"),
    ("가 나", "가\n나"),
    ("문장. 문장.", "문장.\n문장."),
    ("살 것은 우유 빵 계란", "살 것은\n- 우유\n- 빵\n- 계란"),
    ("첫째 청소 둘째 빨래", "1. 청소\n2. 빨래"),
    ("우유 빵 우유", "- 우유\n- 빵\n- 우유"),
    ("가\n나\n다", "라\n나\n마"),
    ("목요일 회의\n목요일 휴가", "금요일 회의\n금요일 휴가"),
    ("가가가", "가가"),
    ("😀 나 😀", "😀\n나"),
    ("네", "아니요"),
    ("하나 하나 하나", "하나\n하나"),
];

const AROUNDS: [(&str, &str); 6] =
    [("", ""), ("앞 ", ""), ("앞\n", ""), ("", "\n뒤"), ("앞 ", " 뒤"), ("우유 빵 ", "\n우유 빵")];

/// 바꾸고, 바꾼 것을 되돌려 본 결과.
struct Tried {
    app: App,
    pressed: bool,
    why: &'static str,
    shown: String,
}

/// 이 일을 모든 시점에 끼워 보고, 지키지 못한 것을 모은다.
fn broken(apps: &[App], events: &[Event]) -> Vec<Tried> {
    let mut found = Vec::new();
    let mut count = 0;
    for &app in apps {
        for (from, to) in TEXTS.into_iter().flat_map(|(from, to)| [(from, to), (to, from)]) {
            for (head, tail) in AROUNDS {
                let (old, new) = (format!("{head}{from}{tail}"), format!("{head}{to}{tail}"));
                // 줄바꿈을 받지 않는 칸에는 처음부터 줄이 하나다.
                if matches!(app, App::OneLine | App::NoBreaks) && old.contains('\n') {
                    continue;
                }
                let swap = Swap {
                    place: Place::Behind,
                    from: from.to_owned(),
                    to: to.to_owned(),
                    end: None,
                    before: Some(head.to_owned()),
                };
                for &event in events {
                    for until in 0.. {
                        let mut page = Page::new(app, &old, units(head).len() + units(from).len(), event, until);
                        let done = run(&mut page, &swap);
                        let calls = page.calls;
                        let done = page.open_again(done);
                        page.event = event;
                        if until > 0 && calls <= until {
                            // 다 끝난 뒤의 일이다.
                            break;
                        }
                        count += 1;
                        let pressed = page.pressed;
                        let shown =
                            format!("{app:?} {event:?} at {until}: {old:?} -> {new:?}, {:?}, {done:?}", page.text());
                        if let Some(why) = wrong(page, &swap, (&old, &new), done) {
                            found.push(Tried { app, pressed, why, shown: format!("{why}: {shown}") });
                        }
                        if event == Event::Nothing {
                            break;
                        }
                    }
                }
            }
        }
    }
    assert!(count > 100, "{count} tried");
    found
}

const SELECTED: &str = "the text is left selected";
const INSIDE: &str = "the cursor is left inside the text";

/// 지키지 못한 것. 글은 바꾸기 전의 것이거나 새 것이어야 하고, 알린 것과 맞아야 한다. 보낸 글은 다시 나타나지 않아야 한다.
fn wrong(mut page: Page, swap: &Swap, (old, new): (&str, &str), done: Put) -> Option<&'static str> {
    let text = page.text();
    if page.event == Event::Send {
        return match text.as_str() {
            "" => None,
            // 비운 칸에 새 글이 모두 들어가면 바꾼 것과 구별할 수 없다.
            text if text == new && matches!(done, Put::Whole(..)) => None,
            text if text == old || text == new => Some("the sent text is back"),
            _ => Some("a piece is left"),
        };
    }
    if !page.sent.is_empty() {
        return Some("the text is sent");
    }
    // 다음에 넣는 글은 말한 글의 뒤에 이어져야 한다. 손가락이 커서를 옮겼으면 그대로 둔다.
    if !matches!(page.event, Event::Touch(_)) && (text == old || text == new) {
        let head = swap.before.as_deref().unwrap_or_default();
        let here = if text == old { &swap.from } else { &swap.to };
        if !page.selected.is_empty() {
            return Some(SELECTED);
        }
        if page.selected.end != units(head).len() + units(here).len() {
            return Some(INSIDE);
        }
    }
    match done {
        Put::Whole(..) if text != new => Some("it is taken for done"),
        Put::Whole(end, now) => {
            if page.selected != (end as usize..end as usize) || matches!(page.app, App::Keeps | App::Jumpy | App::Deaf)
            {
                // 그 뒤에 커서를 옮겼으면 되돌리지 않는다. 줄을 받지 않거나, 연결을 끊거나, 고르지 않는 앱에는 되돌릴 글을 넣을 수 없다.
                return None;
            }
            // 되돌리면 글자까지 같아야 한다.
            let undo = Swap { from: now, to: swap.from.clone(), end: Some(end), ..swap.clone() };
            page.until = usize::MAX;
            let undone = run(&mut page, &undo);
            (!matches!(undone, Put::Whole(..)) || page.text() != old).then_some("it cannot be undone")
        }
        // 넣었는지 모르면 사용자에게 알린다.
        Put::Unsure(..) if text != new && text != old => Some("half is changed"),
        Put::Unsure(..) => None,
        _ => (text != old).then_some("it is taken for refused"),
    }
}

/// 까닭마다 가장 짧은 보기.
fn report<'a>(found: impl Iterator<Item = &'a Tried>) -> String {
    let mut shortest: Vec<&Tried> = Vec::new();
    for one in found {
        match shortest.iter_mut().find(|known| (known.app, known.why) == (one.app, one.why)) {
            Some(known) if known.shown.len() > one.shown.len() => *known = one,
            Some(_) => {}
            None => shortest.push(one),
        }
    }
    shortest.iter().map(|one| format!("\n{}", one.shown)).collect()
}

fn never(found: &[Tried], known: impl Fn(&Tried) -> bool) {
    let left = report(found.iter().filter(|one| !known(one)));
    assert!(left.is_empty(), "{left}");
}

const APPS: [App; 10] = [
    App::LineEnds,
    App::Plain,
    App::Batched,
    App::EnterSends,
    App::Limited(0),
    App::Limited(2),
    App::OneLine,
    App::NoBreaks,
    App::Partial(4),
    App::Partial(30),
];
const TOUCHES: [Event; 3] = [Event::Touch(0), Event::Touch(1), Event::Touch(2)];

#[test]
fn the_text_is_the_old_or_the_new_and_comes_back() {
    never(&broken(&APPS, &[Event::Nothing]), |_| false);
    never(&broken(&[App::Keeps, App::Jumpy], &[Event::Nothing]), |_| false);
    // 커서에 바로 더 넣는 글은 고르지 않고도 넣을 수 있다. 늦게 들어간 것을 모르므로 커서를 앞의 글의 끝에 둔다.
    never(&broken(&[App::Late], &[Event::Nothing]), |one| one.why == INSIDE);
    never(&broken(&[App::Restless], &[Event::Nothing]), |_| false);
}

/// 문단 사이가 몇 줄로 읽히든 같은 글.
fn lines(text: &str) -> Vec<&str> {
    text.split('\n').filter(|line| !line.is_empty()).collect()
}

#[test]
fn a_field_that_reads_more_breaks_takes_the_text() {
    for app in [App::Paragraphs, App::Trailing] {
        for (from, to) in TEXTS.into_iter().flat_map(|(from, to)| [(from, to), (to, from)]) {
            for (head, tail) in AROUNDS {
                let (old, new) = (format!("{head}{from}{tail}"), format!("{head}{to}{tail}"));
                let mut page = Page::new(app, &old, units(head).len() + units(from).len(), Event::Nothing, 0);
                let mut swap = Swap {
                    place: Place::Behind,
                    from: from.to_owned(),
                    to: to.to_owned(),
                    end: None,
                    before: Some(head.to_owned()),
                };
                // 바꾸고, 되돌리고, 다시 바꾼다. 다음에는 다시 읽은 글을 찾는다.
                for wanted in [&new, &old, &new] {
                    let done = run(&mut page, &swap);
                    let Put::Whole(end, now) = done else { panic!("{app:?} {old:?} -> {new:?}: {done:?}, {page:?}") };
                    let text = page.text();
                    assert_eq!(lines(&text), lines(wanted), "{app:?} {old:?}");
                    assert_eq!(page.selected, end as usize..end as usize, "{app:?} {old:?} -> {new:?}, {text:?}");
                    assert!(String::from_utf16_lossy(&page.text[..end as usize]).ends_with(&now), "{text:?} {now:?}");
                    let was = if swap.to == to { from } else { to };
                    swap = Swap { from: now, to: was.to_owned(), end: Some(end), ..swap };
                }
            }
        }
    }
}

#[test]
fn nothing_stays_selected_when_the_connection_is_cut() {
    never(&broken(&[App::Jumpy], &[Event::Nothing]), |_| false);
    never(&broken(&[App::Plain, App::Restless], &[Event::Reopen]), |_| false);
}

#[test]
fn a_finger_on_the_text_breaks_it_only_right_before_it_is_put() {
    never(&broken(&APPS, &TOUCHES), |one| one.pressed);
}

#[test]
fn a_text_seen_through_a_moved_window_is_not_taken_for_cut() {
    never(&broken(&[App::Partial(4)], &TOUCHES), |one| one.pressed);
    // 정말 잘린 글은 커서가 어디에 있든 원래의 글로 되돌린다.
    let swap = Swap {
        place: Place::Behind,
        from: "네".to_owned(),
        to: "아니요".to_owned(),
        end: None,
        before: Some("앞 ".to_owned()),
    };
    for (event, until) in TOUCHES.into_iter().flat_map(|event| [(event, 6), (event, 7)]).chain([(Event::Nothing, 0)]) {
        let mut page = Page::new(App::Limited(1), "앞 네", 3, event, until);
        let done = run(&mut page, &swap);
        assert_eq!((page.text().as_str(), done), ("앞 네", Put::Cut), "{event:?} {until}");
    }
}

#[test]
fn a_field_opened_again_has_the_old_or_the_new_text() {
    let apps = [App::Plain, App::EnterSends, App::Partial(4), App::Partial(30)];
    never(&broken(&apps, &[Event::Reopen]), |_| false);
}

#[test]
fn a_sent_text_leaves_nothing_behind() {
    let apps = [App::Plain, App::Batched, App::EnterSends, App::Partial(4), App::Partial(30)];
    // 넣기 직전에 보냈고 남은 조각이 알려 주는 범위보다 길면, 조각만 남은 것을 알 수 없다.
    never(&broken(&apps, &[Event::Send]), |one| one.app == App::Partial(4) && one.pressed);
}

#[test]
fn an_app_that_does_not_select_keeps_its_text() {
    never(&broken(&[App::Deaf], &[Event::Nothing]), |_| false);
}

#[test]
fn every_line_is_changed_in_an_app_that_opens_the_field_again() {
    let swap = Swap {
        place: Place::Behind,
        from: "가\n나\n다".to_owned(),
        to: "라\n나\n마".to_owned(),
        end: None,
        before: Some("앞 ".to_owned()),
    };
    let mut page = Page::new(App::Restless, "앞 가\n나\n다 뒤", 7, Event::Nothing, usize::MAX);
    let done = run(&mut page, &swap);
    assert_eq!(page.text(), "앞 가\n나\n마 뒤");
    // 다시 열리기 전에 커서를 옮겼으면 손대지 않는다.
    let mut touched = page.clone();
    (touched.selected, touched.cut) = (0..0, false);
    let Put::Unsure(_, left) = &done else { panic!("{done:?}") };
    let seen = touched.read().unwrap();
    assert_eq!(left.clone().settle(&mut touched, &seen), Ok((false, None)));
    assert_eq!((touched.text().as_str(), touched.selected), ("앞 가\n나\n마 뒤", 0..0));
    page.open_again(done);
    assert_eq!((page.text().as_str(), page.selected), ("앞 라\n나\n마 뒤", 7..7));
}

/// 나머지 줄을 이어 바꾸는 도중에 입력란이 한 번 더 열린다.
#[test]
fn a_field_opened_again_while_the_rest_is_changed() {
    for (from, to) in [("가\n나", "라\n마"), ("가\n나\n다", "라\n마\n바")] {
        for until in 0..12 {
            let place = Place::Behind;
            let swap = Swap { place, from: from.to_owned(), to: to.to_owned(), end: None, before: None };
            let mut page = Page::new(App::Restless, from, units(from).len(), Event::Nothing, usize::MAX);
            let done = run(&mut page, &swap);
            let Put::Unsure(end, left) = done else { panic!("{done:?}") };
            page.cut = false;
            let seen = page.read().unwrap();
            (page.calls, page.until, page.event) = (0, until, Event::Reopen);
            let Ok((_, next)) = left.settle(&mut page, &seen);
            if page.calls <= until {
                break;
            }
            page.cut = true;
            page.open_again(Put::Unsure(end, Box::new(next.expect("it is cut again"))));
            assert_eq!(page.text(), to, "{from:?} at {until}");
        }
    }
}

/// 다시 열린 칸이 다른 칸이면 그 칸의 글은 그대로 있다.
#[test]
fn another_field_is_left_alone() {
    let (from, to) = ("가\n나".to_owned(), "라\n마".to_owned());
    let swap = Swap { place: Place::Behind, from, to, end: None, before: Some("앞 ".to_owned()) };
    let mut page = Page::new(App::Restless, "앞 가\n나", 5, Event::Nothing, usize::MAX);
    let done = run(&mut page, &swap);
    let Put::Unsure(_, left) = done else { panic!("{done:?}") };
    for text in ["앞 가\n나", "가\n마", "뒤 가\n마", "앞 가\n마\n바", "뒤앞 가\n마", "가나 가\n다"]
    {
        for cursor in 0..=units(text).len() {
            let mut other = Page::new(App::Plain, text, cursor, Event::Nothing, usize::MAX);
            let seen = other.read().unwrap();
            let Ok(_) = left.clone().settle(&mut other, &seen);
            assert_eq!(other.text(), text, "at {cursor}");
        }
    }
}

/// 줄바꿈까지 들어가고 잘려, 뒤에 있던 줄바꿈과 이어진다.
#[test]
fn a_text_cut_after_a_line_break_is_taken_back() {
    for tail in ["\n", "\n\n", "\n나"] {
        let old = format!("가 .{tail}");
        for spare in 0..4 {
            let (from, to) = ("가 .".to_owned(), "가 다\n가나다".to_owned());
            let swap = Swap { place: Place::Behind, from, to, end: None, before: None };
            let mut page = Page::new(App::Plain, &old, 3, Event::Nothing, usize::MAX);
            page.limit = units(&old).len() + spare;
            let done = run(&mut page, &swap);
            assert_eq!((page.text(), done), (old.clone(), Put::Cut), "{spare} more");
        }
    }
}

/// 아무것도 넣기 전에 커서가 옮겨지고, 앱이 알려 준 글이 우연히 잘린 글처럼 보인다.
#[test]
fn a_text_that_only_looks_cut_is_left_alone() {
    let old = ".🙂- 🙂- - ..";
    for part in 0..3 {
        for until in 0..12 {
            for app in [App::Plain, App::Partial(12)] {
                let (from, to) = ("🙂- - .".to_owned(), "🙂 - .".to_owned());
                let swap = Swap { place: Place::Behind, from, to, end: None, before: Some(".🙂- ".to_owned()) };
                let mut page = Page::new(app, old, 12, Event::Touch(part), until);
                let done = run(&mut page, &swap);
                let text = page.text();
                assert!(text == old || text == ".🙂- 🙂 - ..", "{part} {until} {app:?}: {text:?} {done:?}");
            }
        }
    }
}

/// 알려 주는 범위보다 긴 새 글.
const LONG: &str = "가나다라마바사아자차카타파하거너더러머버서어저처커터퍼허";

fn put_long(around: usize, tail: &str, to: &str, limit: usize, event: (Event, usize)) -> (Page, Put) {
    let mut page = Page::new(App::Partial(around), &format!("음{tail}"), 1, event.0, event.1);
    page.limit = units(tail).len() + limit;
    let swap = Swap { place: Place::Behind, from: "음".to_owned(), to: to.to_owned(), end: None, before: None };
    let done = run(&mut page, &swap);
    (page, done)
}

#[test]
fn a_repeated_text_that_is_cut_is_not_taken_for_whole() {
    let twice = LONG.repeat(2);
    for to in ["안녕하세요 여러분 안녕하세요 여러분 안녕하세요 여러분", &twice] {
        for (around, tail) in [8, 12, 20].into_iter().flat_map(|around| ["", " 뒤", "\n뒤"].map(|tail| (around, tail)))
        {
            for limit in 1..units(to).len() {
                let (page, done) = put_long(around, tail, to, limit, (Event::Nothing, usize::MAX));
                assert!(!matches!(done, Put::Whole(..)), "{around} {tail:?} {limit}: {:?} {done:?}", page.text());
            }
        }
    }
}

/// 잘린 글을 되돌리려고 골랐을 때 끊긴다. 골라진 채 남으면 다음에 넣는 글이 그것을 모두 덮는다.
#[test]
fn a_cut_text_does_not_stay_selected_when_the_connection_is_cut() {
    for (around, tail) in
        [8, 12, 20, 60].into_iter().flat_map(|around| ["", " 뒤에 있던 글"].map(|tail| (around, tail)))
    {
        for until in 0..40 {
            let (page, done) = put_long(around, tail, LONG, 24, (Event::Reopen, until));
            let Put::Unsure(_, left) = &done else { continue };
            // 마무리하는 사이에 한 번 더 끊긴다.
            for later in 0..20 {
                let (mut page, left) = (page.clone(), left.clone());
                (page.cut, page.event, page.until) = (false, Event::Nothing, usize::MAX);
                let Some(seen) = page.read() else { continue };
                (page.calls, page.until, page.event) = (0, later, Event::Reopen);
                let Ok((_, next)) = left.settle(&mut page, &seen);
                if let Some(next) = next {
                    page.open_again(Put::Unsure(0, Box::new(next)));
                }
                assert!(page.selected.is_empty(), "{around} {tail:?} {until} {later}: {:?}", page.text());
            }
        }
    }
}

#[test]
fn a_cleared_text_comes_back() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Batched, App::Paragraphs, App::Late] {
        for (head, tail) in AROUNDS {
            for place in [Place::Selected, Place::Behind] {
                // 늦게 바꾸는 앱은 커서 앞의 글을 통째로 없앤 것을 거절한 것으로 읽힌다. 글은 그대로 남고 알린다.
                if app == App::Late && place == Place::Behind {
                    continue;
                }
                let from = "내일 회의는 3시";
                let start = units(head).len();
                let end = start + units(from).len();
                let mut page = Page::new(app, &format!("{head}{from}{tail}"), end, Event::Nothing, usize::MAX);
                if place == Place::Selected {
                    page.selected = start..end;
                }
                let before = Some(head.to_owned());
                let swap = Swap { place, from: from.to_owned(), to: String::new(), end: None, before: before.clone() };
                let done = run(&mut page, &swap);
                if page.text() != format!("{head}{tail}") {
                    wrong.push(format!("{app:?} {place:?} {head:?} {tail:?}: {done:?} {:?}", page.text()));
                    continue;
                }
                let back = Swap { place: Place::Behind, from: String::new(), to: from.to_owned(), end: None, before };
                let done = run(&mut page, &back);
                if page.text() != format!("{head}{from}{tail}") {
                    wrong.push(format!("back {app:?} {place:?} {head:?} {tail:?}: {done:?} {:?}", page.text()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
