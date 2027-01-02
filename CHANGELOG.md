# Changelog

## [0.26.0](https://github.com/PubCyBerry/Verbatim/compare/v0.25.0...v0.26.0) (2027-01-02)


### Features

* **keyboard:** 기록에 있는 말의 차례로 다음 단어를 추천 ([3d4af10](https://github.com/PubCyBerry/Verbatim/commit/3d4af10c7cd97c6adfd3d73242d8eaab6b8627e4)), refs [#1119](https://github.com/PubCyBerry/Verbatim/issues/1119)
* **keyboard:** 단어 추천에 다음 단어와 이모지를 함께 보이고, 고르면 한 칸 띄움 ([0fc78ea](https://github.com/PubCyBerry/Verbatim/commit/0fc78eaa0ece74f802c45daad73685ff608eb7d1)), refs [#1119](https://github.com/PubCyBerry/Verbatim/issues/1119)
* **keyboard:** 쉼표 키를 길게 누르면 느낌표를 적음 ([0dece6a](https://github.com/PubCyBerry/Verbatim/commit/0dece6a1e714ae2defcc3627910321f257fbf08a)), refs [#1125](https://github.com/PubCyBerry/Verbatim/issues/1125)


### Bug Fixes

* **core:** "도와주어서"도 줄이고 문법의 "주어"가 바뀌는 길을 막음 ([947cad3](https://github.com/PubCyBerry/Verbatim/commit/947cad3c50dc4f3c2f7b45c070d40ebc49acb6a2)), refs [#1124](https://github.com/PubCyBerry/Verbatim/issues/1124)
* **core:** 음성 모델이 "해 주어"로 풀어 적은 말을 말한 대로 "해 줘"로 적음 ([e88cf4a](https://github.com/PubCyBerry/Verbatim/commit/e88cf4ab8761392b64bdfb6ca90dbaa84d0aeec5)), refs [#1124](https://github.com/PubCyBerry/Verbatim/issues/1124)
* **keyboard:** 글을 늦게 반영하는 앱에서 말과 친 글자가 섞이지 않게 하기 ([456b7c4](https://github.com/PubCyBerry/Verbatim/commit/456b7c40a31079251111b4085674c763d92b044b)), refs [#1121](https://github.com/PubCyBerry/Verbatim/issues/1121)
* **keyboard:** 글의 가운데에서 고른 추천이 뒤의 글과 맞게 띄우고, 고친 낱말은 다시 추천 ([7228010](https://github.com/PubCyBerry/Verbatim/commit/7228010cdf33eb70a56f1e31f42c3a09f0f40e14)), refs [#1119](https://github.com/PubCyBerry/Verbatim/issues/1119)
* **keyboard:** 글의 가운데에서 추천을 골라도 커서를 옮기지 않고, 낱말의 가운데에서는 다음 단어를 내지 않음 ([ac26f3f](https://github.com/PubCyBerry/Verbatim/commit/ac26f3fc1bcaf6b4894f18454406b66bb69998a5)), refs [#1119](https://github.com/PubCyBerry/Verbatim/issues/1119)
* **keyboard:** 늦게 반영하는 앱과 사용자가 고른 글을 버려진 글로 보지 않기 ([d2da724](https://github.com/PubCyBerry/Verbatim/commit/d2da72434867d1a6f7edf4f4e85cd5235152b96a)), refs [#898](https://github.com/PubCyBerry/Verbatim/issues/898)
* **keyboard:** 답하지 않는 앱에서 말하며 친 낱자가 두 번 적히지 않게 하기 ([946b0fd](https://github.com/PubCyBerry/Verbatim/commit/946b0fd163aace0a567082e6b310fe16603710d8)), refs [#1121](https://github.com/PubCyBerry/Verbatim/issues/1121)
* **keyboard:** 복사한 것이 있어도 위쪽 줄이 끊기지 않고 함께 미끄러지게 함 ([4e8b83c](https://github.com/PubCyBerry/Verbatim/commit/4e8b83ce555947e1dc2d13364c454b9e2a64d766)), refs [#1118](https://github.com/PubCyBerry/Verbatim/issues/1118)
* **keyboard:** 비밀번호나 번호를 말한 자리에서는 다음 단어를 내지 않고 배우지 않음 ([7a9140f](https://github.com/PubCyBerry/Verbatim/commit/7a9140f4c9ef3a9d1bf6a44bd9840c20935bd4a4)), refs [#1119](https://github.com/PubCyBerry/Verbatim/issues/1119)
* **keyboard:** 옆에 버튼이 생기거나 없어져도 붙여넣기가 미끄러지게 함 ([ff9030f](https://github.com/PubCyBerry/Verbatim/commit/ff9030fc631b270c1bee97d588c468370e283b20)), refs [#1118](https://github.com/PubCyBerry/Verbatim/issues/1118)
* **keyboard:** 읽을 수 없는 다른 칸에 앞의 말을 이어 적지 않음 ([51fa165](https://github.com/PubCyBerry/Verbatim/commit/51fa1651025ac66551f733d06d22f0403c2dac4e)), refs [#898](https://github.com/PubCyBerry/Verbatim/issues/898)
* **keyboard:** 잠긴 동안과 번호 뒤에서는 말한 것을 추천하지 않고, 붙여넣기 버튼의 자리를 둠 ([cefb84c](https://github.com/PubCyBerry/Verbatim/commit/cefb84c45bb65f75564a2a1e90bdef213035b16a)), refs [#1119](https://github.com/PubCyBerry/Verbatim/issues/1119)
* **keyboard:** 칸이 든 사전의 단어를 추천에서 고르면 자판이 다시 만들어지던 문제 수정 ([4f0c015](https://github.com/PubCyBerry/Verbatim/commit/4f0c015f4dfc97afd7cd3c51e13d1353bfb38885)), refs [#1119](https://github.com/PubCyBerry/Verbatim/issues/1119)
* **refine:** 말한 뒤 이어 친 글자를 고친 단어로 배우지 않게 함 ([b218c23](https://github.com/PubCyBerry/Verbatim/commit/b218c23762436c427f20b74c1a90bb8849b2a7d2)), refs [#1112](https://github.com/PubCyBerry/Verbatim/issues/1112)


### Performance Improvements

* **keyboard:** 곧 오는 답을 그 자리에서 기다리기 ([1302e50](https://github.com/PubCyBerry/Verbatim/commit/1302e5088da40cdcf6064b5aae50f0886597663e))
* **keyboard:** 글쇠 하나에 입력란을 한 번만 읽기 ([7949c5b](https://github.com/PubCyBerry/Verbatim/commit/7949c5b693c02a734576f4c7e9845b8526ce0d4a))
* **keyboard:** 읽은 답과 말한 글이 그리는 차례를 기다리지 않게 하기 ([527a012](https://github.com/PubCyBerry/Verbatim/commit/527a01272191ed79147e7cd9974820f0a312af47))


### Documentation

* 업데이트를 설치하지 않는 경우에 화자 나누기와 모델 비교 추가 ([c79c11c](https://github.com/PubCyBerry/Verbatim/commit/c79c11ce4f30cb9bff766fdb9239f6b6f2850c4c)), refs [#1098](https://github.com/PubCyBerry/Verbatim/issues/1098)

## [0.25.0](https://github.com/PubCyBerry/Verbatim/compare/v0.24.0...v0.25.0) (2027-01-02)


### Features

* **app:** 글꼴 Pretendard를 앱에 담아 앱과 키보드의 글에 사용 ([d657d49](https://github.com/PubCyBerry/Verbatim/commit/d657d49c5fb5cd782f91055aa4c55a2986fa132d)), refs [#1099](https://github.com/PubCyBerry/Verbatim/issues/1099)
* **app:** 넓은 화면에서 설정을 목록과 나란히 놓고 태블릿의 세로에도 적용 ([388998c](https://github.com/PubCyBerry/Verbatim/commit/388998c6ee54164b9b1c7634e12c717e25f63e5e)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **app:** 넓은 화면에서 홈과 사전을 두 열로 배치 ([5887da5](https://github.com/PubCyBerry/Verbatim/commit/5887da547fd4b5d920174570ccbbe8fda971c791)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **app:** 앱 정보에서 새 버전 확인과 설치, 자동 업데이트 ([4214182](https://github.com/PubCyBerry/Verbatim/commit/4214182b0b0137e4bec3544a116e8f0c88e4af2f)), refs [#1098](https://github.com/PubCyBerry/Verbatim/issues/1098)
* **app:** 여러 명이 말한 기록의 화면을 제목, 사람, 버튼의 세 층으로 정리 ([b2874c6](https://github.com/PubCyBerry/Verbatim/commit/b2874c6e4fa29fba94208a95b3ab0c0621a6981d)), refs [#1094](https://github.com/PubCyBerry/Verbatim/issues/1094)
* **win:** Windows 앱, 미리 보기, 시험도 앱에 담은 글꼴 사용 ([c009622](https://github.com/PubCyBerry/Verbatim/commit/c009622669efe2937603dff7f7ef9796174db6b4)), refs [#1099](https://github.com/PubCyBerry/Verbatim/issues/1099)


### Bug Fixes

* **app:** 기록이 스스로 닫힌 뒤에도 목록의 옆에 다음 기록을 표시 ([ca8ec3c](https://github.com/PubCyBerry/Verbatim/commit/ca8ec3cdbfd232439d159a677ba522978a58954d)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **app:** 기록이 없는 홈을 한 열의 폭으로 유지 ([24e25e4](https://github.com/PubCyBerry/Verbatim/commit/24e25e4f7b9280cec9730fad4479c373d91f1e57)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **app:** 나란한 두 쪽의 제목과 직접 입력 줄의 그림을 맞추고 정렬을 재는 시험 추가 ([49fa400](https://github.com/PubCyBerry/Verbatim/commit/49fa400121c8608fe20a51896cdb6e59d2e6b1ea)), refs [#1099](https://github.com/PubCyBerry/Verbatim/issues/1099)
* **app:** 나란한 화면에서 화면 낭독기와 Page Down이 읽는 쪽을 밀게 함 ([55ff2aa](https://github.com/PubCyBerry/Verbatim/commit/55ff2aaa38f20b169e2cab61b3d75e11549fc326)), refs [#1106](https://github.com/PubCyBerry/Verbatim/issues/1106)
* **app:** 담은 글꼴을 읽지 못하면 시스템의 글꼴 사용 ([5ae4a38](https://github.com/PubCyBerry/Verbatim/commit/5ae4a38ae436d96003aa75b9ba5ffb686e594a9a)), refs [#1099](https://github.com/PubCyBerry/Verbatim/issues/1099)
* **app:** 사전에서 찾는 동안 남아 있는 단어가 깜박이지 않게 함 ([0e07527](https://github.com/PubCyBerry/Verbatim/commit/0e07527d58aeca59de528c040ae379f5aafb055f)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **app:** 사전의 단어가 옆 열로 사라졌다 나타나지 않고 미끄러지게 함 ([ddf924e](https://github.com/PubCyBerry/Verbatim/commit/ddf924e9f887b64c93de5a36173940c5865f7bec)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **app:** 설치를 미룰 때의 안내를 모든 경우에 맞춤 ([795c235](https://github.com/PubCyBerry/Verbatim/commit/795c2350c936dcdc2ad34a52d248592a9bd3e478)), refs [#1098](https://github.com/PubCyBerry/Verbatim/issues/1098)
* **app:** 작은 글의 글자 사이를 글꼴이 정한 대로 두고 글자의 가운데를 상수로 통일 ([088c0c3](https://github.com/PubCyBerry/Verbatim/commit/088c0c34a15a5187dbd7af6697a116a388829410)), refs [#1099](https://github.com/PubCyBerry/Verbatim/issues/1099)
* **app:** 홈의 큰 숫자가 칠해지는 자리를 아래 글의 왼쪽 끝에 맞춤 ([6b98486](https://github.com/PubCyBerry/Verbatim/commit/6b9848652ec6453e27ef95efb784542e32582709)), refs [#1099](https://github.com/PubCyBerry/Verbatim/issues/1099)
* **keyboard:** 나눈 자판에서 마이크 버튼을 늘 바깥쪽 끝에 유지 ([4d5794a](https://github.com/PubCyBerry/Verbatim/commit/4d5794adc909a119033ac229d79eb4e553e668ba)), refs [#1090](https://github.com/PubCyBerry/Verbatim/issues/1090)
* **keyboard:** 옮긴 마이크 버튼이 곧 눌리고 완료가 그 자리에 있게 함 ([fdb68f5](https://github.com/PubCyBerry/Verbatim/commit/fdb68f552e54ce3c8e68361c5ffe38ca2572db4d)), refs [#1090](https://github.com/PubCyBerry/Verbatim/issues/1090)
* **keyboard:** 위쪽 줄의 버튼이 옅어지지 않고 모서리로 드나들게 함 ([30d3383](https://github.com/PubCyBerry/Verbatim/commit/30d3383d2629724ea47afe1159c5d7caf1bc79c4)), refs [#1090](https://github.com/PubCyBerry/Verbatim/issues/1090)
* **keyboard:** 작은 글자를 새 글꼴에서 가장 높은 글자에 맞춰 키의 위 끝에서 띄움 ([1a22a4c](https://github.com/PubCyBerry/Verbatim/commit/1a22a4cd5668c87d99245f162706a03810da66e6)), refs [#1099](https://github.com/PubCyBerry/Verbatim/issues/1099)
* **refine:** "혹시"로 물은 말의 물음표를 남기고, 확인의 셈을 한 번으로 줄임 ([02bc084](https://github.com/PubCyBerry/Verbatim/commit/02bc08474248c871886891c9a3e064d4c0e8a55b)), refs [#432](https://github.com/PubCyBerry/Verbatim/issues/432)
* **refine:** 물음표가 다른 문장으로 옮겨진 답을 버리고, 뗀 자리의 부호와 긴 수의 넘침을 고침 ([af34602](https://github.com/PubCyBerry/Verbatim/commit/af346024ac597f6a0584c3eae9ec6245e7c6ffd1)), refs [#432](https://github.com/PubCyBerry/Verbatim/issues/432)
* 두 번 두드린 곳으로 옮겨지는 마이크 버튼 ([694194d](https://github.com/PubCyBerry/Verbatim/commit/694194ddc330e95eefcf7a93b44adc262c5beb3d)), refs [#1090](https://github.com/PubCyBerry/Verbatim/issues/1090)

## [0.24.0](https://github.com/PubCyBerry/Verbatim/compare/v0.23.0...v0.24.0) (2027-01-02)


### Features

* **app:** 고른 탭을 막대의 끝과 나란하게 하고 마이크 버튼을 가장 크게 ([fd50124](https://github.com/PubCyBerry/Verbatim/commit/fd50124b9096252ce370498f38edd81e4bf4906e)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **app:** 넓은 화면에서 기록을 열면 가장 새로운 기록을 목록 옆에 표시 ([635e674](https://github.com/PubCyBerry/Verbatim/commit/635e6747c58b2baecff21bb34b26149fbac09a17)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **app:** 이름을 붙인 사람의 목소리를 배워 다음 녹음에서 이름으로 적기 ([fd8d55b](https://github.com/PubCyBerry/Verbatim/commit/fd8d55bc50eec03440544f77592698efc0b8fcfc)), refs [#1062](https://github.com/PubCyBerry/Verbatim/issues/1062)


### Bug Fixes

* **app:** 화면 낭독기로 만진 기록도 좁은 화면에서 유지 ([d7ae818](https://github.com/PubCyBerry/Verbatim/commit/d7ae8185db4d52d2156fb6a352120ad446fd195a)), refs [#1075](https://github.com/PubCyBerry/Verbatim/issues/1075)
* **asr:** 음성 키보드에 대고 속삭인 말이 통째로 빠지던 문제 수정 ([bc7dd9d](https://github.com/PubCyBerry/Verbatim/commit/bc7dd9debc6c8e7c0a1b6adcd65926be02692332)), refs [#685](https://github.com/PubCyBerry/Verbatim/issues/685)

## [0.23.0](https://github.com/PubCyBerry/Verbatim/compare/v0.22.0...v0.23.0) (2027-01-02)


### Features

* **keyboard:** 태블릿 자판의 글자와 그림을 키우고 굵기와 여백을 맞춤 ([1f50d19](https://github.com/PubCyBerry/Verbatim/commit/1f50d19e2d457cc93b2deb74981c7e1a9248160e)), refs [#1063](https://github.com/PubCyBerry/Verbatim/issues/1063) [#1070](https://github.com/PubCyBerry/Verbatim/issues/1070)
* **nn:** 목소리를 견줄 수 있는 벡터로 바꾸는 CAM++ 실행 ([4a9fc37](https://github.com/PubCyBerry/Verbatim/commit/4a9fc37d58ea4871c1ed593dc9f9538e51c7d151)), refs [#1062](https://github.com/PubCyBerry/Verbatim/issues/1062)


### Bug Fixes

* **keyboard:** 버튼 세 개 방식에서 음성 키보드를 열면 흐려지던 내비게이션 버튼 ([287c2b4](https://github.com/PubCyBerry/Verbatim/commit/287c2b4222b507feb376b7b2bd276b9774456963)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)
* **refine:** 둘째 문장의 앞쪽에서 "I mean"으로 고쳐 말하면 앱이 종료되던 문제 수정 ([2439bd9](https://github.com/PubCyBerry/Verbatim/commit/2439bd91c34484b70d4466160e0a2980ca612b63)), refs [#1082](https://github.com/PubCyBerry/Verbatim/issues/1082)

## [0.22.0](https://github.com/PubCyBerry/Verbatim/compare/v0.21.1...v0.22.0) (2027-01-02)


### Features

* **nn:** 언어 모델의 답에 적을 수 있는 것을 정하는 규칙 ([ff840e2](https://github.com/PubCyBerry/Verbatim/commit/ff840e2c4aead7bf380ef6f7344a407fcb374983)), refs [#902](https://github.com/PubCyBerry/Verbatim/issues/902)
* **tools:** GPU 확인 프로그램에서 받아쓴 글의 정리를 CPU와 비교 ([f5d735e](https://github.com/PubCyBerry/Verbatim/commit/f5d735ef99209046befb07314a5dee0a47383c16)), refs [#902](https://github.com/PubCyBerry/Verbatim/issues/902)


### Bug Fixes

* **app:** Android 13에서 키보드를 바꾼 뒤 앱의 뒤로 가기가 듣지 않던 문제 수정 ([10a979d](https://github.com/PubCyBerry/Verbatim/commit/10a979d3792f8f3b9f7b8bf71bde4eba5cddaab2)), refs [#1067](https://github.com/PubCyBerry/Verbatim/issues/1067)
* **core:** 믿을 수 없는 물음표만 떼고 나머지 정리는 넣기 ([bf406fa](https://github.com/PubCyBerry/Verbatim/commit/bf406fab7a8bdf9c5ba369f4937f401f158d22ee)), refs [#432](https://github.com/PubCyBerry/Verbatim/issues/432)
* **engine:** GPU의 확인에서 언어 모델이 말하지 않은 낱말도 답할 수 있게 함 ([1e86973](https://github.com/PubCyBerry/Verbatim/commit/1e869734c0385c2833f478111c6d6371d6c9ed1f)), refs [#902](https://github.com/PubCyBerry/Verbatim/issues/902)
* **keyboard:** 복사한 뒤 바로 글자를 치면 붙여넣기 버튼이 제안의 글과 겹치지 않게 함 ([cfc3c5a](https://github.com/PubCyBerry/Verbatim/commit/cfc3c5a887a1f5df7a746620343ef49fbc94a3b3)), refs [#1069](https://github.com/PubCyBerry/Verbatim/issues/1069)
* **keyboard:** 자판의 위쪽 줄에서 그림과 글이 겹치거나 한 프레임에 바뀌지 않게 함 ([ab10509](https://github.com/PubCyBerry/Verbatim/commit/ab105099cc903ebfc856d8880220e1d640887fbc)), refs [#1052](https://github.com/PubCyBerry/Verbatim/issues/1052)


### Performance Improvements

* **asr:** 언어가 자동일 때 처음 3초만 듣고 언어 정하기 ([cf40ace](https://github.com/PubCyBerry/Verbatim/commit/cf40aceb9fa0bd63a6bb5c65cf21a0cf59232162)), refs [#625](https://github.com/PubCyBerry/Verbatim/issues/625)

## [0.21.1](https://github.com/PubCyBerry/Verbatim/compare/v0.21.0...v0.21.1) (2027-01-01)


### Bug Fixes

* **keyboard:** Android 13 휴대폰에서 내비게이션 막대에 가려지던 자판의 맨 아랫줄 ([5bf0b64](https://github.com/PubCyBerry/Verbatim/commit/5bf0b64caa49f429e133357f86b7572d24233e14)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)
* **keyboard:** 고리의 둘레에 나오는 알림과 알약이 입력란을 덮지 않는 자리 ([b23c928](https://github.com/PubCyBerry/Verbatim/commit/b23c928bddb947a12a7893398d08abedab00afcf)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)
* **keyboard:** 다시 받아쓴 뒤 화면을 돌리고 실행취소하면 말한 글이 모두 지워지던 문제 수정 ([49391f8](https://github.com/PubCyBerry/Verbatim/commit/49391f801199114d0e035f4f1e6b4c0c734ab070)), refs [#1050](https://github.com/PubCyBerry/Verbatim/issues/1050)

## [0.21.0](https://github.com/PubCyBerry/Verbatim/compare/v0.20.0...v0.21.0) (2027-01-01)


### Features

* **keyboard:** 한국어에 없는 말로 잘못 적힌 낱말은 한 번만 고쳐도 배우기 ([122320b](https://github.com/PubCyBerry/Verbatim/commit/122320bd2a160cd66033039cea7fcaab0ea82763)), refs [#695](https://github.com/PubCyBerry/Verbatim/issues/695)


### Bug Fixes

* **keyboard:** 몇몇 화면의 폭에서 키보드가 멈추던 것과, 알약에 겹치던 글 ([8adaa11](https://github.com/PubCyBerry/Verbatim/commit/8adaa11d3fbe24a24b0ae395a47103a12934858f)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)
* **keyboard:** 접는 기기를 펼친 뒤에도 화면의 맨 위까지 옮겨지는 고리 ([2a1c748](https://github.com/PubCyBerry/Verbatim/commit/2a1c748b355247adc7f912bbe524cacb9966a3d0)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)
* **screen:** 쓰는 도중에 접고 펴거나 돌려도 보던 곳과 새로 말한 글을 화면에 유지 ([1a7975b](https://github.com/PubCyBerry/Verbatim/commit/1a7975b1f0384b2094548272b0f022727bcc2000)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)


### Performance Improvements

* **asr:** 언어가 자동일 때 지금 말한 구간의 글을 한 번만 쓰기 ([9a4387c](https://github.com/PubCyBerry/Verbatim/commit/9a4387cd25c1cd0589b0b20054550b76739942d3)), refs [#625](https://github.com/PubCyBerry/Verbatim/issues/625)

## [0.20.0](https://github.com/PubCyBerry/Verbatim/compare/v0.19.0...v0.20.0) (2027-01-01)


### Features

* **keyboard:** 태블릿에서 더 크고 누르기 쉬운 자판과 Ctrl, Del 키 ([491e3ee](https://github.com/PubCyBerry/Verbatim/commit/491e3eedb70ea538861e0d4951f63c317aa12a2c)), refs [#1021](https://github.com/PubCyBerry/Verbatim/issues/1021)
* **screen:** 작은 버튼의 둘레까지 48 dp로 눌리는 앱의 화면 ([5ea8f5b](https://github.com/PubCyBerry/Verbatim/commit/5ea8f5b6bb754334892c093477443648777267e2)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)


### Bug Fixes

* **keyboard:** 높이 올려 둔 고리가 판을 바꿀 때 순간이동하지 않는 움직임 ([a085aef](https://github.com/PubCyBerry/Verbatim/commit/a085aefc406489848dd56385a46f46135e8e4ffe)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)
* **screen:** 좁거나 낮은 화면에서 넘치고 겹치던 글과 버튼 ([eee953d](https://github.com/PubCyBerry/Verbatim/commit/eee953d658988e262c1162d40c4158fa81408212)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)

## [0.19.0](https://github.com/PubCyBerry/Verbatim/compare/v0.18.1...v0.19.0) (2027-01-01)


### Features

* **app:** 다른 앱에서 쓰는 말로 바꾼 화면의 글 ([cf40008](https://github.com/PubCyBerry/Verbatim/commit/cf4000853d29a13f79566a1f235d07ee60793a4c))
* **npu:** S25에서 짧은 말을 더 빨리 전사하는 Nano의 NPU 파일을 받기 ([64cd966](https://github.com/PubCyBerry/Verbatim/commit/64cd9662557ee659c2e165b087e85c168aa435ed))
* **screen:** 사전을 한 목록으로 보이고, 종류로 고르고 검색하기 ([6b850aa](https://github.com/PubCyBerry/Verbatim/commit/6b850aa1b345e2186d68b87144b27bb59385d582)), refs [#1005](https://github.com/PubCyBerry/Verbatim/issues/1005)
* **screen:** 설정을 쓰는 사람의 차례로 다시 묶고, 언어 모델과 배운 단어를 따로 두기 ([5066e55](https://github.com/PubCyBerry/Verbatim/commit/5066e55b42f363baa599ecb910f0d4814ab0fdae)), refs [#1005](https://github.com/PubCyBerry/Verbatim/issues/1005)


### Bug Fixes

* **keyboard:** 분할 키보드에서도 빈 곳을 두 번 눌러 버튼 옮기기 ([d0cea7d](https://github.com/PubCyBerry/Verbatim/commit/d0cea7d11be5463c50c2cc6977047bebb59945d5)), refs [#1018](https://github.com/PubCyBerry/Verbatim/issues/1018)
* **keyboard:** 어느 화면에서든 고리를 끝까지 옮기고 창이 화면을 넘지 않는 음성 키보드 ([33c5e5c](https://github.com/PubCyBerry/Verbatim/commit/33c5e5ca85af7a5dc59069901bf178b7abf6ec5f)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)
* **keyboard:** 화면을 돌리거나 접어도 비슷한 높이에 있는 고리 ([9cb158e](https://github.com/PubCyBerry/Verbatim/commit/9cb158ea2f8ea425e57484f7e06ed652e074541b)), refs [#1015](https://github.com/PubCyBerry/Verbatim/issues/1015)

## [0.18.1](https://github.com/PubCyBerry/Verbatim/compare/v0.18.0...v0.18.1) (2027-01-01)


### Bug Fixes

* **app:** 새 방식의 뒤로 가기를 쓰지 않는 Android 13에서도 앞 화면으로 돌아가게 함 ([21ca186](https://github.com/PubCyBerry/Verbatim/commit/21ca18676bcd6c3b6baa2ffed6187c358edb9b72))
* **keyboard:** 태블릿에서 키보드를 열면 앱의 화면이 위로 밀려 사라지던 문제 수정 ([52060ca](https://github.com/PubCyBerry/Verbatim/commit/52060ca5a4da2e84c8df92ed092d9bb3659b7cf5))
* **keyboard:** 태블릿에서도 고리를 화면의 맨 위까지 올릴 수 있게 함 ([3ebc476](https://github.com/PubCyBerry/Verbatim/commit/3ebc476b47d86bcffbb920c68e42213eef4f959c))

## [0.18.0](https://github.com/PubCyBerry/Verbatim/compare/v0.17.0...v0.18.0) (2027-01-01)


### Features

* **app:** Windows에서 단축키와 듣는 방법을 고르는 창 추가 ([ef4ed91](https://github.com/PubCyBerry/Verbatim/commit/ef4ed91a0e41c199e2050fb577859b21b669e98b)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)
* **app:** Windows에서 정리한 글을 되돌리는 버튼 추가 ([b518b6c](https://github.com/PubCyBerry/Verbatim/commit/b518b6c032ef6b0ae7653801e18b3653158fce79)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)
* **app:** Windows의 메뉴와 알림을 네 언어로 적기 ([e7bb9da](https://github.com/PubCyBerry/Verbatim/commit/e7bb9da938881c14ca5f2c7c758867ee87e67b88)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **app:** 말을 마친 기록의 화자를 저절로 다시 나누는 기능 ([bf584d6](https://github.com/PubCyBerry/Verbatim/commit/bf584d65b25f86bd4c76c1052e7fdb839fb25f7a))
* **history:** 사전의 단어로 들린 말을 기록에서 점선으로 보이고 바꾸기 ([5940f4e](https://github.com/PubCyBerry/Verbatim/commit/5940f4e540d75436cf41d265749f437e9af09526)), refs [#719](https://github.com/PubCyBerry/Verbatim/issues/719)
* **keyboard:** 녹음을 허용하면 쓰던 앱으로 돌아가 바로 듣기 ([f1a4a4c](https://github.com/PubCyBerry/Verbatim/commit/f1a4a4cfdd85f3d8e5c18f69750689b0cc28a0d1)), refs [#906](https://github.com/PubCyBerry/Verbatim/issues/906)
* **keyboard:** 버튼의 바로 옆을 두 번 두드리면 가운데로 되돌리기 ([c7dc831](https://github.com/PubCyBerry/Verbatim/commit/c7dc831697383405582655044a91244e847a7bde))
* **keyboard:** 위의 줄의 빈 곳을 두 번 두드려 버튼을 그쪽으로 옮기기 ([151c61a](https://github.com/PubCyBerry/Verbatim/commit/151c61a2ab3392bd379d749e692e6aa27443ed64))
* **screen:** 넓은 화면에서 기록의 목록과 글을 나란히 놓음 ([d92f32f](https://github.com/PubCyBerry/Verbatim/commit/d92f32fe8da0ddeddfdc62ca176884430bdc4d61)), refs [#714](https://github.com/PubCyBerry/Verbatim/issues/714)
* **screen:** 넓은 화면에서 막대를 왼쪽에 붙이고 마이크를 파형으로 옮김 ([9a4257e](https://github.com/PubCyBerry/Verbatim/commit/9a4257e9f5076478905c5d1b73dad039e9ef2b6a)), refs [#714](https://github.com/PubCyBerry/Verbatim/issues/714)
* **tools:** 다른 PC의 GPU에서 모델이 맞게 실행되는지 확인하는 프로그램 ([5fb9774](https://github.com/PubCyBerry/Verbatim/commit/5fb9774faf322a998c8205eb55dea2126d0e36af)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **win-screen:** 앱의 창에서 글을 적는 칸 추가 ([030b617](https://github.com/PubCyBerry/Verbatim/commit/030b6179ec63085c35d7d8fab92964ebad55b294)), refs [#713](https://github.com/PubCyBerry/Verbatim/issues/713)


### Bug Fixes

* **app:** Windows의 화면 언어를 따라 처음 언어를 정하기 ([1d986fb](https://github.com/PubCyBerry/Verbatim/commit/1d986fb54c531dac4b9de4123f7507f3e3718a5d)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **app:** 같은 말이 또 나오거나 비슷한 단어가 여럿일 때 제안이 빠지던 문제 수정 ([2645b99](https://github.com/PubCyBerry/Verbatim/commit/2645b99c125d9207d509dfb9eeb683027007c9d3)), refs [#719](https://github.com/PubCyBerry/Verbatim/issues/719)
* **app:** 글을 골라 두고 되돌려도 고른 글을 지우지 않음 ([ae4f07f](https://github.com/PubCyBerry/Verbatim/commit/ae4f07f1859435a721acd8d2b1a2674e4d6bbbe1)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)
* **app:** 단축키를 고르는 창이 화면을 넘지 않고, 어떻게 닫혀도 단축키가 돌아오게 함 ([0f7dedc](https://github.com/PubCyBerry/Verbatim/commit/0f7dedc5f2b64b6c0b6da7fd7957d18d016dca28)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)
* **app:** 음성 키보드에서 앱을 연 사람에게 안내를 띄우지 않기 ([faa78ca](https://github.com/PubCyBerry/Verbatim/commit/faa78cad4450bbb91ed47254df22ea951d3f602c)), refs [#674](https://github.com/PubCyBerry/Verbatim/issues/674)
* **app:** 이어서 말한 기록의 메뉴에 눌러도 아무 일이 없는 자르기가 남던 문제 수정 ([acfe0b4](https://github.com/PubCyBerry/Verbatim/commit/acfe0b4a078d3722e8548d96b5501b7eec3ee2d0)), refs [#959](https://github.com/PubCyBerry/Verbatim/issues/959)
* **app:** 저절로 나눈 화자를 넣기 전에 기다리는 동안 화자 구분 모델이 메모리에 남던 문제 수정 ([15b0313](https://github.com/PubCyBerry/Verbatim/commit/15b0313e089380c2db515bf51feb73cc472b3968)), refs [#893](https://github.com/PubCyBerry/Verbatim/issues/893)
* **app:** 조사가 달라지는 낱말은 되돌려도 다음에 또 저절로 바뀌던 문제 수정 ([cad47ea](https://github.com/PubCyBerry/Verbatim/commit/cad47ea86cfe129898f380b3d48207c1d7a862e3)), refs [#977](https://github.com/PubCyBerry/Verbatim/issues/977)
* **app:** 키보드가 닫힌 뒤에 오는 입력란의 자리를 받지 않음 ([33c0894](https://github.com/PubCyBerry/Verbatim/commit/33c0894c86970b30330c3d37069507f759f4e6f6))
* **core:** 앱이 바꾼 낱말이 있는 기록도 다시 정리하기 ([8f4be24](https://github.com/PubCyBerry/Verbatim/commit/8f4be249b7e7e3c35e13fb5d1a7415cecb156346)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **keyboard:** 긴 글을 적던 칸에서 화면을 돌리면 듣기가 멈출 수 있던 문제 수정 ([d516fdd](https://github.com/PubCyBerry/Verbatim/commit/d516fdd28c4701da38633fc4f49bf835174d6b73))
* **keyboard:** 늦게 열린 앞의 그림이 새로 복사한 그림의 자리를 덮지 않게 하기 ([a88faa4](https://github.com/PubCyBerry/Verbatim/commit/a88faa4218ad07a8837e5f4e964af06354c1cdd8))
* **keyboard:** 다른 앱에서 복사한 그림도 붙여넣기 버튼에 작게 보여 주기 ([5a5fe73](https://github.com/PubCyBerry/Verbatim/commit/5a5fe73ca4eb6699188770db02519c9b47552b2c))
* **keyboard:** 말하는 동안 파형이 줄의 끝까지 차고 완료가 버튼 하나의 폭이게 되돌림 ([a0fdc69](https://github.com/PubCyBerry/Verbatim/commit/a0fdc69fc96a77104e14254abcc7d86abf6fa116))
* **keyboard:** 버튼이 옮겨 온 자리를 바로 눌러 듣기가 시작되던 문제 수정 ([14c6812](https://github.com/PubCyBerry/Verbatim/commit/14c68127e38f9e9bab741663ceea9d708ffe7135))
* **keyboard:** 새로 나온 버튼이 0.5초 동안 눌리지 않던 것을 0.3초로 줄이기 ([4da4ded](https://github.com/PubCyBerry/Verbatim/commit/4da4deda33564c1176d67e2d6ed6d66a4c902f23))
* **keyboard:** 위의 줄의 버튼이 반대쪽으로 순간이동하지 않고 미끄러져 가게 함 ([cd26895](https://github.com/PubCyBerry/Verbatim/commit/cd26895adf5f60e37be25db82b6ee97743be3dcf))
* **refine:** 여러 명이 말한 기록에서 뜻이 있는 "이제"와 "그"까지 빼던 문제 수정 ([c9b9f3d](https://github.com/PubCyBerry/Verbatim/commit/c9b9f3d653d6eb232a6b928dd77910b68d0130c4)), refs [#608](https://github.com/PubCyBerry/Verbatim/issues/608)
* **screen:** NPU와 음성 키보드가 없는 기기에서 둘을 말하지 않게 함 ([cfda877](https://github.com/PubCyBerry/Verbatim/commit/cfda8774a53acc08c0f02f239899d0bfe08cb777)), refs [#713](https://github.com/PubCyBerry/Verbatim/issues/713)
* **screen:** 안내의 밝은 면이 다음 단계로 갈 때 높이도 함께 움직이게 하기 ([ec3602a](https://github.com/PubCyBerry/Verbatim/commit/ec3602ad65b5ff546072433d1db1ee8a2adb7ab6)), refs [#674](https://github.com/PubCyBerry/Verbatim/issues/674)
* **win-screen:** 칸이 움직이는 동안 앱이 끝날 수 있던 것과 안내 글이 돌아오지 않던 것 수정 ([2e8dfb7](https://github.com/PubCyBerry/Verbatim/commit/2e8dfb7f36fa0368347b2f93578e9d8228419085)), refs [#713](https://github.com/PubCyBerry/Verbatim/issues/713)


### Performance Improvements

* **diar:** attention을 8프레임씩 끝까지 계산해 화자 구분을 빠르게 함 ([2965e18](https://github.com/PubCyBerry/Verbatim/commit/2965e181abda1a5d02f2e923bff3dca49450bb1b))

## [0.17.0](https://github.com/PubCyBerry/Verbatim/compare/v0.16.0...v0.17.0) (2027-01-01)


### Features

* **app:** Windows에서 말이 끝난 뒤 언어 모델로 글 정리하기 ([879d0fb](https://github.com/PubCyBerry/Verbatim/commit/879d0fb7ce10cd86b9c6ba08906fe0b4cb3cafbc))
* **app:** Windows의 메뉴에서 음성 모델 고르기 ([76ae4fb](https://github.com/PubCyBerry/Verbatim/commit/76ae4fb19e8119e66d2195760f6ec612042e99e3))
* **app:** 같은 것을 부르는 여러 이름을 하나로 합치기 ([44a1aa9](https://github.com/PubCyBerry/Verbatim/commit/44a1aa931af150e736f5b84526558e0dfdf47263)), refs [#906](https://github.com/PubCyBerry/Verbatim/issues/906)
* **app:** 설정 열 개를 없애거나 합치고 "고급" 페이지 제거 ([bf18019](https://github.com/PubCyBerry/Verbatim/commit/bf180191d654217f339daf7e3f07900d3fd54840)), refs [#906](https://github.com/PubCyBerry/Verbatim/issues/906)
* **app:** 언어 모델도 음성 모델을 올리고 남은 그래픽 메모리에 올리기 ([a03a603](https://github.com/PubCyBerry/Verbatim/commit/a03a6039276f55755c08d1561d10b156d20fadeb)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **app:** 음성 키보드로 첫 글을 쓰기까지 누르는 수 줄이기 ([a8fc0fa](https://github.com/PubCyBerry/Verbatim/commit/a8fc0fa864d928596ebb8a4219ccd7fa641f09e4))
* **app:** 처음 쓰는 사람에게 홈에서 다음에 누를 것 하나만 밝게 보여 주기 ([5a8fddf](https://github.com/PubCyBerry/Verbatim/commit/5a8fddfd634be8f896386b9fcdde78f0f675f930)), refs [#674](https://github.com/PubCyBerry/Verbatim/issues/674)
* **app:** 확정을 더 정확한 모델로 하는 스위치와 지운 모델을 다시 권하지 않는 규칙 ([685e234](https://github.com/PubCyBerry/Verbatim/commit/685e234dc76553711b8fb110308e18822c56b3b0)), refs [#906](https://github.com/PubCyBerry/Verbatim/issues/906)
* **engine:** 모델 목록에 TinyASR 영어 추가 ([84a4ddf](https://github.com/PubCyBerry/Verbatim/commit/84a4ddf4c5f3011b0d277d44e31fbe9eef543812)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **keyboard:** 누를 때마다 더하는 점수 하나로 치는 손 알아내기 ([167ae1a](https://github.com/PubCyBerry/Verbatim/commit/167ae1a0c1ce82a66f61ce88619a0d183f882947)), refs [#905](https://github.com/PubCyBerry/Verbatim/issues/905)
* **keyboard:** 메신저에 말로 쓴 글을 평소에 적는 말투로 적기 ([4f019d4](https://github.com/PubCyBerry/Verbatim/commit/4f019d459c843795b7a859f48b5be8fdd17d16f7)), refs [#695](https://github.com/PubCyBerry/Verbatim/issues/695)
* **keyboard:** 메신저에 손으로 적은 말끝과 끝의 부호를 세기 ([0047f20](https://github.com/PubCyBerry/Verbatim/commit/0047f20283c05b15099e29c7e8932078d0f3ece1)), refs [#695](https://github.com/PubCyBerry/Verbatim/issues/695)
* **keyboard:** 사전의 단어로 들린 말을 눌러서 바꾸는 알약 ([27d12cd](https://github.com/PubCyBerry/Verbatim/commit/27d12cd35d675b4420ab85f27d55e6ec8c093c67)), refs [#719](https://github.com/PubCyBerry/Verbatim/issues/719)
* **keyboard:** 손목을 편한 쪽으로 휙 돌려 버튼을 반대쪽으로 옮기기 ([8e6829f](https://github.com/PubCyBerry/Verbatim/commit/8e6829f3b97265fe8d17640d7943b87d9ae0fd5a)), refs [#734](https://github.com/PubCyBerry/Verbatim/issues/734)
* **keyboard:** 손을 알아낸 글자에서 바로 버튼 옮기기 ([9581a73](https://github.com/PubCyBerry/Verbatim/commit/9581a731ceb253d01eb9058af85fb8d17880d587))
* **keyboard:** 손이 정해지면 위의 줄의 버튼을 모두 그 손 쪽 끝에 두고 움직이지 않게 하기 ([4a69a08](https://github.com/PubCyBerry/Verbatim/commit/4a69a0864d1d370de9a55c020446ac05efae3dba))
* **keyboard:** 음성 키보드 버튼을 손 쪽 맨 끝에, 마이크를 그 안쪽에 두기 ([2cc41d8](https://github.com/PubCyBerry/Verbatim/commit/2cc41d8da74c9567f907330238837fa21fbc9ed0))
* **keyboard:** 자판에서도 휴대폰을 휙 돌려 버튼 옮기기 ([8dbff3f](https://github.com/PubCyBerry/Verbatim/commit/8dbff3f0544b74d04d79485c3e0cd110f3b9635e))
* **nn:** TinyASR 영어 모델의 encoder와 decoder ([d8e1d56](https://github.com/PubCyBerry/Verbatim/commit/d8e1d56faa1722dd225d8337752de68f1326d646)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **win-screen:** 앱의 창이 고른 화면 모드를 따르게 함 ([9b3ab8a](https://github.com/PubCyBerry/Verbatim/commit/9b3ab8a826d834b02bab5c8d27a20a4ebc701ed5)), refs [#755](https://github.com/PubCyBerry/Verbatim/issues/755)
* **win:** 단축키로 고를 수 있는 키의 규칙과 저장 추가 ([7c235b5](https://github.com/PubCyBerry/Verbatim/commit/7c235b58a0df8e877122d800684fecbee46cecf2)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)
* **win:** 등록할 수 있는 단축키는 쉬는 동안 글쇠를 받지 않고 알아차림 ([5f8f3f0](https://github.com/PubCyBerry/Verbatim/commit/5f8f3f0a09d06ba2ee4f8b48eb27278ab2a7ce91)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)


### Bug Fixes

* **app:** PC의 자동 시험이 언어 모델을 바꾸는 도중에 끝나지 않게 함 ([4f32746](https://github.com/PubCyBerry/Verbatim/commit/4f3274608ab1d472d1dab1a3e2ea75a384f55e94)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **app:** 누르고 있는 동안 듣는 방법에서 뗀 것을 새 시작으로 보지 않음 ([a9fd9da](https://github.com/PubCyBerry/Verbatim/commit/a9fd9da06b912c90d6ba71dc41df087f7e9c6707)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)
* **app:** 다시 받아쓰는 동안 지운 Nano의 파일이 남을 수 있던 문제 수정 ([96a9bc3](https://github.com/PubCyBerry/Verbatim/commit/96a9bc3d9a1fe982a653e8e75431951a71b1bb1a)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **app:** 열지 못한 음성 모델에서 마지막으로 열린 모델로 돌아가기 ([2308c40](https://github.com/PubCyBerry/Verbatim/commit/2308c4030a6ce74f520a768897fe9bb36e068b91)), refs [#709](https://github.com/PubCyBerry/Verbatim/issues/709)
* **app:** 적지 못한 글이 있으면 정리를 그만두지 않고, 작은 창을 남기지 않음 ([29df197](https://github.com/PubCyBerry/Verbatim/commit/29df197a70019e927a3b0a5686f5e8e3fe88df4f)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)
* **app:** 파일을 받아쓰다가 확정하는 모델을 쓸 수 없게 되면 전사 모델로 이어 받아쓰기 ([26cc974](https://github.com/PubCyBerry/Verbatim/commit/26cc97478d38c5d282eaeb5f3bd2a17ca0f04446)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **app:** 화면 언어를 바꾼 뒤 기록의 찾기와 작업 알림에 앞의 언어가 남던 문제 수정 ([09508bd](https://github.com/PubCyBerry/Verbatim/commit/09508bd23a4db29f90fcac01ed0b525c3baacabf)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** 되돌린 낱말을 사전의 소리 규칙이 다시 바꾸지 않게 하기 ([35d9a2f](https://github.com/PubCyBerry/Verbatim/commit/35d9a2f9cdee9a4046b878c8d7ebf75ed61abf6d)), refs [#901](https://github.com/PubCyBerry/Verbatim/issues/901)
* **core:** 모델 목록의 전사 시간을 지금 엔진으로 잰 값으로 수정 ([2f1ae93](https://github.com/PubCyBerry/Verbatim/commit/2f1ae938807ffb80e320d15da9b9a207a893593a)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **history:** 방금 말한 기록을 자르거나 고치면 사용량이 달라지던 문제 수정 ([d4600be](https://github.com/PubCyBerry/Verbatim/commit/d4600be2fcc2b1f352b1203da937a2fdf9eb51fc)), refs [#900](https://github.com/PubCyBerry/Verbatim/issues/900)
* **keyboard:** 걸으며 칠 때 휴대폰을 돌린 것으로 잘못 알지 않게 하기 ([244e764](https://github.com/PubCyBerry/Verbatim/commit/244e7644da904913f8379c82b49dc306faf1fc8d)), refs [#734](https://github.com/PubCyBerry/Verbatim/issues/734)
* **keyboard:** 글의 가운데에서 말해도 뒤의 띄어쓰기가 그대로 남게 하기 ([db83c11](https://github.com/PubCyBerry/Verbatim/commit/db83c11a9d1b1eafb4e4af661c74fada8f880fa2))
* **keyboard:** 다시 열린 입력란에서 말하면 첫 문장이 두 번 적히던 문제 수정 ([eb978fc](https://github.com/PubCyBerry/Verbatim/commit/eb978fc365b6638e1556a949beb2e9e25fbd2870))
* **keyboard:** 대소문자만 다른 같은 낱말이 제안의 자리를 둘 차지하던 문제 수정 ([57404b2](https://github.com/PubCyBerry/Verbatim/commit/57404b2fbca6f5948aa349f56b79ba273d00c9c0)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **keyboard:** 말끝만 고친 것을 낱말로 배워 다른 곳에도 그렇게 적던 문제 수정 ([455e190](https://github.com/PubCyBerry/Verbatim/commit/455e190feaadfa7c8ad5c56aa417f95ce8da98c2)), refs [#695](https://github.com/PubCyBerry/Verbatim/issues/695)
* **keyboard:** 받지 않은 두 번 두드리기를 화면 낭독기에 눌렀다고 알리던 문제 수정 ([b8cd1fa](https://github.com/PubCyBerry/Verbatim/commit/b8cd1fa2856698361b7175f7d30c8cd1a95dfc50)), refs [#111](https://github.com/PubCyBerry/Verbatim/issues/111)
* **keyboard:** 한국어와 영어 가운데 저절로 정하는 언어를 "자동"으로 표시 ([8e25b23](https://github.com/PubCyBerry/Verbatim/commit/8e25b23a5495e32530997ef5aca32ba74baf2096)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **keyboard:** 화면의 방향을 모를 때 휴대폰을 돌린 쪽을 거꾸로 알아듣지 않게 하기 ([ffb2f17](https://github.com/PubCyBerry/Verbatim/commit/ffb2f1772e7ab219a3dca1e5f5030d917d85ee35)), refs [#734](https://github.com/PubCyBerry/Verbatim/issues/734)
* **rewrite:** 부호만 바꾼 답은 넣고, 읽을 수 없는 글자는 앞처럼 막기 ([cd1b3cd](https://github.com/PubCyBerry/Verbatim/commit/cd1b3cd0939b8afcea9fc1d9c189df61d3ceddea)), refs [#897](https://github.com/PubCyBerry/Verbatim/issues/897)
* **screen:** Windows에서 화면 언어의 첫 항목을 "Windows 설정 따르기"로 표시 ([9d2d70d](https://github.com/PubCyBerry/Verbatim/commit/9d2d70d0499f153c30f4f4a1400b09a0dbf29928)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **screen:** 기록을 읽는 동안 다른 기록이 바뀌면 글이 비던 문제 수정 ([2963671](https://github.com/PubCyBerry/Verbatim/commit/296367150677f7b137b0e2a574215eed5d1e8421)), refs [#893](https://github.com/PubCyBerry/Verbatim/issues/893)
* **screen:** 말투를 배우는 스위치의 영어와 일본어 이름을 목록의 이름과 맞추기 ([5cb1e1a](https://github.com/PubCyBerry/Verbatim/commit/5cb1e1aaf43a61a5d0df2d5585ad7217cee55792)), refs [#695](https://github.com/PubCyBerry/Verbatim/issues/695)
* **win:** 단축키를 뗀 것을 놓쳐도 다음에 누른 것을 알아차림 ([1d9d7cc](https://github.com/PubCyBerry/Verbatim/commit/1d9d7cc2d4d2c689e7c93166012640fdaf72ae66)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)


### Performance Improvements

* **screen:** 끝나지 않는 긴 문단을 화면에 놓을 때 걸리던 시간을 줄임 ([d754134](https://github.com/PubCyBerry/Verbatim/commit/d75413447320034b0e51717efbc91e92dda4bcdd))

## [0.16.0](https://github.com/PubCyBerry/Verbatim/compare/v0.15.0...v0.16.0) (2027-01-01)


### Features

* **app:** TinyASR이 글을 내지 못한 말을 받아 둔 Nano로 다시 받아쓰기 ([732c7d7](https://github.com/PubCyBerry/Verbatim/commit/732c7d77bb05b08abb3f4c9e9db55bfdc829793e)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **app:** Windows에서 고른 GPU로 받아쓰고, 쓸 수 없으면 CPU로 받아쓰기 ([21c2e07](https://github.com/PubCyBerry/Verbatim/commit/21c2e07898ef355c44ed613e3170628825a765a7)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **app:** Windows의 메뉴에 로그인할 때 켜기 추가 ([2010e62](https://github.com/PubCyBerry/Verbatim/commit/2010e62e93a5021d4f85165c8d998e5e4a3f2b13)), refs [#712](https://github.com/PubCyBerry/Verbatim/issues/712)
* **app:** 공유 창과 키보드 목록에 나오는 이름을 휴대폰의 언어로 적기 ([0f9af06](https://github.com/PubCyBerry/Verbatim/commit/0f9af06f1aa6099e7e3dd22e52b49bde08b9d797)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **app:** 되돌린 낱말은 다시 바꾸지 않기 ([2966a79](https://github.com/PubCyBerry/Verbatim/commit/2966a7957b28b789f7782d51cc68c30e71a9dbe9)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **app:** 받다 만 모델을 앱을 열 때 이어 받고, 다 받으면 알리기 ([7cdd22f](https://github.com/PubCyBerry/Verbatim/commit/7cdd22f900db215d3fba2182ceb8af719dd2b12c)), refs [#674](https://github.com/PubCyBerry/Verbatim/issues/674)
* **app:** 받아쓴 글이 없는 녹음을 앱이 저절로 받아써 그 기록에 채우기 ([7a93600](https://github.com/PubCyBerry/Verbatim/commit/7a93600da240d9957a051484e39910e0095e5d25)), refs [#736](https://github.com/PubCyBerry/Verbatim/issues/736)
* **app:** 사전의 단어로 바꾼 낱말을 기록에 표시 ([ae87057](https://github.com/PubCyBerry/Verbatim/commit/ae87057e272cb9889182d9199d8fddda458b0dfb)), refs [#719](https://github.com/PubCyBerry/Verbatim/issues/719)
* **app:** 앱에서 받아쓴 기록에서도 잘못 들은 낱말을 바로잡고 보여 주기 ([72ca5aa](https://github.com/PubCyBerry/Verbatim/commit/72ca5aa5fdcc2fc608cf4f869b62c08c47943d8a)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **app:** 화면 모드를 밝게, 어둡게, 휴대폰 설정 따르기에서 고르기 ([d7b7577](https://github.com/PubCyBerry/Verbatim/commit/d7b757798862cb91336fcebd35e39d20aed7fa98)), refs [#755](https://github.com/PubCyBerry/Verbatim/issues/755)
* **app:** 화면 언어를 설정에서 고르고, 고르지 않으면 휴대폰의 언어를 따르기 ([dd6b371](https://github.com/PubCyBerry/Verbatim/commit/dd6b371807a997b4028ac2253151c7f54201c013)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** Windows 앱의 작은 창에 적는 글을 네 언어로 적기 ([a3b9432](https://github.com/PubCyBerry/Verbatim/commit/a3b94324476cf5efb943102e60bb838fba3e6bdd)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** 모델의 상태와 파일, 언어 모델, 라이선스의 글을 네 언어로 적기 ([4024f9b](https://github.com/PubCyBerry/Verbatim/commit/4024f9bc6cc4fae4c6b28b09e74ee6d490eb8e4b)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** 바꾼 낱말을 기록에 적고 하나씩 되돌리는 함수 추가 ([a9dbc56](https://github.com/PubCyBerry/Verbatim/commit/a9dbc560d4dc22b7292e2646cae1cc9c7002b114)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **engine:** 고른 GPU에 남은 그래픽 메모리를 읽는 기능 ([88a1cd6](https://github.com/PubCyBerry/Verbatim/commit/88a1cd6f4d1902de36ebe5144af988fa7c2e5e26)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **engine:** 사전의 단어로도 들리는 자리를 음성 모델에 되묻기 ([f7680d4](https://github.com/PubCyBerry/Verbatim/commit/f7680d42f8332dbefe23f5126f3e890e8eb0fea7)), refs [#719](https://github.com/PubCyBerry/Verbatim/issues/719)
* **engine:** 언어 모델을 고른 GPU로 열고 답이 맞는지 확인하는 기능 ([9bb4120](https://github.com/PubCyBerry/Verbatim/commit/9bb412013e723584e1aa903db0e9153f3c7a8f88)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **keyboard:** 받아쓸 때 바꾼 낱말도 되돌리기로 돌아가게 하기 ([02bd7ee](https://github.com/PubCyBerry/Verbatim/commit/02bd7ee6e8cb5ef374cdf359a9582be5d232a632)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **keyboard:** 보내기 버튼으로 보낸 말까지 배우고, 쓸 확률이 높은 낱말부터 제안하기 ([be0c225](https://github.com/PubCyBerry/Verbatim/commit/be0c22533e408f61cdefd622c25d1029e414b7ad)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **keyboard:** 자동 완성 서비스의 인증번호와 비밀번호 제안을 키보드에 보이기 ([b613d90](https://github.com/PubCyBerry/Verbatim/commit/b613d90e09e1c5aee5d1fe75ea2b81f118005c32))
* **keyboard:** 자동 완성 제안이 나오면 화면 낭독기로 알리기 ([af3ca6f](https://github.com/PubCyBerry/Verbatim/commit/af3ca6f307f0aee81e29bd3105ad1ee3a955e98d)), refs [#111](https://github.com/PubCyBerry/Verbatim/issues/111)
* **keyboard:** 정리하는 동안 자리가 모자라면 짧은 말이나 그림으로 보이기 ([930f16a](https://github.com/PubCyBerry/Verbatim/commit/930f16a6be2a929a4d8c1d362bbff65dfd360699)), refs [#756](https://github.com/PubCyBerry/Verbatim/issues/756)
* **keyboard:** 최근 기록에 있는 낱말을 저장하지 않고 제안하기 ([aab2b19](https://github.com/PubCyBerry/Verbatim/commit/aab2b190bcef17095ce81e011dae8c2444002c8e)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **keyboard:** 통째로 되돌린 낱말은 두 번째부터 기억하기 ([1b41092](https://github.com/PubCyBerry/Verbatim/commit/1b41092ee5450ebfed573ed4f57e83a972cc04e9)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **keyboard:** 한 번만 쓴 낱말과 이메일의 조각을 글자로 남기지 않는 통계로 옮기기 ([e245978](https://github.com/PubCyBerry/Verbatim/commit/e2459786c973e014e3320f8bd58791c7293c0198)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **keyboard:** 휴대폰을 옆으로 빠르게 돌려 음성 키보드의 고리를 그쪽 손으로 옮기기 ([cba68b4](https://github.com/PubCyBerry/Verbatim/commit/cba68b479bd13c6a73c12ffc8a2c0cab241ec392)), refs [#734](https://github.com/PubCyBerry/Verbatim/issues/734)
* **nn:** Gemma 4 E2B를 Windows의 GPU에서 실행 ([0e503f2](https://github.com/PubCyBerry/Verbatim/commit/0e503f2a041b9df4d2bfaf189a83d8966f2e9fc5)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **nn:** TinyASR이 낱말의 시각을 직접 내기 ([49097f9](https://github.com/PubCyBerry/Verbatim/commit/49097f90866454507fe47051b744e1221d55a910)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **preview:** 디자인을 한눈에 보는 화면에 음성 키보드의 부품 추가 ([be78ce6](https://github.com/PubCyBerry/Verbatim/commit/be78ce67ff3287df3bb7362337c9ff3d1f64a598))
* **screen:** 창과 알림의 글을 네 언어로 옮김 ([58e484f](https://github.com/PubCyBerry/Verbatim/commit/58e484fd40c22023285c683711fa4766ad9d4ca8)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* 한글로 적힌 영어를 영어로 바꾸기 ([3638534](https://github.com/PubCyBerry/Verbatim/commit/36385345c24b03e6b75f015c4d7255499ff4b718)), refs [#694](https://github.com/PubCyBerry/Verbatim/issues/694)


### Bug Fixes

* **app:** GPU를 찾다가 앱이 되풀이해 종료되면 찾지 않고 CPU로 받아씀 ([7bd6d76](https://github.com/PubCyBerry/Verbatim/commit/7bd6d76692cd7f3fc4f4268dcdf3e16fcbaef21e)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **app:** 같은 길이를 적는 두 방법이 다른 초를 적던 문제 수정 ([07e973c](https://github.com/PubCyBerry/Verbatim/commit/07e973ca4e53c99596003f5de1c8a58ad48f6108)), refs [#736](https://github.com/PubCyBerry/Verbatim/issues/736)
* **app:** 글이 없는 녹음의 폴더가 둘로 나뉘었을 때 되돌린 소리를 지우지 않게 함 ([e9f20e2](https://github.com/PubCyBerry/Verbatim/commit/e9f20e2d095e56365fa7e56df9760bd32d79ae9f)), refs [#757](https://github.com/PubCyBerry/Verbatim/issues/757)
* **app:** 녹음을 옮기는 도중에 끝나거나 빈 폴더가 남아도 기록을 잃지 않게 함 ([04a4629](https://github.com/PubCyBerry/Verbatim/commit/04a4629f580022d93832d7c8191713fdd81f419a)), refs [#757](https://github.com/PubCyBerry/Verbatim/issues/757)
* **app:** 마이크 권한이 필요한 까닭을 시스템 설정을 열기 전에 표시 ([02fbae5](https://github.com/PubCyBerry/Verbatim/commit/02fbae54569cef119b39c03ce925eaa4759809b5)), refs [#588](https://github.com/PubCyBerry/Verbatim/issues/588)
* **app:** 작은 창의 끝이 배율에 따라 흐려지던 것과 파형이 가운데에서 벗어난 것 수정 ([5bfc2f8](https://github.com/PubCyBerry/Verbatim/commit/5bfc2f837c827e47ad2c5a259597bdae5619e338)), refs [#756](https://github.com/PubCyBerry/Verbatim/issues/756)
* **app:** 지우지 못한 모델 파일을 다시 지워 보고, 남으면 알림 ([483016d](https://github.com/PubCyBerry/Verbatim/commit/483016d907b0a0d9fd5ab20f30198ef40402b123)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **app:** 확인하는 도중에 실패한 GPU를 틀린 GPU로 저장하지 않음 ([731b85c](https://github.com/PubCyBerry/Verbatim/commit/731b85c84d8934b84e37e548fdb31a6d296f687d)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **core:** 기록을 모두 지울 때의 영어를 다듬기 ([879859c](https://github.com/PubCyBerry/Verbatim/commit/879859c9556d7d34a3264c6f28e44b4820ac1a6e)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** 모델 파일을 지울 때의 영어를 다듬기 ([d576f31](https://github.com/PubCyBerry/Verbatim/commit/d576f31970cd9163539449a2326659fda8203862)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** 모르는 쪽의 이름을 다시 저장할 때도 남기기 ([22e06b9](https://github.com/PubCyBerry/Verbatim/commit/22e06b932da3a2823488384f736b3162435f86ca)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **core:** 모르는 쪽이 고친 낱말이 있어도 기록을 읽기 ([c7529fa](https://github.com/PubCyBerry/Verbatim/commit/c7529fa78a2e56714bb8850ea82610b4d1d139d9)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **core:** 번역한 티가 나는 영어를 다듬기 ([53d4b47](https://github.com/PubCyBerry/Verbatim/commit/53d4b47669ba2a12a5d8dc9f06d7b1a2293d1d8b)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **engine:** 사전의 단어와 비슷한 다른 말을 저절로 바꾸지 않기 ([73e3c4e](https://github.com/PubCyBerry/Verbatim/commit/73e3c4ef0e97f97ce36f2f71926c423d5f238855))
* **habits:** 기록에서 빌리는 낱말도 번호와 이메일을 거르고, 지운 낱말이 되살아나지 않게 하기 ([05a91df](https://github.com/PubCyBerry/Verbatim/commit/05a91df8213a54f26ef954f88a765cfebfdccde6)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **habits:** 보내기 전에 다시 말한 낱말과 배우지 않는 칸에서 적던 조각을 더 세지 않기 ([7036d47](https://github.com/PubCyBerry/Verbatim/commit/7036d47d2256010eb277ee5eaa396d733eb75f5a)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **habits:** 앱의 받아쓰기를 키보드로 말한 뒤에 이어 써도 되풀이한 낱말을 한 번으로 세기 ([1ad63f5](https://github.com/PubCyBerry/Verbatim/commit/1ad63f599d4d50af2615055de99d71d36d73060d)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **habits:** 키보드로 말한 낱말을 같은 칸에서 다시 쳐도 한 번으로 세기 ([1b213b2](https://github.com/PubCyBerry/Verbatim/commit/1b213b2cfd17660b7c55d724e65ca3bbb3f4bd7a)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **history:** 새 버전이 적은 값을 옛 버전이 기록을 고칠 때 지우던 문제 수정 ([426da7d](https://github.com/PubCyBerry/Verbatim/commit/426da7de375eb50ec105383a88bef31eec4eff3a)), refs [#848](https://github.com/PubCyBerry/Verbatim/issues/848)
* **history:** 이 버전이 모르는 값에도 지운 글이 남지 않게 함 ([aabfb91](https://github.com/PubCyBerry/Verbatim/commit/aabfb9133d01ca6487630fb5a88adda88c0fe389)), refs [#848](https://github.com/PubCyBerry/Verbatim/issues/848)
* **keyboard:** 같은 말이 여럿이어도 바꾼 낱말만 되돌리기 ([8f04e9a](https://github.com/PubCyBerry/Verbatim/commit/8f04e9ab61601f71b610ff5a279f319f7b44f267)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **keyboard:** 다시 열린 칸에 넣지 않은 말도 앱의 기록에 있다고 알리기 ([726e646](https://github.com/PubCyBerry/Verbatim/commit/726e6467e683131dbb41c895d887da2dd0512ccc)), refs [#757](https://github.com/PubCyBerry/Verbatim/issues/757)
* **keyboard:** 듣기가 저절로 끝난 직후 화면 낭독기로 완료를 누르면 다시 시작하던 문제 수정 ([3e100c8](https://github.com/PubCyBerry/Verbatim/commit/3e100c8e0cbdd79cc6c48e399cf265951a841ce9)), refs [#111](https://github.com/PubCyBerry/Verbatim/issues/111)
* **keyboard:** 말한 글의 사이로 커서를 옮긴 뒤 글이 두 번 적히던 문제 수정 ([23bbadd](https://github.com/PubCyBerry/Verbatim/commit/23bbadd9ce0b688984bfb4e8005b5940dae93fd7)), refs [#757](https://github.com/PubCyBerry/Verbatim/issues/757)
* **keyboard:** 앞의 칸에 두고 온 말의 알림이 없어지고, 지운 글자를 다시 찾던 문제 수정 ([c57b988](https://github.com/PubCyBerry/Verbatim/commit/c57b98885a1356ed11cdfcf4c8f1f52c36c3117a))
* **keyboard:** 입력란이 늦게 다시 열려도 누른 shift를 남기기 ([e41ef91](https://github.com/PubCyBerry/Verbatim/commit/e41ef9172793317e6aa612a96c7db4859a855371))
* **keyboard:** 입력란이 다시 열리는 순간에 친 글자가 없어지던 문제 수정 ([3e0b257](https://github.com/PubCyBerry/Verbatim/commit/3e0b257021ab71bd1587c4151822a5e8952a10ac)), refs [#604](https://github.com/PubCyBerry/Verbatim/issues/604)
* **keyboard:** 좁은 화면에서 끝이 잘리던 알림 셋을 줄이기 ([746a8af](https://github.com/PubCyBerry/Verbatim/commit/746a8af3e309ee3b918e3357596c17250b539803)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **keyboard:** 키보드가 닫히면 자판이 읽은 입력란의 글을 지우기 ([a8a4efe](https://github.com/PubCyBerry/Verbatim/commit/a8a4efe146e926fd239cee947f46b3450a5a34be)), refs [#733](https://github.com/PubCyBerry/Verbatim/issues/733)
* **keyboard:** 키보드가 닫힌 뒤에 입력란과 복사한 글이 남던 두 곳 막기 ([c72cc21](https://github.com/PubCyBerry/Verbatim/commit/c72cc21dac944cd82c9715afed03e7556b789766)), refs [#733](https://github.com/PubCyBerry/Verbatim/issues/733)
* **nn:** GPU로 연 언어 모델이 물리 메모리를 1.3 GB 더 쓰던 문제 수정 ([e2d281e](https://github.com/PubCyBerry/Verbatim/commit/e2d281e90056e31cd3bd95323daa275b8fadf58a)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **nn:** TinyASR이 짧은 한국어를 영어로 틀리게 적던 문제 수정 ([c95a5c2](https://github.com/PubCyBerry/Verbatim/commit/c95a5c2f4fc3facef62ce9113a3896df8cac2242)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **screen:** 바로잡은 말의 글을 네 언어로 옮김 ([24102a7](https://github.com/PubCyBerry/Verbatim/commit/24102a722cda1c8d3f893abcca7e73270b9b05b5)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **screen:** 화면 낭독기가 보이는 차례로 읽고, 바뀐 상태를 알리게 함 ([d33e8e9](https://github.com/PubCyBerry/Verbatim/commit/d33e8e997f022ba8b2a77856ac54b03f4ff39176)), refs [#111](https://github.com/PubCyBerry/Verbatim/issues/111)
* **win-screen:** 글자가 줄의 가운데보다 위에 그려지던 문제 수정 ([e5e6f42](https://github.com/PubCyBerry/Verbatim/commit/e5e6f4273bd398a90820db25bbba592f2af7172f)), refs [#756](https://github.com/PubCyBerry/Verbatim/issues/756)
* **win-screen:** 배율만 다른 모니터로 옮긴 창이 앞의 배율로 남던 문제 수정 ([995f414](https://github.com/PubCyBerry/Verbatim/commit/995f414994951cda00eaa8424fcf2925e32892b0)), refs [#713](https://github.com/PubCyBerry/Verbatim/issues/713)
* **win:** 녹음 파일을 연 채로 기록을 지우면 실패하던 문제 수정 ([b055ec9](https://github.com/PubCyBerry/Verbatim/commit/b055ec918ec2fc3e4f8ecca8638c5a48da860cf9)), refs [#757](https://github.com/PubCyBerry/Verbatim/issues/757)
* **win:** 작업 표시줄이 늦게 떠도 앱을 끝내지 않고 아이콘을 다시 둠 ([01874f8](https://github.com/PubCyBerry/Verbatim/commit/01874f81765c6cacac69b11a628888de21f1b7bb)), refs [#712](https://github.com/PubCyBerry/Verbatim/issues/712)


### Performance Improvements

* **history:** 끝나지 않는 긴 문단을 나눌 때 걸리던 시간을 줄임 ([9500ace](https://github.com/PubCyBerry/Verbatim/commit/9500ace10a9eaef32c97e4e7df966cf3b5db7613)), refs [#873](https://github.com/PubCyBerry/Verbatim/issues/873)
* **nn:** GPU의 shader가 메모리를 기다리는 시간을 줄임 ([8120d01](https://github.com/PubCyBerry/Verbatim/commit/8120d01f60a7c019d44240e181dc51d55a2019b9)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)

## [0.15.0](https://github.com/PubCyBerry/Verbatim/compare/v0.14.0...v0.15.0) (2026-12-31)


### Features

* **app:** Windows에서 단축키를 누르고 말하면 쓰던 칸에 글을 적음 ([f24174b](https://github.com/PubCyBerry/Verbatim/commit/f24174b42d04a805ab449f0923fb901c7afc440b))
* **app:** 굳지 않은 글을 커서 뒤에 회색으로 보임 ([19a2a0e](https://github.com/PubCyBerry/Verbatim/commit/19a2a0e8762fcb6913f7106f3fe4bc2f464534df)), refs [#741](https://github.com/PubCyBerry/Verbatim/issues/741)
* **app:** 기록과 녹음, 작업 알림의 글을 네 언어로 적기 ([15f7d4f](https://github.com/PubCyBerry/Verbatim/commit/15f7d4f87bf2e40b7536958b5e58293780ef1a11)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **app:** 모델과 음성 파일의 알림을 네 언어로 적기 ([b064eb6](https://github.com/PubCyBerry/Verbatim/commit/b064eb6614c46f1192616b6f441fc57e25707b7b)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **app:** 음성 모델이 헷갈린 낱말을 문맥으로 바로잡기 ([01028e2](https://github.com/PubCyBerry/Verbatim/commit/01028e25ba2f98608eb587f5540a8c3dee0e2a20)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **core:** PC에서 쓰던 칸에 말한 글을 적는 규칙과 결정 기록 추가 ([451a1fa](https://github.com/PubCyBerry/Verbatim/commit/451a1fa99384d6e055fd45cc7de46403f68b7d63))
* **core:** 시간의 길이, 기록, 녹음 종료, 받기의 글을 네 언어로 적기 ([41c8572](https://github.com/PubCyBerry/Verbatim/commit/41c8572bdd8d9e38bdf692664f6f3795a782213a)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** 앱이 바꾼 낱말을 사용자가 되돌리면 그 짝을 기억하는 자리 ([27bc5d4](https://github.com/PubCyBerry/Verbatim/commit/27bc5d4ed0d6b0399c2d53aba36209ae982de0e8)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **core:** 음성 모델이 헷갈린 낱말을 문맥으로 고르는 규칙 추가 ([eebf131](https://github.com/PubCyBerry/Verbatim/commit/eebf1310960b016e427d35c38aae7e5f2f1ad89b)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **core:** 한 번만 쓴 것을 알아보는 해시에 설치마다 다른 열쇠를 섞고 다른 파일에 두기 ([5f5806e](https://github.com/PubCyBerry/Verbatim/commit/5f5806efebb97cabc9fac133350a51182f740d73)), refs [#732](https://github.com/PubCyBerry/Verbatim/issues/732)
* **core:** 화면과 버튼의 이름, 따옴표 뒤에 쓰는 조사를 용어표와 글의 틀에 추가 ([322aa1c](https://github.com/PubCyBerry/Verbatim/commit/322aa1c1ee2dfc7fa599d288a6c5d7aadd1a8687)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** 화면의 글을 네 언어로 적는 틀과 용어표 추가 ([f4ee4d8](https://github.com/PubCyBerry/Verbatim/commit/f4ee4d86110506c15d3b1a990835e3695200e86a)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **core:** 확인한 언어만 보여 주고, 글을 옮길 파일과 시험의 자리 마련 ([483771b](https://github.com/PubCyBerry/Verbatim/commit/483771bd414c81314f8897ae365103b86366e1ac)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **engine:** Windows의 GPU를 골라 모델을 여는 기능 ([e837d79](https://github.com/PubCyBerry/Verbatim/commit/e837d7945108e506daceb2ed71151173f4def70e)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **engine:** 모델 목록에 TinyASR 한국어 추가 ([ba00ea3](https://github.com/PubCyBerry/Verbatim/commit/ba00ea38a6f84637bf03c9084b82e8bfac3c22cd)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **engine:** 섞어 말한 한국어와 영어를 덜 틀리고 덜 빠뜨리기 ([4888d8c](https://github.com/PubCyBerry/Verbatim/commit/4888d8cb41e7001e77617fab312648fe0bbf1ca4)), refs [#694](https://github.com/PubCyBerry/Verbatim/issues/694)
* **engine:** 음성 모델이 헷갈린 낱말과 쓸 뻔한 말 찾기 ([6a84cc7](https://github.com/PubCyBerry/Verbatim/commit/6a84cc77786731188762a77ad4804ae80282805a)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693) [#590](https://github.com/PubCyBerry/Verbatim/issues/590)
* **history:** 들을 수 있는 기록의 표시와 녹음이 없는 까닭 ([8c0272b](https://github.com/PubCyBerry/Verbatim/commit/8c0272b1c01b3516690098b0360b71cfa05be730)), refs [#641](https://github.com/PubCyBerry/Verbatim/issues/641)
* **keyboard:** 나눈 자판에서 숫자판을 양쪽에 두기 ([95b1eb6](https://github.com/PubCyBerry/Verbatim/commit/95b1eb61021fcb6b0a83412b5b6634d9ca538e1e)), refs [#697](https://github.com/PubCyBerry/Verbatim/issues/697)
* **keyboard:** 나타나고 사라지는 것이 모두 이어지게 하고, 길이를 토큰으로 바꾸기 ([771b553](https://github.com/PubCyBerry/Verbatim/commit/771b553cc6d971bb2468f94354d992591629a052)), refs [#701](https://github.com/PubCyBerry/Verbatim/issues/701)
* **keyboard:** 말로 고치기의 알림과 주의를 네 언어로 적기 ([5514e58](https://github.com/PubCyBerry/Verbatim/commit/5514e58c97434bbf06e0572e0ed0560a867656a0)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **keyboard:** 말하는 언어를 바꾸면 방금 한 말도 그 언어로 다시 받아쓰기 ([4ae34f6](https://github.com/PubCyBerry/Verbatim/commit/4ae34f65f8952785ed9b777879422cb3658ece54)), refs [#720](https://github.com/PubCyBerry/Verbatim/issues/720)
* **keyboard:** 받아쓴 낱말을 자판으로 두 번 고치면 다음부터 바르게 적기 ([ec03528](https://github.com/PubCyBerry/Verbatim/commit/ec0352881bfbe4542436390b2d93ce6cd905c806))
* **keyboard:** 알아낸 손을 기억하고, 손을 뗀 뒤에 버튼을 옮기기 ([b11ff6c](https://github.com/PubCyBerry/Verbatim/commit/b11ff6cc0a97d6219fdb1aa5cf7754e6a33d8ab3)), refs [#700](https://github.com/PubCyBerry/Verbatim/issues/700)
* **keyboard:** 음성 키보드의 글을 네 언어로 적기 ([d85bdd6](https://github.com/PubCyBerry/Verbatim/commit/d85bdd66cb0d2371b4416f74f4dfcce00a85e63a)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **keyboard:** 칸을 떠나 넣지 못한 말이 앱의 기록에 있다고 알리기 ([5b09112](https://github.com/PubCyBerry/Verbatim/commit/5b09112889236bdfde80a553c4ed4ca3b5ecc000))
* **nn:** Cohere Transcribe 2의 decoder를 Windows의 GPU에서 실행 ([899626c](https://github.com/PubCyBerry/Verbatim/commit/899626c827066afd375f7878309b2cc3e347f1ef)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **nn:** Cohere Transcribe 2의 encoder를 Windows의 GPU에서 실행 ([c0a366e](https://github.com/PubCyBerry/Verbatim/commit/c0a366e5540a8bbf4f17a804a5d2790b7936a869)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **nn:** TinyASR 한국어 모델의 실행 ([abd098d](https://github.com/PubCyBerry/Verbatim/commit/abd098df546b4e705bad2af8f6b8262364b04c1d)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **nn:** 글마다 얼마나 그럴듯한지 언어 모델로 견주기 ([7d20da3](https://github.com/PubCyBerry/Verbatim/commit/7d20da3522902cc7c909df2b13227b14d9ab1c5a)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **nn:** 쉬는 동안 GPU의 가중치를 다른 프로그램이 쓸 수 있게 내놓음 ([3872399](https://github.com/PubCyBerry/Verbatim/commit/3872399909815fb6ae5f76762b3a7c1ab613c58d)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **preview:** 미리 보기와 저장하는 그림에 영어 화면 추가 ([957abd0](https://github.com/PubCyBerry/Verbatim/commit/957abd02ce5339171b99a9a00d1feb05fa3fabfb)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **screen:** 기록, 받아쓰기, 사전의 글을 네 언어로 옮김 ([08e0b71](https://github.com/PubCyBerry/Verbatim/commit/08e0b717b96cd2958ddeaac1e9289fa32863923c)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **screen:** 설정 화면의 글을 네 언어로 옮김 ([2f0decd](https://github.com/PubCyBerry/Verbatim/commit/2f0decda07b3616aa5c39644e0fd6a93d01c970c)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **screen:** 홈과 모델 화면의 글을 네 언어로 옮김 ([563fb86](https://github.com/PubCyBerry/Verbatim/commit/563fb8649f86283540853a54c21930c2c684dd26)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **win-screen:** 바탕이 투명한 창과 다른 앱의 글꼴로 그리는 기능 추가 ([ed36676](https://github.com/PubCyBerry/Verbatim/commit/ed36676b78f63c81abf36d611099f498f1e64ec8))
* **win-screen:** 앱의 화면을 Direct2D와 DirectWrite로 그리는 crate 추가 ([9fc8ac1](https://github.com/PubCyBerry/Verbatim/commit/9fc8ac10e84a250ec3e90d14e404ac103b47dfd2)), refs [#713](https://github.com/PubCyBerry/Verbatim/issues/713)
* **win-screen:** 앱의 화면을 보여 주는 창과 마우스 휠 추가 ([7f93bf8](https://github.com/PubCyBerry/Verbatim/commit/7f93bf8a4354a55e497d2e046654dc684d38b595))
* **win:** Windows에서 다른 앱의 칸에 글을 적고 단축키를 알아차리는 crate 추가 ([939d434](https://github.com/PubCyBerry/Verbatim/commit/939d4346357b35534008f6731419a0a8bfbaa835))
* **win:** Windows용 압축 파일을 만들어 릴리스에 첨부 ([2aad1a8](https://github.com/PubCyBerry/Verbatim/commit/2aad1a841f4cfe30b90e91e141bdbf1eb7b907c1)), refs [#712](https://github.com/PubCyBerry/Verbatim/issues/712)


### Bug Fixes

* **app:** 녹음을 끝낼지 묻는 동안 전화가 오면 통화 중에 멈추던 문제 수정 ([ad83253](https://github.com/PubCyBerry/Verbatim/commit/ad832537b222619184c0b017ea2ab1973e4084fc))
* **app:** 말이 없어도 끝나지 않던 것과 글이 두 번 적히던 문제 수정 ([5417b47](https://github.com/PubCyBerry/Verbatim/commit/5417b47e2234be36e68b2cecd0a36e321c11b3ff)), refs [#710](https://github.com/PubCyBerry/Verbatim/issues/710)
* **app:** 잘못 들은 낱말을 문맥으로 바꾸는 기능 끄기 ([808f847](https://github.com/PubCyBerry/Verbatim/commit/808f847c46ddf4999876178aa7d460bda502240a)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **app:** 첫 글이 나오기 전에 앱이 끝나면 녹음까지 지워지던 문제 수정 ([c341aaa](https://github.com/PubCyBerry/Verbatim/commit/c341aaa2a58e50b738720aaf9cd755b5b68fead8))
* **app:** 화면을 열지 못하면 앱을 다시 시작하고, 그래도 열지 못하면 할 일을 알림 ([dcdb756](https://github.com/PubCyBerry/Verbatim/commit/dcdb7563f6743fdb557c7222fba18a8912da68fd))
* **core:** TinyASR의 글자 오류율 대신 고를 때 알아야 할 것 표시 ([59e51c6](https://github.com/PubCyBerry/Verbatim/commit/59e51c65a3b18525f7ba26d7bbf87c22832b1237)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **core:** 헷갈린 낱말을 엉뚱한 말로 바꾸는 일 줄이기 ([9bfe8c7](https://github.com/PubCyBerry/Verbatim/commit/9bfe8c75611758d6e8bff7e6ab67020c565921b9)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **core:** 헷갈린 낱말이 많은 글은 더 확실할 때만 고치기 ([5deab56](https://github.com/PubCyBerry/Verbatim/commit/5deab569798925a7bdf17d2ddc346e82385a872f)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **engine:** 적어 둔 토큰을 쓰고 나면 지우고 이미 아는 말 표시 ([e873819](https://github.com/PubCyBerry/Verbatim/commit/e873819563a01bd553ec334fc221cfdb8c58fbdc)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **history:** 글이 없는 녹음을 지운 뒤 되돌릴 수 없던 문제 수정 ([f5fd169](https://github.com/PubCyBerry/Verbatim/commit/f5fd169d258f2d76394e8070f34051553d172e85)), refs [#736](https://github.com/PubCyBerry/Verbatim/issues/736)
* **keyboard:** 고리를 끌어 놓아도 "한 손에 맞춰 버튼 옮기기"를 자동으로 두기 ([a9c0022](https://github.com/PubCyBerry/Verbatim/commit/a9c002270049086d1d8c8efba13712d271706d27)), refs [#700](https://github.com/PubCyBerry/Verbatim/issues/700)
* **keyboard:** 글자를 치는 중에 입력란이 다시 열려도 이어서 조합 ([1796d10](https://github.com/PubCyBerry/Verbatim/commit/1796d1021e0de94e7bb0f1c2d5bd1e2effba211d)), refs [#604](https://github.com/PubCyBerry/Verbatim/issues/604)
* **keyboard:** 나눈 자판에서 양쪽의 마이크가 눌리지 않거나 읽히지 않던 것 수정 ([4cdce0c](https://github.com/PubCyBerry/Verbatim/commit/4cdce0c0565c73d753087ab93167c7230c6c68da)), refs [#697](https://github.com/PubCyBerry/Verbatim/issues/697)
* **keyboard:** 넣지 못한 말의 알림을 기록이 있을 때와 10분 안에만 보이기 ([f457d85](https://github.com/PubCyBerry/Verbatim/commit/f457d8554e352da8c385581494e6c486124f3d49)), refs [#738](https://github.com/PubCyBerry/Verbatim/issues/738)
* **keyboard:** 다른 칸에 말이 들어가거나 한 번 더 보내질 수 있던 틈 막기 ([dcd996e](https://github.com/PubCyBerry/Verbatim/commit/dcd996e40d7d5ebc31ff3184dbcee008ea6885ba)), refs [#631](https://github.com/PubCyBerry/Verbatim/issues/631)
* **keyboard:** 말하는 중에 보내면 그 말이 사라지거나 빠지던 문제 수정 ([ad2fa0d](https://github.com/PubCyBerry/Verbatim/commit/ad2fa0d9dbe159c9e3bedea1185ef2d0d0fea3ee))
* **keyboard:** 말한 글을 지울 때 앱이 멈추면 친 글자까지 없어지던 문제 수정 ([7cf2c84](https://github.com/PubCyBerry/Verbatim/commit/7cf2c84bfb1ca1d4f4a2df49483acad85d69b4a2))
* **keyboard:** 멈춘 앱에서 말한 글을 넣을 때 같은 답을 두 번 기다리던 문제 수정 ([dba26c5](https://github.com/PubCyBerry/Verbatim/commit/dba26c51ce29f8f8c247dd24dc2bfd8771f2a7e6)), refs [#433](https://github.com/PubCyBerry/Verbatim/issues/433)
* **keyboard:** 모델이 열리기 전에 한 말이 빠지거나 순서가 바뀌던 문제 수정 ([72c0edf](https://github.com/PubCyBerry/Verbatim/commit/72c0edf24c0e37c90d933cbaed197bc896cb49c0))
* **keyboard:** 배운 말이 다른 사람의 이름이나 맞는 말까지 바꾸던 문제 수정 ([b13500f](https://github.com/PubCyBerry/Verbatim/commit/b13500f448e126088dd68609055080e8c433422c)), refs [#695](https://github.com/PubCyBerry/Verbatim/issues/695)
* **keyboard:** 버튼을 모으는 쪽이 바뀔 때 카드와 버튼이 뛰지 않게 하기 ([a97dd62](https://github.com/PubCyBerry/Verbatim/commit/a97dd62d3d9b2f28771f0c0bb0b17e354a4400f1)), refs [#701](https://github.com/PubCyBerry/Verbatim/issues/701)
* **keyboard:** 보내는 순간에 넣은 글의 앞에 마침표가 남던 문제 수정 ([38bc826](https://github.com/PubCyBerry/Verbatim/commit/38bc82601da1f54e2cb37b2325f6e0584b8d5f49))
* **keyboard:** 보낸 직후 앱이 답하지 않으면 보낸 글이 되살아나던 문제 수정 ([1574172](https://github.com/PubCyBerry/Verbatim/commit/157417207a52bbac277cdec06f23b3a1121c8046)), refs [#433](https://github.com/PubCyBerry/Verbatim/issues/433)
* **keyboard:** 부르는 말 뒤에 친 글자가 두 번 적히던 문제 수정 ([743fa1e](https://github.com/PubCyBerry/Verbatim/commit/743fa1e896a8fb42905df1cae0be7ff961aac0d0)), refs [#758](https://github.com/PubCyBerry/Verbatim/issues/758)
* **keyboard:** 앱이 한 번 늦게 답한 뒤에 고쳐 말한 것이 정리되지 않던 문제 수정 ([33ee90e](https://github.com/PubCyBerry/Verbatim/commit/33ee90e0d40deec123b4b29b4e8975c9acdebdc3)), refs [#433](https://github.com/PubCyBerry/Verbatim/issues/433)
* **keyboard:** 이모지 판의 끝줄을 글자 판의 아랫줄과 같은 자리에 두기 ([710b762](https://github.com/PubCyBerry/Verbatim/commit/710b76212bddc8e2874074a21177bf20649c5c18)), refs [#756](https://github.com/PubCyBerry/Verbatim/issues/756)
* **keyboard:** 입력란에 보낸 말한 글을 3초가 지나면 메모리에서 지우기 ([54f0a22](https://github.com/PubCyBerry/Verbatim/commit/54f0a2258040466dfa374e373f0388afc3b61753)), refs [#665](https://github.com/PubCyBerry/Verbatim/issues/665)
* **keyboard:** 정리가 늦게 끝난 글의 낱말을 뒤늦게 바꾸지 않도록 수정 ([7c13d77](https://github.com/PubCyBerry/Verbatim/commit/7c13d771eae6caf393bf8a215f4eec0f9448eb6e)), refs [#693](https://github.com/PubCyBerry/Verbatim/issues/693)
* **keyboard:** 첫 글자가 성인 말을 영어 용어로 고친 것도 배우기 ([d0233cb](https://github.com/PubCyBerry/Verbatim/commit/d0233cb0b23d211013e84036342c153e4e58418d)), refs [#695](https://github.com/PubCyBerry/Verbatim/issues/695)
* **keyboard:** 판이 바뀌면 화면 낭독기의 초점이 다른 키로 옮겨 가던 문제 수정 ([844b180](https://github.com/PubCyBerry/Verbatim/commit/844b18001d84110b3a3f632a0fba067fd99f0e56)), refs [#644](https://github.com/PubCyBerry/Verbatim/issues/644)
* **keyboard:** 한 줄의 글자 높이와 위쪽 줄, 고리, 알약의 정렬을 맞추고 시험 추가 ([aec60bb](https://github.com/PubCyBerry/Verbatim/commit/aec60bb8224b569ad0e2f07a885e69ae34cf7d3c)), refs [#756](https://github.com/PubCyBerry/Verbatim/issues/756)
* **keyboard:** 화면을 돌리거나 접고 펴도 치던 글자를 이어서 조합 ([cb191fa](https://github.com/PubCyBerry/Verbatim/commit/cb191fad9cd42caae87305c25265d08f25cd58e5)), refs [#733](https://github.com/PubCyBerry/Verbatim/issues/733)
* **nn:** GPU의 메모리를 제때 놓고 한 번에 넘기는 양을 계산의 크기로 정함 ([3fc0baa](https://github.com/PubCyBerry/Verbatim/commit/3fc0baa7f6257e54d54804ae7177b6081144eb1e)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **nn:** TinyASR 모델 파일의 검사와 제어 토큰 제외 ([e2eedcc](https://github.com/PubCyBerry/Verbatim/commit/e2eedcc4fbda8c84621565368816a571bbc95482)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **screen:** 글자, 그림, 버튼의 정렬을 맞추고 모든 화면에서 재는 시험 추가 ([e9fbf82](https://github.com/PubCyBerry/Verbatim/commit/e9fbf82beb8707dd9ff336478da1dd5a5e032c65)), refs [#756](https://github.com/PubCyBerry/Verbatim/issues/756)
* **screen:** 녹음을 끝낼지 묻는 창에 밀린 시각이 나오지 않던 문제 수정 ([2dcb940](https://github.com/PubCyBerry/Verbatim/commit/2dcb940b961de7abb04bba2a081203bf5ba3e632)), refs [#737](https://github.com/PubCyBerry/Verbatim/issues/737)
* **screen:** 아래 막대에서 고른 탭의 면을 높이의 가운데에 놓기 ([a584eaa](https://github.com/PubCyBerry/Verbatim/commit/a584eaaf4abcfd18e15c192a987feaf2cf1ffa89)), refs [#701](https://github.com/PubCyBerry/Verbatim/issues/701)
* **screen:** 지울 모델의 이름 뒤에 붙는 조사를 읽는 소리에 맞춤 ([aa781df](https://github.com/PubCyBerry/Verbatim/commit/aa781df5200554c6f316ef63b0d99205e9f29fd2)), refs [#706](https://github.com/PubCyBerry/Verbatim/issues/706)
* **screen:** 폭보다 긴 페이지의 제목이 화면 밖으로 나가지 않게 줄을 나눔 ([144530c](https://github.com/PubCyBerry/Verbatim/commit/144530c38087f8073adfbe4750eac0511fc887ec)), refs [#668](https://github.com/PubCyBerry/Verbatim/issues/668)
* **win-screen:** Windows가 아닌 곳에서 예제가 컴파일되지 않던 문제 수정 ([971c0f4](https://github.com/PubCyBerry/Verbatim/commit/971c0f467701b93f14397038d1cf380f74a062a7)), refs [#713](https://github.com/PubCyBerry/Verbatim/issues/713)


### Performance Improvements

* **engine:** 말이 멈추면 확정할 글을 미리 받아쓰는 기능 ([2ea2fdc](https://github.com/PubCyBerry/Verbatim/commit/2ea2fdcd9906bd94e66993a752a44413a45bbcc1)), refs [#722](https://github.com/PubCyBerry/Verbatim/issues/722)
* **history:** 녹음이 있는지를 목록과 함께 기억 ([13c595b](https://github.com/PubCyBerry/Verbatim/commit/13c595b717bf6738add147f4d635f87ee60a50f6)), refs [#641](https://github.com/PubCyBerry/Verbatim/issues/641)
* **nn:** GPU를 찾고 여는 일을 한 번만 하게 함 ([096f88c](https://github.com/PubCyBerry/Verbatim/commit/096f88cba5fe64000f01a862c34d320c2c3bfd13)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **nn:** PC에서 토큰을 하나씩 만드는 시간을 줄임 ([37e933e](https://github.com/PubCyBerry/Verbatim/commit/37e933ea48b7f4255e8267161a4a4b997b1a5453)), refs [#815](https://github.com/PubCyBerry/Verbatim/issues/815)
* **nn:** 모델을 GPU에 올리는 시간을 줄임 ([ca59011](https://github.com/PubCyBerry/Verbatim/commit/ca59011c000993869ea9f16b0fdc194a8634a445)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)

## [0.14.0](https://github.com/PubCyBerry/Verbatim/compare/v0.13.0...v0.14.0) (2026-12-31)


### Features

* **app:** 녹음에서 화자를 다시 나누는 메뉴 추가 ([fd0832e](https://github.com/PubCyBerry/Verbatim/commit/fd0832e295ba0d34528c4b654cf9304e69162eb0)), refs [#605](https://github.com/PubCyBerry/Verbatim/issues/605)
* **core:** 나란히 말한 것의 한쪽과 짧은 영어 문장이 사라진 답 막기 ([58be907](https://github.com/PubCyBerry/Verbatim/commit/58be907ac6635e7790e929e1a62483ca8567682b)), refs [#684](https://github.com/PubCyBerry/Verbatim/issues/684)
* **core:** 단위가 붙은 수를 더 넓게 숫자로 적기 ([3eea1ab](https://github.com/PubCyBerry/Verbatim/commit/3eea1ab43b6e58831e6918fdf3bdfb2f0efe85d5)), refs [#691](https://github.com/PubCyBerry/Verbatim/issues/691)
* **core:** 쉬면서 말해 두 구간으로 나뉜 값을 숫자로 적기 ([71d1016](https://github.com/PubCyBerry/Verbatim/commit/71d10166e5079398bd142df2dd82f99444147228)), refs [#691](https://github.com/PubCyBerry/Verbatim/issues/691)
* **engine:** Windows에서 음성 모델의 속도와 메모리를 재는 예제 추가 ([5721422](https://github.com/PubCyBerry/Verbatim/commit/5721422da5009368ac47af48f140561eaa36af00)), refs [#708](https://github.com/PubCyBerry/Verbatim/issues/708)
* **keyboard:** 넓은 화면에서 자판을 둘로 나누는 설정 ([20d1eeb](https://github.com/PubCyBerry/Verbatim/commit/20d1eeb9cf6eda36a4ca4e5f9f0e190bb28b598b)), refs [#697](https://github.com/PubCyBerry/Verbatim/issues/697)
* **keyboard:** 복사한 것을 붙여넣기 전에 알약으로 미리 보여 주기 ([81c9673](https://github.com/PubCyBerry/Verbatim/commit/81c96737f9e7f6f5ff3fca7d7dc5829101b4f72a))
* **keyboard:** 음성 키보드의 고리를 화면의 양 끝과 거의 맨 위까지 옮기기 ([d19ba47](https://github.com/PubCyBerry/Verbatim/commit/d19ba47166cc9a77eb51331fc62a260a4f2ad32d))
* **nn:** Windows의 GPU에 맡기는 양자화 행렬곱 ([7293bd7](https://github.com/PubCyBerry/Verbatim/commit/7293bd71ad13057d5187560d7b3a3f604b29ec25)), refs [#740](https://github.com/PubCyBerry/Verbatim/issues/740)
* **rewrite:** Raon-1 nano의 지시문을 우리말로 바꾸고 반말을 지키게 하기 ([3c12e0c](https://github.com/PubCyBerry/Verbatim/commit/3c12e0c2cbf80d29f1299ecddc5513290318a164))
* **writer:** 받아쓴 글을 고른 언어 모델로 정리하기 ([fb5b8ec](https://github.com/PubCyBerry/Verbatim/commit/fb5b8ecac19896c3593b356746c7589f4beb7d5d)), refs [#684](https://github.com/PubCyBerry/Verbatim/issues/684)


### Bug Fixes

* **engine:** 음성 파일의 화자를 자르지 않은 소리에서 구하기 ([3f7820a](https://github.com/PubCyBerry/Verbatim/commit/3f7820a1596bb713014f226f78f56f919ae12452)), refs [#605](https://github.com/PubCyBerry/Verbatim/issues/605)
* **keyboard:** 부르는 말 뒤에 친 글자가 앱이 답하지 않을 때 없어지던 문제 수정 ([645436d](https://github.com/PubCyBerry/Verbatim/commit/645436d1305a953d0e7d3c9e8df76179819a1f9b)), refs [#414](https://github.com/PubCyBerry/Verbatim/issues/414)
* **keyboard:** 웹페이지에서 비밀번호 칸으로 옮기는 순간 말한 글이 들어가던 문제 수정 ([cc87ef4](https://github.com/PubCyBerry/Verbatim/commit/cc87ef42778e92830e9403bd4ce2e0601e098aeb)), refs [#665](https://github.com/PubCyBerry/Verbatim/issues/665)
* **rewrite:** 말로 고치기에서 시키지 않은 말투의 변화 막기 ([397f985](https://github.com/PubCyBerry/Verbatim/commit/397f985a7dcb0b6f9721f1a5836b9f3b17846648))
* **screen:** 숫자 기호로 시작하는 아랍어 글이 왼쪽에 맞춰지던 문제 수정 ([c52bc14](https://github.com/PubCyBerry/Verbatim/commit/c52bc14b25988439a61a65adccafe28d7959a4f5)), refs [#559](https://github.com/PubCyBerry/Verbatim/issues/559)


### Performance Improvements

* **chat:** 언어 모델이 생각하는 동안에도 초안을 써서 빠르게 함 ([07dcbee](https://github.com/PubCyBerry/Verbatim/commit/07dcbee02827d0965c25c182e648a1e368a4c7ba))
* **nn:** x86_64에 AVX-512 행렬곱을 더하고 AVX2의 느린 커널을 직접 작성 ([1b14974](https://github.com/PubCyBerry/Verbatim/commit/1b1497493cf6193863afca0770a1f931273e50c6)), refs [#708](https://github.com/PubCyBerry/Verbatim/issues/708)
* **raon1:** 다음 토큰을 고를 때 4비트 가중치로 먼저 어림해 메모리를 0.2 GB 줄임 ([3164e5b](https://github.com/PubCyBerry/Verbatim/commit/3164e5b90659d72db6e4ec412e1dda07b7594d4f)), refs [#662](https://github.com/PubCyBerry/Verbatim/issues/662)
* **screen:** 긴 받아쓰기를 끝낸 직후 화면이 멈추는 시간 줄이기 ([3a00889](https://github.com/PubCyBerry/Verbatim/commit/3a008894ecc25b9a741e0767b28125e3b2c0cc8e)), refs [#57](https://github.com/PubCyBerry/Verbatim/issues/57)
* **test:** 계산이 많은 crate의 시험을 최적화하고 오래 걸리는 시험을 여러 스레드로 나눔 ([dc54353](https://github.com/PubCyBerry/Verbatim/commit/dc5435338257ec64fd7d2816f39ea454d30f8671)), refs [#680](https://github.com/PubCyBerry/Verbatim/issues/680)

## [0.13.0](https://github.com/PubCyBerry/Verbatim/compare/v0.12.0...v0.13.0) (2026-12-29)


### Features

* **keyboard:** 언어 모델이 고친 글을 고리의 옆에 띄우고, 빠진 말을 함께 보이기 ([e55d086](https://github.com/PubCyBerry/Verbatim/commit/e55d086ce5b80d532ab9b7d9724d0ad062aa0261))
* **keyboard:** 음성 키보드의 고리에 띄어쓰기를 넣고, 고칠 글의 글자 수 표시 제거 ([1666c07](https://github.com/PubCyBerry/Verbatim/commit/1666c07c48f162ed81f893cdcdc3c67ad679b700))


### Bug Fixes

* **keyboard:** 어느 쪽 옆면에 붙어도 고리의 버튼을 위에서부터 같은 차례로 두기 ([6f640b4](https://github.com/PubCyBerry/Verbatim/commit/6f640b4690d8cd40489a6e5f9ce999085becd519))

## [0.12.0](https://github.com/PubCyBerry/Verbatim/compare/v0.11.0...v0.12.0) (2026-12-29)


### Features

* **app:** 말이 없으면 녹음을 저절로 멈추고, 말이 없는 시간을 고르기 ([e945731](https://github.com/PubCyBerry/Verbatim/commit/e94573109326ca3ef47952360154d6c4d97eab66)), refs [#682](https://github.com/PubCyBerry/Verbatim/issues/682)
* **keyboard:** 음성 키보드를 위아래로도 옮기고, 옆면에 닿은 만큼만 눌리게 하기 ([e79ae45](https://github.com/PubCyBerry/Verbatim/commit/e79ae45d912ec38738d28e77c2cb3ddbca18a364)), refs [#681](https://github.com/PubCyBerry/Verbatim/issues/681)
* **npu:** Cohere Transcribe 2의 NPU용 encoder를 앱에서 받고, 모델과 함께 지우기 ([cbdde95](https://github.com/PubCyBerry/Verbatim/commit/cbdde9526deacb15ad9419a0888d2c17dc04bf1c)), refs [#683](https://github.com/PubCyBerry/Verbatim/issues/683)
* **npu:** Snapdragon 8 Gen 3의 NPU로 받아쓰기 ([bf2bc54](https://github.com/PubCyBerry/Verbatim/commit/bf2bc544976775e5c60b2b4b69dc9bc8d045561b)), refs [#683](https://github.com/PubCyBerry/Verbatim/issues/683)


### Bug Fixes

* **keyboard:** 옆면에 붙은 고리를 끌면 뒤로 가기가 되어 키보드가 닫히던 것 수정 ([665925a](https://github.com/PubCyBerry/Verbatim/commit/665925ace62bf37df12f40fa50e660815fd1689b)), refs [#681](https://github.com/PubCyBerry/Verbatim/issues/681)
* **screen:** 언어 모델의 이름과 받는 중의 진행률, NPU의 안내를 알기 쉽게 변경 ([ce12771](https://github.com/PubCyBerry/Verbatim/commit/ce12771d6d44fb184270f4d0a0704be02df1b979)), refs [#684](https://github.com/PubCyBerry/Verbatim/issues/684)

## [0.11.0](https://github.com/PubCyBerry/Verbatim/compare/v0.10.0...v0.11.0) (2026-12-29)


### Features

* **app:** 회의가 끝난 것 같으면 묻고, 답이 없으면 일시정지하기 ([e73187e](https://github.com/PubCyBerry/Verbatim/commit/e73187e24acde8ae363b7db262537bd8508d0c2e)), refs [#675](https://github.com/PubCyBerry/Verbatim/issues/675)
* **keyboard:** 음성 키보드를 마이크 버튼을 둘러싼 고리로 바꾸고 앱 위에 띄우기 ([0e9bde0](https://github.com/PubCyBerry/Verbatim/commit/0e9bde03d644a4d0297b7f0e30032d910d2f823c)), refs [#676](https://github.com/PubCyBerry/Verbatim/issues/676)
* **keyboard:** 음성 키보드의 고리를 끌거나 던져 왼쪽, 가운데, 오른쪽에 두기 ([7bd2e2e](https://github.com/PubCyBerry/Verbatim/commit/7bd2e2e6d5f7e433fd319a99efd3f8d3cf287c8d)), refs [#676](https://github.com/PubCyBerry/Verbatim/issues/676)
* **keyboard:** 자판을 그대로 둔 채 받아쓰고, 자판과 음성 키보드를 한 번에 바꾸기 ([27a2bc6](https://github.com/PubCyBerry/Verbatim/commit/27a2bc6d34f222c3da1bb0925a4bfdefd344a571)), refs [#666](https://github.com/PubCyBerry/Verbatim/issues/666)
* **keyboard:** 자판의 마이크 버튼을 가운데에 크게 두고, 설정을 하는 일에 따라 묶기 ([5097773](https://github.com/PubCyBerry/Verbatim/commit/5097773233ec34859df9f2536fd8c13d1be2a5a9)), refs [#666](https://github.com/PubCyBerry/Verbatim/issues/666)
* **rewrite:** 고른 글을 "지워"로 지우고, 짧은 부탁을 모델이 알아듣게 풀기 ([03ba579](https://github.com/PubCyBerry/Verbatim/commit/03ba57985de1c9e6f6178245c12a5e1c90b45528)), refs [#666](https://github.com/PubCyBerry/Verbatim/issues/666)


### Bug Fixes

* **screen:** 카드와 줄 위에 놓인 것이 함께 움직이지 않던 것 수정 ([49af53a](https://github.com/PubCyBerry/Verbatim/commit/49af53a472b564eec51a3f0d95ad527054a48587)), refs [#677](https://github.com/PubCyBerry/Verbatim/issues/677)

## [0.10.0](https://github.com/PubCyBerry/Verbatim/compare/v0.9.0...v0.10.0) (2026-12-28)


### Features

* **android:** 다른 앱에서 공유한 음성 파일 받아쓰기 추가 ([c0da542](https://github.com/PubCyBerry/Verbatim/commit/c0da5420adeaec18659c96999e8634e677f4e383))
* **android:** 받아쓰는 동안 앱을 내려도 상태 표시줄에 상태와 멈춤 버튼 보여 주기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **android:** 시스템의 키보드 설정에서 앱의 설정 열기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **android:** 앱 아이콘과 알림 아이콘을 앵무새로 바꾸기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **app:** 고른 음성 파일을 말하는 글과 다투지 않고 받아써 기록으로 남기는 기능 추가 ([ee17df0](https://github.com/PubCyBerry/Verbatim/commit/ee17df06d6bcfc60de2f0da2798b53c43a06cdf0))
* **app:** 기록의 글과 녹음을 다른 앱으로 보내기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **app:** 실행하는 자동 시험을 adb로 멈추는 값 추가 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **app:** 저장한 녹음을 다른 음성 모델로 다시 받아쓰기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **app:** 저장한 녹음을 원하는 자리부터 듣기 ([cb3f2f6](https://github.com/PubCyBerry/Verbatim/commit/cb3f2f64e49ab5d1f5fef757dc33da29eb63ce63)), refs [#618](https://github.com/PubCyBerry/Verbatim/issues/618)
* **asr:** 긴 말 바로 뒤의 짧은 말도 그 끝부분을 함께 듣기 ([6fac793](https://github.com/PubCyBerry/Verbatim/commit/6fac7938de2b8e4c239c0f43f63faa514b6ceb66)), refs [#613](https://github.com/PubCyBerry/Verbatim/issues/613)
* **asr:** 말이 끝나면 고른 음성 모델로 다시 받아써 확정 ([6552ed2](https://github.com/PubCyBerry/Verbatim/commit/6552ed27f498f9eef46e0a726c4e3b9a75b9e36a)), refs [#594](https://github.com/PubCyBerry/Verbatim/issues/594)
* **asr:** 말이 밀리지 않을 만큼만 바로 앞에 한 말을 함께 듣기 ([de422fc](https://github.com/PubCyBerry/Verbatim/commit/de422fcd8c433c64eaa8046878fbaf6c0ceb73fd)), refs [#613](https://github.com/PubCyBerry/Verbatim/issues/613)
* **asr:** 바로 앞에 한 말을 함께 듣고 지금 구간만 받아쓰기 ([e23b9ce](https://github.com/PubCyBerry/Verbatim/commit/e23b9ce28c1db15e604b4021be426967de865ba3)), refs [#613](https://github.com/PubCyBerry/Verbatim/issues/613)
* **asr:** 사전과 기록에서 고친 글을 다음 말의 앞의 글로 사용 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **asr:** 언어가 자동일 때도 짧은 말을 바로 앞에 한 말과 함께 듣기 ([06d27b2](https://github.com/PubCyBerry/Verbatim/commit/06d27b2912be129072ab3db0a3f81227eba4aad9)), refs [#613](https://github.com/PubCyBerry/Verbatim/issues/613)
* **asr:** 한 구간에서 언어가 바뀌면 바뀐 곳에서 나눠 받아쓰기 ([df6f7ae](https://github.com/PubCyBerry/Verbatim/commit/df6f7ae826e3b319926bc43e2b13e72144aafd94)), refs [#209](https://github.com/PubCyBerry/Verbatim/issues/209)
* **audio:** Android의 복호기로 음성 파일을 풀어 16 kHz mono로 바꾸는 기능 추가 ([4b7c61b](https://github.com/PubCyBerry/Verbatim/commit/4b7c61bf272e61cee9ce785b1a2fc0b3e464e10a))
* **autotest:** 시험용 앱에서 기록 하나를 adb로 꺼내기 ([9202f03](https://github.com/PubCyBerry/Verbatim/commit/9202f03a092314d4c8a12c1b25027aec9dc37d9d)), refs [#616](https://github.com/PubCyBerry/Verbatim/issues/616)
* **core:** 기록에서 화자를 합치거나 글의 일부를 다른 화자로 바꾸는 기능 추가 ([c405379](https://github.com/PubCyBerry/Verbatim/commit/c4053793640c8c2bf79093fc0f1d75b70be19d77)), refs [#607](https://github.com/PubCyBerry/Verbatim/issues/607)
* **dictionary:** 다섯 글자 이상인 한 낱말도 소리로 찾음 ([b36b167](https://github.com/PubCyBerry/Verbatim/commit/b36b16766694da4c3d410fee82cc75b56322464a)), refs [#591](https://github.com/PubCyBerry/Verbatim/issues/591)
* **dictionary:** 사전의 이름이 소리가 같은 다른 말로 적히면 고침 ([c9a2f53](https://github.com/PubCyBerry/Verbatim/commit/c9a2f530a0c66bd39da8fe71f1db6b3f55218707)), refs [#591](https://github.com/PubCyBerry/Verbatim/issues/591)
* **dictionary:** 성과 직함으로 된 이름도 소리로 찾음 ([bb5af57](https://github.com/PubCyBerry/Verbatim/commit/bb5af573e7e52c2e46fbeda1b36443a87fe9dbbe)), refs [#591](https://github.com/PubCyBerry/Verbatim/issues/591)
* **engine:** 음성을 30.4초씩 모아 화자를 한꺼번에 구하는 길 추가 ([e7698fb](https://github.com/PubCyBerry/Verbatim/commit/e7698fba79ca514c4f02854d36598a21d76d0e24))
* **keyboard:** 기호 판에서 한/영을 바꾸면 바꾼 언어의 글자 판 열기 ([498b92f](https://github.com/PubCyBerry/Verbatim/commit/498b92f70ee0db83f0c7e6c1d8478fb1fcf360c0)), refs [#640](https://github.com/PubCyBerry/Verbatim/issues/640)
* **keyboard:** 듣는 동안 쉬며 정리한 글을 되돌리는 버튼 추가 ([ee57540](https://github.com/PubCyBerry/Verbatim/commit/ee575406a53ed3f68a67a6a16c850ab98f158e68)), refs [#557](https://github.com/PubCyBerry/Verbatim/issues/557)
* **keyboard:** 마이크를 켠 채 쉴 때도 말한 글 전체를 정리 ([b103d10](https://github.com/PubCyBerry/Verbatim/commit/b103d10c92de95598ae76155d05a02daa8e4ae95)), refs [#557](https://github.com/PubCyBerry/Verbatim/issues/557)
* **keyboard:** 말한 글에서 문장 끝의 마침표와 느낌표 빼기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **keyboard:** 천지인의 키를 높이고 네 열의 폭을 같게 하기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **npu:** Nano와 Qwen3-ASR의 NPU용 encoder를 앱에서 받기 ([e4e54b5](https://github.com/PubCyBerry/Verbatim/commit/e4e54b51a7daca85d3587dc905e315fcf0cc556f)), refs [#49](https://github.com/PubCyBerry/Verbatim/issues/49)
* **polish:** 맺은 문장까지의 길이를 재는 함수 추가 ([2faffca](https://github.com/PubCyBerry/Verbatim/commit/2faffca10433a660e4620ce9121131d33c51afd6)), refs [#557](https://github.com/PubCyBerry/Verbatim/issues/557)
* **records:** 앱에서 말한 소리를 녹음 파일로 저장하고 기록과 함께 지우기 ([fe94e84](https://github.com/PubCyBerry/Verbatim/commit/fe94e84e4bd89d015eee9b01cedc2c94d1c757e2)), refs [#618](https://github.com/PubCyBerry/Verbatim/issues/618)
* **refine:** 두 사람의 말이 섞인 구간에서도 쉰 자리의 마침표 빼기 ([da4e3db](https://github.com/PubCyBerry/Verbatim/commit/da4e3db56111e3b4606e7406cc09fe5c5935224d)), refs [#626](https://github.com/PubCyBerry/Verbatim/issues/626)
* **refine:** 말을 쉰 자리에 찍힌 마침표 빼기 ([4bdb34e](https://github.com/PubCyBerry/Verbatim/commit/4bdb34e9057732e75b0f4b16aa4870f796fd876b)), refs [#626](https://github.com/PubCyBerry/Verbatim/issues/626)
* **refine:** 여러 명이 말한 기록에서 뜻이 있는 말로도 쓰는 군말 빼기 ([36e7a72](https://github.com/PubCyBerry/Verbatim/commit/36e7a7202f18ceaa39405d168fc5bda2df1bca65)), refs [#608](https://github.com/PubCyBerry/Verbatim/issues/608)
* **refine:** 하다 만 낱말과 더듬어 되풀이한 말 더 빼기 ([23c9dc3](https://github.com/PubCyBerry/Verbatim/commit/23c9dc3bdb144596e584335d1b70e2d6066b8c00)), refs [#608](https://github.com/PubCyBerry/Verbatim/issues/608)
* **screen:** 글 위에서 녹음을 듣는 줄과 "여기부터 듣기" 추가 ([ee0317d](https://github.com/PubCyBerry/Verbatim/commit/ee0317d5178d6456338cf0f380c0d8166637424b)), refs [#618](https://github.com/PubCyBerry/Verbatim/issues/618)
* **screen:** 글을 고르며 화면의 끝까지 끌면 글이 따라 움직이게 함 ([bb1e264](https://github.com/PubCyBerry/Verbatim/commit/bb1e264c342e5492c2aaf9b3ae24ed0603ace0ef)), refs [#110](https://github.com/PubCyBerry/Verbatim/issues/110)
* **screen:** 기록에서 같은 말이 여러 가지로 적힌 곳 찾기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **screen:** 기록에서 화자를 합치고, 문단이나 그 뒤의 글을 다른 화자로 바꾸는 창 추가 ([d781dac](https://github.com/PubCyBerry/Verbatim/commit/d781dac8dae08f8db0e473704dd7dcba4be27b15)), refs [#607](https://github.com/PubCyBerry/Verbatim/issues/607)
* **screen:** 기록을 다시 정리하고 되돌리기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **screen:** 기록을 메신저의 대화처럼 보여 주기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **screen:** 기록의 글을 고치고, 비슷하게 잘못 적힌 곳을 함께 고치기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **screen:** 기록의 목록에서 길게 누르면 복사, 보내기, 지우기를 보여 주기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **screen:** 내 목소리로 음성 모델을 견주는 화면 추가 ([6dc39e4](https://github.com/PubCyBerry/Verbatim/commit/6dc39e4ecaaaab5e1952b547ed4c9afe04bcf7d1)), refs [#601](https://github.com/PubCyBerry/Verbatim/issues/601)
* **screen:** 메모리가 모자랄 때 쓸 언어 모델로 Raon-1 nano 안내 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **screen:** 음성 파일을 고르고, 진행을 보고, 멈추는 화면 추가 ([c14dbac](https://github.com/PubCyBerry/Verbatim/commit/c14dbacd332e4cbb0dd23c4992667b264dad249c))
* **settings:** "녹음도 저장" 스위치와 녹음을 저장하는 까닭의 기록 추가 ([84f60b6](https://github.com/PubCyBerry/Verbatim/commit/84f60b6e888969baccfa9c02676096963d7e4c92)), refs [#618](https://github.com/PubCyBerry/Verbatim/issues/618)
* **settings:** 글 다듬기의 세 설정을 "자동 포맷" 하나로 통합 ([311fdd4](https://github.com/PubCyBerry/Verbatim/commit/311fdd461de0971de0cf005604e7add9cb320ac1)), refs [#554](https://github.com/PubCyBerry/Verbatim/issues/554)
* WebView 없이 그리는 화면을 기본으로 변경 ([56c73fc](https://github.com/PubCyBerry/Verbatim/commit/56c73fcd2ee54b1b8b6fec2d9940c7a0d98c6960)), refs [#112](https://github.com/PubCyBerry/Verbatim/issues/112)
* 꺼냈다가 그만둔 말을 남기고 저절로 뺀 말의 알림 제거 ([6674073](https://github.com/PubCyBerry/Verbatim/commit/6674073f47d5895aeed4dd98727176555ab2947b)), refs [#554](https://github.com/PubCyBerry/Verbatim/issues/554)


### Bug Fixes

* **app:** 고친 자리가 글과 맞지 않는 기록을 열면 앱이 종료되던 문제 수정 ([25de1c2](https://github.com/PubCyBerry/Verbatim/commit/25de1c2116fd0489c308f1087a36cf8257db28d1)), refs [#577](https://github.com/PubCyBerry/Verbatim/issues/577)
* **app:** 데이터를 보내지 않는 파일도 멈출 수 있게 하고, 사본의 크기를 4 GB로 제한 ([ddb1a8e](https://github.com/PubCyBerry/Verbatim/commit/ddb1a8e0364cdea0702f6eb3db50c36835ae0f58))
* **app:** 마침을 눌러도 말끝까지 듣기 ([b474a4d](https://github.com/PubCyBerry/Verbatim/commit/b474a4dd0fea498798648659355df65fe7845aee)), refs [#590](https://github.com/PubCyBerry/Verbatim/issues/590)
* **app:** 말하는 동안 구한 화자를 받아쓰기가 끝난 뒤 덮지 않게 수정 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **app:** 언어 모델로 글을 고치는 동안 음성 파일 받아쓰기를 쉬고, 파일의 구간을 파일에서의 자리로 적기 ([4399f01](https://github.com/PubCyBerry/Verbatim/commit/4399f0199c1331367481191b88a8efe4fddf36e0))
* **app:** 첫 소리가 들어온 뒤에 듣는 중으로 보이기 ([5312de2](https://github.com/PubCyBerry/Verbatim/commit/5312de2b190dd3e2005b34ce40958e0191d8fb3d)), refs [#590](https://github.com/PubCyBerry/Verbatim/issues/590)
* **asr:** NPU에서는 앞에 한 말을 28초까지 함께 듣기 ([7f97374](https://github.com/PubCyBerry/Verbatim/commit/7f9737448bd9ba24945eef4c6dc4e071d773c13b)), refs [#613](https://github.com/PubCyBerry/Verbatim/issues/613)
* **asr:** 다시 받아쓰는 동안 보내거나 키보드를 닫으면 말의 뒷부분이 빠지던 문제 수정 ([8d91844](https://github.com/PubCyBerry/Verbatim/commit/8d91844272bafbcd4cc3f2655673c85a58298589)), refs [#594](https://github.com/PubCyBerry/Verbatim/issues/594)
* **asr:** 새 말이 시작되면 다시 받아쓰기를 멈추고 처음 글로 확정 ([0b03785](https://github.com/PubCyBerry/Verbatim/commit/0b03785e25f83f6acc9e9def0ff99e8e5cf8a41e)), refs [#594](https://github.com/PubCyBerry/Verbatim/issues/594)
* **asr:** 앞에 한 말과 함께 들을 때 단어의 시각이 빠지거나 언어가 섞일 수 있던 문제 수정 ([05ebb57](https://github.com/PubCyBerry/Verbatim/commit/05ebb57b3fe2489aa1faa71d32b7c9f0b5cac819)), refs [#613](https://github.com/PubCyBerry/Verbatim/issues/613)
* **asr:** 한국어 뒤에 짧게 한 영어가 한국어로 기록되던 문제 수정 ([bd3d6a4](https://github.com/PubCyBerry/Verbatim/commit/bd3d6a45cd8f80d80b92a0e4630c3353e70a46bf)), refs [#653](https://github.com/PubCyBerry/Verbatim/issues/653)
* **compare:** 견줄 말의 앞뒤가 잘리고 말할 때마다 모델을 여는 시간이 되풀이되던 문제 수정 ([4430c04](https://github.com/PubCyBerry/Verbatim/commit/4430c046bfc2cdea9ee0feba5f26adada075b625)), refs [#601](https://github.com/PubCyBerry/Verbatim/issues/601)
* **compare:** 말하기를 누르자마자 화면을 가리면 가려진 채로 마이크가 켜질 수 있던 문제 수정 ([f8d0f1e](https://github.com/PubCyBerry/Verbatim/commit/f8d0f1ea2967746fbed76227c7f8639722683041)), refs [#601](https://github.com/PubCyBerry/Verbatim/issues/601)
* **core:** 겹쳐서 길게 한 말이 앞사람의 글이 되던 문제 수정 ([6119d87](https://github.com/PubCyBerry/Verbatim/commit/6119d87c2343e43e6aef8c847b6aeeedf8bef68b)), refs [#606](https://github.com/PubCyBerry/Verbatim/issues/606)
* **core:** 문장 중간의 한두 낱말만 다른 화자로 나뉘던 문제 수정 ([c85d5f6](https://github.com/PubCyBerry/Verbatim/commit/c85d5f64e4c55bbca370af97f5e5992c3955ee52)), refs [#606](https://github.com/PubCyBerry/Verbatim/issues/606)
* **dictionary:** 다르게 적힌 낱말이 흔한 말이면 소리로 고치지 않음 ([7e1fa60](https://github.com/PubCyBerry/Verbatim/commit/7e1fa60febd1ee40de7f20a8762c126e22879135)), refs [#591](https://github.com/PubCyBerry/Verbatim/issues/591)
* **dictionary:** 회사 이름을 성과 직함으로 보지 않음 ([98b35de](https://github.com/PubCyBerry/Verbatim/commit/98b35de078db7b754eb8fa4fad94d5822e645529)), refs [#591](https://github.com/PubCyBerry/Verbatim/issues/591)
* **keyboard:** Android 17에서 받아쓰는 도중에 화면을 돌리면 듣기가 끝나던 문제 수정 ([1f0e078](https://github.com/PubCyBerry/Verbatim/commit/1f0e07893136304dc910892105c582269bd7cd89)), refs [#469](https://github.com/PubCyBerry/Verbatim/issues/469)
* **keyboard:** 그림을 받는다고 알리지 않는 입력란에서도 복사한 그림을 붙여넣게 함 ([c9c0081](https://github.com/PubCyBerry/Verbatim/commit/c9c0081304ebf87ff488910280327c294786a8a9)), refs [#569](https://github.com/PubCyBerry/Verbatim/issues/569)
* **keyboard:** 글 파일의 주소를 붙여넣을 때 고른 글을 남기기 ([d102379](https://github.com/PubCyBerry/Verbatim/commit/d10237941443a556dfc7b53a790cb39032567f11)), refs [#612](https://github.com/PubCyBerry/Verbatim/issues/612)
* **keyboard:** 글을 고른 채 그림을 받는 칸에 링크를 붙여넣기 ([914710c](https://github.com/PubCyBerry/Verbatim/commit/914710c332dfb586b339cdb9e3fa2b884de3d023)), refs [#612](https://github.com/PubCyBerry/Verbatim/issues/612)
* **keyboard:** 글을 바꾸는 도중에 앱이 멈추면 보이던 말이 없어질 수 있던 문제 수정 ([fab43ef](https://github.com/PubCyBerry/Verbatim/commit/fab43efedc959b9f5caf14b97938dd43bb4a4ebf)), refs [#589](https://github.com/PubCyBerry/Verbatim/issues/589)
* **keyboard:** 넓은 화면에서 천지인의 키가 늘어지지 않게 하고, 가려지지 않은 창의 여백을 줄임 ([6e6c679](https://github.com/PubCyBerry/Verbatim/commit/6e6c67933a35f00e4d46c741dbe6e39efc3798a7)), refs [#160](https://github.com/PubCyBerry/Verbatim/issues/160)
* **keyboard:** 말하기 전에 커서를 옮기면 최종 글이 들어가지 않을 수 있던 문제 수정 ([32e55da](https://github.com/PubCyBerry/Verbatim/commit/32e55dad9cb4be47148697272b42f626ea2ea51d)), refs [#549](https://github.com/PubCyBerry/Verbatim/issues/549)
* **keyboard:** 말하는 도중에 커서를 같은 낱말의 뒤로 옮기면 있던 낱말이 바뀌던 문제 수정 ([c883e49](https://github.com/PubCyBerry/Verbatim/commit/c883e493ca3458e7abc0b77714a31061c6cec6e1)), refs [#549](https://github.com/PubCyBerry/Verbatim/issues/549)
* **keyboard:** 쉬며 정리한 글을 넣는 순간 앱이 늦으면 말이 빠질 수 있던 문제 수정 ([38c8d3c](https://github.com/PubCyBerry/Verbatim/commit/38c8d3cf3e41649f9f6cfe7f5b9fad558e06cff7)), refs [#557](https://github.com/PubCyBerry/Verbatim/issues/557)
* **keyboard:** 앱이 넣은 글을 늦게 반영하면 커서를 옮긴 것을 모를 수 있던 문제 수정 ([bd3aac9](https://github.com/PubCyBerry/Verbatim/commit/bd3aac96484d9ceb8681d3e27fc6a2cfe2082d6f)), refs [#549](https://github.com/PubCyBerry/Verbatim/issues/549)
* **keyboard:** 앱이 답하지 않거나 글을 짧게 줄 때 최종 글이 빠질 수 있던 문제 수정 ([2cc058a](https://github.com/PubCyBerry/Verbatim/commit/2cc058a49a95f3742f81b5deb5edb94454ae1030)), refs [#549](https://github.com/PubCyBerry/Verbatim/issues/549)
* **keyboard:** 정리한 글이 들어갔는지 기다리는 동안 마이크나 키를 누르면 그사이에 한 말이 빠지던 문제 수정 ([64772c9](https://github.com/PubCyBerry/Verbatim/commit/64772c95255340dcd39881dbd6f28310be697367)), refs [#557](https://github.com/PubCyBerry/Verbatim/issues/557)
* **keyboard:** 키보드를 고르는 창에 Verbatim이 한 줄만 나오게 함 ([45adb1a](https://github.com/PubCyBerry/Verbatim/commit/45adb1a3b9fafccb10b080b131a9adfd6dc21d1d)), refs [#87](https://github.com/PubCyBerry/Verbatim/issues/87)
* **keyboard:** 판을 움직임 없이 바로 바꿔 키가 깜박이지 않게 함 ([d756bbc](https://github.com/PubCyBerry/Verbatim/commit/d756bbca68143158656d032b47bb16706bc2dd12)), refs [#639](https://github.com/PubCyBerry/Verbatim/issues/639)
* **polish:** 까닭을 대며 바꾼 말을 정리하고 조사 없는 이름과 영어의 그만둔 말을 남김 ([0914313](https://github.com/PubCyBerry/Verbatim/commit/09143132d47a3639794b0d98bf182758b8ab0bfa)), refs [#570](https://github.com/PubCyBerry/Verbatim/issues/570)
* **polish:** 말을 맺기 전에 까닭을 대고 바꾼 말을 새로 정한 말로 이음 ([d235716](https://github.com/PubCyBerry/Verbatim/commit/d23571627edf2c1d2d57370d89c5ccd2ee513e45)), refs [#570](https://github.com/PubCyBerry/Verbatim/issues/570)
* **polish:** 시작과 끝, 타고 내리는 곳을 바꾼 말로 잇지 않음 ([3221c4d](https://github.com/PubCyBerry/Verbatim/commit/3221c4dd76c3ed507f90039cbf6fe5127b8b8353)), refs [#570](https://github.com/PubCyBerry/Verbatim/issues/570)
* **refine:** 번호로 시작하는 차례를 목록으로 적기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **screen:** 구간 창의 글을 고르면 고른 부분의 색이 보이지 않던 문제 수정 ([e497d56](https://github.com/PubCyBerry/Verbatim/commit/e497d567037e2c3afc3751327f9e85d8abd9ce4b)), refs [#552](https://github.com/PubCyBerry/Verbatim/issues/552)
* **screen:** 긴 글이 바뀌었을 때 폭을 끝없이 다시 재며 옛 글을 보여 주던 문제 수정 ([fffff6f](https://github.com/PubCyBerry/Verbatim/commit/fffff6f2efc7e7d550adfc59d217750aa05b06cf)), refs [#642](https://github.com/PubCyBerry/Verbatim/issues/642)
* **screen:** 다른 페이지에 가려진 동안 늘거나 줄어든 기록이 목록에 보이지 않던 문제 수정 ([65270b4](https://github.com/PubCyBerry/Verbatim/commit/65270b4531a39ae36d8a4adcac82566c769a6951)), refs [#572](https://github.com/PubCyBerry/Verbatim/issues/572)
* **screen:** 다른 페이지에 가려진 동안 온 찾기 결과가 버려지던 문제 수정 ([3bcec47](https://github.com/PubCyBerry/Verbatim/commit/3bcec47cf1cc78371d49cc49ba45bc17bc2babc5))
* **screen:** 새 화면에서 오른쪽에서 왼쪽으로 쓰는 글이 거꾸로 그려지는 문제 수정 ([fd802e9](https://github.com/PubCyBerry/Verbatim/commit/fd802e9f399ba41bb8102a1e364d04e41e73be43)), refs [#551](https://github.com/PubCyBerry/Verbatim/issues/551)
* **screen:** 아래로 스크롤해 둔 목록이 많이 짧아지면 비어 보이던 문제 수정 ([e90d6e4](https://github.com/PubCyBerry/Verbatim/commit/e90d6e4b37edf37d1bc1edd3370df9488d08dd2b)), refs [#574](https://github.com/PubCyBerry/Verbatim/issues/574)
* **screen:** 화면 낭독기가 이름 없는 것을 읽지 않게 하기 ([2c356b7](https://github.com/PubCyBerry/Verbatim/commit/2c356b7bc599691835c75da1fb0b7bcf4915a85d)), refs [#590](https://github.com/PubCyBerry/Verbatim/issues/590)
* **settings:** 언어 모델로 더 정리하는 것은 음성 키보드에서만 한다고 적음 ([5a7171d](https://github.com/PubCyBerry/Verbatim/commit/5a7171da74e621589fbc418d30f18cbcf680204f)), refs [#611](https://github.com/PubCyBerry/Verbatim/issues/611)
* **ui:** 앱을 켤 때마다 마이크 버튼이 막대만 하게 나타났다가 줄어들던 문제 수정 ([9d40480](https://github.com/PubCyBerry/Verbatim/commit/9d404806f3da025f0055852e37c4accb0a7b7b70)), refs [#547](https://github.com/PubCyBerry/Verbatim/issues/547)
* **writer:** 메모리가 남아 있는데도 언어 모델을 열지 않던 문제 수정 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* 모델을 여는 동안 마이크를 눌러도 바로 듣고 첫마디부터 받아쓰게 함 ([399ec92](https://github.com/PubCyBerry/Verbatim/commit/399ec9200fcf4173c81af7b81e5a2371313d64ff))


### Performance Improvements

* **app:** 오래 이어지는 받아쓰기에서 중간 결과를 드물게 뽑기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **app:** 음성 파일의 말을 28초까지 묶어 전사하기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* **asr:** 말하는 동안 앞 구간의 음성을 되풀이해 복사하지 않기 ([188f128](https://github.com/PubCyBerry/Verbatim/commit/188f1280242d9281442aad4ea6d901d6b7918d94)), refs [#613](https://github.com/PubCyBerry/Verbatim/issues/613)
* **npu:** 앱이 받는 NPU용 encoder의 구성을 표에 추가 ([ee2d226](https://github.com/PubCyBerry/Verbatim/commit/ee2d226fc8570df6396a7d53eed909964116942f)), refs [#576](https://github.com/PubCyBerry/Verbatim/issues/576)
* **screen:** 받아쓰는 동안 손을 대지 않으면 화면을 덜 그리기 ([eaa6ab1](https://github.com/PubCyBerry/Verbatim/commit/eaa6ab1627183b32e28831ed504cb99ad6222db8))
* 받아쓰기 기록이 많아도 앱과 음성 키보드가 늦게 켜지지 않게 함 ([a05e90f](https://github.com/PubCyBerry/Verbatim/commit/a05e90ff7923427fd60164de814822459a0636b4)), refs [#544](https://github.com/PubCyBerry/Verbatim/issues/544)

## [0.9.0](https://github.com/PubCyBerry/Verbatim/compare/v0.8.0...v0.9.0) (2026-12-27)


### Features

* **app:** 새 화면의 입력란, 글 고르기, 화면 낭독기 ([f7633c7](https://github.com/PubCyBerry/Verbatim/commit/f7633c795b768d1cedda31a1f64e20a4a19c4e78))
* **core:** 되풀이하거나 고쳐 시작한 말을 뺀 답을 받고, 함께 빠진 뜻 있는 말은 되살림 ([23e7e62](https://github.com/PubCyBerry/Verbatim/commit/23e7e62a8dc3c31861cf5acc6dbbb8d0eb24eb0e)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 두 번 말한 것 가운데 뒤의 것을 남긴 모델의 답을 넣고 알림 ([3f90d70](https://github.com/PubCyBerry/Verbatim/commit/3f90d700f4b439df53fdf5648132c4f6a211f22f)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 말하다 고쳐 시작한 글에서 버린 앞의 토막을 빼고, 되살린 말로 없는 문장을 만들지 않음 ([5ab7538](https://github.com/PubCyBerry/Verbatim/commit/5ab7538e635917eb9ce4527ca835fb7fbed02895)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 바꾼 말인지를 말의 짜임으로 가려 넣고 알림 ([6dd8f25](https://github.com/PubCyBerry/Verbatim/commit/6dd8f25a3b456396d159780893c9bf1a898fb372)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 부호 없이 같은 이름으로 다시 시작한 말의 앞을 뺀 답을 넣고 알림 ([95853c8](https://github.com/PubCyBerry/Verbatim/commit/95853c804d3ab0fca524553a2863cd8390380750)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 사실을 옮긴 말로 끝난 글에서 앞의 이름을 뺀 답을 넣고 알림 ([e100d71](https://github.com/PubCyBerry/Verbatim/commit/e100d71338ffdc8645dd82fad3ba3ed49d277141)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 언어 모델이 정리한 답의 확인을 목록, 단계, 마음을 바꾼 말까지 넓힘 ([4bc8410](https://github.com/PubCyBerry/Verbatim/commit/4bc8410595375f7f5936770bede67b78f79ae636)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 여러 낱말을 같은 차례로 다시 말한 앞의 토막을 빼면 알리고, "잠깐" 뒤에서 부탁이 조용히 빠지지 않게 함 ([65555b6](https://github.com/PubCyBerry/Verbatim/commit/65555b66fad11fdfbc21b5fcda492fc0f0c3c8ea)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 이어 말한 것에서 하나를 빼는 지시를 규칙으로 처리 ([fd21b72](https://github.com/PubCyBerry/Verbatim/commit/fd21b726ec86c18d57d09d63b408188cc5d44e8a)), refs [#73](https://github.com/PubCyBerry/Verbatim/issues/73)
* **core:** 자주 쓰는 글을 저장하고 부르는 말로 찾음 ([e9fa7c5](https://github.com/PubCyBerry/Verbatim/commit/e9fa7c55aa6234d886b3f69f6c64de648feaff44)), refs [#76](https://github.com/PubCyBerry/Verbatim/issues/76)
* **core:** 저절로 다듬은 글을 받아들일지 정하는 확인과 지시문 추가 ([08699ef](https://github.com/PubCyBerry/Verbatim/commit/08699ef822c710dfee93da9a543a85f1537f0a85)), refs [#257](https://github.com/PubCyBerry/Verbatim/issues/257)
* **core:** 정리하는 규칙과 답의 확인에서 난 panic이면 그 결과만 버림 ([4bcab9b](https://github.com/PubCyBerry/Verbatim/commit/4bcab9b1287a088fca59050e1587491813cb1552))
* **core:** 한국어 지시문에 군말을 빼는 보기를 더하고, 마음을 바꾼 말에만 안내를 붙임 ([432efd9](https://github.com/PubCyBerry/Verbatim/commit/432efd91e25603a01d9a180e27095b38cc3bc0b8)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **keyboard:** 거둔 말인지 확신할 수 없는 답을 넣고 뺀 말을 알림 ([1d7dc9e](https://github.com/PubCyBerry/Verbatim/commit/1d7dc9efa4225e0a77c0c2ebc26bb4d2241676ee)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **keyboard:** 고르지 않고 고칠 때 커서가 있는 줄 전체를 고침 ([ad258d3](https://github.com/PubCyBerry/Verbatim/commit/ad258d35850fbbcf8b323a8d9b1e2f65c0971020)), refs [#251](https://github.com/PubCyBerry/Verbatim/issues/251)
* **keyboard:** 고치기 버튼을 비밀번호가 아닌 모든 입력란에서 보여 줌 ([f90d136](https://github.com/PubCyBerry/Verbatim/commit/f90d136c9c97ce9535af95434e7c8731da872d77)), refs [#251](https://github.com/PubCyBerry/Verbatim/issues/251)
* **keyboard:** 글자 판이 열려 있어도 말이 끝나면 글을 정리 ([c9d7f91](https://github.com/PubCyBerry/Verbatim/commit/c9d7f9182ee33e6b9ebbfe4c0ca9fd65f598cea5)), refs [#349](https://github.com/PubCyBerry/Verbatim/issues/349)
* **keyboard:** 기호 판의 줄 수와 자리를 글자 판과 같게 맞추고 숫자 줄을 기본으로 켬 ([91ecb0b](https://github.com/PubCyBerry/Verbatim/commit/91ecb0b3206863cd43cc52e6942d30602935bd24)), refs [#258](https://github.com/PubCyBerry/Verbatim/issues/258)
* **keyboard:** 낱말 목록과 손 전체의 치우침으로 키의 경계를 더 잘 맞힘 ([92cb245](https://github.com/PubCyBerry/Verbatim/commit/92cb2459ae8cc281f73a315268323959791319ff)), refs [#334](https://github.com/PubCyBerry/Verbatim/issues/334)
* **keyboard:** 띄어쓰기를 민 거리와 시간을 로그에 남김 ([58dc45c](https://github.com/PubCyBerry/Verbatim/commit/58dc45ce8c99f9975a21ded5e8d27d16133bb45f)), refs [#330](https://github.com/PubCyBerry/Verbatim/issues/330)
* **keyboard:** 띄어쓰기를 옆으로 밀어 한글과 영문을 바꾸고, 입력을 돕는 설정 둘을 더함 ([d2c766b](https://github.com/PubCyBerry/Verbatim/commit/d2c766b192f560bc36389b59e0531d8450e88fe7)), refs [#330](https://github.com/PubCyBerry/Verbatim/issues/330)
* **keyboard:** 말을 마친 직후에도 붙여넣기 버튼을 지우기 버튼 옆에 둠 ([f0acc19](https://github.com/PubCyBerry/Verbatim/commit/f0acc19652a002883eaefb02bd7939ea369e7efd)), refs [#294](https://github.com/PubCyBerry/Verbatim/issues/294)
* **keyboard:** 말이 끝나면 이번에 말한 글 전체를 한 번 정리 ([bf15549](https://github.com/PubCyBerry/Verbatim/commit/bf15549c771f4012c63f99ffaa7001749d5a6fbd)), refs [#365](https://github.com/PubCyBerry/Verbatim/issues/365) [#366](https://github.com/PubCyBerry/Verbatim/issues/366) [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **keyboard:** 말이 끝난 글을 언어 모델이 저절로 다듬음 ([6e19c03](https://github.com/PubCyBerry/Verbatim/commit/6e19c03b4d5ee6edbd808cdd807d261ab4d7fa79)), refs [#257](https://github.com/PubCyBerry/Verbatim/issues/257) [#278](https://github.com/PubCyBerry/Verbatim/issues/278)
* **keyboard:** 밀기, 길게 누르는 시간, 지우기 속도, 진동 세기를 고르는 설정 추가 ([cbb2a73](https://github.com/PubCyBerry/Verbatim/commit/cbb2a731789340de039474ddb7464d41da8875db)), refs [#252](https://github.com/PubCyBerry/Verbatim/issues/252)
* **keyboard:** 배운 낱말이 없어도 자주 쓰는 한국어와 영어 낱말을 제안 ([0617e12](https://github.com/PubCyBerry/Verbatim/commit/0617e121c9ee23fb2a809e06b5f98fd9f91985fd)), refs [#141](https://github.com/PubCyBerry/Verbatim/issues/141)
* **keyboard:** 부르는 말만 말하면 자주 쓰는 글을 넣음 ([3abfd57](https://github.com/PubCyBerry/Verbatim/commit/3abfd57962d6722c4b008b04c924407a4cab3fab)), refs [#76](https://github.com/PubCyBerry/Verbatim/issues/76)
* **keyboard:** 삼성 휴대폰의 "일반" 설정에 "Verbatim 설정"이 나오지 않게 함 ([db37101](https://github.com/PubCyBerry/Verbatim/commit/db37101392e16962d09083c49c9307a7b3bc7b65)), refs [#329](https://github.com/PubCyBerry/Verbatim/issues/329)
* **keyboard:** 숫자 줄을 켠 한글 쿼티에서 길게 누르면 된소리와 ㅒ, ㅖ가 먼저 나오게 함 ([c897c51](https://github.com/PubCyBerry/Verbatim/commit/c897c51513007e46f4daa7e0619cdafac5a0b493)), refs [#335](https://github.com/PubCyBerry/Verbatim/issues/335)
* **keyboard:** 어느 입력란에서나 말한 글의 끝 마침표를 넣지 않음 ([1812d5b](https://github.com/PubCyBerry/Verbatim/commit/1812d5b5464f9f3728c853391f7a0a0c2933ec58)), refs [#257](https://github.com/PubCyBerry/Verbatim/issues/257)
* **keyboard:** 연필로 고친 답을 묻지 않고 넣은 뒤 알림 ([3fa4cc0](https://github.com/PubCyBerry/Verbatim/commit/3fa4cc01a16a698338c82540a17a89e911a5aaab)), refs [#71](https://github.com/PubCyBerry/Verbatim/issues/71)
* **keyboard:** 음성 키보드를 다루다 난 panic이 앱을 끝내지 않고 받아쓰기만 끝나게 함 ([ea69d72](https://github.com/PubCyBerry/Verbatim/commit/ea69d723bde179253b618cb2c46fe2253c9a6cf2)), refs [#443](https://github.com/PubCyBerry/Verbatim/issues/443)
* **keyboard:** 저절로 정리된 목록 뒤에 길게 이어 말한 글도 따로 정리 ([513ab05](https://github.com/PubCyBerry/Verbatim/commit/513ab050480ecfa1369032ec400f0aa2fd1fcb7a)), refs [#353](https://github.com/PubCyBerry/Verbatim/issues/353) [#364](https://github.com/PubCyBerry/Verbatim/issues/364) [#367](https://github.com/PubCyBerry/Verbatim/issues/367) [#368](https://github.com/PubCyBerry/Verbatim/issues/368)
* **keyboard:** 전사가 끝난 글을 확정하기 전에 다듬는 단계와, 언제 묻고 확정할지 정하는 상태 추가 ([f2125da](https://github.com/PubCyBerry/Verbatim/commit/f2125dab2171e2881cf798c620a6b675ed917db3)), refs [#257](https://github.com/PubCyBerry/Verbatim/issues/257)
* **keyboard:** 전에 저장한 설정에서도 숫자 줄을 한 번 켬 ([6db4a82](https://github.com/PubCyBerry/Verbatim/commit/6db4a82ad0f151b8bf25a3d07bb4a4177812e888)), refs [#258](https://github.com/PubCyBerry/Verbatim/issues/258)
* **keyboard:** 찍은 화면을 클립보드에 넣고 붙여넣기 버튼으로 넣음 ([f46ef3c](https://github.com/PubCyBerry/Verbatim/commit/f46ef3c580d88e61cea956645fead6d8ab13501a)), refs [#259](https://github.com/PubCyBerry/Verbatim/issues/259)
* **keyboard:** 처음 쓸 때부터 키의 경계를 누른 글자를 맞힘 ([d356dc5](https://github.com/PubCyBerry/Verbatim/commit/d356dc53249440f87002e2479f393ae4ad4dd427)), refs [#334](https://github.com/PubCyBerry/Verbatim/issues/334)
* **keyboard:** 쿼티의 띄어쓰기를 넓히고 마이크를 위쪽 줄로 옮김 ([1ec8e54](https://github.com/PubCyBerry/Verbatim/commit/1ec8e54c03b77cfd67fc721654bd8b559b62ab7d)), refs [#328](https://github.com/PubCyBerry/Verbatim/issues/328)
* **keyboard:** 키 진동을 강하게 하고, 지우기를 누르는 동안 이어지게 하고, 기호 판의 이모지 키 제거 ([1e60d48](https://github.com/PubCyBerry/Verbatim/commit/1e60d48b534179ce7b4524e4cff2e0f7d06f9b8b)), refs [#253](https://github.com/PubCyBerry/Verbatim/issues/253)
* **nn:** Cohere Transcribe 2가 되풀이에 빠져도 그 뒤에 한 말을 이어 적음 ([8aa23d3](https://github.com/PubCyBerry/Verbatim/commit/8aa23d31d108d95b935d16910baceda0f3629b99)), refs [#475](https://github.com/PubCyBerry/Verbatim/issues/475)
* **polish:** 거둔다는 신호가 있고 새로 정한 말이 모두 남은 답을 넣고 알림 ([8847efd](https://github.com/PubCyBerry/Verbatim/commit/8847efd4d0fc5ce9d49e76764fa6efdd0222b4f7)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 모델이 다르게 적은 같은 수를 말한 글의 표기로 넣음 ([b97e2a2](https://github.com/PubCyBerry/Verbatim/commit/b97e2a2ce6399b2ad6fabde2094f26d477232c6c)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 바로 앞에서 한 말을 되풀이한 낱말을 뺀 답을 넣고 알림 ([c910a81](https://github.com/PubCyBerry/Verbatim/commit/c910a815074c5f1520fc5beedbef7a2a39799977)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 신호가 없어도 같은 틀에서 한 자리만 다시 정한 답을 넣고 알림 ([4dd3279](https://github.com/PubCyBerry/Verbatim/commit/4dd327976f959bdad0ca86ec5bb5a7de00971d40)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 앞에서 말한 것을 "말고"로 다시 불러 바꾼 답을 넣고 알림 ([34b0f27](https://github.com/PubCyBerry/Verbatim/commit/34b0f27ac8fd64f4b40bcd96e1118f27a929c487)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 정리한 글에서 말한 사실이 그대로인지 보는 확인 추가 ([8b7a2a2](https://github.com/PubCyBerry/Verbatim/commit/8b7a2a2e9499b8c299e379661d8871778f9fb7a2)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **refine:** 말끝만으로 묻는 말인 문장의 마침표를 물음표로 고침 ([ec82bf5](https://github.com/PubCyBerry/Verbatim/commit/ec82bf54978afe51546687c470c94dafe7584edb)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **screen:** 새 화면의 사전 페이지에도 자주 쓰는 글을 더함 ([35cde53](https://github.com/PubCyBerry/Verbatim/commit/35cde53f323a0aca832d821205308321cc2e6727)), refs [#76](https://github.com/PubCyBerry/Verbatim/issues/76)
* **ui:** 사전 페이지에서 자주 쓰는 글을 넣고 고치고 지움 ([ee5739c](https://github.com/PubCyBerry/Verbatim/commit/ee5739cee49af8588f87a3257acce66c91588da3)), refs [#76](https://github.com/PubCyBerry/Verbatim/issues/76)
* **writer:** 받아쓴 글을 목록, 단계, 편지로 나누고 마지막에 정한 것만 남기게 함 ([9930a77](https://github.com/PubCyBerry/Verbatim/commit/9930a77c23f4289738b8f9a5212be978bcd6eb43)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **writer:** 언어 모델의 큰 embedding이 상했는지 답한 뒤에 7일마다 확인하고 알림 ([fbab358](https://github.com/PubCyBerry/Verbatim/commit/fbab35836fefff38b0738c64e190732692607652)), refs [#309](https://github.com/PubCyBerry/Verbatim/issues/309)
* 모델이 한도에서 멈춘 구간에 뒤가 빠졌거나 틀렸을 수 있다고 알림 ([64a9aa0](https://github.com/PubCyBerry/Verbatim/commit/64a9aa0fa096a2fdd51cbb4891dc640e1b640262)), refs [#495](https://github.com/PubCyBerry/Verbatim/issues/495)
* 새 화면의 설명에서 아직 되지 않는다는 말을 뺌 ([14e5e16](https://github.com/PubCyBerry/Verbatim/commit/14e5e16301ce6b6966f93eac5c4d9ef4fa327f6e)), refs [#109](https://github.com/PubCyBerry/Verbatim/issues/109)
* 설정에 "제스처 및 피드백" 추가 ([b50ea4b](https://github.com/PubCyBerry/Verbatim/commit/b50ea4b838340dd8c74868fbb44402d8a4d62418)), refs [#252](https://github.com/PubCyBerry/Verbatim/issues/252)
* 통화나 다른 앱이 마이크를 쓰는 동안 들리지 않는 까닭 표시 ([2fd7e32](https://github.com/PubCyBerry/Verbatim/commit/2fd7e3215f0fcb5cf682b675e224106b3072ce0c)), refs [#451](https://github.com/PubCyBerry/Verbatim/issues/451)


### Bug Fixes

* **app:** NPU로 한 번 열지 못한 모델을 다음에 열 때 NPU로 다시 시도 ([88e2ef0](https://github.com/PubCyBerry/Verbatim/commit/88e2ef0b6a761f2f6748ed8ce9864c3a2c0beb27)), refs [#467](https://github.com/PubCyBerry/Verbatim/issues/467)
* **app:** 글을 정리하다 난 오류로 키보드가 꺼지지 않게 하고, panic의 메시지를 남기지 않음 ([d2dd4f9](https://github.com/PubCyBerry/Verbatim/commit/d2dd4f916da0e071908168a30b42fe52ff657eb2))
* **app:** 기록을 두는 기간을 마지막으로 말한 때부터 셈 ([c268df3](https://github.com/PubCyBerry/Verbatim/commit/c268df3a31ae7ecf7c2a416ebb16250cedf5e980)), refs [#461](https://github.com/PubCyBerry/Verbatim/issues/461)
* **app:** 버린 글의 낱말을 배워 자판의 제안에 나오던 문제 수정 ([6fa291b](https://github.com/PubCyBerry/Verbatim/commit/6fa291b43074ccb59c2cf57cedea4136f5c0f77e)), refs [#450](https://github.com/PubCyBerry/Verbatim/issues/450)
* **app:** 사전에 있는 단어를 다시 넣어도 적어 둔 다른 표기를 남김 ([9f0f7e4](https://github.com/PubCyBerry/Verbatim/commit/9f0f7e47bae800df59a3947524f34e15547247a2)), refs [#463](https://github.com/PubCyBerry/Verbatim/issues/463)
* **app:** 새 화면이 앞 activity의 View와 vsync를 받지 않게 함 ([652ca10](https://github.com/PubCyBerry/Verbatim/commit/652ca10854492fc47d9a38e9a430a7f03573f310)), refs [#107](https://github.com/PubCyBerry/Verbatim/issues/107)
* **app:** 앱에서 받아쓰는 동안 음성 키보드를 열어 두면 보이지 않는 중간 결과를 전사하던 문제 수정 ([a9ceb05](https://github.com/PubCyBerry/Verbatim/commit/a9ceb0508c3d216108905fc2e1e6b4f74f0de62e)), refs [#454](https://github.com/PubCyBerry/Verbatim/issues/454)
* **app:** 저장소가 연결되기 전에 키보드를 열면 받은 모델을 찾지 못하던 문제 수정 ([58a64d6](https://github.com/PubCyBerry/Verbatim/commit/58a64d64439f7f269d43fbd121ca726912395635)), refs [#468](https://github.com/PubCyBerry/Verbatim/issues/468)
* **app:** 저장한 직후 휴대폰이 꺼져도 기록과 설정이 비지 않게 함 ([56217b2](https://github.com/PubCyBerry/Verbatim/commit/56217b276d5927736079a4f815bc1f4ecfab6405)), refs [#464](https://github.com/PubCyBerry/Verbatim/issues/464)
* **core:** "늦는다고 해 줘"라는 지시를 글에 그대로 적으면 한 번 더 물음 ([24954b4](https://github.com/PubCyBerry/Verbatim/commit/24954b424a0d1e99ed7e6bb4d22c63b4ab726cf6))
* **core:** "열두 세 자루"처럼 앞의 수에 열이 붙은 어림수도 붙임 ([e322633](https://github.com/PubCyBerry/Verbatim/commit/e32263381459bffe5f9be05d1a6bd5e92493baf1))
* **core:** "잠깐" 뒤에서 다른 층의 부탁이 조용히 빠지지 않게 함 ([a36250f](https://github.com/PubCyBerry/Verbatim/commit/a36250f533481401b8af468988aa05e6a527f901)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** "잠깐"과 "아니 근데" 뒤에서 앞의 할 일이 알림 없이 빠지지 않게 함 ([2ba4736](https://github.com/PubCyBerry/Verbatim/commit/2ba4736f9553b1f06c5d5178eec3672f6968cbda)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 값을 고쳐 말하면서 뒤에만 붙인 끝말을 살림 ([200ee64](https://github.com/PubCyBerry/Verbatim/commit/200ee6446b9da9aad3b2da78c6efa2763da7df07)), refs [#278](https://github.com/PubCyBerry/Verbatim/issues/278)
* **core:** 같은 이름을 다시 말한 글에서 뜻을 잃은 답을 받지 않음 ([416ac11](https://github.com/PubCyBerry/Verbatim/commit/416ac110d5cd49c459fbd52357135fa07e8a90cc)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 고쳐 말한 값을 앞 값과 섞지 않고, 뒤에 값만 말해 고친 문장도 수정 ([dc18880](https://github.com/PubCyBerry/Verbatim/commit/dc1888099c9b45c3aeb59dc9960dd4635e4c60ec)), refs [#286](https://github.com/PubCyBerry/Verbatim/issues/286) [#278](https://github.com/PubCyBerry/Verbatim/issues/278)
* **core:** 권하거나 물은 말을 옮긴 글에서 말한 사람을 뺀 답을 받지 않음 ([edc0841](https://github.com/PubCyBerry/Verbatim/commit/edc0841c8431c0b02e33da5ff853e435e0d9bcd6)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 길게 말한 뒤 짧게 쉬고 덧붙인 한 음절을 버리지 않고 앞의 구간에 넣음 ([09c0bc9](https://github.com/PubCyBerry/Verbatim/commit/09c0bc9fb616cd7236856492cfa189ecd78b14a8)), refs [#466](https://github.com/PubCyBerry/Verbatim/issues/466)
* **core:** 다듬은 글을 확인하다 앱이 꺼지던 문제 수정 ([89e539f](https://github.com/PubCyBerry/Verbatim/commit/89e539fddf69be35ed90eef58b874df6ac1c6a76)), refs [#396](https://github.com/PubCyBerry/Verbatim/issues/396)
* **core:** 되풀이하는 일과 붙여 쓴 "둘다"에서 앞에서 말한 약속을 지우던 문제 수정 ([1526f9c](https://github.com/PubCyBerry/Verbatim/commit/1526f9c184c6b37f2a25e457bb6883d76bdbe004)), refs [#308](https://github.com/PubCyBerry/Verbatim/issues/308)
* **core:** 뒤의 이름이 꾸미는 말의 주어이면 앞의 이름을 뺀 답을 받지 않음 ([f8a801a](https://github.com/PubCyBerry/Verbatim/commit/f8a801a2fffd251f42d7b64afd447ec6a11fa56d)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 띄어 적힌 수와 이어 말한 두 수의 일부만 숫자로 바꾸던 문제 수정 ([32dbb1f](https://github.com/PubCyBerry/Verbatim/commit/32dbb1f79af6d8b9e1968819688867e0cbca3cea)), refs [#400](https://github.com/PubCyBerry/Verbatim/issues/400)
* **core:** 띄어 적힌 어림수의 뒤만 숫자로 바꿔 "두 3개"가 되던 문제 수정 ([dd75096](https://github.com/PubCyBerry/Verbatim/commit/dd750960dd83ffa7aa6facbe1bd5cdd25b1e3de5))
* **core:** 모델이 한 덩어리로 뺀 말을 쪼개 되살려 없던 문장을 만들지 않음 ([7d324a2](https://github.com/PubCyBerry/Verbatim/commit/7d324a2f358541537c19dd4d37faa93d84351aa5)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 범위를 둘 다라는 말로 바꾸거나, 맺은 물음을 빼거나, 두 문장을 하나로 붙인 답을 받지 않음 ([307af94](https://github.com/PubCyBerry/Verbatim/commit/307af94b418683bfdd26612787d15f9e5d4d9fd4)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **core:** 순서말 뒤에 쉼표가 없어도 짧은 항목이면 목록으로 정리 ([8036500](https://github.com/PubCyBerry/Verbatim/commit/80365008840bdc31658379906dbc9a5813f1667f)), refs [#214](https://github.com/PubCyBerry/Verbatim/issues/214) [#127](https://github.com/PubCyBerry/Verbatim/issues/127)
* **core:** 시키지 않았는데 오전과 오후가 바뀐 답을 알림 ([56ae778](https://github.com/PubCyBerry/Verbatim/commit/56ae7787427f24b712f54840da5af8585ead748b)), refs [#71](https://github.com/PubCyBerry/Verbatim/issues/71)
* **core:** 시킨 대로 고친 답을 막고 뜻이 뒤집힌 답을 놓치던 확인 수정 ([37db24b](https://github.com/PubCyBerry/Verbatim/commit/37db24b5a12c0daf485dfff89da2371a5263fbbd))
* **core:** 일정을 하나 더 말하면 앞에서 말한 일정을 지우던 문제 수정 ([4c08f9b](https://github.com/PubCyBerry/Verbatim/commit/4c08f9bb7a90f4c9047d19720788fa254912dc04)), refs [#303](https://github.com/PubCyBerry/Verbatim/issues/303)
* **core:** 전화번호에 괄호가 하나 더 붙고, 간투어와 함께 항목을 나누는 쉼표가 빠지던 문제 수정 ([8e571b4](https://github.com/PubCyBerry/Verbatim/commit/8e571b4fa57692a0e089904b46b54832feb09883)), refs [#284](https://github.com/PubCyBerry/Verbatim/issues/284) [#285](https://github.com/PubCyBerry/Verbatim/issues/285)
* **core:** 줄이 바뀐 다음의 숫자를 앞줄의 "일"과 이어 읽던 문제 수정 ([786e5a6](https://github.com/PubCyBerry/Verbatim/commit/786e5a6a3170a70aeb92d37ee487d2141c339581)), refs [#299](https://github.com/PubCyBerry/Verbatim/issues/299)
* **engine:** 짧은 음성에서 바꾼 언어를 구간 끝까지 쓰던 문제 수정 ([3bd4bdf](https://github.com/PubCyBerry/Verbatim/commit/3bd4bdf1065fb426d9b4fd35e19557d33e1a32f8)), refs [#226](https://github.com/PubCyBerry/Verbatim/issues/226)
* **keyboard:** 검색창처럼 정리하지 않는 자리에 말할 때 언어 모델을 열지 않음 ([11a9d6b](https://github.com/PubCyBerry/Verbatim/commit/11a9d6b5f2b8c526eff29db18e18175ce8efabb5)), refs [#458](https://github.com/PubCyBerry/Verbatim/issues/458)
* **keyboard:** 고치기 직전에 커서가 옮겨지면 아무것도 넣지 않았는데 글자를 더 적던 문제 수정 ([a228e61](https://github.com/PubCyBerry/Verbatim/commit/a228e61f47a214c8ff0c8f4307f6f99b14c1086a)), refs [#372](https://github.com/PubCyBerry/Verbatim/issues/372)
* **keyboard:** 글을 고쳐 줄을 나눌 때 웹의 채팅 칸에서 글이 보내지고, 보낸 글이 다시 나타나던 문제 수정 ([a713aa2](https://github.com/PubCyBerry/Verbatim/commit/a713aa24bb15e56790ed5070e430b6627d711bd8)), refs [#297](https://github.com/PubCyBerry/Verbatim/issues/297) [#298](https://github.com/PubCyBerry/Verbatim/issues/298)
* **keyboard:** 글을 보낸 직후에 말하면 맨 앞에 띄어쓰기가 들어가거나 말이 없어지던 문제 수정 ([132f38f](https://github.com/PubCyBerry/Verbatim/commit/132f38f2218655f03f3708ce8d55c8b8c1533731)), refs [#415](https://github.com/PubCyBerry/Verbatim/issues/415)
* **keyboard:** 글의 일부만 알려 주는 앱에서 고친 직후 커서가 옮겨지면 글이 망가지던 문제 수정 ([3babd15](https://github.com/PubCyBerry/Verbatim/commit/3babd15d82c1cfb6126c1842ac0d7c14161a380d)), refs [#301](https://github.com/PubCyBerry/Verbatim/issues/301)
* **keyboard:** 글이 바뀌자마자 다시 여는 입력란에서 말한 글이 없어지던 문제 수정 ([b6c7958](https://github.com/PubCyBerry/Verbatim/commit/b6c7958d281965c3da5481a3366dd2ed05d422ba)), refs [#504](https://github.com/PubCyBerry/Verbatim/issues/504)
* **keyboard:** 글이 바뀌자마자 다시 여는 입력란에서 버린 말이 남던 문제 수정 ([a20a11c](https://github.com/PubCyBerry/Verbatim/commit/a20a11ccd35fe6039999f70d9018a7934cd0fa84)), refs [#504](https://github.com/PubCyBerry/Verbatim/issues/504)
* **keyboard:** 글이 바뀌자마자 입력란을 다시 여는 앱에서 여러 줄을 고치면 마지막 줄만 바뀌던 문제 수정 ([63a9638](https://github.com/PubCyBerry/Verbatim/commit/63a963875503375bd7b9302312572c940bfcbe5e)), refs [#300](https://github.com/PubCyBerry/Verbatim/issues/300)
* **keyboard:** 글이 보이기 전에 화면을 돌리면 그 사이에 한 말이 없어지고 듣기가 멈추던 문제 수정 ([9951d04](https://github.com/PubCyBerry/Verbatim/commit/9951d04294bea5cb30b1edd49310e2313624b310)), refs [#427](https://github.com/PubCyBerry/Verbatim/issues/427)
* **keyboard:** 글자 자판에서 뺀 말의 알림이 다른 안내나 비워 둔 자리에 가려지던 문제 수정 ([2e76e17](https://github.com/PubCyBerry/Verbatim/commit/2e76e177b6457b75bdc7c2f06df8b8e6d5c9351e)), refs [#505](https://github.com/PubCyBerry/Verbatim/issues/505)
* **keyboard:** 글자를 치고 쉰 뒤 말하면 마지막 글자가 말한 글의 뒤로 밀리던 문제 수정 ([5d80572](https://github.com/PubCyBerry/Verbatim/commit/5d8057259e43d38efa31458887f508dd2801bce2)), refs [#426](https://github.com/PubCyBerry/Verbatim/issues/426)
* **keyboard:** 글자를 치는 중에 칸이 다시 열리면 치던 글자가 없어지던 문제 수정 ([56c2b4d](https://github.com/PubCyBerry/Verbatim/commit/56c2b4d551db7de32dc6aa8bee3f782f677ed3fe)), refs [#447](https://github.com/PubCyBerry/Verbatim/issues/447)
* **keyboard:** 길게 말한 글이 확정된 직후에 친 한글이 자모로 나뉘던 문제 수정 ([7e4a7c8](https://github.com/PubCyBerry/Verbatim/commit/7e4a7c85f712918e92c089568bb748d5fab15725)), refs [#224](https://github.com/PubCyBerry/Verbatim/issues/224)
* **keyboard:** 끊긴 구간의 안내가 화면을 돌리면 없어지고 버린 글에도 나오던 문제 수정 ([939856d](https://github.com/PubCyBerry/Verbatim/commit/939856d83d27be15318b1a9e867bcc2fddb21bf6)), refs [#514](https://github.com/PubCyBerry/Verbatim/issues/514)
* **keyboard:** 끊긴 글을 이미 보냈는데도 끊긴 구간의 안내가 나오던 문제 수정 ([ba2c9f0](https://github.com/PubCyBerry/Verbatim/commit/ba2c9f0438ed443949fda54cbb2b634113a0e3e5)), refs [#529](https://github.com/PubCyBerry/Verbatim/issues/529)
* **keyboard:** 넣은 글을 되돌리는 사이에 끊김이 겹치면 글이 골라진 채 남던 문제 수정 ([acf6902](https://github.com/PubCyBerry/Verbatim/commit/acf6902b48a6401aa430cc0e5aeabb3c1b4b117d))
* **keyboard:** 듣는 동안 온 확신할 수 없는 답을 말이 끝난 뒤에 넣고 알림 ([c08650a](https://github.com/PubCyBerry/Verbatim/commit/c08650a9d85b4f781b8b862942628eb8d2c3ce68)), refs [#455](https://github.com/PubCyBerry/Verbatim/issues/455)
* **keyboard:** 등록한 글로 바꾸는 사이에 글자를 더 치면 먼저 친 글자가 없어지던 문제 수정 ([e7c638f](https://github.com/PubCyBerry/Verbatim/commit/e7c638fa5ab6705cd31b9292fce5ddedc0d5c17b)), refs [#414](https://github.com/PubCyBerry/Verbatim/issues/414)
* **keyboard:** 마이크를 누르고 바로 한 첫마디가 빠질 수 있던 문제 수정 ([77aaef0](https://github.com/PubCyBerry/Verbatim/commit/77aaef0dc241f31e513d9322bb6712cd4dec1703)), refs [#453](https://github.com/PubCyBerry/Verbatim/issues/453)
* **keyboard:** 마이크를 켜고 말하기 전에 손으로 친 부호 뒤에 띄어쓰기가 들어갈 수 있던 문제 수정 ([6f333eb](https://github.com/PubCyBerry/Verbatim/commit/6f333eb0522b875a625c3bf7df3db4db05170599)), refs [#322](https://github.com/PubCyBerry/Verbatim/issues/322)
* **keyboard:** 마이크를 켠 채 글을 보낸 뒤에 한 말은 앞의 말을 빼는 정리가 되지 않던 문제 수정 ([f3dde53](https://github.com/PubCyBerry/Verbatim/commit/f3dde531e786fbdb3ee938b47dd4fb1087608e8c)), refs [#524](https://github.com/PubCyBerry/Verbatim/issues/524)
* **keyboard:** 말을 마치고 바로 마이크를 다시 누르면 앞 문장의 마침표가 빠지던 문제 수정 ([031113a](https://github.com/PubCyBerry/Verbatim/commit/031113a40ec3a5a7627eb04a3eb8a44a67ded5de)), refs [#313](https://github.com/PubCyBerry/Verbatim/issues/313)
* **keyboard:** 말하고 쉰 뒤에 마치거나 화면을 돌리면 되돌리기가 나오지 않던 문제 수정 ([cb7058c](https://github.com/PubCyBerry/Verbatim/commit/cb7058c4ef44123f6014b7dfeecbb8f842809e9d)), refs [#296](https://github.com/PubCyBerry/Verbatim/issues/296) [#291](https://github.com/PubCyBerry/Verbatim/issues/291)
* **keyboard:** 말하기 시작하면 사진을 허용해 달라는 알림을 치우고, 쓰지 않는 작은 그림을 버림 ([9526d6f](https://github.com/PubCyBerry/Verbatim/commit/9526d6f078e78b3e8289886622fcc654c5a4d98a)), refs [#331](https://github.com/PubCyBerry/Verbatim/issues/331)
* **keyboard:** 말하는 동안 온 알림을 말이 끝난 뒤에 보임 ([c133fcb](https://github.com/PubCyBerry/Verbatim/commit/c133fcb74b2d97687b134e50fe758044958e9ee6)), refs [#459](https://github.com/PubCyBerry/Verbatim/issues/459)
* **keyboard:** 말하는 중에 칸의 입력 종류가 바뀌면 다음에 친 글자가 말한 글을 덮던 문제 수정 ([eb2269b](https://github.com/PubCyBerry/Verbatim/commit/eb2269b770de43687d7f863725b6e9f0042b37bb)), refs [#480](https://github.com/PubCyBerry/Verbatim/issues/480)
* **keyboard:** 말한 글이 보이기 전에 버리면 골라 둔 글이 지워지던 문제 수정 ([8acc3eb](https://github.com/PubCyBerry/Verbatim/commit/8acc3eb5c6253abef581f426cb9f00ba5cc54719)), refs [#535](https://github.com/PubCyBerry/Verbatim/issues/535)
* **keyboard:** 말한 뒤 글 없는 구간이 기다리면 조합하던 글자가 나뉘던 문제 수정 ([50e4595](https://github.com/PubCyBerry/Verbatim/commit/50e4595cf2a599849c3ec3914330ff496a1c4ebe)), refs [#528](https://github.com/PubCyBerry/Verbatim/issues/528)
* **keyboard:** 말한 뒤에 손으로 친 글까지 "버리기"가 지우던 문제 수정 ([785d7dd](https://github.com/PubCyBerry/Verbatim/commit/785d7dd16aaf446af1097478956b43a0d86ce543)), refs [#536](https://github.com/PubCyBerry/Verbatim/issues/536)
* **keyboard:** 말한 문장 사이로 커서를 옮기고 화면을 돌리면 뒤의 문장이 한 번 더 들어가던 문제 수정 ([3c3e46e](https://github.com/PubCyBerry/Verbatim/commit/3c3e46e5ae5db9dbb593ff9c821b2e25b41f4cf3)), refs [#292](https://github.com/PubCyBerry/Verbatim/issues/292)
* **keyboard:** 멈춘 웹페이지에서 마이크를 두 번 누르면 키보드가 응답 없음으로 끝나던 문제 수정 ([887be19](https://github.com/PubCyBerry/Verbatim/commit/887be198ed55dbda73b1baa778ae9cba1b976184)), refs [#520](https://github.com/PubCyBerry/Verbatim/issues/520)
* **keyboard:** 문단으로 줄을 나누는 웹의 입력란에서 줄이 나뉜 글을 말하면 끊기던 문제 수정 ([187bbe4](https://github.com/PubCyBerry/Verbatim/commit/187bbe4682db02b69da50e1916efcad340abf03c)), refs [#336](https://github.com/PubCyBerry/Verbatim/issues/336)
* **keyboard:** 받아쓰는 도중에 화면을 돌렸을 때 시스템이 키보드를 닫은 채로 두면 다시 나와 이어서 받아씀 ([a0062aa](https://github.com/PubCyBerry/Verbatim/commit/a0062aa0d133ebdb8a2702c432efa78349c2b72f)), refs [#469](https://github.com/PubCyBerry/Verbatim/issues/469)
* **keyboard:** 받아쓰는 도중에 화면을 돌리면 뒤의 글이 없어지던 오류 수정 ([b8c1b75](https://github.com/PubCyBerry/Verbatim/commit/b8c1b75e96b9ba277a8ef656ed03ad796d40ee01)), refs [#241](https://github.com/PubCyBerry/Verbatim/issues/241)
* **keyboard:** 번호 항목에 글자를 이어 친 뒤 말하면 때에 따라 줄이 달라지던 문제 수정 ([b309c54](https://github.com/PubCyBerry/Verbatim/commit/b309c5404c61ba3de33272655fd8d6dbb2c9c6ec)), refs [#386](https://github.com/PubCyBerry/Verbatim/issues/386)
* **keyboard:** 보낸 글에서 넣지 않은 마침표가 다음 말을 되돌린 뒤에 붙던 문제 수정 ([1d4d97f](https://github.com/PubCyBerry/Verbatim/commit/1d4d97f65da52602b11f2c4c5f99ad842ca3975b)), refs [#539](https://github.com/PubCyBerry/Verbatim/issues/539)
* **keyboard:** 뺀 말을 알린 직후 "되돌리기" 자리에 지우기 버튼이 있던 문제 수정 ([57d6b20](https://github.com/PubCyBerry/Verbatim/commit/57d6b20d1231f6281293b9529b1c3436fd6b0a09)), refs [#492](https://github.com/PubCyBerry/Verbatim/issues/492)
* **keyboard:** 숫자 줄이 있을 때 자판의 줄 높이를 삼성 키보드에 맞춤 ([8ef83ad](https://github.com/PubCyBerry/Verbatim/commit/8ef83ad62f73691d012dec6a1dcb8ba879f6e757)), refs [#333](https://github.com/PubCyBerry/Verbatim/issues/333)
* **keyboard:** 앱의 답이 늦으면 다음 말이 마지막 글자의 앞에 들어갈 수 있던 문제 수정 ([6cf63ca](https://github.com/PubCyBerry/Verbatim/commit/6cf63ca79693ff451ba29cb91ef5e8e17b75a742)), refs [#336](https://github.com/PubCyBerry/Verbatim/issues/336)
* **keyboard:** 앱의 입력란에서 말하는 도중에 키보드를 닫으면 끝의 몇 마디가 빠지던 문제 수정 ([bdba488](https://github.com/PubCyBerry/Verbatim/commit/bdba4885e1edbfe0a65f38aff550c9d19150dca3)), refs [#369](https://github.com/PubCyBerry/Verbatim/issues/369)
* **keyboard:** 앱이 글의 일부만 알려 줄 때 자주 쓰는 글의 가운데에 뒤의 글이 들어가던 문제 수정 ([9b3a886](https://github.com/PubCyBerry/Verbatim/commit/9b3a886e87976563be5e3ac490613d0ba6b29f3f)), refs [#76](https://github.com/PubCyBerry/Verbatim/issues/76)
* **keyboard:** 앱이 답하지 않는 동안 말을 확정하면 조합하던 글자가 한 번 더 남던 문제 수정 ([2ea2554](https://github.com/PubCyBerry/Verbatim/commit/2ea2554fa9515de2e1a2c830f8753a289cf60db1)), refs [#515](https://github.com/PubCyBerry/Verbatim/issues/515)
* **keyboard:** 앱이 답하지 않을 때 버리면 밑줄 친 글까지 남던 문제 수정 ([9708fa7](https://github.com/PubCyBerry/Verbatim/commit/9708fa73f4b9bfa15f2cf3bde949fc8eeb310a93)), refs [#515](https://github.com/PubCyBerry/Verbatim/issues/515)
* **keyboard:** 앱이 밑줄만 없앤 뒤 화면이 바뀌면 말하던 글이 두 번 적히던 문제 수정 ([5fdfd78](https://github.com/PubCyBerry/Verbatim/commit/5fdfd78018e8db2277e42415eb5fb8aa663c5594)), refs [#320](https://github.com/PubCyBerry/Verbatim/issues/320)
* **keyboard:** 앱이 잠깐 답하지 않아 두 번 적힌 글을, 앱이 다시 답하면 지움 ([22a6769](https://github.com/PubCyBerry/Verbatim/commit/22a67695badc96d939417361e5de110316bbe6cd)), refs [#376](https://github.com/PubCyBerry/Verbatim/issues/376)
* **keyboard:** 앱이 잠깐 답하지 않은 뒤 말한 글에 글자를 이어 치고 화면을 돌리면 듣기가 멈추던 문제 수정 ([1479551](https://github.com/PubCyBerry/Verbatim/commit/1479551d2ac5b7524473969a2caacc92c89e4c70)), refs [#418](https://github.com/PubCyBerry/Verbatim/issues/418)
* **keyboard:** 앱이 잠깐 답하지 않은 뒤 화면을 돌리면 마지막에 한 말이 없어지고 듣기가 멈추던 문제 수정 ([8cbc5fc](https://github.com/PubCyBerry/Verbatim/commit/8cbc5fc017ad75d35f88c2725c7f43993851696a)), refs [#391](https://github.com/PubCyBerry/Verbatim/issues/391)
* **keyboard:** 오래 말한 뒤 뺀 말을 알릴 때 키보드가 멈추던 문제 수정 ([5882036](https://github.com/PubCyBerry/Verbatim/commit/5882036aeea492ef8eceec191466095c0bf6da80)), refs [#457](https://github.com/PubCyBerry/Verbatim/issues/457)
* **keyboard:** 웹의 대화창에서 듣는 채로 엔터를 누르면 이어 말한 문장이 들어가지 않던 문제 수정 ([7f08a4a](https://github.com/PubCyBerry/Verbatim/commit/7f08a4a8f216ad5604784a7b9b1790e1d2dccec8)), refs [#517](https://github.com/PubCyBerry/Verbatim/issues/517)
* **keyboard:** 웹의 대화창에서 엔터를 누른 직후 마이크를 눌러 한 첫 문장이 들어가지 않던 문제 수정 ([81804b6](https://github.com/PubCyBerry/Verbatim/commit/81804b6ce4aa712e1b0fa3f53e0b6dec90b0341d)), refs [#526](https://github.com/PubCyBerry/Verbatim/issues/526)
* **keyboard:** 웹의 대화창이 보내기 버튼으로 보낸 글을 비우며 다시 열면 첫 문장이 들어가지 않던 문제 수정 ([5b3e1ac](https://github.com/PubCyBerry/Verbatim/commit/5b3e1ac96cbf0147bab540e3d4b2c4e18b539c46)), refs [#538](https://github.com/PubCyBerry/Verbatim/issues/538)
* **keyboard:** 웹의 편집기에서 목록 뒤에 길게 이어 말하면 중간 결과의 끝 글자가 남던 문제 수정 ([5b8b6cb](https://github.com/PubCyBerry/Verbatim/commit/5b8b6cb84dc04331c2834678d6e7a16ea9f44f92)), refs [#352](https://github.com/PubCyBerry/Verbatim/issues/352)
* **keyboard:** 웹의 편집기에서 여러 줄로 나뉜 말을 하는 도중 화면을 돌리면 듣기가 멈추던 문제 수정 ([ace7571](https://github.com/PubCyBerry/Verbatim/commit/ace75713efedaf0c648d9e4649c36ff7e84ff9a0)), refs [#385](https://github.com/PubCyBerry/Verbatim/issues/385)
* **keyboard:** 웹의 편집기에서 여러 줄의 글을 바꾸면 줄 사이가 하나씩 좁아지던 문제 수정 ([0bcb59f](https://github.com/PubCyBerry/Verbatim/commit/0bcb59f89000e936828de0aa4253fc403b008ef4)), refs [#367](https://github.com/PubCyBerry/Verbatim/issues/367)
* **keyboard:** 웹페이지가 멈춘 사이에 다른 칸을 누르면 앞 칸에서 한 말이 들어갈 수 있던 문제 수정 ([1a6c72f](https://github.com/PubCyBerry/Verbatim/commit/1a6c72f56faebe771781dd12995fac73b1e10e0e)), refs [#441](https://github.com/PubCyBerry/Verbatim/issues/441)
* **keyboard:** 웹페이지가 멈춰 있을 때 말한 첫 문장이 같은 칸에 들어가지 않던 문제 수정 ([d7e5401](https://github.com/PubCyBerry/Verbatim/commit/d7e5401f5226b0d4dc07c2b7e2f1d042afd5f49b)), refs [#501](https://github.com/PubCyBerry/Verbatim/issues/501)
* **keyboard:** 웹페이지에서 말이 보이기 전에 다른 칸을 누르면 앞 칸에서 한 말이 그 칸에 들어가던 문제 수정 ([d04709a](https://github.com/PubCyBerry/Verbatim/commit/d04709a07c59794a92945b456a161974dafe5fa2)), refs [#441](https://github.com/PubCyBerry/Verbatim/issues/441)
* **keyboard:** 음성 키보드의 고치기와 알림이 할 일을 알리지 못하던 네 가지 수정 ([8b19c1c](https://github.com/PubCyBerry/Verbatim/commit/8b19c1cddf11bba6c610e9a88f2f22417f3cdcfb)), refs [#223](https://github.com/PubCyBerry/Verbatim/issues/223)
* **keyboard:** 이 앱의 입력란에 말하거나 적은 글을 기록하거나 배우지 않음 ([bec8d83](https://github.com/PubCyBerry/Verbatim/commit/bec8d83b17e960db62ed1ca29fc9d76e5f57a089)), refs [#76](https://github.com/PubCyBerry/Verbatim/issues/76)
* **keyboard:** 이모지 판을 밀면 화면 낭독기가 위쪽 버튼 대신 그 밑의 이모지를 읽던 문제 수정 ([23533b6](https://github.com/PubCyBerry/Verbatim/commit/23533b63717f54dcfd97f81ccdb721298f28cbd6))
* **keyboard:** 입력란에 돌아와 이어 말하면 앞 문장의 마침표를 넣음 ([dae52e6](https://github.com/PubCyBerry/Verbatim/commit/dae52e6d6f2372972d90a4cf1051c3908c59bfbf)), refs [#273](https://github.com/PubCyBerry/Verbatim/issues/273)
* **keyboard:** 입력란을 한 번 다시 연 앱에서 말을 확정하면 조합하던 글자가 나뉘던 문제 수정 ([a8592d0](https://github.com/PubCyBerry/Verbatim/commit/a8592d0853a6304c613e753e7b8235ef55173188)), refs [#515](https://github.com/PubCyBerry/Verbatim/issues/515)
* **keyboard:** 입력란이 다시 열리면 뺀 말의 알림이 없어지던 문제 수정 ([ab06c8e](https://github.com/PubCyBerry/Verbatim/commit/ab06c8e6e2747ade431ef4d4cc819e76c6b26b02)), refs [#455](https://github.com/PubCyBerry/Verbatim/issues/455)
* **keyboard:** 정리한 글을 넣자마자 뺀 말을 알리고, 들어가지 않았으면 알림을 거둠 ([5afed43](https://github.com/PubCyBerry/Verbatim/commit/5afed432d8d6d37bc67d52929d404ec2cbb8087c)), refs [#455](https://github.com/PubCyBerry/Verbatim/issues/455)
* **keyboard:** 좁은 화면에서 글자를 키우면 "한/영"이 키의 폭을 넘던 문제 수정 ([8739094](https://github.com/PubCyBerry/Verbatim/commit/8739094c56f602293f9359a779392825dd4607aa))
* **keyboard:** 줄바꿈이나 첫 글자가 다르게 읽혀도 뺀 말을 알림 ([be7f715](https://github.com/PubCyBerry/Verbatim/commit/be7f71588f22cf2bfdced53fd53985843a0e815e)), refs [#456](https://github.com/PubCyBerry/Verbatim/issues/456)
* **keyboard:** 줄의 맨 앞을 앞줄의 끝으로 알려 주는 입력란에서도 글을 고침 ([1321e16](https://github.com/PubCyBerry/Verbatim/commit/1321e164d069f66a6007c450641333a356ddae9e)), refs [#321](https://github.com/PubCyBerry/Verbatim/issues/321)
* **keyboard:** 커서를 옮긴 뒤에 말한 글의 앞부분이 빠질 수 있던 문제 수정 ([f8b0a7b](https://github.com/PubCyBerry/Verbatim/commit/f8b0a7b6d4349c040505c57ee56a37b0ad220502)), refs [#312](https://github.com/PubCyBerry/Verbatim/issues/312)
* **keyboard:** 키보드가 열린 채 복사해도 붙여넣기 버튼이 나옴 ([8b0afe2](https://github.com/PubCyBerry/Verbatim/commit/8b0afe285042029f7573ceb2ef9b481170970be4)), refs [#237](https://github.com/PubCyBerry/Verbatim/issues/237)
* **keyboard:** 화면 낭독기에 알릴 때 announceForAccessibility를 쓰지 않음 ([bf262e9](https://github.com/PubCyBerry/Verbatim/commit/bf262e94dc9e23af98f9d620efea65bad3c81035)), refs [#111](https://github.com/PubCyBerry/Verbatim/issues/111)
* **keyboard:** 화면을 가로로 돌리면 입력란이 초점을 잃고 키보드가 닫히던 문제 수정 ([967c508](https://github.com/PubCyBerry/Verbatim/commit/967c508725af37d710e241f283bd6a3674af5784)), refs [#511](https://github.com/PubCyBerry/Verbatim/issues/511)
* **keyboard:** 화면을 늦게 만드는 앱에서 돌리는 사이에 한 말이 없어지고 중간 결과만 남던 문제 수정 ([3b35b86](https://github.com/PubCyBerry/Verbatim/commit/3b35b867f015b48d3ac5fd559a5c9328b1494246)), refs [#391](https://github.com/PubCyBerry/Verbatim/issues/391)
* **keyboard:** 화면을 돌리고 새 입력란이 열리기 전에 글자를 치면 음성 키보드가 종료되던 문제 수정 ([32d8806](https://github.com/PubCyBerry/Verbatim/commit/32d8806e6f4d4568e79cf53c2f093743602e7991)), refs [#442](https://github.com/PubCyBerry/Verbatim/issues/442)
* **keyboard:** 화면을 돌린 뒤 말하던 문장이 사라지던 문제 수정 ([5784e9d](https://github.com/PubCyBerry/Verbatim/commit/5784e9df96f94231d7127a998dc2860902697d6d)), refs [#277](https://github.com/PubCyBerry/Verbatim/issues/277)
* **keyboard:** 화면을 돌린 뒤 키보드가 늦게 다시 나오면 받아쓰기가 끝나 있던 문제 수정 ([4695bfa](https://github.com/PubCyBerry/Verbatim/commit/4695bfa9cadf28b0ecaf24d2d9bb74756fcc04b7)), refs [#469](https://github.com/PubCyBerry/Verbatim/issues/469)
* **keyboard:** 화면을 찍은 뒤 붙여넣기 버튼이 나오지 않던 문제 수정 ([363d131](https://github.com/PubCyBerry/Verbatim/commit/363d1316d8aa915c4d0145a40bb831fc24325fb6)), refs [#331](https://github.com/PubCyBerry/Verbatim/issues/331)
* **keyboard:** 확정한 글을 바꾸는 사이에 앱이 끼어들어도 글이 망가지지 않게 함 ([44d35a4](https://github.com/PubCyBerry/Verbatim/commit/44d35a413a2465da002c9373b4a2d820caba56c0)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **keys:** 말한 글이 확정된 직후에 친 한글이 자모로 나뉘던 오류 수정 ([e33a7b5](https://github.com/PubCyBerry/Verbatim/commit/e33a7b5565a5d6fef9fd250ad6c69b33d2a84170)), refs [#224](https://github.com/PubCyBerry/Verbatim/issues/224)
* **keys:** 앱이 바쁠 때 짧게 누른 키를 길게 누른 것으로 보던 오류 수정 ([2b6f518](https://github.com/PubCyBerry/Verbatim/commit/2b6f5182095468a138988ef4061859a4c0c86e84)), refs [#252](https://github.com/PubCyBerry/Verbatim/issues/252)
* **nn:** Cohere Transcribe 2가 같은 말을 되풀이하면 음성 길이에 맞춘 한도에서 멈추고 하나만 남김 ([71f1804](https://github.com/PubCyBerry/Verbatim/commit/71f18042edfda580c63e059ffd9e3a2664850ceb)), refs [#465](https://github.com/PubCyBerry/Verbatim/issues/465)
* **nn:** Whisper가 긴 구간의 글을 거의 적지 않으면 둘로 나눠 다시 받아씀 ([10d6c8d](https://github.com/PubCyBerry/Verbatim/commit/10d6c8d82055530d4a992f61225202595fe8729f)), refs [#250](https://github.com/PubCyBerry/Verbatim/issues/250)
* **nn:** 언어를 모르는 일본어와 중국어 글이 단어 하나로 정렬되던 문제 수정 ([47f0681](https://github.com/PubCyBerry/Verbatim/commit/47f06811ba4c7375e64dcc511ed7b59a6e5f2fc1)), refs [#227](https://github.com/PubCyBerry/Verbatim/issues/227)
* **nn:** 한 구간에 긴 되풀이가 두 군데 있으면 그 사이에 한 말이 없어지던 문제 수정 ([70345bf](https://github.com/PubCyBerry/Verbatim/commit/70345bfe9820a3b3cd6c1a6f175fd8237178068d)), refs [#516](https://github.com/PubCyBerry/Verbatim/issues/516)
* NPU용 encoder의 파일이 남아 있으면 언제나 지울 수 있게 함 ([a5ef9fd](https://github.com/PubCyBerry/Verbatim/commit/a5ef9fd5607bf1a49c4e10ed9547856fab164771)), refs [#236](https://github.com/PubCyBerry/Verbatim/issues/236)
* **polish:** "2만 원씩", "안 좋으셔서", "6시쯤"처럼 맞게 고친 띄어쓰기를 되돌리지 않음 ([4e05898](https://github.com/PubCyBerry/Verbatim/commit/4e05898c4ef18cd12eeb1cb418e6de5d64163ce1)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "가지 사 와 가지 말고 오이도 사 와"에서 앞의 할 일이 조용히 빠지지 않게 함 ([05b31fb](https://github.com/PubCyBerry/Verbatim/commit/05b31fb496114d7add38b9031e448382c76e8466)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "도라지 말려 줘 도라지 말고"의 "도라지"를 앞에서 말한 이름으로 봄 ([6a2a507](https://github.com/PubCyBerry/Verbatim/commit/6a2a507861bbb5033534ef4db6d3c8c3fec840f4)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "만들어 놔"가 "만들 놔"로 잘린 답도 넣지 않음 ([4b555c5](https://github.com/PubCyBerry/Verbatim/commit/4b555c5658a2731c1a94cfc09f9029374b43adae)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "못 가", "몇 시", "이십 명"처럼 맞게 고친 띄어쓰기를 되돌리지 않음 ([223f8e7](https://github.com/PubCyBerry/Verbatim/commit/223f8e7ae38762df7e6f53346c7f3ab26cb2c44c)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "사와"를 "사 와"로 띄어 쓴 답을 버리지 않음 ([d8ff83e](https://github.com/PubCyBerry/Verbatim/commit/d8ff83eb2e0f120d7987410ab2274da1f38864fb)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "아 잠깐" 뒤에 한 자리만 바꾸어 다시 말한 답을 넣고 알림 ([557da62](https://github.com/PubCyBerry/Verbatim/commit/557da6259499bc2233c942e6abeb85bc503fabaa)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "아니 그리고"에서 "아니"만 남은 글을 넣지 않음 ([74bc18a](https://github.com/PubCyBerry/Verbatim/commit/74bc18a89f9850fb0d6db44f9c655d5c55756307)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "우유 말고 두유 사 와"에서 빠진 앞의 말을 언제나 알림 ([4650536](https://github.com/PubCyBerry/Verbatim/commit/4650536588840053d8217908ac2a8c9be0bcd909)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "우유 말고 두유도 사 와"에서 앞의 우유가 빠진 답을 막음 ([f6db2f8](https://github.com/PubCyBerry/Verbatim/commit/f6db2f8c9efe2b5fb800ec56169cfc9c643d1b2a)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** "커피 말고 물이라도 줘"를 하나를 더하는 말로 보지 않음 ([5e1022b](https://github.com/PubCyBerry/Verbatim/commit/5e1022bfbcc7dc65939856aa067e94bf5871cc27)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 같은 틀로 다시 말한 지난 일은 고쳐 말한 것으로 봄 ([b27dcc5](https://github.com/PubCyBerry/Verbatim/commit/b27dcc5c457ed2f76deadb76c4390e3313dd85f5)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 같은 화제를 다시 정한 말만 고쳐 말한 것으로 봄 ([ab6307b](https://github.com/PubCyBerry/Verbatim/commit/ab6307b8e50e5473c64c0b9bc448028c8ded1262)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 거둔 값을 남기고 새로 정한 값을 뺀 답을 넣지 않음 ([98db783](https://github.com/PubCyBerry/Verbatim/commit/98db783f426ad2b741d98af187608f787d7d22fa)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 되풀이한 이름만 빼고 "그"나 "요즘"이 홀로 남은 답을 받지 않음 ([9a475f6](https://github.com/PubCyBerry/Verbatim/commit/9a475f67cc2a13f9ebb76e1233a16b3014ccd32d)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 드물게 뜻이 바뀌던 띄어쓰기 넷을 말한 대로 둠 ([2d22949](https://github.com/PubCyBerry/Verbatim/commit/2d22949f413333a1c2ada3e52bfda5d67ff5cbdc)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 묻는 말에 찍은 물음표를 버리지 않고, 묻지 않는 말에 찍은 것은 받지 않음 ([c84f165](https://github.com/PubCyBerry/Verbatim/commit/c84f1654006f4e6fbb5aadbb3da78d920ec05094)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 물음에 답한 "아니"를 "아니 그리고"의 남은 말로 보고 빼지 않음 ([1e03571](https://github.com/PubCyBerry/Verbatim/commit/1e035719013b1b51207ed46e33e5232934f94bae)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 받기로 정한 띄어쓰기 말고는 말한 글의 띄어쓰기로 넣음 ([78da631](https://github.com/PubCyBerry/Verbatim/commit/78da6319be3a253840be15558de8e0f44b0a4bad)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 빠진 "우리"를 되살린 글도 마지막 확인을 거침 ([6435db0](https://github.com/PubCyBerry/Verbatim/commit/6435db0eb0fe10cdeed894eac282472783ac12d9)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 성씨의 뒤에 새로 찍은 마침표를 뺌 ([88ff278](https://github.com/PubCyBerry/Verbatim/commit/88ff278279a2d4fe2e1cc146ea1f79d9dae10609)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 앞의 것을 다시 부르며 더하는 말에서 앞의 할 일이 조용히 빠지지 않게 함 ([73a2185](https://github.com/PubCyBerry/Verbatim/commit/73a21851e7dffea4102f297859c3ee153c1a8d02)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 앞의 말을 바꿔 다시 말한 글도 마지막 확인을 거침 ([6442d04](https://github.com/PubCyBerry/Verbatim/commit/6442d044d3c1aa6ffbf40722b9a71766e4c57a57)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 이름의 가운데만 바꾸어 다시 말한 답을 넣고 알림 ([252cbbc](https://github.com/PubCyBerry/Verbatim/commit/252cbbc581a3c6f30bdeb2dada6b9404840b54ad)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 한 글자 낱말에 글자를 붙여 다른 말로 만든 답을 말한 대로 되돌림 ([6acb0db](https://github.com/PubCyBerry/Verbatim/commit/6acb0db231c74c534b672a26bf33f8d7b9293ba7)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 한 사람의 것에 다른 사람의 값을 붙인 답을 넣지 않음 ([1ea0904](https://github.com/PubCyBerry/Verbatim/commit/1ea090435b5c7bb4c305dfe048cf3b2929186b04)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 할 일이 목록의 제목이 된 답은 문장으로 넣음 ([e1b3639](https://github.com/PubCyBerry/Verbatim/commit/e1b36398a972b5d58b7d7a8c55681bf379636a2a)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 항목이 둘 이하인 목록은 나누지 않고 문장으로 넣음 ([f1e4f91](https://github.com/PubCyBerry/Verbatim/commit/f1e4f9147529ef9387e4eff457271bfc1571db4a)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 활용이 한 글자로 잘린 답을 넣지 않음 ([348545c](https://github.com/PubCyBerry/Verbatim/commit/348545c4dac1f31d6c66382a7262321109cd8511)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **refine:** "두시면"처럼 높여 말한 "두다"를 시각으로 바꾸던 문제 수정 ([f36c685](https://github.com/PubCyBerry/Verbatim/commit/f36c6854a30d6cfd7d4d7edb64fb44084739436f)), refs [#323](https://github.com/PubCyBerry/Verbatim/issues/323)
* **refine:** 영어의 "I mean" 뒤에 "I'd" 같은 줄인 말이 오면 쉼표를 남김 ([0c745dd](https://github.com/PubCyBerry/Verbatim/commit/0c745dd720d6a9e3feab37ca5b767b05a458d98e)), refs [#356](https://github.com/PubCyBerry/Verbatim/issues/356)
* **refine:** 영어의 "I mean"으로 고쳐 말한 시각과 장소가 나란히 남던 문제 수정 ([f313a16](https://github.com/PubCyBerry/Verbatim/commit/f313a167fdd3c3efe2799c4c9e21c589d34e49c5)), refs [#350](https://github.com/PubCyBerry/Verbatim/issues/350)
* **screen:** 고른 글을 밀면 손잡이와 메뉴가 위쪽 버튼에 겹치던 문제 수정 ([3e80641](https://github.com/PubCyBerry/Verbatim/commit/3e8064191807bfa34454ad9c3525f03372253cac)), refs [#110](https://github.com/PubCyBerry/Verbatim/issues/110)
* **screen:** 아래 패널의 긴 글이 내비게이션 버튼과 겹치던 문제 수정 ([bd661fa](https://github.com/PubCyBerry/Verbatim/commit/bd661fa5e756a29ed82d4016fcec66304a60519a)), refs [#357](https://github.com/PubCyBerry/Verbatim/issues/357)
* **screen:** 아주 빠르게 밀면 스크롤되지 않고 누른 것이 되던 문제 수정 ([bee5e24](https://github.com/PubCyBerry/Verbatim/commit/bee5e2472461daeddb6946854ed03fb1e071a095)), refs [#261](https://github.com/PubCyBerry/Verbatim/issues/261)
* **screen:** 이어 말하기를 버릴 때 이번에 말한 글만 묻고, 다듬는 모델의 줄로 바로 엶 ([9444095](https://github.com/PubCyBerry/Verbatim/commit/9444095d760104103ad1b50e6773d4b04f4fad52)), refs [#109](https://github.com/PubCyBerry/Verbatim/issues/109)
* **screen:** 짧게 민 것이 사라지거나 슬라이더의 값이 바뀌던 문제 수정 ([494d69c](https://github.com/PubCyBerry/Verbatim/commit/494d69cc575a8384be6631ad0dff6de390bc4490))
* **ui:** 전화기를 가로로 들면 아래 막대 옆의 글이 잘려 보이던 문제 수정 ([ff3d62c](https://github.com/PubCyBerry/Verbatim/commit/ff3d62c60cf8d6840cffb5d5e5f1f489b0790b2c)), refs [#245](https://github.com/PubCyBerry/Verbatim/issues/245)
* **ui:** 화면을 바꿀 때 바탕만 보이는 순간 없애기 ([32f6ef0](https://github.com/PubCyBerry/Verbatim/commit/32f6ef060c3c0733c1339d2e890dbd13345f02b0)), refs [#407](https://github.com/PubCyBerry/Verbatim/issues/407)
* **vad:** 쉬지 않고 말하는 구간을 29초 안의 조용한 자리에서 나눔 ([5ce93b9](https://github.com/PubCyBerry/Verbatim/commit/5ce93b987bc6acfa2f775ae98030c6a211ef387f)), refs [#249](https://github.com/PubCyBerry/Verbatim/issues/249)
* **writer:** 깨진 언어 모델을 지우면 알리고, 지우기 전에 저장 장치에서 다시 읽음 ([04f9021](https://github.com/PubCyBerry/Verbatim/commit/04f9021e15db19d979fe56aba09833a738ad5cbd)), refs [#459](https://github.com/PubCyBerry/Verbatim/issues/459)
* **writer:** 파일이 메모리에서 비워졌는지 알 수 없으면 깨진 언어 모델을 지우지 않고 알림 ([1386c14](https://github.com/PubCyBerry/Verbatim/commit/1386c1473536e3d9a6ec9bc4b175423900fc85b8)), refs [#459](https://github.com/PubCyBerry/Verbatim/issues/459)
* 기록을 두는 기간을 줄여 지난 기록이 지워지면 먼저 물음 ([24473e3](https://github.com/PubCyBerry/Verbatim/commit/24473e3130191a87221a47ed8b157918741be245)), refs [#460](https://github.com/PubCyBerry/Verbatim/issues/460)
* 받기를 취소하면 함께 시작한 모델도 멈추고, 취소 버튼이 없던 화면에 넣음 ([65d6672](https://github.com/PubCyBerry/Verbatim/commit/65d66728e3a5376e99e250d406f895ac135a7431)), refs [#235](https://github.com/PubCyBerry/Verbatim/issues/235)
* 사전의 단어와 자주 쓰는 글을 뺀 뒤 되돌릴 수 있게 함 ([24956f3](https://github.com/PubCyBerry/Verbatim/commit/24956f3e308d1d08946a231a0edf974041e14e21)), refs [#470](https://github.com/PubCyBerry/Verbatim/issues/470)
* 새 화면에서 비거나 겹치거나 튀는 움직임 고치기 ([1d27fc0](https://github.com/PubCyBerry/Verbatim/commit/1d27fc0e345bd79306df95e0b3c12d838635d95d)), refs [#109](https://github.com/PubCyBerry/Verbatim/issues/109)
* 새 화면을 켜고 끄는 스위치가 바뀐 것을 보여 준 뒤 앱 닫기 ([e745b0a](https://github.com/PubCyBerry/Verbatim/commit/e745b0ae80192dca4ea87cf52d48aae8180f9d56)), refs [#112](https://github.com/PubCyBerry/Verbatim/issues/112)
* 자주 쓰는 글을 적는 칸의 글을 다른 키보드가 배우지 않게 함 ([1f6c541](https://github.com/PubCyBerry/Verbatim/commit/1f6c5419041d612700e6dd79da9fc83a3cc6cc99)), refs [#76](https://github.com/PubCyBerry/Verbatim/issues/76)
* 저장하지 않은 글도 "되돌리기"로 되돌림 ([48f613c](https://github.com/PubCyBerry/Verbatim/commit/48f613c259f6110a2ca8bda1a1f68b0460253fc5)), refs [#462](https://github.com/PubCyBerry/Verbatim/issues/462)
* 화면을 돌렸다가 되돌려도 읽던 자리에 두기 ([ac15b0e](https://github.com/PubCyBerry/Verbatim/commit/ac15b0e38af0188e58403255cb7b4a088050acd3)), refs [#109](https://github.com/PubCyBerry/Verbatim/issues/109)


### Performance Improvements

* **app:** 많은 글의 폭을 다른 스레드에서 재고, 글꼴이 바뀌면 다시 잼 ([4072c38](https://github.com/PubCyBerry/Verbatim/commit/4072c389264378805f931bef33fcf49ec9fbc3b6)), refs [#276](https://github.com/PubCyBerry/Verbatim/issues/276)
* **app:** 화면 낭독기가 꺼져 있으면 읽을 항목을 만들지 않음 ([f11ec24](https://github.com/PubCyBerry/Verbatim/commit/f11ec24580ca3f9cda09dbffd562cbec04f22ce0)), refs [#111](https://github.com/PubCyBerry/Verbatim/issues/111)
* **core:** 긴 글에서 보이지 않는 문단의 모습을 미리 만들지 않음 ([c4f700d](https://github.com/PubCyBerry/Verbatim/commit/c4f700d20bc7f6601e4e39f254e2427dea7ae4a4)), refs [#276](https://github.com/PubCyBerry/Verbatim/issues/276)
* **nn:** 언어 모델의 받은 파일을 바로 여는 파일 하나로 바꿔 저장 공간을 줄임 ([6e200ac](https://github.com/PubCyBerry/Verbatim/commit/6e200acf226f42202d131bd0286ce117fd52b419)), refs [#254](https://github.com/PubCyBerry/Verbatim/issues/254) [#231](https://github.com/PubCyBerry/Verbatim/issues/231)
* **nn:** 언어 모델의 초안을 목록에 맞추고, 한 번에 넣는 길이를 기기에서 잰 시간으로 정함 ([4885721](https://github.com/PubCyBerry/Verbatim/commit/4885721c5cafb0b239043ec77f5dcc8dd30a5501)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)
* **polish:** 바꾼 말을 확인하는 시간을 줄임 ([a1f2e19](https://github.com/PubCyBerry/Verbatim/commit/a1f2e19aec2273be1aa9f22d09e8e82d5a899404)), refs [#283](https://github.com/PubCyBerry/Verbatim/issues/283)

## [0.8.0](https://github.com/PubCyBerry/Verbatim/compare/v0.7.1...v0.8.0) (2026-12-23)


### Features

* **app:** 새 화면을 Android에 그리고 설정에서 켤 수 있게 함 ([fe2ac1c](https://github.com/PubCyBerry/Verbatim/commit/fe2ac1c42545c3befa08026854ebbc179285e74a)), refs [#107](https://github.com/PubCyBerry/Verbatim/issues/107)
* **asr:** 언어가 자동일 때 휴대폰에 넣은 언어를 점수로 골라 받아씀 ([5a130aa](https://github.com/PubCyBerry/Verbatim/commit/5a130aad6227e49f8d6881c3a9e250619885372c)), refs [#148](https://github.com/PubCyBerry/Verbatim/issues/148)
* **core:** 새 화면이 쓸 그리는 약속과 글 배치를 core에 추가 ([17f3571](https://github.com/PubCyBerry/Verbatim/commit/17f357100a4237b6bd1eb0869b4e4b3a55a12c7c)), refs [#104](https://github.com/PubCyBerry/Verbatim/issues/104)
* **core:** 언어 모델이 고친 글을 넣기 전에 규칙으로 확인 ([adec64f](https://github.com/PubCyBerry/Verbatim/commit/adec64f35a7d241d7c555b78b85ef53633ac0253)), refs [#71](https://github.com/PubCyBerry/Verbatim/issues/71)
* **engine:** Qwen3-ASR을 직접 만든 엔진으로 실행 ([a26520a](https://github.com/PubCyBerry/Verbatim/commit/a26520a169a1a19cfb71c91a0004afcdacb6e7d2)), refs [#59](https://github.com/PubCyBerry/Verbatim/issues/59)
* **engine:** Whisper를 직접 만든 엔진으로 실행 ([c2d1972](https://github.com/PubCyBerry/Verbatim/commit/c2d1972d6ebc3f8c3daa326ae3e731dd0d01bfa0)), refs [#60](https://github.com/PubCyBerry/Verbatim/issues/60)
* **engine:** 화자 구분을 직접 만든 엔진으로 실행 ([34136c9](https://github.com/PubCyBerry/Verbatim/commit/34136c917c043c1a0dab8d02507c0230469a6738)), refs [#61](https://github.com/PubCyBerry/Verbatim/issues/61)
* **keyboard:** 규칙이 읽지 못한 지시를 언어 모델에 맡김 ([15d5ce0](https://github.com/PubCyBerry/Verbatim/commit/15d5ce0bdfd99b8d8250fe9850a1149cf18ef706)), refs [#73](https://github.com/PubCyBerry/Verbatim/issues/73)
* **keyboard:** 길게 누르는 시간을 0.3초로 단축 ([81f6650](https://github.com/PubCyBerry/Verbatim/commit/81f66503bab48f5aafc438bed7ba5ae228b53de9)), refs [#139](https://github.com/PubCyBerry/Verbatim/issues/139)
* **keyboard:** 말로 시켜 글을 고치는 버튼과 되돌리기 추가 ([cfcce11](https://github.com/PubCyBerry/Verbatim/commit/cfcce117df1990d9a426a4f8a7d0cff4011612f0)), refs [#67](https://github.com/PubCyBerry/Verbatim/issues/67)
* **keyboard:** 맨 아랫줄에 쉼표 키 추가 ([49f2b05](https://github.com/PubCyBerry/Verbatim/commit/49f2b05d685266e6b2d2ff4e2d2b9ac6a85a0673)), refs [#136](https://github.com/PubCyBerry/Verbatim/issues/136)
* **keyboard:** 복사한 글을 붙여넣는 버튼 추가 ([480e35c](https://github.com/PubCyBerry/Verbatim/commit/480e35c02cbe0a07d290be9cf8e7d632ab9936f5)), refs [#140](https://github.com/PubCyBerry/Verbatim/issues/140)
* **keyboard:** 위쪽 줄에 이모지 버튼 추가 ([5826488](https://github.com/PubCyBerry/Verbatim/commit/5826488d0976d51630434b211ef57585450468a8)), refs [#138](https://github.com/PubCyBerry/Verbatim/issues/138)
* **keyboard:** 천지인 자판 추가 ([03d9166](https://github.com/PubCyBerry/Verbatim/commit/03d9166382c33f3a705ceab2e0874b9dd1786f87)), refs [#142](https://github.com/PubCyBerry/Verbatim/issues/142)
* **keyboard:** 키의 종류마다 다른 진동 ([98f28e6](https://github.com/PubCyBerry/Verbatim/commit/98f28e6bae2c8f861cdc7b10d147113096982b3b)), refs [#137](https://github.com/PubCyBerry/Verbatim/issues/137)
* **keyboard:** 태블릿에서 키보드의 높이와 고치기 버튼의 자리를 제한 ([e7a522c](https://github.com/PubCyBerry/Verbatim/commit/e7a522c1483d48cc8957d7ad4baf909461c3a203)), refs [#160](https://github.com/PubCyBerry/Verbatim/issues/160)
* **nn:** Gemma 4 E2B 추가 ([53bde05](https://github.com/PubCyBerry/Verbatim/commit/53bde05698b7d5300f1da6f319c1222bbaed257f)), refs [#131](https://github.com/PubCyBerry/Verbatim/issues/131)
* **nn:** LFM3-1.7B 추가 ([4baee78](https://github.com/PubCyBerry/Verbatim/commit/4baee7832003ec17e90794e80185de03b27507d4)), refs [#70](https://github.com/PubCyBerry/Verbatim/issues/70)
* **nn:** Raon-1 nano 추가 ([bbfc7d5](https://github.com/PubCyBerry/Verbatim/commit/bbfc7d5e496c783853563c05f568e28b076a21f3)), refs [#132](https://github.com/PubCyBerry/Verbatim/issues/132)
* **nn:** 언어 모델에 묻고 답을 받는 방법과 Qwen3-1.7B 추가 ([7f2811e](https://github.com/PubCyBerry/Verbatim/commit/7f2811edbebad7d4f34ebe27accf26dcbebebc3c)), refs [#130](https://github.com/PubCyBerry/Verbatim/issues/130)
* **preview:** 새 화면을 PC의 Chrome에서 실행하는 도구 추가 ([9a96e19](https://github.com/PubCyBerry/Verbatim/commit/9a96e19ea6d19cd0bff8a01384833f7902043428)), refs [#108](https://github.com/PubCyBerry/Verbatim/issues/108)
* **screen:** WebView 없이 그리는 화면 추가 ([1df3eef](https://github.com/PubCyBerry/Verbatim/commit/1df3eef3b1c04c4d0cca60503a640de831ff275e))
* **screen:** 고르는 동안 겹칠 글의 줄 계산 ([7af36fe](https://github.com/PubCyBerry/Verbatim/commit/7af36fe6225559341c2af571b66878cf26ce74b3)), refs [#110](https://github.com/PubCyBerry/Verbatim/issues/110)
* **screen:** 언어 창의 자동 감지 아래에 알아보는 언어 표시 ([5074c87](https://github.com/PubCyBerry/Verbatim/commit/5074c8732131ff1eafd17255c3739ecb623aa2e8)), refs [#148](https://github.com/PubCyBerry/Verbatim/issues/148)
* **ui:** 넓은 화면에서 내용의 폭 제한 ([fbc2632](https://github.com/PubCyBerry/Verbatim/commit/fbc2632f7cb0c84694de5dc74230f5a59944d4bc)), refs [#160](https://github.com/PubCyBerry/Verbatim/issues/160)
* 모델을 받다가 연결이 끊기면 저절로 이어 받음 ([dd97c9d](https://github.com/PubCyBerry/Verbatim/commit/dd97c9deff623b88f754e5d9e7d42df146957954)), refs [#162](https://github.com/PubCyBerry/Verbatim/issues/162)
* 모델이 쓰는 저장 공간을 보이고 빨리 열기 위한 파일을 지울 수 있게 함 ([dede4a1](https://github.com/PubCyBerry/Verbatim/commit/dede4a17979edfa1069c7332725c632f93bbe673)), refs [#125](https://github.com/PubCyBerry/Verbatim/issues/125)
* 언어 모델을 목록에서 받고 고르고, 쓸 때만 열게 함 ([ff12a2f](https://github.com/PubCyBerry/Verbatim/commit/ff12a2f0e397964b0d873cdb4a9d23133a0e6533))


### Bug Fixes

* **app:** Rust 코드의 panic으로 끝났을 때 NPU를 막지 않게 함 ([cc5ee71](https://github.com/PubCyBerry/Verbatim/commit/cc5ee710a6c4af530a9dcf4c9ee654f5422666dd)), refs [#106](https://github.com/PubCyBerry/Verbatim/issues/106)
* **asr:** 언어가 자동일 때 짧은 소리를 영어로 받아쓰던 문제 수정 ([d4e7a09](https://github.com/PubCyBerry/Verbatim/commit/d4e7a09e08e8c4cbdb314a555fe8a043d89b762a)), refs [#148](https://github.com/PubCyBerry/Verbatim/issues/148)
* **core:** 고치기 규칙이 때와 목록을 잘못 고치던 경우 수정 ([20ae8df](https://github.com/PubCyBerry/Verbatim/commit/20ae8dfb0d1ec983888aeebc6919fcde66710b1d)), refs [#67](https://github.com/PubCyBerry/Verbatim/issues/67)
* **core:** 긴 글을 줄이며 뺀 옛 날짜와 절, 괄호를 막지 않음 ([d0c6c8f](https://github.com/PubCyBerry/Verbatim/commit/d0c6c8f9176f544d0f41f5ab8eb6483651faf408)), refs [#73](https://github.com/PubCyBerry/Verbatim/issues/73)
* **core:** 분명하지 않은 지시를 규칙이 읽어 틀린 글을 알리지 않고 넣던 오류 수정 ([5bea428](https://github.com/PubCyBerry/Verbatim/commit/5bea42879e80c02e0a59386d3459f79683f5474d)), refs [#207](https://github.com/PubCyBerry/Verbatim/issues/207)
* **core:** 사람이 바뀌거나 번역된 답을 놓치고 시킨 대로 고친 답을 막던 확인 수정 ([83b60c0](https://github.com/PubCyBerry/Verbatim/commit/83b60c05a58defce545997f45b0837dc79bdf6bb)), refs [#71](https://github.com/PubCyBerry/Verbatim/issues/71)
* **engine:** 길게 말한 구간의 짧은 꼬리를 앞 구간의 언어로 받아쓰도록 수정 ([ba27c5b](https://github.com/PubCyBerry/Verbatim/commit/ba27c5ba97639b641acee612b579a87d02a546c5))
* **keyboard:** 늦게 닿거나 판의 옆에 얹은 손가락이 지시를 취소하거나 글을 지우던 문제 수정 ([ad5634b](https://github.com/PubCyBerry/Verbatim/commit/ad5634bdeacb37d3e98418ac9f922da0f21afc3b)), refs [#206](https://github.com/PubCyBerry/Verbatim/issues/206)
* **keyboard:** 목록 뒤에 새로 듣기 시작한 글도 새 줄에 적음 ([49da9b3](https://github.com/PubCyBerry/Verbatim/commit/49da9b3331509f9ed651bd2a7f835a44c443133b)), refs [#127](https://github.com/PubCyBerry/Verbatim/issues/127)
* **keyboard:** 버튼을 거듭 누르다가 복사한 글을 붙여넣지 않게 함 ([f68f04a](https://github.com/PubCyBerry/Verbatim/commit/f68f04a4519599d67b2bf1ca2dfe93335dfd0777)), refs [#229](https://github.com/PubCyBerry/Verbatim/issues/229)
* **nn:** Whisper가 30초에 나뉜 구간의 끝에 말하지 않은 글을 붙이던 문제 수정 ([2f8b920](https://github.com/PubCyBerry/Verbatim/commit/2f8b920b2df872ff243486eca05dc3d0c40589a7))
* **nn:** 여러 스레드가 함께 쓰는 배열의 슬라이스를 조각 안에서만 만듦 ([a34f2d3](https://github.com/PubCyBerry/Verbatim/commit/a34f2d38654e5661ed72ad450097f84d14dfc205)), refs [#161](https://github.com/PubCyBerry/Verbatim/issues/161)
* **ui:** 페이지를 내리면 글이 상태 표시줄의 시계와 겹치던 문제 수정 ([8278e32](https://github.com/PubCyBerry/Verbatim/commit/8278e32fc23659072fbb9feb56c509479656dcdb)), refs [#165](https://github.com/PubCyBerry/Verbatim/issues/165)
* VPN을 쓸 때 Wi-Fi에서 시작한 모델 받기가 모바일 데이터로 이어지지 않게 함 ([f2de4c6](https://github.com/PubCyBerry/Verbatim/commit/f2de4c60c7f42c4ee9c63be0f3b71e297cb82ef5)), refs [#230](https://github.com/PubCyBerry/Verbatim/issues/230)
* Wi-Fi에서 시작한 모델 받기가 모바일 데이터로 이어지지 않게 함 ([9538c31](https://github.com/PubCyBerry/Verbatim/commit/9538c31123287434af7f3791cf9da1179f855f53)), refs [#200](https://github.com/PubCyBerry/Verbatim/issues/200)
* 모델의 저장 공간을 실제로 쓰는 만큼 확인하고, 보여 주고, 지움 ([7006597](https://github.com/PubCyBerry/Verbatim/commit/70065977ed6ca574f70fa42a75bad5770b443f9e)), refs [#201](https://github.com/PubCyBerry/Verbatim/issues/201)
* 받기가 실제와 다른 상태를 보이거나 늦게 취소되던 문제 수정 ([f79f595](https://github.com/PubCyBerry/Verbatim/commit/f79f5954b08ddf8021cd24b538308a9130769a3f)), refs [#202](https://github.com/PubCyBerry/Verbatim/issues/202)


### Performance Improvements

* **engine:** 다시 놓은 가중치를 파일로 저장해 메모리를 줄임 ([c5feffd](https://github.com/PubCyBerry/Verbatim/commit/c5feffd0959a82cd20e0eb521e7684b175b0b51b)), refs [#65](https://github.com/PubCyBerry/Verbatim/issues/65)
* **nn:** 읽어 둔 지시문의 상태를 파일로 저장해 언어 모델을 빨리 다시 엶 ([75c0929](https://github.com/PubCyBerry/Verbatim/commit/75c0929da3f2c81bda10fcf749a0c0c296830cb9))
* **npu:** 음성 길이에 맞는 짧은 encoder 그래프를 골라 실행 ([c4af8c0](https://github.com/PubCyBerry/Verbatim/commit/c4af8c04d959a44b9867308575df683f0ddc85eb)), refs [#52](https://github.com/PubCyBerry/Verbatim/issues/52)

## [0.7.1](https://github.com/PubCyBerry/Verbatim/compare/v0.7.0...v0.7.1) (2026-12-23)


### Bug Fixes

* **app:** 앱이 켜지는 도중에 다시 열려도 종료되지 않게 함 ([9bcb74a](https://github.com/PubCyBerry/Verbatim/commit/9bcb74a3bdafe9e2c1ed4acb0d4ee04f462068b5)), refs [#149](https://github.com/PubCyBerry/Verbatim/issues/149)

## [0.7.0](https://github.com/PubCyBerry/Verbatim/compare/v0.6.1...v0.7.0) (2026-12-23)


### ⚠ BREAKING CHANGES

* **app:** Android 12 이하의 기기와 arm64-v8a가 아닌 기기에는 설치할 수 없습니다.

### Features

* **app:** Tauri의 Kotlin 클래스와 Gradle 없이 APK 빌드 ([42763f4](https://github.com/PubCyBerry/Verbatim/commit/42763f44cb6ebed078a485b64eeee88fbd976995))
* **app:** 글이 이어지는 화면과 기록, 사전 추가 ([c20ff16](https://github.com/PubCyBerry/Verbatim/commit/c20ff16115755e534638390589aff3ad82e11736))
* **app:** 받아쓴 글의 간투어, 되풀이, 고친 말, 숫자, 목록을 다듬음 ([6ffdf9b](https://github.com/PubCyBerry/Verbatim/commit/6ffdf9bfc349cd6e9d407d0622a93aad6b1cfaab)), refs [#43](https://github.com/PubCyBerry/Verbatim/issues/43)
* **app:** 배포 범위를 Android 13 이상의 arm64-v8a로 좁히고 앱 크기를 줄임 ([cf070ab](https://github.com/PubCyBerry/Verbatim/commit/cf070ab97f0196b5d5adbe5e36d185e527f36c80))
* **app:** 제어부와 Android 연결을 Tauri 2로 작성, 화면이 가려져도 받아쓰기와 받기 계속 ([9869415](https://github.com/PubCyBerry/Verbatim/commit/986941505a66d7d2834734154a6560c471ffa699))
* **audio:** 스테레오 마이크 입력과 작은 소리 증폭 제거 ([ff3cb84](https://github.com/PubCyBerry/Verbatim/commit/ff3cb84845bca397b11f4fb78f6ae4a8a98980df))
* **core:** 앱과 화면과 도구가 함께 쓰는 형식과 규칙을 Rust로 작성 ([03702a2](https://github.com/PubCyBerry/Verbatim/commit/03702a2de0f3b06dfc8a65d99c5b828bc5ea5ada))
* **engine:** GPU 실행을 빼고 NPU를 우선으로 사용 ([94f0bad](https://github.com/PubCyBerry/Verbatim/commit/94f0badf7889176fe1e1942fb3e398d9490300ca))
* **engine:** 받아쓰기 엔진과 NPU 실행 코드를 Rust로 작성 ([cd82777](https://github.com/PubCyBerry/Verbatim/commit/cd82777544e0973147d195db227a6d98317567c4))
* **keyboard:** 다른 앱의 입력란에 말로 적는 음성 키보드 추가 ([df99815](https://github.com/PubCyBerry/Verbatim/commit/df9981506d1c0bb7afd469f1f792de241be808dd))
* **keyboard:** 대화 앱에 말한 글의 마지막 마침표를 넣지 않음 ([20013a9](https://github.com/PubCyBerry/Verbatim/commit/20013a963bb364ad53f02ec3704fdec845b58fc5)), refs [#68](https://github.com/PubCyBerry/Verbatim/issues/68)
* **keyboard:** 음성 키보드의 화면을 다시 만들고 손으로 치는 자판 추가 ([0ff6b82](https://github.com/PubCyBerry/Verbatim/commit/0ff6b8228da88a538cfa4e244b1eb02261cb4a2d))
* **keys:** 손으로 치는 자판과 낱말 제안의 로직 추가 ([a1cf783](https://github.com/PubCyBerry/Verbatim/commit/a1cf7837390b2a1af31cf9fc3c712abd3314c65e))
* **nn:** 글 다듬기 모델(Qwen3)의 실행 추가 ([be82d17](https://github.com/PubCyBerry/Verbatim/commit/be82d17c6a0d943a70d4ad33e11744537826b54a))
* **tools:** 성능 측정과 NPU 변환 도구를 Rust로 작성 ([7d61b40](https://github.com/PubCyBerry/Verbatim/commit/7d61b40fb1eb70f9e1cad8bddb746a709b42ca47))
* **ui:** 글 다듬기가 고친 곳을 보여 주는 움직임과 말한 그대로의 글로 바꾸는 조작 추가 ([80cada8](https://github.com/PubCyBerry/Verbatim/commit/80cada8f8ffd34fe74db2005238fca3c340faba0))
* **ui:** 속도를 RTF 대신 RTFx로 표시 ([12a5f16](https://github.com/PubCyBerry/Verbatim/commit/12a5f166b7f83c60e2a8159ccd8d48df2c8e5115))
* **ui:** 화면을 Leptos로 작성 ([f871b9f](https://github.com/PubCyBerry/Verbatim/commit/f871b9fb67d8d79813f81dfe8de5c3d4f3b5c2cc))
* **ui:** 화면의 움직임을 스프링으로 통일하고 조작에 맞춘 진동을 추가함 ([7367e96](https://github.com/PubCyBerry/Verbatim/commit/7367e96f9c5a216e79a53cd48643e6782049007c))
* **xtask:** 빌드 준비와 APK 빌드를 Rust로 작성 ([79ca20b](https://github.com/PubCyBerry/Verbatim/commit/79ca20b4f7c863947691bfa50d7690eb7096f4f1))


### Bug Fixes

* **android:** WebView를 그리는 프로세스가 끝나도 앱을 유지 ([fe6bfd9](https://github.com/PubCyBerry/Verbatim/commit/fe6bfd98f242a74b8e97ae5177e31ae1ae143c36))
* **android:** 음성 키보드와 앱의 수명, 권한, 자동 시험의 오류 수정 ([94dafb9](https://github.com/PubCyBerry/Verbatim/commit/94dafb9f566ce889130444e02dc63c0eb14185ff))
* **app:** NPU가 실패하거나 앱이 강제로 끝난 뒤의 처리 수정 ([eca498a](https://github.com/PubCyBerry/Verbatim/commit/eca498aef310039e063646a03e36d9ab93b1659b)), refs [#47](https://github.com/PubCyBerry/Verbatim/issues/47)
* **app:** 간투어와 글자가 같은 말을 지우거나 되돌린 글을 덮어쓰던 오류 수정 ([609281d](https://github.com/PubCyBerry/Verbatim/commit/609281dcf0af3e8434fd9d53e8b2bbd14a91c600))
* **app:** 다듬은 글을 되돌릴 때 화면이 바뀌지 않거나 다른 구간이 바뀌던 오류 수정 ([9548ca4](https://github.com/PubCyBerry/Verbatim/commit/9548ca4279105ebcaa85fde6d4247b21fac41f97))
* **app:** 받아쓰기의 수명과 기록 읽기의 오류 수정 ([556c02a](https://github.com/PubCyBerry/Verbatim/commit/556c02af3f5d1b68e3be0310f3fd5b77e42301ec))
* **app:** 버린 글이 기록에 다시 저장되지 않게 함 ([f0996f9](https://github.com/PubCyBerry/Verbatim/commit/f0996f91e5dc5a1ca5042080dc15bd59a49cba83))
* **app:** 음성 키보드로 말하면 앱의 글이 빈 화면으로 바뀌던 문제와 화면의 오류 수정 ([46a602c](https://github.com/PubCyBerry/Verbatim/commit/46a602cf1e6a937469635766ef529a016a4baa36))
* **core:** 뜻이 있는 말을 간투어로 빼던 문제를 고치고 고쳐 말한 물음과 단위를 다듬음 ([9cfc29b](https://github.com/PubCyBerry/Verbatim/commit/9cfc29b0a8e9529dfb733679ca95414a57a94992)), refs [#78](https://github.com/PubCyBerry/Verbatim/issues/78)
* **core:** 사전, 띄어쓰기, 화자 수, 저장한 값의 오류 수정 ([08a2330](https://github.com/PubCyBerry/Verbatim/commit/08a233041f2a78a4948b9ca59d252b6de8dcf256))
* **engine:** NPU나 단어 타임스탬프가 실패해도 글을 잃지 않게 하고 메모리를 줄임 ([90ceb65](https://github.com/PubCyBerry/Verbatim/commit/90ceb65657d0ea7ce6fb8a97fd35c9bdfa0c2778))
* **engine:** PC에 clang이 있어도 NDK의 header로 QNN 정의 생성 ([86af678](https://github.com/PubCyBerry/Verbatim/commit/86af678fa39eb494e26f04b520383aa30019874a))
* **engine:** 단어 타임스탬프를 쓰지 않을 때 head를 계산하지 않음 ([78179f7](https://github.com/PubCyBerry/Verbatim/commit/78179f71d76c7e6ed1ffd82e7080aedb47369c94))
* **engine:** 자동 언어가 한국어를 일본어로 받아쓰면 한국어로 다시 전사 ([f72bb1c](https://github.com/PubCyBerry/Verbatim/commit/f72bb1c7d9daeb71d1b8231fa830bd47c79cc3a9)), refs [#134](https://github.com/PubCyBerry/Verbatim/issues/134)
* **keyboard:** 닫힌 동안 화면이 바뀌어도 맨 아래 줄이 가려지지 않음 ([bac1057](https://github.com/PubCyBerry/Verbatim/commit/bac105738ad0c5e433fde514b961ed006c7c01c1)), refs [#124](https://github.com/PubCyBerry/Verbatim/issues/124)
* **keyboard:** 목록 뒤에 이어 말한 글, 이모지 목록, 배운 낱말의 오류 수정 ([e759410](https://github.com/PubCyBerry/Verbatim/commit/e7594105e714f49f767fe51a12b9027d1c7c49be)), refs [#42](https://github.com/PubCyBerry/Verbatim/issues/42)
* **keyboard:** 앱을 덮어 설치한 뒤 처음 연 키보드의 맨 아래 줄이 가려지지 않음 ([f4e3209](https://github.com/PubCyBerry/Verbatim/commit/f4e320961fb6d81dd6fd9ab0ca982b744e14a0d6)), refs [#124](https://github.com/PubCyBerry/Verbatim/issues/124)
* **keyboard:** 키보드가 보이지 않으면 약 2초 뒤 듣기를 멈춤 ([e446c08](https://github.com/PubCyBerry/Verbatim/commit/e446c086c56c5f7000ba7d7bc810c1f16befdc2c)), refs [#86](https://github.com/PubCyBerry/Verbatim/issues/86)
* **keyboard:** 키의 진동이 소리 모드를 따르게 하고 지구 모양 버튼을 없앰 ([5fb6e81](https://github.com/PubCyBerry/Verbatim/commit/5fb6e810f2a6ea66f67d8cb52f335ffc2a1a1c36)), refs [#135](https://github.com/PubCyBerry/Verbatim/issues/135)
* **keyboard:** 화면을 돌리면 받아쓰기가 멈추고 말한 글이 앞뒤 글과 붙던 오류 수정 ([22189c7](https://github.com/PubCyBerry/Verbatim/commit/22189c779788c255aa8db01439755a0f7f59c7d0))
* **keys:** 한 번만 적은 표기가 배운 낱말에 저장되던 오류 수정 ([2cd06b9](https://github.com/PubCyBerry/Verbatim/commit/2cd06b94a7cee6898c5e7ad8190a75632c99ed5d))
* **nn:** 구간의 길이에 따라 mel 값이 달라지지 않게 함 ([5c71192](https://github.com/PubCyBerry/Verbatim/commit/5c71192c05ff5be7ad505b29b5e50db3238e549c))
* **nn:** 코어를 얻지 못한 스레드를 기다리지 않음 ([95649fa](https://github.com/PubCyBerry/Verbatim/commit/95649faa0e13cf7850a6fc6b2fce051f374f78cc))
* **ui:** 받아쓰기를 시작한 누름이 완료와 버리기 버튼에 닿지 않게 함 ([afc2615](https://github.com/PubCyBerry/Verbatim/commit/afc26154fb554d3271f72c4a8ed5fb22cec3516e)), refs [#63](https://github.com/PubCyBerry/Verbatim/issues/63)
* **ui:** 사전에서 뺀 단어가 다시 저장되던 오류 수정 ([517656c](https://github.com/PubCyBerry/Verbatim/commit/517656c3f807ac4028c8b619ee9ce791ce7bda00)), refs [#102](https://github.com/PubCyBerry/Verbatim/issues/102)
* **ui:** 완료를 빠르게 두 번 누르면 받아쓰기가 다시 시작되던 문제 수정 ([9d42025](https://github.com/PubCyBerry/Verbatim/commit/9d420251b0d4a094d7cbc101b387ca5860db4695))
* **ui:** 짧게 누른 마이크가 바로 멈추고 되돌린 구간에 줄이 그어지던 오류 수정 ([79975aa](https://github.com/PubCyBerry/Verbatim/commit/79975aa264231a99b8e471cad4b6f524e9c48fde))
* **xtask:** setup에서 화면까지 빌드 ([a28eb2c](https://github.com/PubCyBerry/Verbatim/commit/a28eb2cc7ba863251ed9354ff00c9245c50d737b))
* **xtask:** 홈 폴더가 맨 위 폴더인 곳에서도 APK 빌드 ([5582dda](https://github.com/PubCyBerry/Verbatim/commit/5582dda588349210c6be810d7e0c1ddcefd268c5))


### Performance Improvements

* **engine:** Cohere Transcribe 2를 Rust와 arm64 어셈블리로 만든 verbatim-nn으로 실행 ([4c2ddd8](https://github.com/PubCyBerry/Verbatim/commit/4c2ddd801df6b6d8fd00703fdb4b273026ed6c79))
* **engine:** NPU로 실행할 때 CPU 스레드를 필요한 만큼만 사용 ([7945b1b](https://github.com/PubCyBerry/Verbatim/commit/7945b1b142a9f31d0e83475836688d73bf07d3d1))
* **nn:** VAD 가중치의 배치를 바꿔 APK 크기 축소 ([723839b](https://github.com/PubCyBerry/Verbatim/commit/723839be0784d0a3b5fc6fd8a54f3e8b1509a09b)), refs [#55](https://github.com/PubCyBerry/Verbatim/issues/55)

## [0.6.1](https://github.com/PubCyBerry/Verbatim/compare/v0.6.0...v0.6.1) (2026-12-21)


### Bug Fixes

* **npu:** Qwen3-ASR의 외부 encoder 경로에서 configure_sched_n_threads 호출 ([#14](https://github.com/PubCyBerry/Verbatim/issues/14)) ([62ae2f3](https://github.com/PubCyBerry/Verbatim/commit/62ae2f3847439d62aac9852c39ff36a0e7978457))

## [0.6.0](https://github.com/PubCyBerry/Verbatim/compare/v0.5.0...v0.6.0) (2026-12-20)


### Features

* **app:** runBench와 tools/bench로 Galaxy S25의 속도와 전성비 측정 ([#12](https://github.com/PubCyBerry/Verbatim/issues/12)) ([01998ff](https://github.com/PubCyBerry/Verbatim/commit/01998ff25db5f68713c35ad5bc1811e8f5d027f4))
* **npu:** QwenEncoder로 Qwen3-ASR encoder를 NPU에서 실행 ([#13](https://github.com/PubCyBerry/Verbatim/issues/13)) ([68c1a0b](https://github.com/PubCyBerry/Verbatim/commit/68c1a0bf160b76a67e60eec4407cc76fcc5c6bdf))


### Bug Fixes

* **gpu:** DeviceCheck가 내용이 다른 음성 두 개를 이어서 전사해 확인 ([#10](https://github.com/PubCyBerry/Verbatim/issues/10)) ([b0ddece](https://github.com/PubCyBerry/Verbatim/commit/b0ddecef2b8228cd0fb2bd2367bec03b94c8fae2))

## [0.5.0](https://github.com/PubCyBerry/Verbatim/compare/v0.4.0...v0.5.0) (2026-12-20)


### Features

* **app:** SpeakerLabeler로 화자 구분, 메시지에 화자 번호 표시 ([#9](https://github.com/PubCyBerry/Verbatim/issues/9)) ([dcc6808](https://github.com/PubCyBerry/Verbatim/commit/dcc6808ca816e80a0dc12e8d301099fc286b1898))
* **engine:** 실행 장치에 NPU 추가 (Snapdragon 8 Elite, encoder를 QNN으로 실행) ([a846314](https://github.com/PubCyBerry/Verbatim/commit/a8463144fa517a1903886e2a7db727863a526308))
* **model:** Whisper large-v3-turbo의 NPU용 encoder 받기 ([a846314](https://github.com/PubCyBerry/Verbatim/commit/a8463144fa517a1903886e2a7db727863a526308))
* **tools:** Cohere Transcribe 2의 encoder를 NPU용으로 변환하는 도구 ([a846314](https://github.com/PubCyBerry/Verbatim/commit/a8463144fa517a1903886e2a7db727863a526308))


### Bug Fixes

* **gpu:** OpenCL로 모델을 올리다 앱이 종료되는 문제 수정 ([a846314](https://github.com/PubCyBerry/Verbatim/commit/a8463144fa517a1903886e2a7db727863a526308))

## [0.4.0](https://github.com/PubCyBerry/Verbatim/compare/v0.3.0...v0.4.0) (2026-12-19)


### Features

* **engine:** GPU에 모델을 처음 올릴 때 전사 결과를 검증하고 틀리면 CPU로 열기 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))
* **engine:** 실행 장치에 Adreno용 GPU(OpenCL) 추가 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))
* **model:** Qwen3-ASR 1.7B Q4_K_M 추가 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))
* **ui:** 단어 타임스탬프를 내지 않는 모델도 정렬 모델로 단어별 시각 표시 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))


### Bug Fixes

* **engine:** Adreno의 Vulkan에서 전사 결과가 깨지고 화면이 멈추던 문제의 수정 적용 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))
* **pipeline:** 최종 결과를 늦추는 느린 중간 결과 건너뛰기 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))

## [0.3.0](https://github.com/PubCyBerry/Verbatim/compare/v0.2.0...v0.3.0) (2026-12-19)


### Features

* **audio:** 스테레오 마이크 입력 추가 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **engine:** 실행 장치 설정 추가, GPU(Vulkan)로 모델 실행 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **ui:** 공유, 복사, 샘플 재생 버튼 삭제 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **ui:** 단어 타임스탬프를 메시지에서 펼쳐 표시 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **ui:** 모델 목록을 모델당 두 줄로 축소 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **ui:** 전사 결과를 구간 하나가 메시지 하나인 목록으로 표시 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))


### Bug Fixes

* **ui:** 설정 패널과 모델 목록을 위로 던지면 계속 떨리던 문제 수정 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))

## [0.2.0](https://github.com/PubCyBerry/Verbatim/compare/v0.1.0...v0.2.0) (2026-12-19)


### Features

* **audio:** 작은 소리 자동 증폭 추가, 음성 판정 임계값의 기본값을 0.4로 변경 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* **model:** Qwen3-ASR 1.7B, 0.6B와 Whisper large-v3-turbo 추가 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* **ui:** 듣는 동안 입력 크기 막대와 수치 표시 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* **ui:** 메인 화면의 모델 카드에 로드 시간, 평균 RTF, 메모리 표시 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* **ui:** 모델 목록을 사양 표가 있는 카드로 재구성 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* 음성 명령과 모델 파일에서 가져오기 삭제 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
