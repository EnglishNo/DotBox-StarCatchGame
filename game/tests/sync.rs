//! 두 모듈 엔진을 메모리 링크로 이어, 오른쪽 모듈이 왼쪽 모듈의 상태를 그리는지 확인한다.

use dotbox_core::testing::{FakeDisplay, FakeInput, LoopbackLink, loopback_pair};
use dotbox_core::{Engine, EngineConfig, Io, LinkState, Rgb, Side};
use star_catch::StarCatch;

/// 왼쪽·오른쪽 모듈 한 쌍. 인덱스 0이 왼쪽(마스터), 1이 오른쪽(슬레이브)이다.
struct Pair {
    engines: [Engine; 2],        // [왼쪽 엔진, 오른쪽 엔진]
    displays: [FakeDisplay; 2],  // [왼쪽 가상 화면, 오른쪽 가상 화면]
    inputs: [FakeInput; 2],      // [왼쪽 가상 입력, 오른쪽 가상 입력]
    links: [LoopbackLink; 2],    // [왼쪽 메모리 링크, 오른쪽 메모리 링크]
}

impl Pair {
    /// `from_ms`부터 `to_ms`까지 2 ms마다 두 엔진을 한 번씩 돌린다.
    fn run(&mut self, from_ms: u32, to_ms: u32) {
        for now_ms in (from_ms..to_ms).step_by(2) {
            for i in [1, 0] {
                let mut io = Io {
                    display: &mut self.displays[i], // 해당 모듈의 화면 장치
                    input: &mut self.inputs[i],     // 해당 모듈의 입력 장치
                    link: &mut self.links[i],       // 해당 모듈의 통신 링크
                    buzzer: None,                   // 테스트에서는 부저 생략
                };
                self.engines[i].step(now_ms, &mut io).unwrap(); // 현재 시각 기준으로 엔진 1회 실행
            }
        }
    }
}

#[test]
fn right_module_draws_the_masters_state() {
    let (left_link, right_link, switch) = loopback_pair(); // 서로 연결된 링크 쌍과 차단 스위치 생성
    let build_id = *b"tutorial";                           // 두 모듈이 일치해야 하는 8바이트 빌드 ID

    let mut pair = Pair {
        engines: [Side::Left, Side::Right].map(|side| {
            Engine::new(StarCatch::new(), EngineConfig::new(side, build_id), 0).unwrap()
        }),
        displays: Default::default(), // 가상 디스플레이 2개 초기화
        inputs: Default::default(),   // 가상 입력 2개 초기화
        links: [left_link, right_link],
    };

    // 0 ms ~ 1000 ms(1초) 동안 실행하여 두 모듈이 연결되고 초기 화면이 동기화되도록 한다.
    pair.run(0, 1000);
    assert_eq!(pair.engines[0].link_state(), LinkState::Connected); // 왼쪽 모듈 연결 확인

    // P2의 시작 위치 (24, 7)은 오른쪽 패널(x: 16~31) 기준 로컬 좌표 (8, 7)에 해당한다.
    let right_panel = pair.displays[1].last_frame();                // 오른쪽 16×16 패널 픽셀 배열
    assert_eq!(right_panel[7 * 16 + 8], Rgb::new(0, 128, 255));     // P2 파란색 렌더링 확인

    // 링크 스위치를 끊으면 500 ms 뒤 양쪽 모두 연결 끊김으로 판단하고 상대를 다시 찾는다.
    switch.set_connected(false); // 물리적 링크 단절 시뮬레이션
    pair.run(1000, 1600);        // 600 ms 추가 진행 (500 ms 타임아웃 초과)
    assert_eq!(pair.engines[0].link_state(), LinkState::Searching); // 왼쪽 모듈 탐색 상태 확인
    assert_eq!(pair.engines[1].link_state(), LinkState::Searching); // 오른쪽 모듈 탐색 상태 확인
}