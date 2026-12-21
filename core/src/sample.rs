//! 앱에 들어 있는 시험용 음성. FLEURS test split(CC BY 4.0)에서 골랐다.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    Ko10,
    Ko26,
    En26,
}

impl Sample {
    pub const ALL: [Self; 3] = [Self::Ko10, Self::Ko26, Self::En26];

    /// 자동 시험에서 쓰는 이름.
    pub fn key(self) -> &'static str {
        match self {
            Self::Ko10 => "ko-10s",
            Self::Ko26 => "ko-26s",
            Self::En26 => "en-26s",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|sample| sample.key() == key)
    }
}
