//! Complete authentic Namco Xevious (1982) gameplay simulation, 16-area progression,
//! enemy AI, weapons (Zapper & Blaster), Andor Genesis boss, hidden Sol Towers & Special Flags,
//! attract mode, options menu, and high score initials entry.
//!
//! Timing & speeds match `reference/xevious/src/xevious_main.68k` & `xevious_sub.68k` at 60 Hz:
//! - Background scroll: 0.5 px/frame (30 px/sec), 2048 px per Area (~68.3 sec/Area)
//! - Solvalou flight: 1.5 px/frame horizontal, 1.0 px/frame vertical, 1.0/1.0 diagonal
//! - Zapper air shots: up to 3 concurrent, -6.0 px/frame upward
//! - Blaster ground bomb: reticle 96 px ahead, target scrolls +0.5 px/frame,
//!   bomb accelerates -0.125 px/frame² (~35 frames / ~0.59s flight time)

#![allow(dead_code)]

use crate::audio::{AudioEngine, Sfx};
use crate::highscores::HighScores;
use crate::settings::UserSettings;
use crate::video::{
    Framebuffer, RGB_BLUE, RGB_CYAN, RGB_GREEN, RGB_GREY, RGB_ORANGE, RGB_RED, RGB_WHITE,
    RGB_YELLOW, SCREEN_H, SCREEN_W,
};

/// Authentic arcade scroll speed: 16/32 = 0.5 pixels per 60 Hz frame (30 px/sec).
const SCROLL_SPEED: f32 = 0.5;
/// Length of one full Area in pixels (256 map rows × 8 px = 2048 px ≈ 68.3 s).
const AREA_LENGTH_PX: f32 = 2048.0;
/// Authentic 70% area checkpoint threshold (dying past this advances to next area).
const AREA_CHECKPOINT_PX: f32 = AREA_LENGTH_PX * 0.70;

/// Authentic Solvalou speeds from `dir_delta_tbl` (`xevious_main.68k` $1633).
const SOLVALOU_VX: f32 = 1.5;
const SOLVALOU_VY: f32 = 1.0;
const SOLVALOU_DIAG: f32 = 1.0;

/// Authentic Zapper shot velocity (`-0x60 * 2 / 32 = -6.0 px/frame`).
const ZAPPER_VY: f32 = -6.0;
const MAX_ZAPPER_SHOTS: usize = 3;

/// Authentic Blaster reticle offset ahead of Solvalou (`0x0C00 / 32 = 96 px`).
const RETICLE_OFFSET_Y: f32 = 96.0;
/// Authentic Blaster bomb acceleration (`-2 * 2 / 32 = -0.125 px/frame²`).
const BOMB_ACCEL_Y: f32 = -0.125;

/// Authentic arcade enemy & bullet speeds from `xevious_main.68k` (`px/frame = dX / 16.0`):
/// - `angle_dX_dY_toroid_tbl` (`0x18`) = 1.5 px/frame (Toroid, Zoshi)
/// - `angle_dX_dY_tbl` (`0x20`) = 2.0 px/frame (Torkan entry, Kapi, Zakato, Spario bullets)
/// - `angle_dX_dY_terrazi_torkan_tbl` (`0x30`) = 3.0 px/frame (Torkan retreat, Jara, Terrazi, Garu Zakato, radiating Spario)
/// - `angle_dX_dY_sheonite_tbl` (`0x40`) = 4.0 px/frame (Sheonite, Giddo Spario)
/// - Bacura (`dX = 16`) = 1.0 px/frame
/// - Andor Genesis descend (`dX = 16`) = 1.0 px/frame, retreat (`dX = -8`) = -0.5 px/frame
const SPD_TOROID: f32 = 1.5;
const SPD_STANDARD: f32 = 2.0;
const SPD_FAST: f32 = 3.0;
const SPD_SHEONITE: f32 = 4.0;
const SPD_BACURA: f32 = 1.0;
const SPD_SPARIO: f32 = 2.0;
const SPD_SPARIO_RADIAL: f32 = 3.0;
const SPD_ANDOR_DESCEND: f32 = 1.0;
const SPD_ANDOR_RETREAT: f32 = 0.5;

#[derive(Clone, Copy, Default)]
pub struct FrameInput {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub zapper_held: bool,
    pub zapper_pressed: bool,
    pub blaster_held: bool,
    pub blaster_pressed: bool,
    pub start_1p: bool,
    pub start_2p: bool,
    pub menu_up: bool,
    pub menu_down: bool,
    pub menu_left: bool,
    pub menu_right: bool,
    pub menu_confirm: bool,
    pub menu_back: bool,
    pub open_options: bool,
    pub pause: bool,
    pub toggle_mute: bool,
    pub toggle_scanlines: bool,
    pub toggle_fullscreen: bool,
    pub gamepad_connected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GameMode {
    Attract,
    Ready,
    Playing,
    PlayerDying,
    GameOver,
    HighScoreEntry,
    Options,
}

#[derive(Clone, Copy, Debug)]
struct PlayerState {
    score: u32,
    lives: u8,
    area: usize, // 0..15 (Area 1..16)
    next_bonus: u32,
    ai_rank: f32,
    solvalou_count: u32,
}

impl PlayerState {
    fn new(settings: &UserSettings, start_area: usize) -> Self {
        Self {
            score: 0,
            lives: settings.starting_lives,
            area: start_area.min(15),
            next_bonus: settings.bonus_first,
            ai_rank: 1.0 * settings.difficulty.ai_rank_mult(),
            solvalou_count: 1,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ZapperShot {
    x: f32,
    y: f32,
    vy: f32,
    reflected: bool,
    reflect_timer: u8,
}

#[derive(Clone, Copy, Debug)]
struct BlasterBomb {
    x: f32,
    y: f32,
    vy: f32,
    target_x: f32,
    target_y: f32,
    timer: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroundKind {
    Barra,
    Zolbak,
    Logram,
    Derota,
    GaruBarra,
    GaruDerota,
    BozaLogramCenter,
    Domogram,
    Grobda,
    SolTower,
    SpecialFlag,
}

#[derive(Clone, Copy, Debug)]
struct GroundObj {
    kind: GroundKind,
    x: f32,
    y: f32,
    vx: f32,
    alive: bool,
    hidden: bool,     // True for unrevealed Sol Tower / Special Flag
    revealed: bool,   // True once Sol Tower / Flag has been bombed to emerge
    emerge_timer: u8, // Animation progress when emerging
    fire_cooldown: u16,
    dodged: bool,
    group_id: u16, // Links Boza Logram 4-dome clusters
}

impl GroundObj {
    fn is_large(&self) -> bool {
        matches!(self.kind, GroundKind::GaruBarra | GroundKind::GaruDerota)
    }

    fn hit_radius(&self) -> f32 {
        if self.is_large() { 18.0 } else { 12.0 }
    }

    fn points(&self) -> u32 {
        match self.kind {
            GroundKind::Barra => 100,
            GroundKind::Zolbak => 200,
            GroundKind::Logram => 300,
            GroundKind::Derota => 1000,
            GroundKind::GaruBarra => 300,
            GroundKind::GaruDerota => 2000,
            GroundKind::BozaLogramCenter => 2000,
            GroundKind::Domogram => 800,
            GroundKind::Grobda => if self.vx.abs() > 0.01 { 500 } else { 200 },
            GroundKind::SolTower => 2000,
            GroundKind::SpecialFlag => 1000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AirKind {
    Toroid,
    Torkan,
    Zoshi,
    Jara,
    Kapi,
    Terrazi,
    Zakato,
    BragZakato,
    GaruZakato,
    Bacura,
    Sheonite,
}

#[derive(Clone, Copy, Debug)]
struct AirEnemy {
    kind: AirKind,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    timer: u16,
    phase: u8,
    fire_cooldown: u16,
    alive: bool,
}

impl AirEnemy {
    fn points(&self) -> u32 {
        match self.kind {
            AirKind::Toroid => 30,
            AirKind::Torkan => 50,
            AirKind::Zoshi => 100,
            AirKind::Jara => 150,
            AirKind::Kapi => 300,
            AirKind::Terrazi => 700,
            AirKind::Zakato => 100,
            AirKind::BragZakato => 1000,
            AirKind::GaruZakato => 1000,
            AirKind::Bacura => 0,
            AirKind::Sheonite => 300,
        }
    }

    fn indestructible(&self) -> bool {
        matches!(self.kind, AirKind::Bacura)
    }
}

#[derive(Clone, Copy, Debug)]
struct Spario {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: u16,
}

#[derive(Clone, Copy, Debug)]
struct Explosion {
    x: f32,
    y: f32,
    timer: u8,
    max_timer: u8,
    is_ground: bool,
    is_large: bool,
}

#[derive(Clone, Copy, Debug)]
struct Crater {
    x: f32,
    y: f32,
    large: bool,
}

#[derive(Clone, Copy, Debug)]
struct ScorePopup {
    x: f32,
    y: f32,
    text: &'static str,
    timer: u8,
    rgb: u32,
}

#[derive(Clone, Debug)]
struct AndorGenesis {
    active: bool,
    x: f32,
    y: f32,
    timer: u16,
    retreating: bool,
    turret_alive: [bool; 4], // TL, TR, BL, BR
    core_alive: bool,
    fire_cooldown: u16,
}

impl AndorGenesis {
    fn inactive() -> Self {
        Self {
            active: false,
            x: 112.0,
            y: -48.0,
            timer: 0,
            retreating: false,
            turret_alive: [true; 4],
            core_alive: true,
            fire_cooldown: 45,
        }
    }

    fn turret_pos(&self, idx: usize) -> (f32, f32) {
        match idx {
            0 => (self.x - 18.0, self.y - 14.0),
            1 => (self.x + 18.0, self.y - 14.0),
            2 => (self.x - 18.0, self.y + 14.0),
            _ => (self.x + 18.0, self.y + 14.0),
        }
    }
}

/// Deterministic fast PRNG (xorshift32) for reproducible enemy waves & attract mode.
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        let t = (self.next_u32() & 0xFFFF) as f32 / 65535.0;
        lo + (hi - lo) * t
    }

    fn range_usize(&mut self, max: usize) -> usize {
        if max == 0 {
            0
        } else {
            (self.next_u32() as usize) % max
        }
    }
}

pub struct Game {
    pub settings: UserSettings,
    pub highscores: HighScores,
    mode: GameMode,
    prev_mode: GameMode,
    paused: bool,

    // Frame & scroll state
    frame: u32,
    mode_timer: u32,
    scroll_px: f32,
    attract_scroll_px: f32,

    // Players (1P or 2P alternating)
    two_player: bool,
    curr_player: usize,
    players: [PlayerState; 2],

    // Solvalou state
    ship_x: f32,
    ship_y: f32,
    ship_alive: bool,
    ship_invuln: u16,
    ship_explode_timer: u16,
    zapper_cooldown: u8,
    reticle_locked: bool,

    // Active entities
    shots: Vec<ZapperShot>,
    bomb: Option<BlasterBomb>,
    ground_objs: Vec<GroundObj>,
    air_enemies: Vec<AirEnemy>,
    sparios: Vec<Spario>,
    explosions: Vec<Explosion>,
    craters: Vec<Crater>,
    popups: Vec<ScorePopup>,
    boss: AndorGenesis,

    // Spawner cursors
    next_ground_scroll: f32,
    next_air_timer: u16,
    next_bacura_timer: u16,
    boss_spawned_this_area: bool,
    next_group_id: u16,
    rng: Rng,

    // UI state
    gamepad_connected: bool,
    options_cursor: usize,
    hs_initials: [u8; 3],
    hs_cursor: usize,
    hs_score: u32,
    hs_area: u32,
}

impl Game {
    pub fn new(settings: UserSettings) -> Self {
        let highscores = HighScores::load();
        let p0 = PlayerState::new(&settings, 0);
        let p1 = PlayerState::new(&settings, 0);
        Self {
            settings,
            highscores,
            mode: GameMode::Attract,
            prev_mode: GameMode::Attract,
            paused: false,
            frame: 0,
            mode_timer: 0,
            scroll_px: 0.0,
            attract_scroll_px: 0.0,
            two_player: false,
            curr_player: 0,
            players: [p0, p1],
            ship_x: 112.0,
            ship_y: 232.0,
            ship_alive: true,
            ship_invuln: 0,
            ship_explode_timer: 0,
            zapper_cooldown: 0,
            reticle_locked: false,
            shots: Vec::new(),
            bomb: None,
            ground_objs: Vec::new(),
            air_enemies: Vec::new(),
            sparios: Vec::new(),
            explosions: Vec::new(),
            craters: Vec::new(),
            popups: Vec::new(),
            boss: AndorGenesis::inactive(),
            next_ground_scroll: 48.0,
            next_air_timer: 90,
            next_bacura_timer: 360,
            boss_spawned_this_area: false,
            next_group_id: 1,
            rng: Rng::new(0x1982_CAFE),
            gamepad_connected: false,
            options_cursor: 0,
            hs_initials: [b'A', b'A', b'A'],
            hs_cursor: 0,
            hs_score: 0,
            hs_area: 1,
        }
    }

    pub fn is_menu(&self) -> bool {
        matches!(self.mode, GameMode::Options | GameMode::HighScoreEntry)
    }

    pub fn is_attract(&self) -> bool {
        self.mode == GameMode::Attract
    }

    pub fn open_options(&mut self) {
        if self.mode != GameMode::Options {
            self.prev_mode = self.mode;
            self.mode = GameMode::Options;
            self.options_cursor = 0;
        }
    }

    pub fn start_game(&mut self, two_player: bool, start_area_1based: u32, audio: &AudioEngine) {
        let start_area = (start_area_1based.clamp(1, 16) - 1) as usize;
        self.two_player = two_player;
        self.curr_player = 0;
        self.players = [
            PlayerState::new(&self.settings, start_area),
            PlayerState::new(&self.settings, start_area),
        ];
        self.paused = false;
        audio.stop_all();
        audio.play(Sfx::Coin);
        self.begin_life(audio);
    }

    fn begin_life(&mut self, audio: &AudioEngine) {
        self.scroll_px = 0.0;
        self.ship_x = 112.0;
        self.ship_y = 232.0;
        self.ship_alive = true;
        self.ship_invuln = 120; // 2 sec spawn grace
        self.ship_explode_timer = 0;
        self.zapper_cooldown = 0;
        self.reticle_locked = false;

        self.shots.clear();
        self.bomb = None;
        self.ground_objs.clear();
        self.air_enemies.clear();
        self.sparios.clear();
        self.explosions.clear();
        self.craters.clear();
        self.popups.clear();
        self.boss = AndorGenesis::inactive();

        let area = self.players[self.curr_player].area;
        self.rng = Rng::new(0x5E71_0001u32 ^ ((area as u32 + 1) * 0x9E37_79B9));
        self.next_ground_scroll = 40.0;
        self.next_air_timer = 75;
        self.next_bacura_timer = 300;
        self.boss_spawned_this_area = false;

        self.mode = GameMode::Ready;
        self.mode_timer = 115; // ~1.9s PLAYER READY
        audio.stop(Sfx::AndorGenesis);
        audio.stop(Sfx::Bomb);
        audio.start_loop(Sfx::MainTheme);
    }

    fn add_score(&mut self, pts: u32, audio: &AudioEngine) {
        if pts == 0 {
            return;
        }
        let p = &mut self.players[self.curr_player];
        p.score = p.score.saturating_add(pts);

        // Authentic bonus Solvalou check (default 20,000 then every 60,000)
        if p.next_bonus > 0 && p.score >= p.next_bonus {
            p.lives = p.lives.saturating_add(1).min(9);
            audio.play(Sfx::ExtraSolvalou);
            if self.settings.bonus_every > 0 {
                if p.next_bonus == self.settings.bonus_first {
                    p.next_bonus = self.settings.bonus_every;
                    if p.next_bonus <= p.score {
                        p.next_bonus = p.score + self.settings.bonus_every;
                    }
                } else {
                    p.next_bonus = p.next_bonus.saturating_add(self.settings.bonus_every);
                }
            } else {
                p.next_bonus = 0;
            }
        }
    }

    pub fn update(&mut self, inp: FrameInput, audio: &AudioEngine) {
        self.frame = self.frame.wrapping_add(1);
        self.gamepad_connected = inp.gamepad_connected;

        // Global hotkeys
        if inp.toggle_mute {
            self.settings.muted = !self.settings.muted;
            audio.set_muted(self.settings.muted);
            self.settings.save();
        }
        if inp.toggle_scanlines {
            self.settings.scanlines = !self.settings.scanlines;
            self.settings.save();
        }
        if inp.toggle_fullscreen {
            self.settings.fullscreen = !self.settings.fullscreen;
            self.settings.save();
        }
        if inp.open_options && self.mode != GameMode::HighScoreEntry {
            if self.mode == GameMode::Options {
                self.mode = self.prev_mode;
            } else {
                self.open_options();
            }
            return;
        }

        match self.mode {
            GameMode::Options => self.update_options(inp, audio),
            GameMode::Attract => self.update_attract(inp, audio),
            GameMode::Ready => self.update_ready(audio),
            GameMode::Playing => {
                if inp.pause {
                    self.paused = !self.paused;
                    if self.paused {
                        audio.stop(Sfx::MainTheme);
                        audio.stop(Sfx::AndorGenesis);
                    } else {
                        audio.start_loop(Sfx::MainTheme);
                        if self.boss.active {
                            audio.start_loop(Sfx::AndorGenesis);
                        }
                    }
                }
                if !self.paused {
                    self.update_playing(inp, audio);
                }
            }
            GameMode::PlayerDying => self.update_player_dying(audio),
            GameMode::GameOver => self.update_game_over(inp, audio),
            GameMode::HighScoreEntry => self.update_high_score_entry(inp, audio),
        }
    }

    fn update_attract(&mut self, inp: FrameInput, audio: &AudioEngine) {
        self.attract_scroll_px = (self.attract_scroll_px + SCROLL_SPEED) % AREA_LENGTH_PX;
        if inp.start_1p || inp.menu_confirm {
            self.start_game(false, 1, audio);
        } else if inp.start_2p {
            self.start_game(true, 1, audio);
        }
    }

    fn update_ready(&mut self, _audio: &AudioEngine) {
        self.scroll_px += SCROLL_SPEED;
        if self.mode_timer > 0 {
            self.mode_timer -= 1;
        } else {
            self.mode = GameMode::Playing;
        }
    }

    fn update_playing(&mut self, inp: FrameInput, audio: &AudioEngine) {
        // 1. Advance terrain scroll at authentic 0.5 px/frame (30 px/sec)
        self.scroll_px += SCROLL_SPEED;
        if self.scroll_px >= AREA_LENGTH_PX {
            self.scroll_px -= AREA_LENGTH_PX;
            let p = &mut self.players[self.curr_player];
            p.area += 1;
            if p.area >= 16 {
                p.area = 6; // Authentic Namco arcade loop: Area 16 -> Area 7!
            }
            p.ai_rank = (p.ai_rank + 0.14 * self.settings.difficulty.ai_rank_mult()).min(3.0);
            self.next_ground_scroll = 32.0;
            self.boss_spawned_this_area = false;
        }

        // 2. Move Solvalou at authentic 1.5 px/frame H, 1.0 px/frame V, 1.0/1.0 diagonal
        if self.ship_invuln > 0 {
            self.ship_invuln -= 1;
        }
        let dx_dir = (inp.right as i32) - (inp.left as i32);
        let dy_dir = (inp.down as i32) - (inp.up as i32);
        let (vx, vy) = match (dx_dir, dy_dir) {
            (0, 0) => (0.0, 0.0),
            (dx, 0) => (dx as f32 * SOLVALOU_VX, 0.0),
            (0, dy) => (0.0, dy as f32 * SOLVALOU_VY),
            (dx, dy) => (dx as f32 * SOLVALOU_DIAG, dy as f32 * SOLVALOU_DIAG),
        };
        self.ship_x = (self.ship_x + vx).clamp(14.0, SCREEN_W as f32 - 14.0);
        self.ship_y = (self.ship_y + vy).clamp(112.0, SCREEN_H as f32 - 22.0);

        // 3. Zapper (air cannon): max 3 concurrent shots
        if self.zapper_cooldown > 0 {
            self.zapper_cooldown -= 1;
        }
        let want_zapper = inp.zapper_pressed
            || (inp.zapper_held && self.zapper_cooldown == 0);
        if want_zapper && self.shots.len() < MAX_ZAPPER_SHOTS {
            self.shots.push(ZapperShot {
                x: self.ship_x,
                y: self.ship_y - 8.0,
                vy: ZAPPER_VY,
                reflected: false,
                reflect_timer: 0,
            });
            self.zapper_cooldown = if self.settings.auto_fire { 7 } else { 20 };
            audio.play(Sfx::Shot);
        }

        // 4. Blaster (ground bomb): 1 active at a time, reticle 96 px ahead
        let reticle_x = self.ship_x;
        let reticle_y = self.ship_y - RETICLE_OFFSET_Y;
        self.reticle_locked = self.is_ground_target_under(reticle_x, reticle_y);

        if (inp.blaster_pressed || inp.blaster_held) && self.bomb.is_none() {
            self.bomb = Some(BlasterBomb {
                x: self.ship_x,
                y: self.ship_y - 2.0,
                vy: 0.0,
                target_x: reticle_x,
                target_y: reticle_y,
                timer: 0,
            });
            audio.play(Sfx::Bomb);
        }

        // 5. Spawn ground targets, air waves, Bacura, and Andor Genesis
        self.update_spawners(audio);

        // 6. Update Zapper shots & check hits against air enemies / Bacura
        self.update_shots(audio);

        // 7. Update Blaster bomb & check detonation against ground targets / Andor Genesis
        self.update_bomb(audio);

        // 8. Update ground objects, craters, air enemies, boss, Spario bullets, explosions
        self.update_ground_objects(reticle_x, reticle_y, audio);
        self.update_air_enemies(audio);
        self.update_boss(audio);
        self.update_sparios();
        self.update_effects();

        // 9. Check Solvalou collisions (air enemies, Bacura, Spario bullets)
        if self.ship_invuln == 0 && self.check_solvalou_hit() {
            self.kill_solvalou(audio);
        }
    }

    fn is_ground_target_under(&self, rx: f32, ry: f32) -> bool {
        for g in &self.ground_objs {
            if !g.alive {
                continue;
            }
            let r = g.hit_radius();
            if (g.x - rx).abs() <= r && (g.y - ry).abs() <= r {
                return true;
            }
        }
        if self.boss.active {
            if self.boss.core_alive
                && (self.boss.x - rx).abs() <= 14.0
                && (self.boss.y - ry).abs() <= 14.0
            {
                return true;
            }
            for i in 0..4 {
                if self.boss.turret_alive[i] {
                    let (tx, ty) = self.boss.turret_pos(i);
                    if (tx - rx).abs() <= 12.0 && (ty - ry).abs() <= 12.0 {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn update_spawners(&mut self, audio: &AudioEngine) {
        let area = self.players[self.curr_player].area;
        let rank = self.players[self.curr_player].ai_rank;

        // Ground objects spawn based on scroll progress through the area
        if self.scroll_px >= self.next_ground_scroll && self.scroll_px < AREA_LENGTH_PX - 120.0 {
            let step = (95.0 - (area as f32 * 2.5)).clamp(58.0, 95.0);
            self.next_ground_scroll += step;
            self.spawn_ground_formation(area);
        }

        // Hidden Sol Tower (once per area around scroll 820) and Special Flag (Areas 1, 4, 8, 12 around scroll 1280)
        if (self.scroll_px - 820.0).abs() < SCROLL_SPEED {
            let sx = 44.0 + ((area * 37) % 136) as f32;
            self.ground_objs.push(GroundObj {
                kind: GroundKind::SolTower,
                x: sx,
                y: -12.0,
                vx: 0.0,
                alive: true,
                hidden: true,
                revealed: false,
                emerge_timer: 0,
                fire_cooldown: 999,
                dodged: false,
                group_id: 0,
            });
        }
        if matches!(area, 0 | 3 | 7 | 11) && (self.scroll_px - 1280.0).abs() < SCROLL_SPEED {
            let fx = 56.0 + ((area * 53) % 112) as f32;
            self.ground_objs.push(GroundObj {
                kind: GroundKind::SpecialFlag,
                x: fx,
                y: -12.0,
                vx: 0.0,
                alive: true,
                hidden: true,
                revealed: false,
                emerge_timer: 0,
                fire_cooldown: 999,
                dodged: false,
                group_id: 0,
            });
        }

        // Andor Genesis mothership boss in Areas 3, 5, 7, 9, 11, 13, 15, 16 (0-based: 2, 4, 6, 8, 10, 12, 14, 15)
        let has_boss = matches!(area, 2 | 4 | 6 | 8 | 10 | 12 | 14 | 15);
        if has_boss && !self.boss_spawned_this_area && self.scroll_px >= 1360.0 {
            self.boss_spawned_this_area = true;
            self.boss = AndorGenesis {
                active: true,
                x: 112.0,
                y: -44.0,
                timer: 0,
                retreating: false,
                turret_alive: [true; 4],
                core_alive: true,
                fire_cooldown: 40,
            };
            audio.start_loop(Sfx::AndorGenesis);
        }

        // Air enemy waves
        if self.next_air_timer > 0 {
            self.next_air_timer -= 1;
        } else if self.air_enemies.len() < 7 && !self.boss.active {
            self.spawn_air_wave(area, rank, audio);
            let base = (130.0 / rank.clamp(0.7, 2.2)) as u16;
            self.next_air_timer = base.clamp(48, 150);
        }

        // Bacura (indestructible spinning slabs) from Area 2 onward
        if area >= 1 {
            if self.next_bacura_timer > 0 {
                self.next_bacura_timer -= 1;
            } else {
                let count = if area >= 5 { 2 } else { 1 };
                for _ in 0..count {
                    let bx = self.rng.range_f32(24.0, SCREEN_W as f32 - 24.0);
                    self.air_enemies.push(AirEnemy {
                        kind: AirKind::Bacura,
                        x: bx,
                        y: -16.0,
                        vx: 0.0,
                        vy: SPD_BACURA,
                        timer: 0,
                        phase: 0,
                        fire_cooldown: 999,
                        alive: true,
                    });
                }
                self.next_bacura_timer = (320u16.saturating_sub(area as u16 * 12)).max(130);
            }
        }
    }

    fn spawn_ground_formation(&mut self, area: usize) {
        let roll = self.rng.range_usize(100);
        let x = self.rng.range_f32(28.0, SCREEN_W as f32 - 28.0);

        if roll < 12 && area >= 1 {
            // Boza Logram: 1 center + 4 surrounding Lograms
            let cx = x.clamp(48.0, SCREEN_W as f32 - 48.0);
            let gid = self.next_group_id;
            self.next_group_id = self.next_group_id.wrapping_add(1).max(1);
            self.ground_objs.push(GroundObj {
                kind: GroundKind::BozaLogramCenter,
                x: cx,
                y: -24.0,
                vx: 0.0,
                alive: true,
                hidden: false,
                revealed: true,
                emerge_timer: 0,
                fire_cooldown: 70,
                dodged: false,
                group_id: gid,
            });
            for (ox, oy) in [(-16.0, 0.0), (16.0, 0.0), (0.0, -16.0), (0.0, 16.0)] {
                self.ground_objs.push(GroundObj {
                    kind: GroundKind::Logram,
                    x: cx + ox,
                    y: -24.0 + oy,
                    vx: 0.0,
                    alive: true,
                    hidden: false,
                    revealed: true,
                    emerge_timer: 0,
                    fire_cooldown: 80 + self.rng.range_usize(50) as u16,
                    dodged: false,
                    group_id: gid,
                });
            }
            return;
        }

        let kind = match roll {
            0..=26 => GroundKind::Barra,
            27..=42 => GroundKind::Logram,
            43..=54 => GroundKind::Zolbak,
            55..=66 => GroundKind::Grobda,
            67..=76 => if area >= 1 { GroundKind::Derota } else { GroundKind::Logram },
            77..=84 => GroundKind::Domogram,
            85..=92 => GroundKind::GaruBarra,
            _ => if area >= 2 { GroundKind::GaruDerota } else { GroundKind::GaruBarra },
        };

        let vx = if kind == GroundKind::Domogram {
            if self.rng.next_u32() & 1 == 0 { 0.35 } else { -0.35 }
        } else {
            0.0
        };

        self.ground_objs.push(GroundObj {
            kind,
            x,
            y: -18.0,
            vx,
            alive: true,
            hidden: false,
            revealed: true,
            emerge_timer: 0,
            fire_cooldown: 55 + self.rng.range_usize(55) as u16,
            dodged: false,
            group_id: 0,
        });
    }

    fn spawn_air_wave(&mut self, area: usize, rank: f32, audio: &AudioEngine) {
        let roll = self.rng.range_usize(100);
        let kind = match area {
            0 => match roll {
                0..=45 => AirKind::Toroid,
                46..=75 => AirKind::Torkan,
                76..=90 => AirKind::Zoshi,
                _ => AirKind::Zakato,
            },
            1..=3 => match roll {
                0..=25 => AirKind::Toroid,
                26..=45 => AirKind::Torkan,
                46..=62 => AirKind::Jara,
                63..=76 => AirKind::Zoshi,
                77..=88 => AirKind::Zakato,
                89..=95 => AirKind::Sheonite,
                _ => AirKind::Kapi,
            },
            _ => match roll {
                0..=15 => AirKind::Toroid,
                16..=30 => AirKind::Torkan,
                31..=45 => AirKind::Jara,
                46..=58 => AirKind::Kapi,
                59..=70 => AirKind::Zoshi,
                71..=80 => AirKind::Terrazi,
                81..=88 => AirKind::BragZakato,
                89..=94 => AirKind::GaruZakato,
                _ => AirKind::Sheonite,
            },
        };

        let sx_ship = self.ship_x;
        let sy_ship = self.ship_y;
        match kind {
            AirKind::Toroid => {
                let count = 3 + (rank as usize).min(2);
                let base_x = self.rng.range_f32(32.0, SCREEN_W as f32 - 32.0);
                for i in 0..count {
                    let ex = (base_x + (i as f32 - 1.0) * 18.0).clamp(16.0, SCREEN_W as f32 - 16.0);
                    let ey = -14.0 - (i as f32) * 18.0;
                    let (vx, vy) = Self::aimed_vec(ex, ey, sx_ship, sy_ship, SPD_TOROID);
                    self.air_enemies.push(AirEnemy {
                        kind,
                        x: ex,
                        y: ey,
                        vx,
                        vy,
                        timer: 0,
                        phase: 0,
                        fire_cooldown: if area >= 2 { 1 } else { 0 },
                        alive: true,
                    });
                }
            }
            AirKind::Sheonite => {
                audio.play(Sfx::Sheonite);
                for side in [-1.0f32, 1.0] {
                    let ex = 112.0 + side * 64.0;
                    let (vx, vy) = Self::aimed_vec(ex, -14.0, 112.0, 120.0, SPD_SHEONITE);
                    self.air_enemies.push(AirEnemy {
                        kind,
                        x: ex,
                        y: -14.0,
                        vx,
                        vy,
                        timer: 0,
                        phase: 0,
                        fire_cooldown: 999,
                        alive: true,
                    });
                }
            }
            AirKind::GaruZakato => {
                audio.play(Sfx::GaruZakato);
                self.air_enemies.push(AirEnemy {
                    kind,
                    x: self.rng.range_f32(36.0, SCREEN_W as f32 - 36.0),
                    y: -14.0,
                    vx: 0.0,
                    vy: SPD_FAST, // Authentic dX=48 -> 3.0 px/frame!
                    timer: 0,
                    phase: 0,
                    fire_cooldown: 32 + self.rng.range_usize(32) as u16,
                    alive: true,
                });
            }
            _ => {
                let count = if matches!(kind, AirKind::Jara | AirKind::Zoshi) { 2 } else { 1 };
                for i in 0..count {
                    let ex = self.rng.range_f32(24.0, SCREEN_W as f32 - 24.0);
                    let ey = -14.0 - (i as f32) * 24.0;
                    let spd = match kind {
                        AirKind::Jara | AirKind::Terrazi => SPD_FAST,
                        AirKind::Torkan | AirKind::Kapi | AirKind::BragZakato => SPD_STANDARD,
                        AirKind::Zoshi => SPD_TOROID,
                        AirKind::Zakato => if area >= 2 { SPD_STANDARD } else { 1.0 },
                        _ => SPD_TOROID,
                    };
                    let (vx, vy) = if matches!(kind, AirKind::Zakato) && area < 2 {
                        (0.0, spd)
                    } else {
                        Self::aimed_vec(ex, ey, sx_ship, sy_ship, spd)
                    };
                    let cd = match kind {
                        AirKind::Torkan | AirKind::Terrazi => 52 + self.rng.range_usize(44) as u16,
                        AirKind::Zakato | AirKind::BragZakato => 48 + self.rng.range_usize(36) as u16,
                        _ => 42 + self.rng.range_usize(32) as u16,
                    };
                    self.air_enemies.push(AirEnemy {
                        kind,
                        x: ex,
                        y: ey,
                        vx,
                        vy,
                        timer: 0,
                        phase: 0,
                        fire_cooldown: cd,
                        alive: true,
                    });
                }
            }
        }
    }

    fn update_shots(&mut self, audio: &AudioEngine) {
        let mut gained_pts = 0u32;
        let mut new_explosions = Vec::new();
        let mut new_popups = Vec::new();

        for shot in &mut self.shots {
            if shot.reflected {
                shot.y += shot.vy;
                shot.reflect_timer = shot.reflect_timer.saturating_add(1);
                continue;
            }
            shot.y += shot.vy;

            for enemy in &mut self.air_enemies {
                if !enemy.alive {
                    continue;
                }
                let rx = if enemy.kind == AirKind::Bacura { 14.0 } else { 10.0 };
                let ry = if enemy.kind == AirKind::Bacura { 12.0 } else { 10.0 };
                if (shot.x - enemy.x).abs() <= rx && (shot.y - enemy.y).abs() <= ry {
                    if enemy.indestructible() {
                        // Authentic Bacura deflection!
                        shot.reflected = true;
                        shot.vy = 1.5;
                        shot.reflect_timer = 0;
                        audio.play(Sfx::BacuraHit);
                    } else {
                        enemy.alive = false;
                        shot.y = -100.0; // remove shot
                        gained_pts += enemy.points();
                        audio.play(Sfx::FlyingEnemyHit);
                        new_explosions.push(Explosion {
                            x: enemy.x,
                            y: enemy.y,
                            timer: 0,
                            max_timer: 18,
                            is_ground: false,
                            is_large: false,
                        });
                        if enemy.points() >= 700 {
                            new_popups.push(ScorePopup {
                                x: enemy.x,
                                y: enemy.y,
                                text: match enemy.points() {
                                    1000 => "1000",
                                    _ => "700",
                                },
                                timer: 36,
                                rgb: RGB_YELLOW,
                            });
                        }
                    }
                    break;
                }
            }
        }

        self.shots.retain(|s| {
            if s.reflected {
                s.reflect_timer < 8
            } else {
                s.y > -16.0 && s.y < SCREEN_H as f32 + 16.0
            }
        });
        self.explosions.extend(new_explosions);
        self.popups.extend(new_popups);
        if gained_pts > 0 {
            self.add_score(gained_pts, audio);
        }
    }

    fn update_bomb(&mut self, audio: &AudioEngine) {
        let Some(mut b) = self.bomb else {
            return;
        };
        b.timer = b.timer.saturating_add(1);
        b.vy += BOMB_ACCEL_Y;
        b.y += b.vy;
        b.target_y += SCROLL_SPEED;

        if b.y <= b.target_y {
            // Bomb impact!
            audio.stop(Sfx::Bomb);
            let ix = b.target_x;
            let iy = b.target_y;
            self.bomb = None;
            self.detonate_bomb(ix, iy, audio);
        } else {
            self.bomb = Some(b);
        }
    }

    fn detonate_bomb(&mut self, ix: f32, iy: f32, audio: &AudioEngine) {
        let mut hit_anything = false;
        let mut gained_pts = 0u32;
        let mut destroyed_boza_group: Option<u16> = None;

        // 1. Check Andor Genesis boss first (core & 4 outer turrets)
        if self.boss.active {
            if self.boss.core_alive
                && (self.boss.x - ix).abs() <= 15.0
                && (self.boss.y - iy).abs() <= 15.0
            {
                // Destroying the central core obliterates the entire Andor Genesis!
                hit_anything = true;
                self.boss.core_alive = false;
                self.boss.active = false;
                audio.stop(Sfx::AndorGenesis);
                audio.play(Sfx::GroundExplosion);
                gained_pts += 4000;
                self.popups.push(ScorePopup {
                    x: self.boss.x,
                    y: self.boss.y,
                    text: "4000",
                    timer: 55,
                    rgb: RGB_YELLOW,
                });
                for (ox, oy) in [(0.0, 0.0), (-18.0, -14.0), (18.0, -14.0), (-18.0, 14.0), (18.0, 14.0)] {
                    self.explosions.push(Explosion {
                        x: self.boss.x + ox,
                        y: self.boss.y + oy,
                        timer: 0,
                        max_timer: 32,
                        is_ground: true,
                        is_large: true,
                    });
                }
            } else {
                for i in 0..4 {
                    if self.boss.turret_alive[i] {
                        let (tx, ty) = self.boss.turret_pos(i);
                        if (tx - ix).abs() <= 13.0 && (ty - iy).abs() <= 13.0 {
                            hit_anything = true;
                            self.boss.turret_alive[i] = false;
                            audio.play(Sfx::GroundExplosion);
                            gained_pts += 1000;
                            self.popups.push(ScorePopup {
                                x: tx,
                                y: ty,
                                text: "1000",
                                timer: 40,
                                rgb: RGB_ORANGE,
                            });
                            self.explosions.push(Explosion {
                                x: tx,
                                y: ty,
                                timer: 0,
                                max_timer: 24,
                                is_ground: true,
                                is_large: false,
                            });
                            break;
                        }
                    }
                }
            }
        }

        // 2. Check ground objects (including hidden Sol Towers & Special Flags!)
        for g in &mut self.ground_objs {
            if !g.alive {
                continue;
            }
            let r = g.hit_radius() + 4.0;
            if (g.x - ix).abs() <= r && (g.y - iy).abs() <= r {
                if g.hidden && !g.revealed {
                    // Reveal hidden Sol Tower or Special Flag!
                    hit_anything = true;
                    g.hidden = false;
                    g.revealed = true;
                    g.emerge_timer = 1;
                    if g.kind == GroundKind::SolTower {
                        gained_pts += 2000;
                        audio.play(Sfx::Teleport);
                        self.popups.push(ScorePopup {
                            x: g.x,
                            y: g.y,
                            text: "2000",
                            timer: 45,
                            rgb: RGB_CYAN,
                        });
                    } else if g.kind == GroundKind::SpecialFlag {
                        audio.play(Sfx::BonusFlag);
                    }
                    continue;
                }

                if g.kind == GroundKind::SpecialFlag {
                    // Special Flag is collected by flying over it, not destroyed by bombs
                    continue;
                }

                hit_anything = true;
                g.alive = false;
                let pts = g.points();
                gained_pts += pts;
                audio.play(Sfx::GroundExplosion);

                // Authentic Xevious rule: destroying Zolbak lowers enemy AI rank!
                if g.kind == GroundKind::Zolbak {
                    let p = &mut self.players[self.curr_player];
                    p.ai_rank = (p.ai_rank - 0.18).max(0.75);
                }

                if g.kind == GroundKind::BozaLogramCenter && g.group_id != 0 {
                    destroyed_boza_group = Some(g.group_id);
                }

                let large = g.is_large();
                self.craters.push(Crater {
                    x: g.x,
                    y: g.y,
                    large,
                });
                self.explosions.push(Explosion {
                    x: g.x,
                    y: g.y,
                    timer: 0,
                    max_timer: if large { 28 } else { 22 },
                    is_ground: true,
                    is_large: large,
                });
                if pts >= 1000 {
                    self.popups.push(ScorePopup {
                        x: g.x,
                        y: g.y,
                        text: match pts {
                            2000 => "2000",
                            _ => "1000",
                        },
                        timer: 42,
                        rgb: RGB_YELLOW,
                    });
                }
            }
        }

        // Chain-destroy all 4 outer Lograms of a Boza Logram when its center is bombed!
        if let Some(gid) = destroyed_boza_group {
            for g in &mut self.ground_objs {
                if g.alive && g.group_id == gid {
                    g.alive = false;
                    self.craters.push(Crater {
                        x: g.x,
                        y: g.y,
                        large: false,
                    });
                    self.explosions.push(Explosion {
                        x: g.x,
                        y: g.y,
                        timer: 0,
                        max_timer: 22,
                        is_ground: true,
                        is_large: false,
                    });
                }
            }
        }

        // Small ground blast puff even if nothing was hit
        if !hit_anything {
            self.explosions.push(Explosion {
                x: ix,
                y: iy,
                timer: 0,
                max_timer: 14,
                is_ground: true,
                is_large: false,
            });
        }

        if gained_pts > 0 {
            self.add_score(gained_pts, audio);
        }
    }

    fn update_ground_objects(&mut self, reticle_x: f32, reticle_y: f32, audio: &AudioEngine) {
        let rank = self.players[self.curr_player].ai_rank;
        let sx = self.ship_x;
        let sy = self.ship_y;
        let mut sparios_to_add = Vec::new();
        let mut collected_flag = false;

        for g in &mut self.ground_objs {
            if !g.alive {
                continue;
            }
            g.y += SCROLL_SPEED;
            g.x += g.vx;
            if g.x < 18.0 || g.x > SCREEN_W as f32 - 18.0 {
                g.vx = -g.vx;
            }

            if g.revealed && g.emerge_timer > 0 && g.emerge_timer < 32 {
                g.emerge_timer += 1;
            }

            // Grobda dodges along the terrain (`dX=14` fwd / `dX=2` back -> ±0.375 px/frame relative to scroll)
            if g.kind == GroundKind::Grobda && !g.dodged {
                if (g.x - reticle_x).abs() < 14.0 && (g.y - reticle_y).abs() < 18.0 {
                    g.dodged = true;
                    g.y += 0.375;
                    g.vx = 0.0;
                }
            }
            if g.kind == GroundKind::Grobda && g.dodged {
                g.y += 0.375; // Authentic dX=14 (0.875 total = 0.5 scroll + 0.375 fwd)
            }

            // Special Flag collection by flying Solvalou over it -> EXTRA LIFE!
            if g.kind == GroundKind::SpecialFlag && g.revealed {
                if (g.x - sx).abs() <= 14.0 && (g.y - sy).abs() <= 14.0 {
                    g.alive = false;
                    collected_flag = true;
                }
            }

            // Ground turret firing (Logram, Derota, Garu Derota, Boza Logram)
            let can_fire = matches!(
                g.kind,
                GroundKind::Logram
                    | GroundKind::Derota
                    | GroundKind::GaruDerota
                    | GroundKind::BozaLogramCenter
            );
            if can_fire && g.y > 16.0 && g.y < sy - 36.0 {
                if g.fire_cooldown > 0 {
                    g.fire_cooldown -= 1;
                } else {
                    // Authentic handle_06_Bullet speed: 2.0 px/frame (angle_dX_dY_tbl)
                    sparios_to_add.push(Self::aimed_spario(g.x, g.y, sx, sy, SPD_SPARIO));
                    let base_cd = match g.kind {
                        GroundKind::Derota | GroundKind::GaruDerota => 78.0,
                        _ => 118.0,
                    };
                    g.fire_cooldown = (base_cd / rank.clamp(0.7, 2.0)) as u16;
                }
            }
        }

        if collected_flag {
            let p = &mut self.players[self.curr_player];
            p.lives = p.lives.saturating_add(1).min(9);
            audio.play(Sfx::ExtraSolvalou);
            self.popups.push(ScorePopup {
                x: sx,
                y: sy - 16.0,
                text: "1UP",
                timer: 60,
                rgb: RGB_CYAN,
            });
        }

        self.sparios.extend(sparios_to_add);
        self.ground_objs
            .retain(|g| g.alive && g.y < SCREEN_H as f32 + 28.0);
        for c in &mut self.craters {
            c.y += SCROLL_SPEED;
        }
        self.craters.retain(|c| c.y < SCREEN_H as f32 + 24.0);
    }

    fn update_air_enemies(&mut self, _audio: &AudioEngine) {
        let sx = self.ship_x;
        let sy = self.ship_y;
        let rank = self.players[self.curr_player].ai_rank;
        let mut new_sparios = Vec::new();

        for e in &mut self.air_enemies {
            if !e.alive {
                continue;
            }
            e.timer = e.timer.saturating_add(1);

            match e.kind {
                AirKind::Toroid => {
                    // Authentic handle_0A/0B_Toroid: approaches at 1.5 px/frame,
                    // then curves away smoothly with ±1/16 px/frame² when aligned with Solvalou X!
                    if e.phase == 0 && (e.x - sx).abs() < 16.0 && e.y > 24.0 {
                        e.phase = if e.x < sx { 1 } else { 2 };
                        if e.fire_cooldown > 0 {
                            new_sparios.push(Self::aimed_spario(e.x, e.y, sx, sy, SPD_SPARIO));
                        }
                    }
                    if e.phase == 1 {
                        e.vx -= 0.0625;
                    } else if e.phase == 2 {
                        e.vx += 0.0625;
                    }
                    e.x += e.vx;
                    e.y += e.vy;
                }
                AirKind::Torkan | AirKind::Terrazi => {
                    // Authentic handle_0F_Torkan / handle_11_Terrazi:
                    // flies aimed (2.0 or 3.0 px/frame), fires Spario, pauses scrolling 28 frames,
                    // then retreats directly away from Solvalou at 3.0 px/frame!
                    if e.phase == 0 {
                        e.x += e.vx;
                        e.y += e.vy;
                        if e.fire_cooldown > 0 {
                            e.fire_cooldown -= 1;
                        } else if e.y > 28.0 {
                            e.phase = 1;
                            e.timer = 0;
                            new_sparios.push(Self::aimed_spario(e.x, e.y, sx, sy, SPD_SPARIO));
                        }
                    } else if e.phase == 1 {
                        e.y += SCROLL_SPEED;
                        if e.timer >= 28 {
                            e.phase = 2;
                            let (rx, ry) = Self::aimed_vec(sx, sy, e.x, e.y, SPD_FAST);
                            e.vx = rx;
                            e.vy = ry;
                        }
                    } else {
                        e.x += e.vx;
                        e.y += e.vy;
                    }
                }
                AirKind::Zoshi => {
                    // Authentic Zoshi: 1.5 px/frame, re-aims every ~44 frames & shoots 2.0 px/frame Spario
                    if e.timer % 44 == 0 {
                        let (rx, ry) = Self::aimed_vec(e.x, e.y, sx, sy, SPD_TOROID);
                        e.vx = rx;
                        e.vy = ry;
                    }
                    e.x += e.vx;
                    e.y += e.vy;
                    if e.fire_cooldown > 0 {
                        e.fire_cooldown -= 1;
                    } else if e.y > 24.0 && e.y < sy - 24.0 {
                        new_sparios.push(Self::aimed_spario(e.x, e.y, sx, sy, SPD_SPARIO));
                        e.fire_cooldown = (88.0 / rank.clamp(0.7, 2.0)) as u16;
                    }
                }
                AirKind::Jara => {
                    // Authentic handle_55/56_Jara: enters at 3.0 px/frame, shoots & curves ±0.0625 px/frame²
                    if e.phase == 0 && (e.x - sx).abs() < 48.0 && e.y > 24.0 {
                        e.phase = if e.x < sx { 1 } else { 2 };
                        new_sparios.push(Self::aimed_spario(e.x, e.y, sx, sy, SPD_SPARIO));
                    }
                    if e.phase == 1 {
                        e.vx -= 0.0625;
                    } else if e.phase == 2 {
                        e.vx += 0.0625;
                    }
                    e.x += e.vx;
                    e.y += e.vy;
                }
                AirKind::Kapi => {
                    // Authentic handle_10_Kapi: enters at 2.0 px/frame, then peels up (`ddY = -0.125`) while firing
                    if e.phase == 0 && e.y > 88.0 {
                        e.phase = if e.x < 112.0 { 1 } else { 2 };
                        new_sparios.push(Self::aimed_spario(e.x, e.y, sx, sy, SPD_SPARIO));
                    }
                    if e.phase == 1 {
                        e.vx += 0.0625;
                        e.vy -= 0.125;
                    } else if e.phase == 2 {
                        e.vx -= 0.0625;
                        e.vy -= 0.125;
                    }
                    e.x += e.vx;
                    e.y += e.vy;
                }
                AirKind::Zakato | AirKind::BragZakato | AirKind::GaruZakato => {
                    e.x += e.vx;
                    e.y += e.vy;
                    if e.fire_cooldown > 0 {
                        e.fire_cooldown -= 1;
                    } else {
                        // Detonate into authentic Spario burst!
                        e.alive = false;
                        match e.kind {
                            AirKind::Zakato => {
                                new_sparios.push(Self::aimed_spario(e.x, e.y, sx, sy, SPD_SPARIO));
                            }
                            AirKind::BragZakato => {
                                // Authentic 4-way Brag Spario at 2.0 px/frame (`0x20 / 16`)
                                for &(dx, dy) in &[(-1.414, -1.414), (1.414, -1.414), (-1.414, 1.414), (1.414, 1.414)] {
                                    new_sparios.push(Spario { x: e.x, y: e.y, vx: dx, vy: dy, age: 0 });
                                }
                            }
                            AirKind::GaruZakato => {
                                // Authentic radiating Spario at 3.0 px/frame (`angle_dX_dY_terrazi_torkan_tbl`)
                                for k in 0..8 {
                                    let a = (k as f32) * std::f32::consts::TAU / 8.0;
                                    new_sparios.push(Spario {
                                        x: e.x,
                                        y: e.y,
                                        vx: a.cos() * SPD_SPARIO_RADIAL,
                                        vy: a.sin() * SPD_SPARIO_RADIAL,
                                        age: 0,
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                }
                AirKind::Bacura => {
                    e.y += e.vy;
                }
                AirKind::Sheonite => {
                    // Authentic 4.0 px/frame dive, combine at center, flee upward at -4.0 px/frame!
                    e.x += e.vx;
                    e.y += e.vy;
                    if e.phase == 0 && (e.x - 112.0).abs() < 8.0 {
                        e.phase = 1;
                        e.vx = 0.0;
                        e.vy = -SPD_SHEONITE;
                    }
                }
            }
        }

        self.sparios.extend(new_sparios);
        self.air_enemies.retain(|e| {
            e.alive
                && e.x > -28.0
                && e.x < SCREEN_W as f32 + 28.0
                && e.y > -48.0
                && e.y < SCREEN_H as f32 + 28.0
        });
    }

    fn update_boss(&mut self, audio: &AudioEngine) {
        if !self.boss.active {
            return;
        }
        self.boss.timer = self.boss.timer.saturating_add(1);
        if !self.boss.retreating {
            if self.boss.y < 76.0 {
                self.boss.y += SPD_ANDOR_DESCEND; // Authentic dX=0x10 -> 1.0 px/frame!
            } else if self.boss.timer > 600 {
                self.boss.retreating = true;
            }
        } else {
            self.boss.y -= SPD_ANDOR_RETREAT; // Authentic dX=-8 -> -0.5 px/frame!
            if self.boss.y < -56.0 {
                self.boss.active = false;
                audio.stop(Sfx::AndorGenesis);
                return;
            }
        }

        // Surviving turrets fire aimed Spario at authentic 2.0 px/frame
        if self.boss.fire_cooldown > 0 {
            self.boss.fire_cooldown -= 1;
        } else {
            let sx = self.ship_x;
            let sy = self.ship_y;
            let mut fired = false;
            for i in 0..4 {
                if self.boss.turret_alive[i] && (self.rng.next_u32() & 1 == 0) {
                    let (tx, ty) = self.boss.turret_pos(i);
                    self.sparios.push(Self::aimed_spario(tx, ty, sx, sy, SPD_SPARIO));
                    fired = true;
                }
            }
            if !fired && self.boss.core_alive {
                self.sparios.push(Self::aimed_spario(self.boss.x, self.boss.y, sx, sy, SPD_SPARIO));
            }
            self.boss.fire_cooldown = 48;
        }
    }

    fn aimed_vec(x: f32, y: f32, tx: f32, ty: f32, speed: f32) -> (f32, f32) {
        let dx = tx - x;
        let dy = ty - y;
        let dist = (dx * dx + dy * dy).sqrt().max(1.0);
        (dx / dist * speed, dy / dist * speed)
    }

    fn aimed_spario(x: f32, y: f32, tx: f32, ty: f32, speed: f32) -> Spario {
        let (vx, vy) = Self::aimed_vec(x, y, tx, ty, speed);
        Spario {
            x,
            y,
            vx,
            vy,
            age: 0,
        }
    }

    fn update_sparios(&mut self) {
        for sp in &mut self.sparios {
            sp.x += sp.vx;
            sp.y += sp.vy;
            sp.age = sp.age.saturating_add(1);
        }
        self.sparios.retain(|sp| {
            sp.x > -8.0
                && sp.x < SCREEN_W as f32 + 8.0
                && sp.y > -8.0
                && sp.y < SCREEN_H as f32 + 8.0
        });
    }

    fn update_effects(&mut self) {
        for ex in &mut self.explosions {
            ex.timer = ex.timer.saturating_add(1);
            if ex.is_ground {
                ex.y += SCROLL_SPEED;
            }
        }
        self.explosions.retain(|ex| ex.timer < ex.max_timer);

        for pop in &mut self.popups {
            pop.y -= 0.25;
            pop.timer = pop.timer.saturating_sub(1);
        }
        self.popups.retain(|p| p.timer > 0);
    }

    fn check_solvalou_hit(&self) -> bool {
        let sx = self.ship_x;
        let sy = self.ship_y;
        // Authentic tight hitbox (`check_bullet_or_flying_hit_solvalou`: ±6..8 px)
        for sp in &self.sparios {
            if (sp.x - sx).abs() <= 6.0 && (sp.y - sy).abs() <= 6.0 {
                return true;
            }
        }
        for e in &self.air_enemies {
            if !e.alive {
                continue;
            }
            let (rx, ry) = if e.kind == AirKind::Bacura { (12.0, 10.0) } else { (7.0, 7.0) };
            if (e.x - sx).abs() <= rx && (e.y - sy).abs() <= ry {
                return true;
            }
        }
        false
    }

    fn kill_solvalou(&mut self, audio: &AudioEngine) {
        self.ship_alive = false;
        self.ship_explode_timer = 0;
        self.mode = GameMode::PlayerDying;
        self.mode_timer = 110;
        audio.stop(Sfx::MainTheme);
        audio.stop(Sfx::AndorGenesis);
        audio.stop(Sfx::Bomb);
        audio.play(Sfx::SolvalouExplosion);
    }

    fn update_player_dying(&mut self, audio: &AudioEngine) {
        self.ship_explode_timer = self.ship_explode_timer.saturating_add(1);
        self.update_effects();
        if self.mode_timer > 0 {
            self.mode_timer -= 1;
            return;
        }

        // Authentic 70% checkpoint rule: if past 70% of current area, advance to next area!
        let past_checkpoint = self.scroll_px >= AREA_CHECKPOINT_PX;
        {
            let p = &mut self.players[self.curr_player];
            if past_checkpoint {
                p.area += 1;
                if p.area >= 16 {
                    p.area = 6;
                }
            }
            p.lives = p.lives.saturating_sub(1);
            p.solvalou_count += 1;
            p.ai_rank = (p.ai_rank - 0.15).max(0.8);
        }

        // Switch player in 2P mode if other player has lives left
        if self.two_player {
            let other = 1 - self.curr_player;
            if self.players[other].lives > 0 {
                self.curr_player = other;
            }
        }

        if self.players[self.curr_player].lives > 0 {
            self.begin_life(audio);
        } else {
            self.mode = GameMode::GameOver;
            self.mode_timer = 180;
        }
    }

    fn update_game_over(&mut self, inp: FrameInput, audio: &AudioEngine) {
        if self.mode_timer > 0 {
            self.mode_timer -= 1;
            if !inp.menu_confirm && !inp.start_1p {
                return;
            }
        }
        let best_idx = if self.two_player && self.players[1].score > self.players[0].score {
            1
        } else {
            0
        };
        let best_score = self.players[best_idx].score;
        let best_area = (self.players[best_idx].area + 1) as u32;

        if self.highscores.qualifies(best_score) {
            self.hs_score = best_score;
            self.hs_area = best_area;
            self.hs_initials = [b'A', b'A', b'A'];
            self.hs_cursor = 0;
            self.mode = GameMode::HighScoreEntry;
            if best_score > self.highscores.top_score() {
                audio.play(Sfx::HighestScore);
            } else {
                audio.play(Sfx::HighScore);
            }
        } else {
            self.mode = GameMode::Attract;
        }
    }

    fn update_high_score_entry(&mut self, inp: FrameInput, _audio: &AudioEngine) {
        let ch = &mut self.hs_initials[self.hs_cursor];
        if inp.menu_up {
            *ch = if *ch >= b'Z' { b'A' } else { *ch + 1 };
        } else if inp.menu_down {
            *ch = if *ch <= b'A' { b'Z' } else { *ch - 1 };
        } else if inp.menu_left && self.hs_cursor > 0 {
            self.hs_cursor -= 1;
        } else if inp.menu_right && self.hs_cursor < 2 {
            self.hs_cursor += 1;
        } else if inp.menu_confirm {
            if self.hs_cursor < 2 {
                self.hs_cursor += 1;
            } else {
                let initials = String::from_utf8_lossy(&self.hs_initials).into_owned();
                self.highscores.insert(initials, self.hs_score, self.hs_area);
                self.mode = GameMode::Attract;
            }
        } else if inp.menu_back {
            self.mode = GameMode::Attract;
        }
    }

    fn update_options(&mut self, inp: FrameInput, audio: &AudioEngine) {
        const NUM_ROWS: usize = 8;
        if inp.menu_up {
            self.options_cursor = (self.options_cursor + NUM_ROWS - 1) % NUM_ROWS;
        } else if inp.menu_down {
            self.options_cursor = (self.options_cursor + 1) % NUM_ROWS;
        } else if inp.menu_back {
            self.settings.save();
            self.mode = self.prev_mode;
            return;
        }

        let dir = (inp.menu_right as i32) - (inp.menu_left as i32);
        let toggle = dir != 0 || inp.menu_confirm;
        if !toggle {
            return;
        }

        match self.options_cursor {
            0 => {
                // Starting Solvalou (1..5)
                let delta = if dir < 0 { -1 } else { 1 };
                self.settings.starting_lives =
                    ((self.settings.starting_lives as i32 - 1 + delta).rem_euclid(5) + 1) as u8;
            }
            1 => {
                // Difficulty
                self.settings.difficulty = if dir < 0 {
                    self.settings.difficulty.prev()
                } else {
                    self.settings.difficulty.next()
                };
            }
            2 => {
                // Auto-Fire Zapper
                self.settings.auto_fire = !self.settings.auto_fire;
            }
            3 => {
                // CRT Scanlines
                self.settings.scanlines = !self.settings.scanlines;
            }
            4 => {
                // Fullscreen
                self.settings.fullscreen = !self.settings.fullscreen;
            }
            5 => {
                // Audio Volume
                let step = if dir < 0 { -0.1 } else { 0.1 };
                self.settings.audio_volume = (self.settings.audio_volume + step).clamp(0.0, 1.0);
                audio.set_volume(self.settings.audio_volume);
            }
            6 => {
                // Audio Mute
                self.settings.muted = !self.settings.muted;
                audio.set_muted(self.settings.muted);
            }
            7 => {
                // Resume / Back
                if inp.menu_confirm {
                    self.settings.save();
                    self.mode = self.prev_mode;
                    return;
                }
            }
            _ => {}
        }
        self.settings.save();
    }

    pub fn render(&self, fb: &mut Framebuffer) {
        match self.mode {
            GameMode::Attract => self.render_attract(fb),
            GameMode::Options => {
                self.render_gameplay_scene(fb);
                self.render_options(fb);
            }
            GameMode::HighScoreEntry => {
                fb.draw_scrolling_map(0, self.attract_scroll_px);
                fb.dim_rect(0, 0, SCREEN_W as i32, SCREEN_H as i32);
                self.render_hud(fb);
                self.render_high_score_entry(fb);
            }
            _ => {
                self.render_gameplay_scene(fb);
                if self.mode == GameMode::Ready {
                    let p_label = if self.curr_player == 0 {
                        "PLAYER 1"
                    } else {
                        "PLAYER 2"
                    };
                    let area_label = format!("AREA {:02}", self.players[self.curr_player].area + 1);
                    fb.draw_text_centered(p_label, 124, RGB_CYAN);
                    fb.draw_text_centered(&area_label, 140, RGB_YELLOW);
                    fb.draw_text_centered("READY", 158, RGB_WHITE);
                } else if self.mode == GameMode::GameOver {
                    fb.draw_text_centered("GAME OVER", 136, RGB_RED);
                } else if self.paused {
                    fb.dim_rect(40, 120, 144, 44);
                    fb.draw_rect_outline_rgb(40, 120, 144, 44, RGB_CYAN);
                    fb.draw_text_centered("PAUSED", 132, RGB_YELLOW);
                    fb.draw_text_centered("P TO RESUME", 148, RGB_WHITE);
                }
            }
        }
    }

    fn render_attract(&self, fb: &mut Framebuffer) {
        // Authentic scrolling Area 1 terrain behind the XEVIOUS title logo!
        fb.draw_scrolling_map(0, self.attract_scroll_px);
        fb.dim_rect(0, 0, SCREEN_W as i32, SCREEN_H as i32);
        self.render_hud(fb);

        // Authentic Namco XEVIOUS title banner from `bg_data_title` (64 px tall: y = 32..96)
        fb.draw_title_banner(32);

        // High Scores
        fb.draw_text_centered("HIGH SCORES", 106, RGB_YELLOW);
        for (i, e) in self.highscores.entries.iter().take(5).enumerate() {
            let init = e.initials.replace('.', " ");
            let line = format!("{} {:3} {:6} A{:02}", i + 1, init, e.score, e.area);
            let col = if i == 0 { RGB_ORANGE } else { RGB_WHITE };
            fb.draw_text_centered(&line, 122 + (i as i32) * 12, col);
        }

        // Animated Solvalou demo silhouette
        let demo_x = 112 + (((self.frame as f32) * 0.03).sin() * 54.0) as i32;
        fb.draw_sprite_shadow(80, demo_x - 4, 208);
        fb.draw_sprite(80, 1, demo_x - 8, 202, false, false);
        fb.draw_sprite(276, 32, demo_x - 8, 184, false, false);

        if (self.frame / 24) % 2 == 0 {
            let prompt = if self.gamepad_connected {
                "PRESS START OR 1"
            } else {
                "PRESS 1 OR SPACE"
            };
            fb.draw_text_centered(prompt, 228, RGB_CYAN);
        }
        fb.draw_text_centered("2 FOR 2P  O OPTIONS", 244, RGB_GREY);
        if self.gamepad_connected {
            fb.draw_text_centered("GAMEPAD DETECTED", 258, RGB_GREEN);
        } else {
            fb.draw_text_centered("Z ZAPPER   X BLASTER", 258, RGB_GREEN);
        }
        fb.draw_text_centered("@ 1982 NAMCO", 274, RGB_WHITE);
    }

    fn render_gameplay_scene(&self, fb: &mut Framebuffer) {
        let area = self.players[self.curr_player].area;
        // 1. Authentic scrolling Namco Xevious terrain map
        fb.draw_scrolling_map(area, self.scroll_px);

        // 2. Ground craters
        for c in &self.craters {
            let code = if c.large { 167 } else { 166 };
            fb.draw_sprite(code, 13, c.x as i32 - 8, c.y as i32 - 8, false, false);
        }

        // Pulsing red LED CLUT (7..11) matching `sub_fn_5__handle_pulsing_colours`
        let pulse_step = ((self.frame / 5) % 8) as usize;
        let pulse_clut = [7, 8, 9, 10, 11, 10, 9, 8][pulse_step];

        // 3. Ground objects
        for g in &self.ground_objs {
            if !g.alive || g.hidden {
                continue;
            }
            let gx = g.x as i32;
            let gy = g.y as i32;
            match g.kind {
                GroundKind::Barra => fb.draw_sprite(23, 7, gx - 8, gy - 8, false, false),
                GroundKind::Zolbak => fb.draw_sprite(31, pulse_clut, gx - 8, gy - 8, false, false),
                GroundKind::Logram => fb.draw_sprite(39, pulse_clut, gx - 8, gy - 8, false, false),
                GroundKind::Derota => fb.draw_sprite(39, 7 + ((self.frame / 2) % 5) as usize, gx - 8, gy - 8, false, false),
                GroundKind::BozaLogramCenter => fb.draw_sprite(58, pulse_clut, gx - 8, gy - 8, false, false),
                GroundKind::GaruBarra => {
                    fb.draw_sprite_2x2(72, 73, 74, 75, 7, gx - 16, gy - 16);
                }
                GroundKind::GaruDerota => {
                    fb.draw_sprite_2x2(68, 69, 70, 71, pulse_clut, gx - 16, gy - 16);
                }
                GroundKind::Domogram | GroundKind::Grobda => {
                    let frame = ((self.frame / 6) % 4) as usize;
                    fb.draw_sprite(76 + frame, pulse_clut, gx - 8, gy - 8, false, false);
                }
                GroundKind::SolTower => {
                    let stage = ((g.emerge_timer as usize) / 8).min(3);
                    let base = 168 + stage * 4;
                    fb.draw_sprite_2x2(base, base + 1, base + 2, base + 3, pulse_clut, gx - 16, gy - 16);
                }
                GroundKind::SpecialFlag => {
                    fb.draw_sprite(287, 14, gx - 8, gy - 8, false, false);
                }
            }
        }

        // 4. Andor Genesis mothership
        if self.boss.active {
            let bx = self.boss.x as i32;
            let by = self.boss.y as i32;
            let ag_clut = [2, 3, 4, 5, 6, 5, 4, 3][pulse_step];
            // 4×4 hull tiles from authentic Andor Genesis sprite bank (128..159)
            for row in 0..4 {
                for col in 0..4 {
                    let code = 128 + row * 4 + col;
                    fb.draw_sprite(
                        code,
                        ag_clut,
                        bx - 32 + (col as i32) * 16,
                        by - 32 + (row as i32) * 16,
                        false,
                        false,
                    );
                }
            }
            // Outer gun turrets
            for i in 0..4 {
                if self.boss.turret_alive[i] {
                    let (tx, ty) = self.boss.turret_pos(i);
                    fb.draw_sprite(88 + i, pulse_clut, tx as i32 - 8, ty as i32 - 8, false, false);
                }
            }
            // Pulsing central core
            if self.boss.core_alive {
                let core_clut = 2 + ((self.frame / 3) % 5) as usize;
                fb.draw_sprite(92, core_clut, bx - 8, by - 8, false, false);
            }
        }

        // 5. Blaster targeting reticle & active bomb
        if self.ship_alive {
            let rx = self.ship_x as i32;
            let ry = (self.ship_y - RETICLE_OFFSET_Y) as i32;
            let ret_clut = if self.reticle_locked {
                if (self.frame / 3) % 2 == 0 { 41 } else { 42 }
            } else {
                32
            };
            fb.draw_sprite(276, ret_clut, rx - 8, ry - 8, false, false);
        }
        if let Some(b) = &self.bomb {
            // Target lock marker on ground
            fb.draw_sprite(276, 34, b.target_x as i32 - 8, b.target_y as i32 - 8, false, false);
            // Bomb shrinking as it falls (`284 -> 285 -> 286`)
            let stage = (b.timer / 10).min(2) as usize;
            let b_clut = 37 + ((b.timer / 4) % 4) as usize;
            fb.draw_sprite(284 + stage, b_clut, b.x as i32 - 8, b.y as i32 - 8, false, false);
        }

        // 6. Air enemies (+ subtle terrain shadows!)
        for e in &self.air_enemies {
            if !e.alive {
                continue;
            }
            let ex = e.x as i32;
            let ey = e.y as i32;
            let (code, clut) = match e.kind {
                AirKind::Toroid => (8 + ((e.timer / 3) % 8) as usize, pulse_clut),
                AirKind::Torkan => (16 + ((e.timer / 4) % 7) as usize, pulse_clut),
                AirKind::Zoshi => (40 + ((e.timer / 3) % 8) as usize, pulse_clut),
                AirKind::Jara => (160 + ((e.timer / 3) % 6) as usize, pulse_clut),
                AirKind::Kapi => (32 + ((e.timer / 3) % 7) as usize, pulse_clut),
                AirKind::Terrazi => (1 + ((e.timer / 3) % 7) as usize, pulse_clut),
                AirKind::Zakato => (274, 16 + ((e.timer / 3) % 5) as usize),
                AirKind::BragZakato => (274, 17 + ((e.timer / 2) % 4) as usize),
                AirKind::GaruZakato => (275, 16 + ((e.timer / 2) % 5) as usize),
                AirKind::Bacura => (288 + ((e.timer / 3) % 8) as usize, 43),
                AirKind::Sheonite => (48 + ((e.timer / 3) % 8) as usize, pulse_clut),
            };
            fb.draw_sprite_shadow(code, ex - 2, ey + 6);
            fb.draw_sprite(code, clut, ex - 8, ey - 8, false, false);
        }

        // 7. Zapper shots
        for s in &self.shots {
            if s.reflected {
                let code = 280 + ((s.reflect_timer / 2) % 4) as usize;
                fb.draw_sprite(code, 35, s.x as i32 - 8, s.y as i32 - 8, false, (s.reflect_timer & 1) != 0);
            } else {
                let code = 278 + ((self.frame / 4) % 2) as usize;
                let clut = 35 + ((self.frame / 2) % 2) as usize;
                fb.draw_sprite(code, clut, s.x as i32 - 8, s.y as i32 - 8, false, (self.frame & 1) != 0);
            }
        }

        // 8. Solvalou (or 7-stage Solvalou explosion!)
        let sx = self.ship_x as i32;
        let sy = self.ship_y as i32;
        if self.ship_alive {
            let blink = self.ship_invuln > 0 && (self.frame / 4) % 2 == 0;
            if !blink {
                fb.draw_sprite_shadow(80, sx - 2, sy + 8);
                fb.draw_sprite(80, 1, sx - 8, sy - 8, false, false);
            }
        } else if self.mode == GameMode::PlayerDying && self.ship_explode_timer < 56 {
            let stage = (self.ship_explode_timer / 8).min(6) as usize;
            let codes = [192, 193, 196, 200, 194, 195, 204];
            let clut = 48 + stage;
            let fx = (self.frame & 4) != 0;
            let fy = (self.frame & 8) != 0;
            fb.draw_sprite(codes[stage], clut, sx - 8, sy - 8, fx, fy);
        }

        // 9. Spario enemy bullets
        for sp in &self.sparios {
            let code = 256 + ((sp.age / 2) % 4) as usize;
            let clut = 38 + ((sp.age / 3) % 4) as usize;
            fb.draw_sprite(code, clut, sp.x as i32 - 8, sp.y as i32 - 8, false, false);
        }

        // 10. Explosions & floating score popups
        for ex in &self.explosions {
            let step = ((ex.timer as usize) * 6 / ex.max_timer.max(1) as usize).min(5);
            let code = 96 + step * 2;
            let fx = (ex.timer & 2) != 0;
            fb.draw_sprite(code, 12, ex.x as i32 - 8, ex.y as i32 - 8, fx, false);
            if ex.is_large {
                fb.draw_sprite(code + 1, 12, ex.x as i32, ex.y as i32 - 8, !fx, false);
            }
        }
        for pop in &self.popups {
            fb.draw_text(pop.text, pop.x as i32 - 12, pop.y as i32 - 4, pop.rgb);
        }

        // 11. Authentic Namco Xevious HUD (top scores + bottom Solvalou lives & Area)
        self.render_hud(fb);
    }

    fn render_hud(&self, fb: &mut Framebuffer) {
        let p1_flash = self.mode == GameMode::Playing && self.curr_player == 0 && (self.frame / 16) % 2 == 0;
        if !p1_flash {
            fb.draw_text("1UP", 16, 2, RGB_RED);
        }
        fb.draw_text("HIGH SCORE", 72, 2, RGB_RED);
        if self.two_player {
            let p2_flash = self.mode == GameMode::Playing && self.curr_player == 1 && (self.frame / 16) % 2 == 0;
            if !p2_flash {
                fb.draw_text("2UP", 184, 2, RGB_RED);
            }
        }

        let hi = self
            .highscores
            .top_score()
            .max(self.players[0].score)
            .max(self.players[1].score);
        fb.draw_text(&format!("{:6}", self.players[0].score), 8, 11, RGB_WHITE);
        fb.draw_text(&format!("{:7}", hi), 84, 11, RGB_WHITE);
        if self.two_player {
            fb.draw_text(&format!("{:6}", self.players[1].score), 168, 11, RGB_WHITE);
        }

        if self.mode != GameMode::Attract {
            // Remaining reserve Solvalou icons (authentic fg_tile 0x25)
            let reserves = self.players[self.curr_player].lives.saturating_sub(1).min(8);
            for i in 0..reserves {
                fb.draw_fg_tile(0x25, 4 + (i as i32) * 10, SCREEN_H as i32 - 11, RGB_CYAN);
            }
            let area_txt = format!("A{:02}", self.players[self.curr_player].area + 1);
            fb.draw_text(&area_txt, SCREEN_W as i32 - 28, SCREEN_H as i32 - 11, RGB_YELLOW);
        }
    }

    fn render_options(&self, fb: &mut Framebuffer) {
        fb.dim_rect(12, 34, 200, 212);
        fb.draw_rect_outline_rgb(12, 34, 200, 212, RGB_BLUE);
        fb.draw_text_centered("OPTIONS", 44, RGB_YELLOW);

        let vol = format!("{}", (self.settings.audio_volume * 100.0).round() as u32);
        let rows: [(&str, String); 8] = [
            ("SHIPS", format!("{}", self.settings.starting_lives)),
            ("DIFFICULTY", self.settings.difficulty.label().into()),
            ("AUTO FIRE", if self.settings.auto_fire { "ON".into() } else { "OFF".into() }),
            ("SCANLINES", if self.settings.scanlines { "ON".into() } else { "OFF".into() }),
            ("FULLSCREEN", if self.settings.fullscreen { "ON".into() } else { "OFF".into() }),
            ("VOLUME", vol),
            ("MUTE", if self.settings.muted { "YES".into() } else { "NO".into() }),
            ("RESUME", String::new()),
        ];

        for (i, (label, val)) in rows.iter().enumerate() {
            let y = 70 + (i as i32) * 18;
            let sel = i == self.options_cursor;
            let col = if sel { RGB_YELLOW } else { RGB_WHITE };
            if sel {
                fb.draw_fg_tile(0x25, 19, y, RGB_CYAN);
            }
            fb.draw_text(label, 30, y, col);
            if !val.is_empty() {
                let vx = 202 - (val.len() as i32) * 8;
                fb.draw_text(val, vx, y, if sel { RGB_CYAN } else { RGB_GREEN });
            }
        }
        fb.draw_text_centered("ESC TO CLOSE", 226, RGB_GREY);
    }

    fn render_high_score_entry(&self, fb: &mut Framebuffer) {
        fb.draw_text_centered("NEW HIGH SCORE", 76, RGB_YELLOW);
        fb.draw_text_centered(&format!("{}", self.hs_score), 96, RGB_WHITE);
        fb.draw_text_centered("ENTER INITIALS", 124, RGB_CYAN);

        for i in 0..3 {
            let x = 84 + (i as i32) * 24;
            let ch = self.hs_initials[i] as char;
            let col = if i == self.hs_cursor { RGB_YELLOW } else { RGB_WHITE };
            fb.draw_text(&ch.to_string(), x, 152, col);
            if i == self.hs_cursor && (self.frame / 12) % 2 == 0 {
                fb.fill_rect_rgb(x, 163, 8, 2, RGB_CYAN);
            }
        }
        fb.draw_text_centered("UP/DOWN  ENTER", 196, RGB_GREY);
    }
}
