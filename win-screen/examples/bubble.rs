//! 말하는 동안의 작은 창을 상태와 순간마다 그려 PNG로 저장한다. 창은 띄우지 않는다.
//!
//! ```text
//! cargo run -p verbatim-win-screen --example bubble -- <폴더> [1 dp의 px]
//! ```

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    use std::{path::Path, time::Duration};

    use verbatim_core::{
        bubble::{Bubble, Press, Show},
        ipc::Level,
        paint::{Color, Colors},
    };
    use verbatim_win_screen::{Gpu, Sketch, family};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let folder = Path::new(arguments.first().expect("the first argument is a folder"));
    let density: f32 = arguments.get(1).map_or(2.0, |density| density.parse().expect("the density is a number"));
    // SAFETY: 프로그램이 끝날 때까지 연다.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let mut sketch = Sketch::new(Gpu::software()?, family()?, density, 1.0)?;
    let left = Show::Left {
        why: "커서가 옮겨져 나머지를 적지 않았습니다".into(),
        text: "장소는 도서관 2층 회의실이고, 올 때 자료를 가져오면 돼요.".into(),
        puts: true,
    };
    let kept = Show::Left {
        why: "글이 바뀌어 되돌리지 않았습니다".into(),
        text: "내일 가져갈 것은 물이랑 이름표랑 충전기예요. 모임은 세 시예요".into(),
        puts: false,
    };
    let listening = |tail: &str| Show::Listening(tail.into());
    // 이름, 앞에 보이던 것, 보일 것, 바꾼 뒤 흐른 시간(ms).
    let scenes = [
        ("1-listening", Show::Nothing, listening(""), 2000),
        ("2-tail", listening(""), listening("회의실이고 올 때"), 2000),
        ("3-busy", listening("회의실이고"), Show::Busy, 2000),
        ("4-left", Show::Busy, left.clone(), 2000),
        ("5-told", Show::Nothing, Show::Told("연결된 마이크가 없습니다".into()), 2000),
        ("5-undo", Show::Busy, Show::Undo, 2000),
        ("5-undo-80", Show::Busy, Show::Undo, 80),
        ("5-kept", Show::Undo, kept, 2000),
        ("6-appears-60", Show::Nothing, listening(""), 60),
        ("6-appears-140", Show::Nothing, listening(""), 140),
        ("7-grows-60", listening(""), listening("회의실이고"), 60),
        ("7-grows-160", listening(""), listening("회의실이고"), 160),
        ("8-opens-60", Show::Busy, left.clone(), 60),
        ("8-opens-160", Show::Busy, left, 160),
        ("9-leaves-80", Show::Busy, Show::Nothing, 80),
        ("9-pressed", Show::Nothing, listening(""), 2000),
    ];
    for (theme, colors, ground) in [("light", Colors::LIGHT, 0xfff4_f5f7), ("dark", Colors::DARK, 0xff13_1417)] {
        for (name, before, show, later) in &scenes {
            let ms = Duration::from_millis;
            let mut bubble = Bubble::new(colors, density, false);
            bubble.show(before.clone(), ms(0), sketch.fonts());
            for i in 0..20_u64 {
                let loud = (i as f32 * 0.9).sin() * (i as f32 * 0.35).cos();
                bubble.hear(Level { db: -42.0 + 28.0 * loud.abs(), voice: i % 7 != 3 }, ms(100 + i * 128));
            }
            bubble.show(show.clone(), ms(3000), sketch.fonts());
            if name.ends_with("pressed") {
                bubble.press(Some(Press::Finish), ms(4000));
            }
            let now = ms(3000 + later);
            let bounds = bubble.bounds(now);
            let sheet = sketch.gpu().sheet(bounds.0, bounds.1)?;
            sketch.draw(&sheet, Color(ground), |pen| bubble.draw(now, bounds, pen))?;
            sketch.gpu().save(&sheet, &folder.join(format!("{theme}-{name}.png")))?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {}
