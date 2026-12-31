// 콘솔 창을 띄우지 않는다. 자동 시험의 출력은 개발용 빌드에서 본다.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    // Android용 라이브러리에는 이 함수가 없다.
    #[cfg(not(target_os = "android"))]
    verbatim::run();
}
