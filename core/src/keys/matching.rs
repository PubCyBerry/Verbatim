//! 적은 낱말에 맞는 이모지.

use crate::refine::words::is_josas;

/// 낱말 뒤에 제안하는 이모지. `-`로 끝나는 것은 그렇게 시작하는 말을 모두 가리키고, 나머지는 명사라 조사나 "~이다", "~하다"가 붙어도 된다.
///
/// 맞지 않는 이모지가 나오는 것이 나오지 않는 것보다 나쁘므로 뜻이 둘인 말은 넣지 않는다. "배", "눈", "사과", "판다"
#[rustfmt::skip]
const WORDS: &[(&str, &str)] = &[
    ("❤️", "사랑 애정 love"),
    ("🙏", "고마워- 고맙- 고마운- 감사 부탁 기도 제발 땡큐 thanks thank"),
    ("🎉", "축하 합격 성공 당첨 파티 축제 congrats congratulations party"),
    ("🎂", "생일 생일날 생신 birthday"),
    ("🎁", "선물 크리스마스 gift christmas"),
    ("🎊", "새해 연말"),
    ("😂", "ㅋㅋ- 웃겨- 웃기- 웃긴- 빵터- lol haha"),
    ("😭", "ㅠㅠ- ㅜㅜ-"),
    ("😢", "슬퍼- 슬프- 슬픈- 속상 서운 눈물 sad"),
    ("😔", "우울 외로워- 외롭- 외로운-"),
    ("😞", "실망"),
    ("😩", "피곤 힘들- 힘든- 지쳤- 지친- tired"),
    ("😴", "졸려- 졸리- 졸린- 낮잠 sleepy"),
    ("😡", "화나- 화났- 짜증 열받- angry"),
    ("😱", "무서워- 무섭- 무서운- 소름 scary"),
    ("😮", "놀랐- 깜짝 우와 와우 wow"),
    ("🤔", "고민 글쎄-"),
    ("😅", "민망 머쓱-"),
    ("😳", "부끄러- 부끄럽- 창피"),
    ("🙇", "죄송 미안 송구 sorry"),
    ("👋", "안녕 안녕히- 반가워- 반갑- hello hi bye"),
    ("👍", "최고 대박 굿 훌륭 good great nice"),
    ("👏", "잘했- 수고 고생 칭찬 박수"),
    ("👌", "오케이 오키 ok okay"),
    ("💪", "화이팅 파이팅 힘내- 응원 운동 헬스 헬스장 workout gym"),
    ("🥰", "행복 happy"),
    ("😍", "예뻐- 예쁘- 예쁜- 귀여워- 귀엽- 귀여운- 멋져- 멋있- cute pretty beautiful"),
    ("😋", "맛있- 맛나- 냠냠 yummy delicious"),
    ("😆", "신나- 신난- 신났- 재밌- 재미있- fun"),
    ("🤩", "기대돼- 기대된- 기대되-"),
    ("😌", "다행 힐링"),
    ("🤗", "보고싶- 포옹 hug"),
    ("😘", "뽀뽀"),
    ("💘", "설레- 설렘 첫사랑"),
    ("💕", "데이트 결혼 결혼식 여자친구 남자친구 여친 남친 애인 wedding"),
    ("👶", "아기 출산 baby"),
    ("👨‍👩‍👧‍👦", "가족 family"),
    ("🤫", "비밀 secret"),
    ("💰", "돈 월급 용돈 보너스 저금 money salary"),
    ("💳", "신용카드 체크카드 카드값"),
    ("☕", "커피 카페 아메리카노 라떼 카페라떼 coffee cafe latte"),
    ("🍵", "녹차 홍차 tea"),
    ("🧋", "버블티 밀크티"),
    ("🥤", "콜라 주스 음료수"),
    ("🍺", "맥주 치맥 beer"),
    ("🍻", "술 술자리 회식 건배 cheers"),
    ("🍷", "와인 wine"),
    ("🍗", "치킨 닭강정 chicken"),
    ("🍕", "피자 pizza"),
    ("🍔", "햄버거 burger"),
    ("🍜", "라면 라멘 쌀국수 국수 칼국수 냉면 짬뽕 ramen noodles"),
    ("🍝", "파스타 스파게티 pasta"),
    ("🍣", "초밥 스시 sushi"),
    ("🍖", "고기 삼겹살 갈비 고깃집"),
    ("🍛", "카레 curry"),
    ("🍲", "찌개 김치찌개 된장찌개 부대찌개 샤브샤브"),
    ("🥟", "만두 딤섬"),
    ("🍱", "도시락"),
    ("🍚", "밥 쌀밥 집밥 비빔밥 볶음밥 배고파- 배고프- 배고픈- hungry"),
    ("🍙", "김밥 삼각김밥 주먹밥"),
    ("🍞", "빵 식빵 빵집 bread bakery"),
    ("🍰", "케이크 디저트 cake dessert"),
    ("🍦", "아이스크림"),
    ("🍫", "초콜릿 초콜렛 chocolate"),
    ("🍪", "쿠키 cookie cookies"),
    ("🍓", "딸기 strawberry"),
    ("🍊", "귤 오렌지"),
    ("🍉", "수박 watermelon"),
    ("🍇", "포도"),
    ("🍑", "복숭아"),
    ("🍌", "바나나 banana"),
    ("🍎", "apple"),
    ("🍅", "토마토"),
    ("🍋", "레몬"),
    ("🥑", "아보카도"),
    ("🌽", "옥수수"),
    ("🥚", "계란 달걀"),
    ("🍳", "요리 cooking breakfast"),
    ("🥗", "샐러드 다이어트 salad diet"),
    ("🧀", "치즈 cheese"),
    ("✈️", "여행 비행기 공항 출국 휴가 travel trip flight airport vacation"),
    ("🏖️", "해수욕장 바닷가 beach"),
    ("🌊", "바다 sea ocean"),
    ("⛺", "캠핑 캠핑장 camping"),
    ("🏔️", "등산 hiking"),
    ("🎣", "낚시 fishing"),
    ("⛷️", "스키 스키장 skiing"),
    ("🏊", "수영 수영장 swimming"),
    ("🚲", "자전거 bike bicycle"),
    ("🏃", "달리기 러닝 조깅 마라톤 running jogging"),
    ("🚶", "산책"),
    ("⚽", "축구 soccer football"),
    ("🏀", "농구 basketball"),
    ("⚾", "야구 야구장 baseball"),
    ("🎾", "테니스 tennis"),
    ("🏸", "배드민턴 badminton"),
    ("🏓", "탁구"),
    ("⛳", "골프 golf"),
    ("🎮", "게임 피시방 game games"),
    ("🎬", "영화 영화관 movie movies"),
    ("📺", "드라마 넷플릭스 netflix"),
    ("🎵", "노래 음악 song music"),
    ("🎤", "노래방 콘서트 karaoke concert"),
    ("🎹", "피아노 piano"),
    ("🎨", "그림 미술 미술관"),
    ("📷", "사진 카메라 photo photos camera"),
    ("📚", "책 공부 독서 도서관 book books study library"),
    ("✏️", "숙제 과제 homework"),
    ("🏆", "우승 champion"),
    ("🥇", "금메달"),
    ("🏠", "집 집들이 home house"),
    ("🏢", "회사 사무실 출근 office"),
    ("🏫", "학교 등교 개학 school"),
    ("🏥", "병원"),
    ("🏦", "은행 bank"),
    ("🏪", "편의점"),
    ("⛪", "교회 성당 church"),
    ("🚗", "운전 드라이브 자동차 car"),
    ("🚕", "택시 taxi"),
    ("🚌", "버스 bus"),
    ("🚇", "지하철 전철 subway"),
    ("🚆", "기차 train"),
    ("⛽", "주유소"),
    ("📱", "휴대폰 핸드폰 스마트폰 phone"),
    ("💻", "노트북 컴퓨터 laptop computer"),
    ("✉️", "메일 이메일 편지 email"),
    ("📦", "택배 배송 package delivery"),
    ("📅", "약속 스케줄 schedule calendar"),
    ("⏰", "알람 늦잠 alarm"),
    ("🔋", "배터리 충전 충전기 battery"),
    ("🔑", "열쇠"),
    ("💡", "아이디어 idea"),
    ("🛒", "쇼핑 장보기 마트 shopping"),
    ("💊", "감기약 진통제 영양제 비타민"),
    ("😷", "마스크 미세먼지"),
    ("🤒", "몸살 독감"),
    ("🤧", "재채기 콧물 비염"),
    ("☀️", "햇살 햇빛 sunny"),
    ("🥵", "더워- 덥다- 덥네- 더운- 폭염"),
    ("🥶", "추워- 춥다- 춥네- 추운- 한파"),
    ("🌧️", "비 장마 소나기 rain rainy"),
    ("⛈️", "천둥 번개 태풍 storm"),
    ("❄️", "함박눈 폭설 snow"),
    ("🌈", "무지개 rainbow"),
    ("🌙", "잘자- 굿나잇 꿀잠 보름달 goodnight"),
    ("🌸", "꽃 벚꽃 꽃구경"),
    ("🌷", "튤립"),
    ("🌹", "장미 rose"),
    ("🌻", "해바라기"),
    ("🍁", "단풍"),
    ("🍀", "행운 luck lucky"),
    ("🐶", "강아지 멍멍이 댕댕이 puppy dog"),
    ("🐱", "고양이 냥이 cat kitten"),
    ("🐰", "토끼 rabbit"),
    ("🐼", "panda"),
    ("🐷", "돼지"),
    ("🐯", "호랑이 tiger"),
    ("🐧", "펭귄 penguin"),
    ("👻", "귀신 유령 핼러윈 halloween ghost"),
    ("🤖", "로봇 챗봇 인공지능 robot"),
    ("🚀", "로켓 rocket"),
    ("✅", "완료 done"),
    ("⚠️", "주의"),
    ("🇰🇷", "한국 대한민국 korea"),
    ("🇺🇸", "미국"),
    ("🇯🇵", "일본 japan"),
    ("🇨🇳", "중국 china"),
];

/// 이 말이 앞의 글에 있으면 이모지를 제안하지 않는다. 죽음과 사고, 병, 이별을 알리는 글이다.
#[rustfmt::skip]
const GRAVE: [&str; 55] = [
    "장례", "돌아가셨", "돌아가신", "돌아가시", "사망", "부고", "조문", "빈소", "발인", "삼가", "명복", "유가족",
    "별세", "임종", "죽", "자살", "유산", "추모", "하늘나라", "무지개다리", "투병", "항암", "중환자", "응급실",
    "입원", "수술", "진단", "말기", "암이", "암으로", "우울증", "사고", "화재", "참사", "실종", "이별",
    "헤어지", "헤어졌", "헤어져", "이혼", "파혼", "해고", "funeral", "died", "death", "suicide", "killed", "accident",
    "cancer", "condolences", "세상을 떠", "세상을 등", "passed away", "passed on", "your loss",
];

/// 명사를 일이나 문장으로 만드는 말의 첫 글자. "축하드려요", "생일이에요"
const MAKERS: [&str; 21] = [
    "하", "해", "했", "합", "한", "할", "드", "되", "돼", "됐", "이", "예", "였", "입", "인", "네", "라", "야", "다",
    "고", "죠",
];

/// 낱말 `word`의 뒤에 제안할 이모지. `before`는 그 앞에 적은 글이다. 글쇠를 누를 때마다 부르므로 할당하지 않는다.
pub fn matching(before: &str, word: &str) -> Option<&'static str> {
    // "별로"와 "책임"을 "별"과 "책"으로 보지 않는다.
    const AFTER_ONE: [&str; 10] = ["", "이", "가", "은", "는", "을", "를", "에", "에서", "이랑"];
    let fits = |known: &str| match known.strip_suffix('-') {
        Some(start) => word.starts_with(start),
        None if known.is_ascii() => word.eq_ignore_ascii_case(known),
        None => word.strip_prefix(known).is_some_and(|rest| match known.chars().nth(1) {
            None => AFTER_ONE.contains(&rest),
            Some(_) => rest.is_empty() || is_josas(rest) || MAKERS.iter().any(|maker| rest.starts_with(maker)),
        }),
    };
    let (emoji, _) = WORDS.iter().find(|(_, words)| words.split(' ').any(fits))?;
    let has = |text: &str, grave: &str| {
        text.as_bytes().windows(grave.len()).any(|part| part.eq_ignore_ascii_case(grave.as_bytes()))
    };
    (!GRAVE.iter().any(|grave| has(before, grave) || has(word, grave))).then_some(emoji)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::emoji;

    #[test]
    fn a_word_is_followed_by_the_emoji_that_means_it() {
        let listed = |emoji| emoji::GROUPS.iter().any(|group| group.list.contains(emoji));
        assert!(WORDS.iter().all(|(emoji, _)| listed(emoji)));
        let mut words: Vec<_> = WORDS.iter().flat_map(|(_, words)| words.split(' ')).collect();
        let count = words.len();
        words.sort();
        words.dedup();
        assert_eq!(words.len(), count);
        for (word, emoji) in [
            ("생일", "🎂"),
            ("생일이에요", "🎂"),
            ("생일에", "🎂"),
            ("사랑해", "❤️"),
            ("사랑합니다", "❤️"),
            ("축하드려요", "🎉"),
            ("축하해요", "🎉"),
            ("고마워요", "🙏"),
            ("맛있겠다", "😋"),
            ("커피는", "☕"),
            ("꽃이", "🌸"),
            ("Happy", "🥰"),
        ] {
            assert_eq!(matching("", word), Some(emoji), "{word}");
        }
        for word in [
            "별로",
            "책임",
            "집중",
            "돈까스",
            "비용",
            "술래",
            "빵점",
            "밥상",
            "생이",
            "사과",
            "사고",
            "배",
            "눈",
            "happen",
            "",
        ] {
            assert_eq!(matching("", word), None, "{word}");
        }
    }

    #[test]
    fn grave_news_is_followed_by_no_emoji() {
        for (before, word) in [
            ("할머니가 돌아가셨어 ", "고마워"),
            ("삼가 고인의 ", "행복"),
            ("교통사고 나서 ", "병원"),
            ("내일 ", "장례식"),
            ("He died on his ", "birthday"),
            ("할머니가 세상을 떠나셔서 ", "안녕"),
            ("강아지가 무지개다리를 건넜어. ", "사랑해"),
            ("아빠가 투병 중이라 ", "병원"),
            ("걔랑 헤어졌어 이제 ", "행복"),
            ("sorry for your loss, ", "family"),
        ] {
            assert_eq!(matching(before, word), None, "{before}{word}");
        }
    }
}
