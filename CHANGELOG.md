# Changelog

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
