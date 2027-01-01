use anyhow::{Context as _, Result};

use crate::adb::{Area, Device, Entry, Seen};

/// 내비게이션 막대나 작업 표시줄의 가장 큰 높이(dp).
const BAR: i32 = 80;
/// 글자 자판의 가장 작은 높이(dp). 낮은 가로 화면에서도 이보다 높다.
const LEAST: i32 = 150;

#[derive(Clone, Copy)]
pub struct Screen {
    pub name: &'static str,
    pub width: i32,
    pub height: i32,
    pub density: i32,
}

/// 크기는 세로로 든 화면의 dp다. 배율은 모두 2이다.
pub const SCREENS: [Screen; 6] = [
    Screen::new("small phone", 360, 780),
    Screen::new("phone", 411, 915),
    Screen::new("unfolded phone", 673, 841),
    Screen::new("8 inch tablet", 600, 960),
    Screen::new("11 inch tablet", 800, 1280),
    Screen::new("12.4 inch tablet", 824, 1318),
];

impl Screen {
    const fn new(name: &'static str, width: i32, height: i32) -> Self {
        Self { name, width: 2 * width, height: 2 * height, density: 320 }
    }

    /// 돌린 뒤의 폭과 높이.
    pub fn turned(self, rotation: u32) -> (i32, i32) {
        if rotation.is_multiple_of(2) { (self.width, self.height) } else { (self.height, self.width) }
    }

    fn px(self, dp: i32) -> i32 {
        dp * self.density / 160
    }

    fn is_large(self) -> bool {
        self.width.min(self.height) * 160 / self.density >= 600
    }
}

/// 이름과, 어긋난 것을 모두 돌려주는 확인.
type Check = (&'static str, fn(&Device, u32, Screen) -> Result<Vec<String>>);

pub const ALL: [Check; 4] = [
    ("letters", |device, version, screen| turning(device, version, screen, false)),
    ("voice", |device, version, screen| turning(device, version, screen, true)),
    ("carrying the ring", |device, _, screen| carrying(device, screen)),
    ("going back", |device, _, _| going_back(device)),
];

/// 키보드를 연 채로 가로로 돌렸다가 세운다. 그때마다 어긋난 것을 적는다.
fn turning(device: &Device, version: u32, screen: Screen, voice: bool) -> Result<Vec<String>> {
    device.open_keyboard(voice)?;
    let mut wrong = Vec::new();
    for rotation in [0, 1, 0] {
        device.turn(screen, rotation)?;
        wrong.extend(
            keyboard(device, version, screen, voice, rotation)?
                .into_iter()
                .map(|one| format!("rotation {rotation}: {one}")),
        );
    }
    Ok(wrong)
}

fn keyboard(device: &Device, version: u32, screen: Screen, voice: bool, rotation: u32) -> Result<Vec<String>> {
    if !device.waits_for_keyboard(true)? {
        return Ok(vec!["the keyboard closed".to_owned()]);
    }
    let seen = device.settle()?;
    println!("API {version} {} rotation={rotation}: {seen:?}", screen.name);
    let (_, height) = screen.turned(rotation);
    let mut wrong = seen.wrong(screen, height);
    if seen.ring.is_some() != voice {
        wrong.push(format!("the ring should float: {voice}"));
    }
    // Android 15까지는 키보드의 창과 내비게이션 막대의 창이 겹친 곳도 가린 것이 된다. 막대의 창이 화면 전체인 태블릿이 있으므로, 창이 크면 앱이 그만큼 밀린다.
    let (tall, covered) = (height - seen.window[1], height - seen.told[1]);
    if version < 36 && screen.is_large() && !voice && tall > covered {
        wrong.push(format!("the window of the keyboard is {tall} tall but covers {covered}"));
    }
    Ok(wrong)
}

impl Seen {
    /// 어느 기기에서나 맞아야 하는 것 가운데 어긋난 것.
    pub fn wrong(&self, screen: Screen, height: i32) -> Vec<String> {
        let (field, told) = (self.field, self.told);
        let covered = height - told[1];
        let mut wrong = Vec::new();
        // 입력란의 한 줄은 이보다 높다. 낮으면 대부분 가려진 것이다.
        if field[1] < 0 || field[3] - field[1] < screen.px(32) {
            wrong.push(format!("the text field is off the screen: {field:?}"));
        }
        if field[3] > told[1] {
            wrong.push(format!("the keyboard covers the text field: {field:?} {told:?}"));
        }
        // 내비게이션 막대나 작업 표시줄의 높이는 가린 것이 맞다.
        if self.ring.is_some() && covered > screen.px(BAR) {
            wrong.push(format!("the floating ring pushes the app up by {covered}"));
        }
        if self.ring.is_none() && covered < screen.px(LEAST) {
            wrong.push(format!("the letters cover only {covered}"));
        }
        if covered * 10 > height * 7 {
            wrong.push(format!("the keyboard covers {covered} of {height}"));
        }
        wrong
    }
}

/// 세운 채와 가로로 돌려서, 고리를 화면의 맨 위까지 끌어 올린다. 화면의 크기와 상관없이 올라가고, 그래도 앱은 밀리지 않는다.
fn carrying(device: &Device, screen: Screen) -> Result<Vec<String>> {
    // 고리의 위에 남아도 되는 높이(dp). 상태 표시줄과 그림자가 든다.
    const ABOVE: i32 = 110;
    device.open_keyboard(true)?;
    let mut wrong = Vec::new();
    for rotation in [0, 1] {
        device.turn(screen, rotation)?;
        let (_, height) = screen.turned(rotation);
        let [left, top, right, bottom] = device.settle()?.ring.context("the ring")?;
        // 가운데는 마이크다. 왼쪽 테두리의 버튼을 잡는다.
        let (x, y) = (left + (right - left) / 8, (top + bottom) / 2);
        device.shell(&format!("input swipe {x} {y} {x} {} 900", screen.px(60)))?;
        let seen = device.settle()?;
        println!("{} carried, rotation={rotation}: {seen:?}", screen.name);
        let ring = seen.ring.context("the ring")?;
        // 낮은 화면에서는 고리가 이미 위아래로 거의 꽉 찬다.
        if ring[1] > screen.px(ABOVE).max(height - ring[3] + screen.px(ABOVE)) {
            wrong.push(format!("rotation {rotation}: the ring stops at {} of {height}", ring[1]));
        }
        wrong.extend(seen.wrong(screen, height).into_iter().map(|one| format!("rotation {rotation}, carried: {one}")));
    }
    Ok(wrong)
}

/// 키보드를 연 채로 뒤로 가기를 누르면 키보드만 닫힌다.
fn going_back(device: &Device) -> Result<Vec<String>> {
    device.open_keyboard(false)?;
    let before = device.focus()?;
    let mut wrong = Vec::new();
    device.shell("input keyevent 4")?;
    if !device.waits_for_keyboard(false)? {
        wrong.push("going back did not close the keyboard".to_owned());
    }
    if device.focus()? != before {
        wrong.push("going back with the keyboard open left the app".to_owned());
    }
    Ok(wrong)
}

/// 이름이 `name`인 버튼의 자리. 자리나 차례로 고르면 화면이 바뀐 뒤에 받아쓰기나 내려받기를 시작시킬 수 있다.
fn button(page: &[Entry], name: &str) -> Result<Area> {
    let found = page.iter().find(|entry| entry.button && entry.name == name);
    found.map(|entry| entry.area).with_context(|| format!("the button {name}"))
}

/// 앱에서 설정을 열고 그 안의 것을 하나 연 뒤, 뒤로 가기를 누를 때마다 바로 앞의 화면이 나오고 첫 화면에서만 앱을 나가는지 본다.
pub fn leaving(device: &Device) -> Result<Vec<String>> {
    device.open_app()?;
    let mut first = device.page()?;
    // 앱을 처음 열면 나오는 안내가 나머지 화면을 덮는다.
    if let Ok(skip) = button(&first, "Skip") {
        device.press(skip)?;
        first = device.page()?;
    }
    let app = device.focus()?;
    device.press(button(&first, "Settings")?)?;
    let settings = device.page()?;
    device.press(button(&settings, "Speech model")?)?;
    let opened = device.page()?;
    anyhow::ensure!(first != settings && settings != opened, "nothing opened");
    let mut wrong = Vec::new();
    for (name, expected) in [("settings", &settings), ("first", &first)] {
        device.go_back()?;
        if device.focus()? != app {
            return Ok(vec![format!("going back left the app instead of showing the {name} page")]);
        }
        if device.page()? != *expected {
            wrong.push(format!("going back did not show the {name} page"));
        }
    }
    device.go_back()?;
    if device.focus()? == app {
        wrong.push("going back on the first page did not leave the app".to_owned());
    }
    Ok(wrong)
}
