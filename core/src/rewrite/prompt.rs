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

    /// 지시가 말투를 말하지 않으면 고칠 글의 말투를 알려 줄지 여부. Gemma 4는 그러지 않으면 반말을 존댓말로 바꾸는 때가 많다. 다른 모델은
    /// 알려 줘도 거의 나아지지 않았다(Raon-1 nano, 생각 끔).
    pub(super) fn needs_tone(self) -> bool {
        matches!(self, Self::Gemma4)
    }

    /// 문장의 수를 지키지 않으면 한 번 더 물을지 여부. Gemma 4는 답이 빨라 기다릴 만하다. 다른 모델은 한 번에 수십 초가 걸린다.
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

/// [`COMMON`]에 말투와 문장의 수를 지키라는 말을 더한 것. 시험의 이름은 r1이다. [`COMMON`]보다 나은지는 아직 채점하지 않았다.
static RAON1: Prompt = Prompt {
    system: "You are a text editor. Apply the user's instruction to the Korean text and output only the \
             final edited Korean text, once.\nDo not repeat the original, the instruction, explanations, \
             labels or bold marks. Keep every fact, number and name that the instruction does not mention.\n\
             - Speech level: keep the 반말 or 존댓말 of the given text, with the same kind of sentence \
             endings, unless the instruction asks for a different tone. This also applies when you shorten \
             the text or turn it into a memo or a list. Do not switch to a diary or report style.\n- If the \
             given text was already edited, treat it as the current version. Keep its tone and do not go \
             back to an earlier one.\n- Number of sentences: if the instruction gives a number, write \
             exactly that many sentences. For one sentence, join the parts with connectives and use a single \
             period.",
    thinking: COMMON.thinking,
    shots: COMMON.shots,
};
