//! 앱에 들어 있는 시험용 음성. FLEURS test split(CC BY 4.0)에서 골랐다.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    Ko10,
    Ko26,
    /// PC의 시험에서만 쓴다. 앱의 크기를 줄이려고 Android에는 넣지 않는다.
    #[cfg(not(target_os = "android"))]
    En26,
}

impl Sample {
    pub const ALL: &[Self] = &[
        Self::Ko10,
        Self::Ko26,
        #[cfg(not(target_os = "android"))]
        Self::En26,
    ];

    /// 자동 시험에서 쓰는 이름.
    pub fn key(self) -> &'static str {
        match self {
            Self::Ko10 => "ko-10s",
            Self::Ko26 => "ko-26s",
            #[cfg(not(target_os = "android"))]
            Self::En26 => "en-26s",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|sample| sample.key() == key)
    }
}
