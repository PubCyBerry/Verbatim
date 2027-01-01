//! 이 PC의 GPU가 모델을 맞게, 얼마나 빨리 실행하는지 보고 결과를 파일 하나로 남긴다. 쓰는 방법은 README.md에 있다.

#[cfg(windows)]
mod check;
#[cfg(windows)]
mod report;

fn main() {
    #[cfg(windows)]
    check::main();
    #[cfg(not(windows))]
    println!("GPUs are only used on Windows");
}
