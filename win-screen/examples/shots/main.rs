//! 화면을 창 없이 그려 PNG로 저장한다. 사용법은 `draw.rs`에 있다. Windows가 아니면 아무것도 하지 않는다.

#[cfg(windows)]
mod draw;

fn main() {
    #[cfg(windows)]
    draw::run().expect("the pages can be drawn and saved");
}
