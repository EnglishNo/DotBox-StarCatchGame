//! 별 모으기(Star Catch): DotBox Engine 튜토리얼 예제.
//!
//! - 화면 구성(Wide, 32×16):
//!   - `y = 0`    : 상단 점수 막대 (왼쪽 P1, 오른쪽 P2) 및 모듈 분리 구분점
//!   - `y = 1..14`: 플레이어와 별이 움직이는 게임 필드
//!   - `y = 15`   : 하단 남은 시간 막대 (제한 시간 모드 전용)

use dbx::{
    Context, Direction, DockState, Error, FrameBuffer, Game, GameConfig, GameState,
    Icon, Input, Note, PlayerInput, Rgb, ScreenLayout, StateReader, StateWriter,
};
use dotbox_core as dbx;

// ============================================================================
// 1. 색상 · 효과음 · 게임 밸런스 상수
// ============================================================================

const PLAYER_COLORS: [Rgb; 2] = [
    Rgb::new(0, 255, 0),   // P1 기본 색상 (초록)
    Rgb::new(0, 128, 255), // P2 기본 색상 (파랑)
];
const STAR_COLOR: Rgb = Rgb::new(255, 220, 0);      // 별 색상 (노랑)
const CHARGED_COLOR: Rgb = Rgb::new(255, 255, 255); // 대시 충전 완료 표시 (흰색)
const STALE_COLOR: Rgb = Rgb::new(40, 40, 40);      // P2 연결 끊김 표시 (어두운 회색)
const TIME_COLOR: Rgb = Rgb::new(0, 200, 200);      // 하단 시간 막대 (청록)
const DIVIDER_COLOR: Rgb = Rgb::new(80, 80, 80);    // 모듈 분리 시 중앙 구분점 (회색)

// 효과음: Note::new(주파수 Hz, 길이 ms), Note::rest(쉼표 길이 ms)
static PICKUP: [Note; 2] = [Note::new(988, 40), Note::new(1319, 80)]; // 별 획득음
static DASH: [Note; 1] = [Note::new(440, 30)];                        // 대시 발동음
static GAME_OVER: [Note; 4] = [                                       // 판 종료 멜로디
    Note::new(784, 120),
    Note::rest(40),
    Note::new(659, 120),
    Note::new(523, 240),
];

const REPEAT_DELAY_TICKS: u8 = 12; // 방향키를 꾹 누를 때 첫 연속 이동까지 대기 틱
const CHARGE_TICKS: u8 = 15;       // 대시 완충에 필요한 버튼 홀드 틱 (30FPS 기준 0.5초)
const DASH_CELLS: usize = 3;       // 대시 1회당 순간 이동 칸 수
const ROUND_TICKS: u16 = 30 * 30;  // 한 판 제한 시간 (30FPS × 30초 = 900틱)

// ============================================================================
// 2. 메뉴 아이콘 (컴파일 타임 생성)
// ============================================================================

/// 메인 메뉴에 표시할 16×16 노란 십자 별 아이콘.
pub static ICON: Icon = make_icon();

/// 컴파일 시점에 16×16 픽셀 버퍼를 채워 아이콘을 만든다.
const fn make_icon() -> Icon {
    let mut icon = [Rgb::BLACK; 256];
    let mut y = 0;

    while y < 16 {
        let mut x = 0;
        while x < 16 {
            // 중앙 2px 두께(7, 8번 줄)로 가로·세로 막대를 교차시켜 별 모양 생성
            let vertical = (x == 7 || x == 8) && y >= 3 && y <= 12;
            let horizontal = (y == 7 || y == 8) && x >= 3 && x <= 12;

            if vertical || horizontal {
                icon[y * 16 + x] = STAR_COLOR;
            }
            x += 1;
        }
        y += 1;
    }

    icon
}

// ============================================================================
// 3. 게임 로직 객체 (마스터 전용 내부 상태)
// ============================================================================

/// 게임 본체.
/// 마스터(연산 담당)에서만 사용하며, 렌더링이나 네트워크 동기화가 불필요한 값을 보관한다.
#[derive(Debug)]
pub struct StarCatch {
    name: &'static str,       // 엔진에 등록할 게임 식별 이름
    move_wait: [u8; 2],       // 플레이어별 다음 연속 이동까지 남은 대기 틱
    facing: [Direction; 2],   // 플레이어별 마지막으로 바라본 방향 (대시 방향 기준)
    charge: [u8; 2],          // 플레이어별 버튼 홀드 누적 틱
    round_ticks: Option<u16>, // 제한 시간 (Some: 일반 모드, None: 무제한 연습 모드)
}

impl StarCatch {
    /// 30초 제한 시간이 있는 기본 모드 생성자.
    pub fn new() -> Self {
        Self {
            name: "star-catch",
            move_wait: [0; 2],
            facing: [Direction::Right, Direction::Left], // P1은 오른쪽, P2는 왼쪽을 향해 시작
            charge: [0; 2],
            round_ticks: Some(ROUND_TICKS),
        }
    }

    /// 시간 제한이 없는 연습 모드 생성자.
    pub fn practice() -> Self {
        Self {
            name: "star-catch-practice",
            move_wait: [0; 2],
            facing: [Direction::Right, Direction::Left],
            charge: [0; 2],
            round_ticks: None,
        }
    }

    /// 아날로그 스틱 기울기 크기에 따라 연속 이동 간격을 결정한다.
    /// - 끝까지 기울임(절댓값 90 이상): 3틱마다 1칸 (빠름)
    /// - 살짝 기울임(90 미만)         : 8틱마다 1칸 (느림)
    fn repeat_interval(player: &PlayerInput) -> u8 {
        let tilt = player
            .axis_x
            .unsigned_abs()
            .max(player.axis_y.unsigned_abs());

        if tilt >= 90 { 3 } else { 8 }
    }

    /// 특정 플레이어(index: 0=P1, 1=P2)의 이번 틱 입력을 처리한다.
    fn control(
        &mut self,
        index: usize,
        player: &PlayerInput,
        state: &mut StarCatchState,
        ctx: &mut Context,
    ) {
        // 1) 바라보는 방향 갱신
        if let Some(direction) = player.direction {
            self.facing[index] = direction;
        }

        // 2) 방향키 이동 계산: 첫 입력 시 즉시 1칸, 유지 시 기울기에 맞춰 반복 이동
        let mut steps = 0;
        if player.direction_pressed.is_some() {
            steps = 1;
            self.move_wait[index] = REPEAT_DELAY_TICKS;
        } else if player.direction.is_some() {
            if self.move_wait[index] == 0 {
                steps = 1;
                self.move_wait[index] = Self::repeat_interval(player);
            } else {
                self.move_wait[index] -= 1;
            }
        }

        // 3) 버튼 충전 및 대시 발동: 누르는 동안 충전, 완충 후 떼면 3칸 대시
        if player.button.held {
            self.charge[index] = self.charge[index].saturating_add(1); // u8 오버플로 방지
        }

        if player.button.released {
            if self.charge[index] >= CHARGE_TICKS {
                steps = DASH_CELLS;
                ctx.play_sound(&DASH);
            }
            self.charge[index] = 0;
        }

        // 화면 표시용 완충 상태 동기화
        state.charged[index] = self.charge[index] >= CHARGE_TICKS;

        // 4) 실제 이동 적용 (대시 경로상의 별도 놓치지 않도록 1칸씩 순차 판정)
        let (dx, dy) = self.facing[index].delta();
        for _ in 0..steps {
            let (x, y) = state.players[index];
            let x = (i32::from(x) + dx).clamp(0, 31) as u8; // 좌우 화면 경계 (0~31)
            let y = (i32::from(y) + dy).clamp(1, 14) as u8; // 상단 점수줄(0)·하단 시간줄(15) 제외
            state.players[index] = (x, y);

            // 별과 겹치면 득점 후 빈 자리에 별 재배치
            if (x, y) == state.star {
                state.scores[index] = state.scores[index].saturating_add(1);
                state.star = place_star(ctx, &state.players);
                ctx.play_sound(&PICKUP);
            }
        }
    }
}

// ============================================================================
// 4. 동기화용 게임 상태 (직렬화 / 역직렬화)
// ============================================================================

/// 화면 렌더링에 필요한 모든 상태.
/// 마스터에서 슬레이브(보조 모듈)로 매 틱 직렬화되어 전송된다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StarCatchState {
    pub players: [(u8, u8); 2], // P1, P2 위치 (x: 0..=31, y: 1..=14)
    pub star: (u8, u8),         // 별 위치 (x: 0..=31, y: 1..=14)
    pub scores: [u8; 2],        // P1, P2 점수
    pub timed: bool,            // 제한 시간 모드 여부
    pub time_left: u16,         // 남은 시간 (틱)
    pub over: bool,             // 판 종료 여부 (true면 결과 화면 출력)
    pub charged: [bool; 2],     // 플레이어별 대시 완충 여부
    pub p2_stale: bool,         // P2 모듈 입력 끊김 여부
    pub undocked: bool,         // 두 모듈이 물리적으로 분리되었는지 여부
}

impl GameState for StarCatchState {
    // 직렬화 바이트 합계: players(4) + star(2) + scores(2) + timed(1)
    // + time_left(2) + over(1) + charged(2) + p2_stale(1) + undocked(1) = 16바이트
    const MAX_BYTES: usize = 16;

    fn encode(&self, out: &mut StateWriter<'_>) -> dbx::Result<()> {
        for (x, y) in self.players {
            out.u8(x)?;
            out.u8(y)?;
        }
        out.u8(self.star.0)?;
        out.u8(self.star.1)?;
        out.bytes(&self.scores)?;   // [u8; 2]를 한 번에 기록
        out.bool(self.timed)?;
        out.u16(self.time_left)?;
        out.bool(self.over)?;
        out.bool(self.charged[0])?;
        out.bool(self.charged[1])?;
        out.bool(self.p2_stale)?;
        out.bool(self.undocked)
    }

    fn decode(input: &mut StateReader<'_>) -> dbx::Result<Self> {
        // 좌표 1쌍을 읽고 유효 필드 범위(x: 0..=31, y: 1..=14)를 검증하는 헬퍼 클로저
        let mut point = || -> dbx::Result<(u8, u8)> {
            let (x, y) = (input.u8()?, input.u8()?);
            if x > 31 || !(1..=14).contains(&y) {
                return Err(Error::InvalidArgument); // 범위 이탈 데이터 거부
            }
            Ok((x, y))
        };

        let players = [point()?, point()?];
        let star = point()?;

        Ok(Self {
            players,
            star,
            scores: input.array()?, // 2바이트 배열([u8; 2]) 복원
            timed: input.bool()?,
            time_left: input.u16()?,
            over: input.bool()?,
            charged: [input.bool()?, input.bool()?],
            p2_stale: input.bool()?,
            undocked: input.bool()?,
        })
    }
}

// ============================================================================
// 5. 보조 함수 및 렌더링
// ============================================================================

/// 플레이어 위치와 겹치지 않는 무작위 필드 좌표(x: 0..32, y: 1..15)를 반환한다.
fn place_star(ctx: &mut Context, players: &[(u8, u8); 2]) -> (u8, u8) {
    loop {
        let x = ctx.random_below(32) as u8;
        let y = 1 + ctx.random_below(14) as u8;
        if !players.contains(&(x, y)) {
            return (x, y);
        }
    }
}

/// 플레이 화면 렌더링 (Wide 레이아웃, 32×16).
fn render_play(state: &StarCatchState, frame: &mut FrameBuffer) {
    // 1) 상단 점수 막대 (y = 0, 최대 14칸씩 표시해 중앙 구분점 영역 보호)
    for i in 0..i32::from(state.scores[0].min(14)) {
        frame.set_pixel(i, 0, PLAYER_COLORS[0]);      // P1: 왼쪽 끝부터 오른쪽으로
    }
    for i in 0..i32::from(state.scores[1].min(14)) {
        frame.set_pixel(31 - i, 0, PLAYER_COLORS[1]); // P2: 오른쪽 끝부터 왼쪽으로
    }

    // 2) 모듈 분리 표시: 두 패널이 떨어져 있으면 중앙 경계(x=15, 16)에 회색 점 표시
    if state.undocked {
        frame.set_pixel(15, 0, DIVIDER_COLOR);
        frame.set_pixel(16, 0, DIVIDER_COLOR);
    }

    // 3) 별 렌더링
    let (sx, sy) = state.star;
    frame.set_pixel(i32::from(sx), i32::from(sy), STAR_COLOR);

    // 4) 플레이어 렌더링 (색상 우선순위: P2 연결 끊김 > 대시 완충 > 기본 색상)
    for (index, (x, y)) in state.players.into_iter().enumerate() {
        let color = if index == 1 && state.p2_stale {
            STALE_COLOR
        } else if state.charged[index] {
            CHARGED_COLOR
        } else {
            PLAYER_COLORS[index]
        };
        frame.set_pixel(i32::from(x), i32::from(y), color);
    }

    // 5) 하단 남은 시간 막대 (y = 15, 제한 시간 모드 전용)
    if state.timed {
        let width = i32::from(frame.width());
        let lit = i32::from(state.time_left) * width / i32::from(ROUND_TICKS);

        for x in 0..lit {
            frame.set_pixel(x, 15, TIME_COLOR);
        }
    }
}

/// 결과 화면 렌더링 (Mirrored 레이아웃, 16×16).
/// 양쪽 모듈에 동일한 승패 배경과 세로 점수 막대를 그린다.
fn render_result(state: &StarCatchState, frame: &mut FrameBuffer) {
    let [p1, p2] = state.scores;

    // 승자에 따라 어두운 톤의 배경색 선택
    let background = match p1.cmp(&p2) {
        std::cmp::Ordering::Greater => Rgb::new(0, 40, 0), // P1 승리 (어두운 초록)
        std::cmp::Ordering::Less => Rgb::new(0, 20, 40),   // P2 승리 (어두운 파랑)
        std::cmp::Ordering::Equal => Rgb::new(30, 30, 30), // 무승부  (어두운 회색)
    };
    frame.fill(background);

    // 점수 막대: 폭 3px, 바닥 1칸 위(y = 14)부터 위로 최대 14칸 쌓기
    let width = i32::from(frame.width());   // 16
    let height = i32::from(frame.height()); // 16
    let bars = [
        (p1, 2, PLAYER_COLORS[0]),         // P1 막대: x = 2..5
        (p2, width - 5, PLAYER_COLORS[1]), // P2 막대: x = 11..14
    ];

    for (score, left, color) in bars {
        for i in 0..i32::from(score.min(14)) {
            for x in left..left + 3 {
                frame.set_pixel(x, height - 2 - i, color);
            }
        }
    }
}

// ============================================================================
// 6. DotBox Engine Game 트레이트 구현
// ============================================================================

impl Game for StarCatch {
    type State = StarCatchState;

    /// 게임 메타데이터(이름, 메뉴 아이콘 등)를 엔진에 제공한다.
    fn config(&self) -> GameConfig {
        GameConfig {
            icon: Some(&ICON),
            ..GameConfig::new(self.name)
        }
    }

    /// 새 판 시작 시 내부 상태와 초기 화면 상태를 초기화한다.
    fn init(&mut self, ctx: &mut Context) -> StarCatchState {
        self.move_wait = [0; 2];
        self.facing = [Direction::Right, Direction::Left];
        self.charge = [0; 2];

        let players = [(7, 7), (24, 7)]; // 좌우 패널 각각의 중앙 부근에 스폰
        StarCatchState {
            players,
            star: place_star(ctx, &players),
            scores: [0, 0],
            timed: self.round_ticks.is_some(),
            time_left: self.round_ticks.unwrap_or(0),
            over: false,
            charged: [false, false],
            p2_stale: false,
            undocked: false,
        }
    }

    /// 매 틱(30Hz)마다 입력과 타이머를 반영해 게임 상태를 갱신한다.
    fn update(&mut self, state: &mut StarCatchState, input: &Input, ctx: &mut Context) {
        // 하드웨어 상태는 게임 진행/종료 여부와 무관하게 매 틱 갱신
        state.p2_stale = input.players[1].stale;
        state.undocked = input.dock == DockState::Undocked;

        // 결과 화면 대기 중: 누구든 버튼을 새로 누르면 판을 종료하고 재시작
        if state.over {
            if input.players.iter().any(|p| p.button.pressed) {
                ctx.exit();
            }
            return;
        }

        // 플레이어별 조작 처리
        for (index, player) in input.players.iter().enumerate() {
            self.control(index, player, state, ctx);
        }

        // 제한 시간 모드 타이머 갱신 및 종료 처리
        if let Some(round) = self.round_ticks {
            let elapsed = ctx.tick() + 1;
            state.time_left = u64::from(round).saturating_sub(elapsed) as u16;

            if state.time_left == 0 {
                state.over = true;
                state.charged = [false; 2];
                ctx.set_layout(ScreenLayout::Mirrored); // 양쪽 화면에 동일 결과 출력
                ctx.play_sound(&GAME_OVER);
            }
        }
    }

    /// 현재 상태에 맞는 화면(플레이 화면 또는 결과 화면)을 프레임 버퍼에 그린다.
    fn render(state: &StarCatchState, frame: &mut FrameBuffer) {
        if state.over {
            render_result(state, frame);
        } else {
            render_play(state, frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dbx::testing::Harness;

    /// [추가] 테스트용 하네스를 만들고, 이동 경로를 막지 않도록 별을 구석(0, 1)으로 치워 둔다.
    fn harness(game: StarCatch) -> Harness<StarCatch> {
        let mut h = Harness::new(game, 1); // 난수 시드 1로 가상 엔진 생성
        h.state_mut().star = (0, 1);       // 테스트 간섭 방지를 위해 별 위치 고정
        h
    }

    /// [추가] P1 입력만 채운 전체 Input 구조체를 만든다.
    fn p1(player: PlayerInput) -> Input {
        let mut input = Input::default(); // 기본 입력 생성
        input.players[0] = player;        // P1 슬롯에 입력 주입
        input
    }

    /// [추가] 방향키를 이번 틱에 새로 누른 PlayerInput을 만든다.
    fn press(direction: Direction) -> PlayerInput {
        PlayerInput {
            direction: Some(direction),         // 유지 상태 설정
            direction_pressed: Some(direction), // 이번 틱 단발 입력 설정
            ..PlayerInput::default()
        }
    }

    /// [추가] 방향키를 계속 누르고 있는 PlayerInput을 만든다 (기울기 0 -> 느린 반복 8틱).
    fn hold(direction: Direction) -> PlayerInput {
        PlayerInput {
            direction: Some(direction), // 유지 상태만 설정 (pressed는 None)
            ..PlayerInput::default()
        }
    }

    #[test]
    fn p1_moves_right() {
        let mut h = harness(StarCatch::new());                      // 일반 모드 하네스 생성
        h.step(&p1(press(Direction::Right)));                       // P1 오른쪽 1회 입력
        assert_eq!(h.state().players[0], (8, 7));                   // 좌표 이동 확인 (7 -> 8)
        assert_eq!(h.frame().pixel(8, 7), Some(PLAYER_COLORS[0]));  // 프레임버퍼 색상 확인
    }

    #[test]
    fn catching_a_star_scores() {
        let mut h = harness(StarCatch::new()); // 일반 모드 하네스 생성
        h.state_mut().star = (8, 7);           // P1 바로 오른쪽에 별 배치
        h.step(&p1(press(Direction::Right)));  // 오른쪽으로 이동해 별 획득
        assert_eq!(h.state().scores, [1, 0]);  // P1 점수 1점 증가 확인
        assert_ne!(h.state().star, (8, 7));    // 별이 다른 칸으로 재배치되었는지 확인
    }

    #[test]
    fn undocked_renders_divider() {
        let mut h = harness(StarCatch::new()); // 일반 모드 하네스 생성
        let input = Input {
            dock: DockState::Undocked,         // 모듈 분리 상태 직접 주입
            ..Input::default()
        };
        h.step(&input);

        assert!(h.state().undocked);                             // 분리 상태 반영 확인
        assert_eq!(h.frame().pixel(15, 0), Some(DIVIDER_COLOR)); // 왼쪽 패널 중앙 구분점 확인
        assert_eq!(h.frame().pixel(16, 0), Some(DIVIDER_COLOR)); // 오른쪽 패널 중앙 구분점 확인
    }

    #[test]
    fn holding_a_direction_repeats() {
        let mut h = harness(StarCatch::practice()); // 시간 제한 없는 연습 모드 생성
        h.step(&p1(press(Direction::Right)));       // 처음 누른 틱에 1칸 이동 (7 -> 8)
        assert_eq!(h.state().players[0], (8, 7));

        // 첫 반복 대기 12틱 + 이동 1틱 -> (9, 7), 이후 반복 간격 8틱 + 이동 1틱 -> (10, 7)
        h.run(12 + 1 + 8 + 1, &p1(hold(Direction::Right)));
        assert_eq!(h.state().players[0], (10, 7));
    }

    #[test]
    fn round_ends_on_a_mirrored_result_screen_and_exits() {
        let mut h = harness(StarCatch::new());            // 30초 제한 일반 모드 생성
        h.run(u32::from(ROUND_TICKS), &Input::default()); // 제한 시간만큼 빈 입력으로 진행

        assert!(h.state().over);                                // 게임 종료 플래그 확인
        assert_eq!(h.context().layout(), ScreenLayout::Mirrored); // 미러링 레이아웃 전환 확인
        assert_eq!(h.frame().width(), 16);                      // 화면 폭이 16으로 줄었는지 확인
        assert!(!h.exited());                                   // 아직 exit() 전인지 확인

        let mut pressed = PlayerInput::default(); // 결과 화면용 버튼 입력 생성
        pressed.button.pressed = true;            // 버튼 단발 누름 설정
        h.step(&p1(pressed));                     // P1 버튼 입력 주입
        assert!(h.exited());                      // ctx.exit() 호출 여부 확인
    }
}