//! 앱의 새 버전을 찾고, 받은 파일을 설치해도 되는지 가리는 규칙.
//!
//! 규칙과 까닭은 docs/decisions/0033-update-from-github-releases.md에 있다.

use std::{
    fmt::{self, Display, Formatter},
    str::FromStr,
};

use serde::{Deserialize, Serialize};

use crate::state::Transfer;

/// 마지막으로 공개한 버전을 알려 주는 주소. 시험판과 초안은 나오지 않는다.
pub const LATEST: &str = "https://api.github.com/repos/PubCyBerry/Verbatim/releases/latest";

/// 버전마다 달라진 것을 적은 페이지. Windows에서는 여기에서 받는다.
pub const RELEASES: &str = "https://github.com/PubCyBerry/Verbatim/releases";

/// 문제를 적는 페이지. 공개된 곳으로 가는 주소이므로 앱의 버전만 넣는다.
pub fn report(version: &str) -> String {
    format!("https://github.com/PubCyBerry/Verbatim/issues/new?template=bug.md&title=%5B{version}%5D%20")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version([u32; 3]);

impl FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let mut parts = text.split('.').map(|part| {
            let plain = part.len() < 6 && part.bytes().all(|byte| byte.is_ascii_digit());
            if plain { part.parse().map_err(drop) } else { Err(()) }
        });
        let mut next = || parts.next().ok_or(())?;
        let version = Self([next()?, next()?, next()?]);
        if parts.next().is_none() { Ok(version) } else { Err(()) }
    }
}

impl Display for Version {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Self([major, minor, patch]) = self;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// 공개한 버전 하나와 그 APK.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    pub url: String,
    pub bytes: u64,
    /// 소문자 16진수로 적은 파일의 SHA-256.
    pub sha256: String,
}

/// 설치한 앱이나 받은 APK에서 읽은 것.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// 시스템이 견주는 버전. 커져야 덮어 설치할 수 있다.
    pub code: i64,
    /// 서명한 인증서.
    pub signers: Vec<Vec<u8>>,
}

impl Package {
    /// `release`로 알고 받은 이 APK로 `mine`을 바꿔도 되는지 본다. 안 되면 까닭을 돌려준다.
    pub fn replaces(&self, mine: &Self, release: &Release) -> Result<(), &'static str> {
        let signers = |package: &Self| {
            let mut signers = package.signers.clone();
            signers.sort();
            signers
        };
        if self.name != mine.name {
            Err("it is another app")
        } else if self.signers.is_empty() || signers(self) != signers(mine) {
            Err("it is signed with another key")
        } else if self.version != release.version.to_string() {
            Err("it is not the version that was announced")
        } else if self.code <= mine.code {
            Err("it is not newer")
        } else {
            Ok(())
        }
    }
}

/// 업데이트하지 못한 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trouble {
    /// 새 버전이 있는지 확인하지 못했다.
    Ask,
    Receive,
    Space,
    /// 받은 파일이 알려 준 것과 다르거나, 이 앱을 만든 쪽이 서명한 것이 아니다.
    Refused,
    Install,
    /// 받아쓰는 중이라 설치하지 않았다.
    Busy,
}

/// 사용자가 시킨 업데이트가 어디까지 됐는지. 저절로 하는 업데이트는 앱을 쓰지 않을 때 하므로 여기에 나오지 않는다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// 확인하지 않았다.
    #[default]
    Unknown,
    Asking,
    Latest,
    Ready {
        version: Version,
        bytes: u64,
    },
    Receiving(Transfer),
    /// 받아 두었다. 시스템이 사용자에게 물어야 설치할 수 있거나, 설치하다가 멈춰 그만두었다. 사용자가 누르면 다시 설치한다.
    Prepared {
        version: Version,
    },
    /// 시스템이 설치하거나, 설치할지 사용자에게 묻고 있다. 설치되면 앱이 닫힌다.
    Installing,
    Failed(Trouble),
}

impl Status {
    /// 확인하거나 받는 중이라 새로 시킬 수 없는지 여부.
    pub fn busy(self) -> bool {
        matches!(self, Self::Asking | Self::Receiving(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        let version = |text: &str| text.parse::<Version>();
        assert!(version("0.10.0") > version("0.9.12") && version("1.0.0") > version("0.99.99"));
        assert_eq!(version("0.24.1").unwrap().to_string(), "0.24.1");
        for wrong in
            ["", "1", "1.2", "1.2.3.4", "1.2.x", "v1.2.3", "1.2.-3", "1.2.+3", "1.2.3-beta", "1..3", "1.2.9999999"]
        {
            assert_eq!(version(wrong), Err(()), "{wrong}");
        }
        assert!(version(include_str!("../../version.txt").trim()).is_ok());
    }

    #[test]
    fn only_a_newer_build_by_the_same_maker_replaces_the_app() {
        let version = "0.23.0".parse().unwrap();
        let release = Release { version, url: String::new(), bytes: 1, sha256: String::new() };
        let signers = vec![vec![1, 2], vec![3]];
        let mine = Package { name: "app".into(), version: "0.22.1".into(), code: 2201, signers };
        let new = Package { version: "0.23.0".into(), code: 2300, ..mine.clone() };
        let may = |new: &Package| new.replaces(&mine, &release);
        assert_eq!(may(&new), Ok(()));
        assert_eq!(may(&Package { signers: vec![vec![3], vec![1, 2]], ..new.clone() }), Ok(()));
        for wrong in [
            Package { name: "other".into(), ..new.clone() },
            Package { signers: vec![], ..new.clone() },
            Package { signers: vec![vec![1, 2]], ..new.clone() },
            Package { signers: vec![vec![1, 2], vec![3], vec![4]], ..new.clone() },
            Package { signers: vec![vec![9]], ..new.clone() },
            Package { version: "0.24.0".into(), ..new.clone() },
            Package { code: 2201, ..new.clone() },
            Package { code: 2200, ..new.clone() },
        ] {
            assert!(may(&wrong).is_err(), "{wrong:?}");
        }
        // 서명을 읽지 못한 것끼리 같다고 보지 않는다.
        let unsigned = |package: &Package| Package { signers: vec![], ..package.clone() };
        assert!(unsigned(&new).replaces(&unsigned(&mine), &release).is_err());
    }

    #[test]
    fn a_report_tells_only_the_version() {
        let page = report("0.24.0");
        assert!(page.starts_with("https://github.com/PubCyBerry/Verbatim/issues/new?"));
        assert!(page.ends_with("title=%5B0.24.0%5D%20") && page.matches('&').count() == 1);
    }
}
