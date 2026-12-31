//! 말로 고치기와 다시 정리하기의 글.

use super::{many, words};

words! {
    // 다시 정리하기를 되돌린 뒤
    nothing_to_undo {
        ko: "되돌릴 것이 없습니다",
        en: "Nothing to undo",
        ja: "元に戻すものがありません",
        zh: "没有可撤销的内容",
    }
    all_changed_by_hand {
        ko: "정리한 뒤에 모두 직접 바꾸어 되돌릴 것이 없습니다",
        en: "Nothing to undo. You've edited everything since it was tidied",
        ja: "整理したあとにすべて手で直したため、元に戻すものがありません",
        zh: "整理后的内容都已手动修改，没有可撤销的内容",
    }
    tidying_undone {
        ko: "정리하기 전으로 되돌렸습니다",
        en: "Tidying undone",
        ja: "整理する前に戻しました",
        zh: "已恢复到整理前",
    }
    /// `left`는 사용자가 직접 바꿔 되돌리지 않은 곳의 수다.
    tidying_undone_but(left: usize) {
        ko: format!("되돌렸습니다. 직접 바꾼 {left}곳은 그대로 두었습니다"),
        en: format!("Tidying undone. Kept {} you edited", many(left, "place", "places")),
        ja: format!("元に戻しました。手で直した{left}か所はそのままです"),
        zh: format!("已撤销。手动修改的 {left} 处保持不变"),
    }
}
