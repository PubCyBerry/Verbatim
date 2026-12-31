//! 모든 프로그램이 쓰는 그래픽 메모리를 Windows의 성능 카운터에서 읽는다.

use windows::{
    Win32::{
        Foundation::LUID,
        System::Performance::{
            PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE, PDH_FMT_LARGE, PDH_HCOUNTER,
            PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
            PdhOpenQueryW,
        },
    },
    core::HSTRING,
};

/// 카운터의 값을 믿어도 되는 상태인지 여부. 앞서 읽은 뒤로 바뀐 값은 새 값이라는 상태로 온다.
fn is_valid(status: u32) -> bool {
    matches!(status, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA)
}

/// `adapter`에서 모든 프로그램이 쓰는 전용 메모리의 바이트 수. 카운터가 꺼져 있거나 망가졌으면 `None`이다.
pub fn dedicated_usage(adapter: LUID) -> Option<u64> {
    let LUID { HighPart: high, LowPart: low } = adapter;
    let path = format!("\\GPU Adapter Memory(luid_0x{high:08X}_0x{low:08X}_phys_0)\\Dedicated Usage");
    let mut query = PDH_HQUERY::default();
    // SAFETY: 받을 자리를 모두 넘기고, 연 query는 아래에서 한 번 닫는다.
    unsafe {
        if PdhOpenQueryW(None, 0, &mut query) != 0 {
            return None;
        }
        let read = || {
            let (mut counter, mut value) = (PDH_HCOUNTER::default(), PDH_FMT_COUNTERVALUE::default());
            let failed = PdhAddEnglishCounterW(query, &HSTRING::from(path), 0, &mut counter) != 0
                || PdhCollectQueryData(query) != 0
                || PdhGetFormattedCounterValue(counter, PDH_FMT_LARGE, None, &mut value) != 0;
            // 상태가 올바르면 `PDH_FMT_LARGE`로 부탁한 칸이 채워져 있다.
            (!failed && is_valid(value.CStatus)).then_some(value.Anonymous.largeValue)
        };
        let value = read();
        PdhCloseQuery(query);
        u64::try_from(value?).ok()
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Performance::{PDH_CSTATUS_INVALID_DATA, PDH_CSTATUS_NO_INSTANCE};

    use super::*;

    #[test]
    fn new_values_are_valid_too() {
        assert!(is_valid(PDH_CSTATUS_VALID_DATA) && is_valid(PDH_CSTATUS_NEW_DATA));
        assert!(!is_valid(PDH_CSTATUS_NO_INSTANCE) && !is_valid(PDH_CSTATUS_INVALID_DATA));
    }

    #[test]
    fn the_usage_of_an_unknown_adapter_is_unknown() {
        assert_eq!(dedicated_usage(LUID { HighPart: 0x7fff_ffff, LowPart: 1 }), None);
    }
}
