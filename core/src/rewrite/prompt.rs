//! 언어 모델에 글을 고치게 하는 말. 모델마다 다르게 할 수 있다.

/// 글을 고치는 언어 모델.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Writer {
    /// LFM3-1.7B
    Lfm3,
    /// Qwen3-1.7B
    Qwen3,
    /// Gemma 4 E2B
    Gemma4,
    /// Raon-1 nano
    Raon1,
}

/// 모델 하나에 하는 말.
pub(super) struct Prompt {
    pub system: &'static str,
    /// 생각을 켰을 때 `system` 뒤에 붙이는 말.
    pub thinking: &'static str,
    /// 대화로 보여 주는 예시. 앞부분이 늘 같아야 모델이 미리 읽어 둔 것을 다시 쓸 수 있다.
    pub shots: &'static [Shot],
}

pub(super) struct Shot {
    pub target: &'static str,
    pub said: &'static str,
    /// 생각을 켰을 때 함께 보여 주는 짧은 생각. 없으면 모델이 길게 생각한다.
    pub thought: &'static str,
    pub result: &'static str,
}

impl Writer {
    pub const ALL: [Self; 4] = [Self::Lfm3, Self::Qwen3, Self::Gemma4, Self::Raon1];

    /// 사용자가 고르지 않았을 때 생각을 켤지 여부. 모델 카드가 권하는 값이다.
    pub fn thinks(self) -> bool {
        !matches!(self, Self::Gemma4)
    }

    /// 반말로 쓴 글을 고치라는 지시의 앞에 [`CASUAL_FIRST`]를 붙여야 반말로 답하는 모델인지 여부.
    pub(super) fn needs_casual_first(self) -> bool {
        matches!(self, Self::Raon1)
    }

    /// 지시가 말투를 말하지 않으면 고칠 글의 말투를 알려 줄지 여부. Gemma 4는 그러지 않으면 반말을 존댓말로 바꾸는 때가 많다. 다른 모델은
    /// 알려 줘도 거의 나아지지 않았다(Raon-1 nano, 생각 끔).
    pub(super) fn needs_tone(self) -> bool {
        matches!(self, Self::Gemma4)
    }

    /// 말투를 바꾸거나 지시를 그대로 적었으면 한 번 더 물을지 여부. Gemma 4는 답이 빨라 기다릴 만하다. 다른 모델은 한 번에 수십 초가 걸린다.
    pub(super) fn asks_again(self) -> bool {
        matches!(self, Self::Gemma4)
    }

    /// 예시에도 생각을 넣을지 여부. Gemma 4는 대화의 형식이 앞 차례의 생각을 지운다.
    pub(super) fn shows_thoughts(self) -> bool {
        !matches!(self, Self::Gemma4)
    }

    /// 모델마다 더 나은 말을 찾으면 여기에서 나눈다.
    pub(super) fn prompt(self) -> &'static Prompt {
        match self {
            Self::Lfm3 | Self::Qwen3 | Self::Gemma4 => &COMMON,
            Self::Raon1 => &RAON1,
        }
    }
}

/// LFM3-1.7B에서 견준 것 가운데 가장 나은 말. 시험의 이름은 p5이고, 생각을 끄면 p3과 같다.
static COMMON: Prompt = Prompt {
    system: "You are a text editor. Apply the user's instruction to the Korean text and output only the final edited \
             Korean text, once.\nDo not repeat the original, the instruction, explanations, labels or bold marks. Keep \
             every fact, number and name that the instruction does not mention.",
    thinking: "\nThink briefly: in two or three short lines, note only what to change and what to keep. Never quote \
               the whole text. Then answer.",
    shots: &[
        Shot {
            target: "일요일에 은행 앞에서 만나자. 우산은 안 챙겨도 돼.",
            said: "일요일을 토요일로 바꿔 줘",
            thought: "Change: 일요일 -> 토요일.\nKeep: 은행 앞, 우산.",
            result: "토요일에 은행 앞에서 만나자. 우산은 안 챙겨도 돼.",
        },
        Shot {
            target: "보고서 2장은 내가 쓸게. 너는 표만 만들어.",
            said: "존댓말로 바꿔 줘",
            thought: "Change: informal -> polite. 내가 쓸게 -> 제가 쓸게요, 만들어 -> 만들어 주세요.\nKeep: 2장, 표.",
            result: "보고서 2장은 제가 쓸게요. 표만 만들어 주세요.",
        },
        Shot {
            target: "오늘 배운 노래가 생각보다 어려웠어. 그래도 선생님이 천천히 알려 주셔서 끝까지 불렀어. 다음 수업은 4월 2일이야.",
            said: "한 문장으로 줄여 줘",
            thought: "Change: three sentences -> one.\nKeep: hard, sang to the end, 4월 2일.",
            result: "오늘 노래가 어려웠지만 끝까지 불렀고 다음 수업은 4월 2일이야.",
        },
        Shot {
            target: "이 빵은 제가 만들었는대 맛있을지 모르겠내요.",
            said: "맞춤법 고쳐 줘",
            thought: "Change: 만들었는대 -> 만들었는데, 모르겠내요 -> 모르겠네요.\nKeep: everything else.",
            result: "이 빵은 제가 만들었는데 맛있을지 모르겠네요.",
        },
        Shot {
            target: "사과랑 배는 샀고 포도는 못 샀어.",
            said: "배는 빼 줘",
            thought: "Change: remove 배.\nKeep: 사과 bought, 포도 not bought.",
            result: "사과는 샀고 포도는 못 샀어.",
        },
    ],
};

/// 우리말로 적고, 반말과 존댓말을 그대로 둔 예시를 더한 것. 시험의 이름은 k1이다.
///
/// Raon-1 nano는 반말로 쓴 글을 거의 언제나 존댓말로 바꾼다. 이 말만으로는 나아지지 않고, 지시의 앞에 [`CASUAL_FIRST`]도 붙여야 한다.
static RAON1: Prompt = Prompt {
    system: "너는 글 다듬기 도구다. \"글\"을 \"지시\"대로 고쳐서 고친 글만 한 번 적는다. 글에 대답하지 않고, 설명이나 제목을 붙이지 않는다.\n\
             - 말투: 글이 반말이면 반말로, 존댓말이면 존댓말로 적는다. 지시가 말투를 바꾸라고 할 때만 바꾼다. \"다듬어 줘\", \"짧게 해 줘\"는 말투를 바꾸라는 말이 아니다.\n\
             - 지시가 말하지 않은 사실, 수, 이름, 때는 그대로 둔다. 없던 말을 지어내지 않는다.\n\
             - 지시가 문장의 수를 말하면 그 수에 맞춘다.",
    thinking: "\n\
             생각은 두세 줄로 짧게 한다. 글의 말투, 바꿀 것, 그대로 둘 것만 적고 바로 답한다.",
    shots: &[
        Shot {
            target: "일요일에 은행 앞에서 만나자. 우산은 안 챙겨도 돼.",
            said: "일요일을 토요일로 바꿔 줘",
            thought: "Change: 일요일 -> 토요일.\nKeep: 은행 앞, 우산.",
            result: "토요일에 은행 앞에서 만나자. 우산은 안 챙겨도 돼.",
        },
        Shot {
            target: "우산 들고 나가. 오후에 비 온대. 나는 여섯 시쯤 들어갈 거 같아.",
            said: "자연스럽게 다듬어 줘",
            thought: "Speech level: 반말, keep it.\nChange: smoother wording.\nKeep: rain, 여섯 시.",
            result: "우산 챙겨서 나가. 오후에 비 온대. 나는 여섯 시쯤 들어갈 것 같아.",
        },
        Shot {
            target: "보고서 2장은 내가 쓸게. 너는 표만 만들어.",
            said: "존댓말로 바꿔 줘",
            thought: "Change: informal -> polite. 내가 쓸게 -> 제가 쓸게요, 만들어 -> 만들어 주세요.\nKeep: 2장, 표.",
            result: "보고서 2장은 제가 쓸게요. 표만 만들어 주세요.",
        },
        Shot {
            target: "어제 준 책 다 읽엇어. 마지막 장이 제일 재밌더라.",
            said: "맞춤법 고쳐 줘",
            thought: "Speech level: 반말, keep it.\nChange: 읽엇어 -> 읽었어.\nKeep: everything else.",
            result: "어제 준 책 다 읽었어. 마지막 장이 제일 재밌더라.",
        },
        Shot {
            target: "오늘 배운 노래가 생각보다 어려웠어. 그래도 선생님이 천천히 알려 주셔서 끝까지 불렀어. 다음 수업은 4월 2일이야.",
            said: "한 문장으로 줄여 줘",
            thought: "Change: three sentences -> one.\nKeep: hard, sang to the end, 4월 2일.",
            result: "오늘 노래가 어려웠지만 끝까지 불렀고 다음 수업은 4월 2일이야.",
        },
        Shot {
            target: "이번 주에는 일이 많이 있어서 아무래도 만나기가 어려울 것 같아요. 다음 주 화요일은 괜찮아요.",
            said: "짧게 해 줘",
            thought: "Speech level: 존댓말, keep it.\nChange: shorter.\nKeep: this week no, 다음 주 화요일.",
            result: "이번 주는 일이 많아 어렵고 다음 주 화요일은 괜찮아요.",
        },
        Shot {
            target: "사과랑 배는 샀고 포도는 못 샀어.",
            said: "배는 빼 줘",
            thought: "Change: remove 배.\nKeep: 사과 bought, 포도 not bought.",
            result: "사과는 샀고 포도는 못 샀어.",
        },
    ],
};

/// 반말로 쓴 글을 고치게 할 때 지시의 앞에 붙이는 말. 뒤에 붙인 "반말로 써 줘"는 듣지 않는다.
pub(super) const CASUAL_FIRST: &str = "친구한테 하는 반말로";
