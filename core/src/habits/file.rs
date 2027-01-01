//! 통계를 저장하는 모양. 무엇을 저장하고 저장하지 않는지는 `docs/decisions/0023-count-words-instead-of-keeping-text.md`에 있다.

use serde::{Deserialize, Serialize};

use crate::manner::Manner;

/// 이 앱이 읽고 쓰는 형식의 버전.
pub const VERSION: u32 = 1;

/// `habits.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub(super) version: u32,
    /// 해시에 섞은 열쇠를 확인하는 값.
    pub(super) check: u64,
    /// 낱말과 쓴 횟수. 오래된 것은 줄어들어 정수가 아니다.
    pub(super) words: Vec<(String, f32)>,
    /// `words`와 같은 차례로, 글자로 남은 뒤에 손으로 친 횟수.
    pub(super) typed: Vec<u16>,
    /// 앞의 낱말과 뒤의 낱말의 번호, 이어 쓴 횟수.
    pub(super) next: Vec<(u32, u32, f32)>,
    /// 문장의 처음에 쓴 낱말의 번호와 횟수.
    pub(super) first: Vec<(u32, f32)>,
    /// 아직 글자로 남기지 않은 것의 해시. 새 묶음과 앞의 묶음이다.
    pub(super) once: [Vec<u64>; 2],
    /// 묶음을 바꾼 날.
    pub(super) turned: u64,
    /// 제안하지 않게 지운 낱말.
    pub(super) hidden: Vec<String>,
    /// 기록에서 빌리지 않을 낱말의 해시.
    pub(super) barred: Vec<u64>,
    /// 이 번호의 기록까지는 빌리지 않는다.
    pub(super) since: u64,
    /// 메신저에서 쓰는 말끝과 끝의 부호를 센 수.
    #[serde(skip_serializing_if = "Manner::is_empty")]
    pub(super) manner: Manner,
}

/// 파일의 버전만 읽는다. 더 새로운 앱이 쓴 파일은 모양이 달라 [`File`]로 읽히지 않을 수 있다.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Version {
    version: u32,
}

impl Version {
    /// 이 앱보다 새로운 앱이 쓴 파일인지 여부. 덮어쓰면 그 앱이 배운 것을 잃는다.
    pub fn is_newer(self) -> bool {
        self.version > VERSION
    }
}

/// `learned.json`에 있던 옛 통계.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Old {
    pub(super) list: Vec<OldWord>,
    pub(super) hidden: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub(super) struct OldWord {
    pub word: String,
    pub count: u16,
    pub next: Vec<(String, u16)>,
}
