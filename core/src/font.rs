//! 앱에 담은 글꼴 Pretendard. 어느 기기에서나 같은 글꼴로 그린다.
//!
//! 이름이 예약된 글꼴이라 파일을 줄이거나 고치지 않는다. 라이선스는 `core/assets/pretendard/LICENSE`에 있다. 한자와 이모지처럼 이
//! 글꼴에 없는 글자는 시스템의 글꼴로 그린다.

/// 글꼴 파일에 적힌 이름.
pub const FAMILY: &str = "Pretendard Variable";

/// 글꼴 파일. 굵기를 [`WEIGHTS`]의 안에서 고를 수 있다.
pub const FILE: &[u8] = include_bytes!("../assets/pretendard/PretendardVariable.ttf");

/// 글꼴의 가장 가는 굵기와 가장 굵은 굵기.
pub const WEIGHTS: [i32; 2] = [45, 930];
