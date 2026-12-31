fn main() {
    // Android용 라이브러리에는 이 함수가 없다.
    #[cfg(not(target_os = "android"))]
    verbatim::run();
}
