//! 바꾸는 말끝의 표.

use std::ops::Range;

/// 말끝의 자리. 차례가 저장하는 자리이므로 바꾸지 않고, 새것은 뒤에 더한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// "했어", "갔어", "있어"처럼 받침 ㅆ 뒤의 "어"
    Past,
    /// "좋아요"의 "요"
    Yo,
    /// "합니다", "먹습니다"의 "다"
    Nida,
    /// 이 말만 있는 "네"
    Ne,
    /// 이 말만 있는 "응"
    Eung,
    /// "갈 거야", "고양이야"의 "야"
    Ya,
}

pub const SPOTS: [Spot; 6] = [Spot::Past, Spot::Yo, Spot::Nida, Spot::Ne, Spot::Eung, Spot::Ya];

/// "용", "여", "욤"의 앞에 있으면 "요"를 바꿔 적은 것으로 보는 글자. "사용", "휴대용", "참여"처럼 끝이 같은 명사가 많아 말끝의 글자만 둔다.
const BEFORE_YO: &str =
    "아어여해워와러려겨져쳐혀셔춰꿔줘봐돼네데지가나까게께세에예고래대군걸서써커꺼떠뻐내매깨펴켜쪄빼자차타파사든되봬";

/// 그래도 명사일 수 있는 낱말. 전체가 같을 때만 본다.
const NOT_YO: [&str; 14] =
    ["사용", "대용", "고용", "군용", "내용", "차용", "타용", "자용", "파용", "대여", "하여", "가여", "세여", "되여"];

/// "요"로 끝나는 명사. "불필요"처럼 앞에 다른 말이 붙기도 한다.
const NOUNS_IN_YO: [&str; 6] = ["필요", "중요", "주요", "수요", "소요", "개요"];

/// 전체가 같을 때만 명사로 보는 것. "그러더라고요"는 말끝이다.
const ALONE_IN_YO: [&str; 5] = ["강요", "동요", "민요", "고요", "담요"];

impl Spot {
    /// 표기. 첫째가 표준이다.
    pub fn forms(self) -> &'static [&'static str] {
        match self {
            Self::Past => &["어", "오", "엉", "옹"],
            Self::Yo => &["요", "용", "여", "욤"],
            Self::Nida => &["다", "당"],
            Self::Ne => &["네", "넹", "넵"],
            Self::Eung => &["응", "웅", "엉"],
            Self::Ya => &["야", "양"],
        }
    }

    /// `word`가 표기 하나를 뺀 `stem`과 그 표기로 되어 있을 때, 정말 이 말끝인지 여부. `alone`은 문장에 이 낱말만 있는지 여부다.
    fn fits(self, stem: &str, word: &str, alone: bool) -> bool {
        let last = stem.chars().next_back();
        match self {
            Self::Past => last.and_then(batchim) == Some(SSANG_SIOT),
            // 표준은 말끝이 아닌 명사가 몇 개뿐이라 그것만 뺀다.
            Self::Yo if word.ends_with('요') => {
                let noun = ALONE_IN_YO.contains(&word) || NOUNS_IN_YO.iter().any(|noun| word.ends_with(noun));
                last.is_some() && !noun
            }
            // "휴대용"은 명사이고 "쉰대용"은 말끝이다. 말끝의 "대"는 받침 뒤에 온다.
            Self::Yo if last == Some('대') => {
                stem.chars().rev().nth(1).and_then(batchim).is_some_and(|under| under > 0)
            }
            Self::Yo => {
                last.is_some_and(|c| BEFORE_YO.contains(c)) && !NOT_YO.contains(&word) && !word.ends_with("사용")
            }
            Self::Nida => {
                let mut before = stem.chars().rev();
                before.next() == Some('니') && before.next().and_then(batchim) == Some(BIEUP)
            }
            Self::Ne | Self::Eung => alone && stem.is_empty(),
            Self::Ya => stem.ends_with('거') || stem.ends_with('이') && stem.chars().nth(1).is_some(),
        }
    }
}

const BIEUP: u32 = 17;
const SSANG_SIOT: u32 = 20;

/// 받침의 번호. 받침이 없으면 0이고, 한글이 아니면 `None`이다.
fn batchim(c: char) -> Option<u32> {
    ('가'..='힣').contains(&c).then(|| (c as u32 - '가' as u32) % 28)
}

/// `word`의 말끝이 표에 있으면 자리와 표기의 차례, 낱말에서의 범위.
pub fn find(word: &str, alone: bool) -> Option<(Spot, usize, Range<usize>)> {
    SPOTS.into_iter().find_map(|spot| {
        spot.forms().iter().enumerate().find_map(|(choice, form)| {
            let stem = word.strip_suffix(form)?;
            spot.fits(stem, word, alone).then_some((spot, choice, stem.len()..word.len()))
        })
    })
}
