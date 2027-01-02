use std::{fs, ops::Deref, path::Path, process::Command, thread, time::Duration};

use anyhow::{Context as _, Result, bail, ensure};

use crate::checks::Screen;

pub const PACKAGE: &str = "dev.verbatim.demo";

const START: &str = "am start -W -n dev.verbatim.demo/.MainActivity";

/// 화면에서 `[왼쪽, 위, 오른쪽, 아래]`.
pub type Area = [i32; 4];

/// 한 번 잰 것. 화면의 글은 담지 않는다.
#[derive(Debug, PartialEq, Eq)]
pub struct Seen {
    /// 키보드의 창.
    pub window: Area,
    /// 시스템이 앱에 알리는 키보드의 자리.
    pub told: Area,
    pub field: Area,
    pub ring: Option<Area>,
}

/// 앱이 화면 낭독기에 알리는 것 하나.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub button: bool,
    /// 글을 넣는 칸인지 여부.
    pub field: bool,
    pub name: String,
    pub area: Area,
}

/// 읽기만 하는 기기. 사용자가 쓰는 기기일 수 있으므로, 여기에는 누르거나 설치하거나 설정을 바꾸는 것을 두지 않는다.
pub struct Reader {
    serial: String,
}

/// 상태를 바꿔 가며 쓰는 에뮬레이터.
pub struct Device {
    reader: Reader,
    /// 상태를 바꾸기 전의 기본 키보드.
    keyboard: String,
    /// 상태를 바꾸기 전에 비행기 모드였는지 여부.
    offline: bool,
    /// 상태를 바꾸기 전에 켜져 있던 내비게이션 방식.
    bars: Option<Bars>,
}

/// 내비게이션 방식을 정하는 시스템의 꾸러미.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bars {
    Gestures,
    Buttons,
}

impl Bars {
    fn package(self) -> &'static str {
        match self {
            Self::Gestures => "com.android.internal.systemui.navbar.gestural",
            Self::Buttons => "com.android.internal.systemui.navbar.threebutton",
        }
    }

    /// 지금 쓰는 방식. 아는 방식이 아니면 `None`이다.
    fn now(reader: &Reader) -> Result<Option<Self>> {
        // config_navBarInteractionMode
        Ok(match reader.say("settings get secure navigation_mode")?.trim() {
            "0" => Some(Self::Buttons),
            "2" => Some(Self::Gestures),
            _ => None,
        })
    }
}

impl Deref for Device {
    type Target = Reader;

    fn deref(&self) -> &Reader {
        &self.reader
    }
}

/// 오류로 끝나도 처음의 키보드와 화면으로 되돌린다.
impl Drop for Device {
    fn drop(&mut self) {
        let screen = "wm size reset; wm density reset; settings put system user_rotation 0; settings put system accelerometer_rotation 1; settings delete global hide_error_dialogs";
        let network = if self.offline { "true" } else { "cmd connectivity airplane-mode disable" };
        let rest = self.shell(&format!("{screen}; {network}; ime set {}", self.keyboard)).map(drop);
        // 하나를 되돌리지 못해도 나머지는 되돌린다.
        for e in [rest, self.restore_bars()].into_iter().filter_map(Result::err) {
            eprintln!("could not restore {}: {e:#}", self.reader.serial);
        }
    }
}

impl Reader {
    pub fn new(serial: &str) -> Self {
        Self { serial: serial.to_owned() }
    }

    /// 명령의 출력에는 화면의 글이 있을 수 있으므로 오류에 넣지 않는다.
    fn adb(&self, arguments: &[&str]) -> Result<Vec<u8>> {
        let output = Command::new("adb").args(["-s", &self.serial]).args(arguments).output().context("adb")?;
        let why = String::from_utf8_lossy(&output.stderr);
        ensure!(output.status.success(), "adb {arguments:?}: {}: {}", output.status, why.trim());
        Ok(output.stdout)
    }

    fn say(&self, command: &str) -> Result<String> {
        // 찾는 것이 없을 때의 종료 코드는 실패가 아니다.
        let said = self.adb(&["shell", &format!("{command}; true")])?;
        Ok(String::from_utf8_lossy(&said).replace('\r', ""))
    }

    /// 지금 열려 있는 키보드와 입력란의 자리. 아무것도 누르거나 바꾸지 않는다.
    pub fn measure(&self) -> Result<Seen> {
        let windows = self.say("dumpsys window windows")?;
        let window = windows
            .split("Window #")
            .find(|window| window.lines().next().is_some_and(|name| name.contains(" InputMethod}")));
        let window = window.and_then(|window| area_after(window, " frame=")).context("the window of the keyboard")?;
        let all = self.say("dumpsys window")?;
        // Android 13까지와 그 뒤의 이름.
        let told =
            all.lines().find(|line| ["ITYPE_IME frame=", "type=ime frame="].iter().any(|name| line.contains(name)));
        let told = told.and_then(|line| area_after(line, " frame=")).context("the inset of the keyboard")?;
        Ok(Seen { window, told, field: self.field()?, ring: self.ring(window)? })
    }

    /// 띄운 고리의 자리. 키보드가 시스템에 알린, 손가락을 받는 자리의 첫째다. 띄우지 않았으면 없다.
    fn ring(&self, window: Area) -> Result<Option<Area>> {
        let said = self.say(&format!("dumpsys activity service {PACKAGE}/.VoiceKeyboard"))?;
        // InputMethodService.Insets.TOUCHABLE_INSETS_REGION
        let Some(said) = said.split("touchableInsets=3").nth(1) else { return Ok(None) };
        let region = said.split("SkRegion(").nth(1).context("the touchable region")?.replace(['(', ')'], ",");
        let mut sides = region.split(',').filter_map(|part| part.trim().parse::<i32>().ok());
        let mut side = |from: i32| sides.next().map(|side| side + from).context("the ring");
        Ok(Some([side(window[0])?, side(window[1])?, side(window[0])?, side(window[1])?]))
    }

    /// 화면의 폭과 높이(px), 배율. 돌린 채이면 돌린 크기다.
    pub fn screen(&self) -> Result<[i32; 3]> {
        let (sizes, density) = (self.say("dumpsys window displays")?, self.say("wm density")?);
        let size = sizes.split(" cur=").nth(1).and_then(|rest| rest.split_whitespace().next()).context("the size")?;
        let (width, height) = size.split_once('x').context("the size")?;
        let density = density.trim().rsplit(' ').next().context("the density")?;
        Ok([width.parse()?, height.parse()?, density.parse()?])
    }

    /// 앞에 있는 화면에서 초점이 있는 입력란의 자리. 초점이 없으면 처음 보이는 것이다.
    ///
    /// 시스템이 적는 화면의 구조에서 읽는다. 여기에는 글이 없고, `uiautomator`와 달리 다른 접근성 서비스를 멈추지 않으며, 화면의 크기를 바꿔도 자리가
    /// 맞다. 화면을 View로 만들지 않은 앱에서는 입력란을 찾지 못한다.
    pub fn field(&self) -> Result<Area> {
        let focus = self.focus()?;
        let name = focus.rsplit(' ').next().context("the name of the window in front")?;
        // 창의 이름은 앱이 정한다. 화면의 이름이 아니면 기기에서 다른 명령이 될 수 있으므로 넘기지 않는다.
        ensure!(is_component(name), "the window in front is not a page of an app");
        let said = self.say(&format!("dumpsys activity '{name}'"))?;
        let tree = said.split("View Hierarchy:").nth(1).context("the views of the window in front")?;
        let fields = fields(tree);
        let field = fields.iter().find(|(_, focused)| *focused).or(fields.first());
        let (area, _) = field.context("no text field on the screen")?;
        // 화면의 구조에 있는 자리는 창에서 잰 것이다. 화면을 나누거나 카메라 구멍을 피하면 창이 화면의 구석에서 시작하지 않는다.
        let windows = self.say("dumpsys window windows")?;
        let window =
            windows.split("Window #").find(|window| window.lines().next().is_some_and(|name| name.contains(&focus)));
        let [x, y, ..] = window.and_then(|window| area_after(window, " frame=")).context("the window in front")?;
        Ok([area[0] + x, area[1] + y, area[2] + x, area[3] + y])
    }

    /// 앞에 있는 창의 이름. `1a2b3c u0 패키지/화면`이다.
    pub fn focus(&self) -> Result<String> {
        let all = self.say("dumpsys window")?;
        let line = all.lines().find_map(|line| line.trim().strip_prefix("mCurrentFocus=Window{"));
        Ok(line.context("the window in front")?.trim_end_matches('}').to_owned())
    }
}

impl Device {
    /// root로 쓸 수 있는 에뮬레이터만 받는다.
    pub fn new(serial: &str) -> Result<Self> {
        ensure!(serial.starts_with("emulator-"), "{serial} is not an emulator. Use --read to measure it as it is.");
        let reader = Reader::new(serial);
        ensure!(reader.say("su 0 id -u")?.trim() == "0", "{serial} has no root");
        let keyboard = current_keyboard(&reader)?;
        let offline = reader.say("cmd connectivity airplane-mode")?.trim() == "enabled";
        let bars = Bars::now(&reader)?;
        let device = Self { reader, keyboard, offline, bars };
        device.go_offline()?;
        // 에뮬레이터가 느리면 시스템의 다른 앱이 응답하지 않는다는 창이 입력란을 덮는다.
        device.shell("settings put global hide_error_dialogs 1")?;
        Ok(device)
    }

    /// 네트워크를 끊는다. 잘못된 버튼을 누르더라도 앱이 모델을 내려받지 못하게 한다.
    fn go_offline(&self) -> Result<()> {
        self.shell("cmd connectivity airplane-mode enable")?;
        for _ in 0..10 {
            wait(1);
            if self.say("dumpsys connectivity")?.contains("Active default network: none") {
                return Ok(());
            }
        }
        bail!("the network is still on")
    }

    pub fn shell(&self, command: &str) -> Result<String> {
        self.say(command)
    }

    pub fn install(&self, apk: &Path) -> Result<()> {
        self.adb(&["install", "-r", "-d", apk.to_str().context("the path of the APK")?]).map(drop)
    }

    /// 실패한 때의 화면을 `path`에 남긴다.
    pub fn picture(&self, path: &str) -> Result<()> {
        Ok(fs::write(path, self.adb(&["exec-out", "screencap", "-p"])?)?)
    }

    /// 화면을 `screen`의 크기로 바꾼다. 그대로 바뀌지 않으면 오류다.
    pub fn resize(&self, screen: Screen) -> Result<()> {
        let Screen { width, height, density, .. } = screen;
        self.shell(&format!("wm size {width}x{height}; wm density {density}"))?;
        self.turn(screen, 0)
    }

    /// 화면을 돌린다. `rotation`은 `Surface.ROTATION_*`다. 그대로 돌지 않으면 오류다.
    pub fn turn(&self, screen: Screen, rotation: u32) -> Result<()> {
        self.shell(&format!(
            "settings put system accelerometer_rotation 0; settings put system user_rotation {rotation}"
        ))?;
        let (width, height) = screen.turned(rotation);
        let mut now = [0; 3];
        for _ in 0..20 {
            // 시스템이 바쁘면 답이 비어 있을 때가 있다.
            now = self.screen().unwrap_or_default();
            if now == [width, height, screen.density] {
                return Ok(());
            }
            wait(1);
        }
        bail!("the screen is {now:?} instead of {width}x{height} {}", screen.density)
    }

    /// 화면의 크기를 기기의 것으로 되돌리고 앱을 처음부터 연다.
    pub fn open_app(&self) -> Result<()> {
        self.reset_screen()?;
        self.shell(&format!("am force-stop {PACKAGE}; {START}")).map(drop)
    }

    /// 지금의 크기로 앱을 처음부터 연다. 입력란을 누르면 글자 자판이 나온다.
    pub fn open_app_to_type(&self) -> Result<()> {
        self.prepare_keyboard(false)?;
        self.shell(START).map(drop)
    }

    /// 다 그려진 앱의 화면. 이어서 두 번 같으면 다 그려진 것으로 본다.
    pub fn page(&self) -> Result<Vec<Entry>> {
        self.settled(|| self.entries("dump"))
    }

    /// 앱의 화면과 그 위의 키보드.
    pub fn page_and_keys(&self) -> Result<Vec<Entry>> {
        self.settled(|| self.entries("dump --windows"))
    }

    fn settled(&self, read: impl Fn() -> Result<Vec<Entry>>) -> Result<Vec<Entry>> {
        let mut last = Vec::new();
        for _ in 0..15 {
            wait(1);
            let now = read().unwrap_or_default();
            if now == last && now.iter().any(|entry| entry.button) {
                return Ok(now);
            }
            last = now;
        }
        bail!("the page keeps changing or has no button")
    }

    /// 앱이 화면 낭독기에 알리는 것의 종류와 이름, 자리. 에뮬레이터에서 우리 앱의 화면을 볼 때만 쓴다.
    fn entries(&self, dump: &str) -> Result<Vec<Entry>> {
        let tree = self.adb(&["exec-out", &format!("timeout 30 uiautomator {dump} /dev/tty")])?;
        let tree = String::from_utf8_lossy(&tree);
        let value = |node: &str, name: &str| {
            let rest = node.split_once(&format!(" {name}=\""))?.1;
            Some(rest.split_once('"')?.0.to_owned())
        };
        let entries = tree.split("<node ").filter_map(|node| {
            let node = format!(" {node}");
            let name = value(&node, "text")? + &value(&node, "content-desc")?;
            Some(Entry {
                button: value(&node, "class")?.ends_with(".Button"),
                field: value(&node, "class")?.ends_with(".EditText"),
                name,
                area: area_after(&node, " bounds=\"")?,
            })
        });
        Ok(entries.filter(|entry| !entry.name.is_empty()).collect())
    }

    pub fn press(&self, [left, top, right, bottom]: Area) -> Result<()> {
        self.shell(&format!("input tap {} {}", (left + right) / 2, (top + bottom) / 2))?;
        wait(2);
        Ok(())
    }

    pub fn go_back(&self) -> Result<()> {
        self.shell("input keyevent 4")?;
        wait(2);
        Ok(())
    }

    /// Android 13에서 뒤로 가기를 앱에 알리는 방식을 정하고 시스템을 다시 시작한다. `false`면 예전의 `onBackPressed`만 부른다.
    pub fn use_new_back(&self, new: bool) -> Result<()> {
        // 다시 켜지는 동안 연결이 끊길 수 있다.
        let _ = self.shell(&format!(
            "su 0 setprop persist.wm.debug.predictive_back {}; su 0 setprop sys.boot_completed 0; su 0 stop; su 0 start",
            u8::from(new)
        ));
        for _ in 0..90 {
            wait(2);
            if self.shell("getprop sys.boot_completed").is_ok_and(|done| done.trim() == "1") && self.focus().is_ok() {
                self.shell("wm dismiss-keyguard")?;
                wait(5);
                return Ok(());
            }
        }
        bail!("the system did not start again")
    }

    /// 앱과 메신저를 처음부터 켜고, 새 메시지의 입력란에서 키보드를 연다.
    pub fn open_keyboard(&self, voice: bool) -> Result<()> {
        self.shell("am force-stop com.android.messaging")?;
        self.prepare_keyboard(voice)?;
        self.shell("am start -a android.intent.action.SENDTO -d sms:5550100")?;
        for _ in 0..20 {
            wait(2);
            if self.keyboard_shown()? {
                return Ok(());
            }
            // 화면이 바뀌는 사이에는 앞에 있는 창이 없다.
            let Ok(front) = self.focus() else { continue };
            if front.contains("DeprecatedTargetSdkVersionDialog") {
                // Android 15부터 메시지 앱이 오래된 판용이라고 알리는 창이 입력란을 덮는다.
                self.shell("input keyevent 4")?;
            } else if let Ok(field) = self.field() {
                self.press(field)?;
            }
        }
        bail!("the keyboard did not open")
    }

    pub fn use_bars(&self, bars: Bars) -> Result<()> {
        self.shell(&format!("cmd overlay enable-exclusive --category {}", bars.package()))?;
        for _ in 0..60 {
            wait(1);
            if Bars::now(self)? == Some(bars) {
                // 바뀐 막대가 놓이고 앱이 다시 배치될 때까지 둔다.
                wait(4);
                return Ok(());
            }
        }
        bail!("the navigation did not change to {bars:?}")
    }

    pub fn restore_bars(&self) -> Result<()> {
        self.bars.map_or(Ok(()), |bars| self.use_bars(bars))
    }

    /// 화면의 크기를 기기의 것으로 되돌린다.
    pub fn reset_screen(&self) -> Result<()> {
        self.shell("wm size reset; wm density reset; settings put system user_rotation 0")?;
        wait(3);
        Ok(())
    }

    /// 앱을 멈추고, 다음에 키보드를 열면 음성 키보드(`voice`)나 글자 자판이 나오게 한다.
    fn prepare_keyboard(&self, voice: bool) -> Result<()> {
        let file = format!("/data/data/{PACKAGE}/files/keyboard-voice.json");
        self.shell(&format!(
            "am force-stop {PACKAGE}; \
             owner=$(su 0 stat -c %u /data/data/{PACKAGE}); su 0 mkdir -p /data/data/{PACKAGE}/files; \
             su 0 sh -c 'echo {voice} > {file}'; su 0 chown -R $owner:$owner /data/data/{PACKAGE}/files"
        ))?;
        self.use_our_keyboard()
    }

    /// 기본 키보드를 우리 것으로 정한다. 앱을 멈추면 시스템이 조금 뒤에 다른 키보드로 되돌리므로, 그대로 있을 때까지 다시 정한다.
    pub fn use_our_keyboard(&self) -> Result<()> {
        let ours = format!("{PACKAGE}/.VoiceKeyboard");
        for _ in 0..10 {
            self.shell(&format!("ime enable {ours}; ime set {ours}"))?;
            wait(1);
            if current_keyboard(self)? == ours {
                return Ok(());
            }
        }
        bail!("the keyboard is {}", current_keyboard(self)?)
    }

    /// 다른 키보드로 바꾼다. 우리 키보드의 서비스가 끝난다.
    pub fn use_another_keyboard(&self) -> Result<()> {
        self.shell(
            "ime enable com.android.inputmethod.latin/.LatinIME; ime set com.android.inputmethod.latin/.LatinIME",
        )?;
        wait(2);
        Ok(())
    }

    /// 키보드가 `shown`이 될 때까지 기다린다. 되지 않으면 `false`다.
    pub fn waits_for_keyboard(&self, shown: bool) -> Result<bool> {
        for _ in 0..8 {
            if self.keyboard_shown()? == shown {
                return Ok(true);
            }
            wait(1);
        }
        Ok(false)
    }

    fn keyboard_shown(&self) -> Result<bool> {
        Ok(self.shell("dumpsys input_method")?.contains("mInputShown=true"))
    }

    /// 움직임이 끝날 때까지 기다린 뒤 잰다. 이어서 두 번 같으면 끝난 것으로 본다.
    pub fn settle(&self) -> Result<Seen> {
        let mut last = self.measure();
        for _ in 0..15 {
            wait(1);
            let now = self.measure();
            if let (Ok(a), Ok(b)) = (&last, &now)
                && a == b
            {
                return now;
            }
            last = now;
        }
        last.and_then(|last| bail!("it keeps moving: {last:?}"))
    }
}

/// 화면의 구조에서 보이는 입력란의 자리와, 거기에 초점이 있는지 여부.
///
/// 줄마다 `이름{번호 상태 상태 왼쪽,위-오른쪽,아래 …}`이고, 자리는 두 칸 들여쓴 부모에서 잰 것이다.
fn fields(tree: &str) -> Vec<(Area, bool)> {
    // 부모의 들여쓰기와 화면에서의 자리. 보이지 않으면 자리가 없다.
    let mut parents: Vec<(usize, Option<[i32; 2]>)> = Vec::new();
    let mut found = Vec::new();
    for line in tree.lines() {
        let (indent, view) = (line.len() - line.trim_start().len(), line.trim_start());
        while parents.last().is_some_and(|(parent, _)| *parent >= indent) {
            parents.pop();
        }
        let parent = parents.last().map_or(Some([0, 0]), |(_, at)| *at);
        let Some((name, rest)) = view.split_once('{') else {
            // 맨 위의 DecorView에는 자리가 없다.
            parents.push((indent, parent));
            continue;
        };
        let mut words = rest.split([' ', '}']).skip(1);
        let (flags, state, area) = (words.next(), words.next().unwrap_or_default(), words.next().and_then(sides));
        let shown = flags.is_some_and(|flags| flags.starts_with('V'));
        let at = parent.zip(area).filter(|_| shown);
        let at = at.map(|([x, y], [left, top, right, bottom])| [x + left, y + top, x + right, y + bottom]);
        parents.push((indent, at.map(|[left, top, ..]| [left, top])));
        if let Some(area) = at.filter(|[left, top, right, bottom]| left < right && top < bottom)
            && name.ends_with("EditText")
        {
            found.push((area, state.chars().nth(1) == Some('F')));
        }
    }
    found
}

/// `1,2-3,4`. 음수도 있다.
fn sides(text: &str) -> Option<Area> {
    let (start, end) = text.split_once(',')?;
    let (top, right) =
        end.split_once(',')?.0.char_indices().skip(1).find(|(_, c)| *c == '-').map(|(at, _)| end.split_at(at))?;
    let (right, bottom) = right[1..].split_once(',')?;
    Some([start.parse().ok()?, top.parse().ok()?, right.parse().ok()?, bottom.parse().ok()?])
}

/// `패키지/화면`의 모양인지 여부.
fn is_component(name: &str) -> bool {
    let plain = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || "._$".contains(c));
    name.split_once('/').is_some_and(|(package, page)| plain(package) && plain(page))
}

fn current_keyboard(reader: &Reader) -> Result<String> {
    Ok(reader.say("settings get secure default_input_method")?.trim().to_owned())
}

/// `name`의 뒤에 있는 `[1,2][3,4]`.
fn area_after(text: &str, name: &str) -> Option<Area> {
    let rest = &text[text.find(name)? + name.len()..];
    let mut numbers = rest.split(['[', ']', ',']).filter(|part| !part.is_empty()).map(|part| part.parse().ok());
    Some([numbers.next()??, numbers.next()??, numbers.next()??, numbers.next()??])
}

fn wait(seconds: u64) {
    thread::sleep(Duration::from_secs(seconds));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_name_of_a_page_is_given_to_the_shell() {
        assert!(is_component("com.android.messaging/com.android.messaging.ui.Conversation$Activity"));
        for name in ["a/b;reboot", "a/$(reboot)", "a/b'c", "a b/c", "StatusBar", "a/", "/b", "a/b/c"] {
            assert!(!is_component(name), "{name}");
        }
    }

    #[test]
    fn the_text_field_is_found_among_the_views() {
        let tree = "
      DecorView@38c871c[ConversationActivity]
        android.widget.LinearLayout{368e806 V.E...... ........ 0,0-1346,1682}
          android.widget.FrameLayout{c4c1590 V.E...... ........ 0,95-1346,1682}
            android.widget.RelativeLayout{3189db4 G.E...... ......I. 0,0-500,50 #7f0a017a app:id/hidden}
              app.PlainTextEditText{ec02ddd VFED..CL. ......I. 0,0-500,50 #7f0a0097 app:id/inside_hidden}
            android.widget.EditText{ec02dde VFED..CL. ........ 10,-5-500,50 #7f0a0098 app:id/first}
            android.widget.LinearLayout{784fabc V.E...... ........ 0,1434-1346,1587}
              app.PlainTextEditText{ec02ddf VFED..CL. .F...... 128,20-1238,104 #7f0a0099 app:id/second}
";
        let found = fields(tree);
        assert_eq!(found, [([10, 90, 500, 145], false), ([128, 1549, 1238, 1633], true)]);
    }

    #[test]
    fn an_area_is_read_from_what_the_system_prints() {
        let line = "    Frames: parent=[0,56][1600,2560] frame=[0,1858][1600,2560] last=[0,0][0,0]";
        assert_eq!(area_after(line, " frame="), Some([0, 1858, 1600, 2560]));
        assert_eq!(area_after(" frame=[12,-3][40,50]", " frame="), Some([12, -3, 40, 50]));
        assert_eq!(area_after("nothing here", " frame="), None);
    }
}
