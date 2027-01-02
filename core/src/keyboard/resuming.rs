//! 글자를 조합하는 중에 앱이나 웹페이지가 같은 입력란을 다시 열었을 때 이어서 조합한다.
//!
//! 입력란이 다시 열리면 조합하던 글자의 밑줄이 풀리기도 하고 그대로 남기도 한다. 확인하지 않고 이어서 조합하면 글자가 두 번 적히거나, 다른 글자를
//! 덮는다. 커서 앞의 글을 읽어 그대로 있는 것을 확인했을 때만 밑줄을 다시 치고 이어 가고, 아니면 밑줄을 풀고 다음 글자부터 새로 조합한다.

use super::pen::Line;
use crate::keys::{Keys, Standing};

/// 글자를 치지 않는 동안 이어 가는 횟수. 밑줄을 칠 때마다 입력란을 다시 여는 앱이 있으면 끝없이 되풀이된다.
const MOST: u8 = 3;

#[derive(Debug, Default)]
pub struct Resuming {
    /// 마지막으로 글자를 친 뒤에 이어 간 횟수.
    tries: u8,
    /// 다시 열린 입력란에서 푼 밑줄이 남아 있을 수 있는지 여부. 앱이 또 다시 여는 중이면 푸는 것이 옛 연결로 가서 버려진다.
    unsure: bool,
}

impl Resuming {
    /// 글자를 쳤다.
    pub fn typed(&mut self) {
        self.tries = 0;
    }

    /// 입력란이 다시 열렸고 조합을 이어 가지 않는다. 말한 글의 밑줄을 이어 갈 때는 부르지 않는다.
    pub fn let_go(&mut self) {
        self.unsure = true;
    }

    /// 글을 넣거나 지우려고 한다. `true`면 남아 있을 수 있는 밑줄을 먼저 풀어야 한다. 두면 넣는 글이 그 글을 덮는다. 같은
    /// 연결로 이어서 보내므로 푸는 것만 버려지지는 않는다.
    pub fn must_loosen(&mut self) -> bool {
        std::mem::take(&mut self.unsure)
    }

    /// 같은 입력란이 다시 열렸다. 조합하던 글을 이어 가면 `true`이고, `false`면 부르는 쪽이 밑줄을 풀어야 한다. 어느 쪽이든 다음에
    /// [`Keys::open`]을 부른다.
    ///
    /// `before`는 커서 앞의 글이다. 읽지 못했거나 고른 글이 있으면 `None`이다. 앱이 잇달아 다시 열면 첫 번째에는 읽지 못하므로, 또 열릴 때 이어 갈 수
    /// 있게 둔다.
    pub fn resume<L: Line>(&mut self, line: &mut L, keys: &mut Keys, before: Option<&str>) -> Result<bool, L::Error> {
        keys.keep(Standing::Changed);
        self.unsure = true;
        if !keys.composed().is_empty() {
            keys.join();
        }
        let Some(before) = before else {
            keys.put_aside();
            return Ok(false);
        };
        keys.take_up();
        let (standing, composed) = (keys.standing(before), keys.composed());
        if composed.is_empty() {
            // 영어처럼 조합하지 않는 낱말도 이어 적는다.
            keys.keep(standing);
            return Ok(false);
        }
        if self.tries == MOST {
            return Ok(false);
        }
        self.tries += 1;
        let goes_on = match standing {
            Standing::Same => line.underline_behind(&composed)?,
            Standing::Lost => {
                // 밑줄이 남아 있으면 그 글을 덮는다.
                line.finish()?;
                line.compose(&composed)?;
                true
            }
            Standing::Behind => match keys.behind(before) {
                Some(old) if line.underline_behind(&old)? => {
                    line.compose(&composed)?;
                    true
                }
                _ => false,
            },
            Standing::Queued | Standing::Changed => false,
        };
        if goes_on {
            self.unsure = false;
            keys.keep(standing);
        }
        Ok(goes_on)
    }
}
