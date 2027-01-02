//! Roboto와 Noto Sans KR의 글자가 실제로 칠해지는 자리. 글꼴이 없는 곳(예제의 그림과 시험)에서 쓴다.

use std::{collections::HashMap, sync::OnceLock};

/// 줄마다 글과, 크기가 1000일 때의 폭, 왼쪽과 오른쪽 끝, 밑선에서 위와 아래로 잰 값. Chrome의 `measureText`로 쟀다.
const INK: &str = include_str!("ink.tsv");

fn table() -> &'static HashMap<&'static str, [f32; 5]> {
    static TABLE: OnceLock<HashMap<&str, [f32; 5]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let read = |line: &'static str| {
            let row: Vec<_> = line.split('\t').collect();
            (row[0], [1, 2, 3, 4, 5].map(|at| row[at].parse::<f32>().expect("a number") / 1000.0))
        };
        INK.lines().map(read).collect()
    })
}

/// `text`를 `wide`의 폭과 `size`의 크기로 적을 때 칠해지는 왼쪽 끝, 위 끝, 폭, 높이. 위 끝은 글의 세로 가운데에서 잰다. 표에 없으면 폭을 모두 쓰는
/// 대문자로 본다.
pub fn inked(text: &str, wide: f32, size: f32) -> [f32; 4] {
    let Some([all, left, right, up, down]) = table().get(text) else { return [0.0, -0.36 * size, wide, 0.72 * size] };
    // 어림한 폭에서도 글자의 가운데는 그대로 있다.
    let spare = (wide - all * size) / 2.0;
    [spare + left * size, (0.36 - up) * size, (right - left) * size, (up + down) * size]
}
