//! PC 시뮬레이터로 star-catch을 실행한다. `dotbox run`이 이 바이너리를 실행한다.
//! 조작: 왼쪽 모듈 WASD + Space, 오른쪽 모듈 방향키 + Enter, F2 링크 끊기/잇기, Esc 종료.

use dotbox_core::Games;
use star_catch::StarCatch;

fn main() -> dotbox_core::Result<()> {
    // 시뮬레이터는 마스터와 슬레이브 엔진을 둘 다 돌리므로 클로저로 게임 목록을 두 벌 생성한다.
    dotbox_sim::run(|| {
        Games::new()
            .with(StarCatch::new())      // 0번 게임: 30초 제한 일반 모드
            .with(StarCatch::practice()) // 1번 게임: 시간 제한 없는 연습 모드
    })
}