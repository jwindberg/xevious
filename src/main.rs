//! Xevious (1982 Namco Arcade) — faithful native cross-platform Rust recreation.
//!
//! Uses the lightweight native stack (`winit` + `softbuffer` + `cpal`):
//! - Authentic 224×288 vertical Namco raster software renderer with optional CRT scanlines
//! - All 512 FG tiles, 512 BG tiles, 320 sprites, 128-color palette, 16-area map ROMs,
//!   and XEVIOUS title logo extracted directly from `reference/xevious/`
//! - All 17 authentic arcade PCM sound effects & looping main theme over `cpal`
//! - Exact 60 Hz arcade timing (0.5 px/frame scroll, 1.5/1.0 px/frame Solvalou flight)
//! - 1-Player and 2-Player alternating modes, persistent Options & Hall of Fame

mod assets;
mod audio;
mod game;
mod gamepad;
mod highscores;
mod input;
mod settings;
mod video;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::audio::AudioEngine;
use crate::game::{FrameInput, Game};
use crate::input::InputState;
use crate::settings::UserSettings;
use crate::video::{Framebuffer, SCREEN_H, SCREEN_W};

/// Default window dimensions (crisp 3× Namco 224×288 vertical CRT window).
const DEFAULT_WIN_W: u32 = 672;
const DEFAULT_WIN_H: u32 = 864;

/// Authentic Namco Xevious cadence: 60.606060 Hz (16.5 ms/frame).
const FRAME_DURATION: Duration = Duration::from_nanos(16_500_000);

struct CliOpts {
    start_area: Option<u32>,
    two_player: bool,
    no_scanlines: bool,
    screenshot: Option<String>,
    screenshot_title: Option<String>,
    screenshot_options: Option<String>,
}

impl CliOpts {
    fn parse() -> Self {
        let mut opts = Self {
            start_area: None,
            two_player: false,
            no_scanlines: false,
            screenshot: None,
            screenshot_title: None,
            screenshot_options: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--area" | "--level" => {
                    if let Some(v) = args.next().and_then(|s| s.parse::<u32>().ok()) {
                        opts.start_area = Some(v.clamp(1, 16));
                    }
                }
                "--2p" => opts.two_player = true,
                "--no-scanlines" => opts.no_scanlines = true,
                "--screenshot" => opts.screenshot = args.next(),
                "--screenshot-title" => opts.screenshot_title = args.next(),
                "--screenshot-options" => opts.screenshot_options = args.next(),
                "--help" | "-h" => {
                    println!("Xevious (1982 Namco Arcade — Native Rust Recreation)");
                    println!("  --area N                Start directly at Area 1..16");
                    println!("  --2p                    Start directly in 2-player alternating mode");
                    println!("  --no-scanlines          Disable CRT scanlines");
                    println!("  --screenshot PATH       Render gameplay screenshot to PPM and exit");
                    println!("  --screenshot-title P    Render title screen screenshot to PPM and exit");
                    println!("  --screenshot-options P  Render options menu screenshot to PPM and exit");
                    std::process::exit(0);
                }
                _ => {}
            }
        }
        opts
    }
}

struct App {
    fb: Framebuffer,
    game: Game,
    input: InputState,
    audio: AudioEngine,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    last_time: Instant,
    accumulator: Duration,
    applied_fullscreen: bool,
    cached_draw_w: usize,
    sx_lut: Vec<usize>,
}

impl App {
    fn new(opts: &CliOpts) -> Self {
        let mut settings = UserSettings::load();
        if opts.no_scanlines {
            settings.scanlines = false;
        }
        let mut fb = Framebuffer::new();
        fb.scanlines = settings.scanlines;

        let audio = AudioEngine::new();
        audio.set_volume(settings.audio_volume);
        audio.set_muted(settings.muted);

        let mut game = Game::new(settings);
        if let Some(area) = opts.start_area {
            game.start_game(opts.two_player, area, &audio);
        } else if opts.two_player {
            game.start_game(true, 1, &audio);
        }

        Self {
            fb,
            game,
            input: InputState::new(),
            audio,
            window: None,
            surface: None,
            last_time: Instant::now(),
            accumulator: Duration::ZERO,
            applied_fullscreen: false,
            cached_draw_w: 0,
            sx_lut: Vec::new(),
        }
    }

    fn sync_window(&mut self) {
        self.fb.scanlines = self.game.settings.scanlines;
        let want_fs = self.game.settings.fullscreen;
        if want_fs != self.applied_fullscreen {
            if let Some(win) = &self.window {
                win.set_fullscreen(if want_fs {
                    Some(Fullscreen::Borderless(None))
                } else {
                    None
                });
                self.applied_fullscreen = want_fs;
            }
        }
    }

    fn present(&mut self) {
        let (Some(win), Some(surface)) = (&self.window, &mut self.surface) else {
            return;
        };
        let size = win.inner_size();
        let (Some(win_w), Some(win_h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        if surface.resize(win_w, win_h).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else {
            return;
        };

        let dst_w = win_w.get() as usize;
        let dst_h = win_h.get() as usize;

        // Aspect-preserving vertical 224×288 CRT scaling
        let target_aspect = (SCREEN_W as f32) / (SCREEN_H as f32);
        let win_aspect = (dst_w as f32) / (dst_h as f32);
        let (draw_w, draw_h) = if win_aspect > target_aspect {
            let h = dst_h;
            let w = ((h as f32 * target_aspect).round() as usize).clamp(1, dst_w);
            (w, h)
        } else {
            let w = dst_w;
            let h = ((w as f32 / target_aspect).round() as usize).clamp(1, dst_h);
            (w, h)
        };
        let off_x = (dst_w - draw_w) / 2;
        let off_y = (dst_h - draw_h) / 2;

        if self.cached_draw_w != draw_w {
            self.sx_lut.clear();
            self.sx_lut.reserve(draw_w);
            for dx in 0..draw_w {
                self.sx_lut.push((dx * SCREEN_W) / draw_w);
            }
            self.cached_draw_w = draw_w;
        }

        let scanlines = self.fb.scanlines && draw_h >= SCREEN_H * 2;
        buf.fill(0x0000_0000);

        for dy in 0..draw_h {
            let sy = (dy * SCREEN_H) / draw_h;
            let src = &self.fb.pixels[sy * SCREEN_W..(sy + 1) * SCREEN_W];
            let dst = &mut buf[(off_y + dy) * dst_w + off_x..(off_y + dy) * dst_w + off_x + draw_w];
            let darken_line = scanlines && (dy % 3 == 2);
            if darken_line {
                for (d, &sx) in dst.iter_mut().zip(self.sx_lut.iter()) {
                    let c = src[sx];
                    let r = (((c >> 16) & 0xFF) * 3) >> 2;
                    let g = (((c >> 8) & 0xFF) * 3) >> 2;
                    let b = ((c & 0xFF) * 3) >> 2;
                    *d = (r << 16) | (g << 8) | b;
                }
            } else {
                for (d, &sx) in dst.iter_mut().zip(self.sx_lut.iter()) {
                    *d = src[sx];
                }
            }
        }
        let _ = buf.present();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("XEVIOUS (1982 Namco)")
            .with_inner_size(LogicalSize::new(DEFAULT_WIN_W, DEFAULT_WIN_H));
        let window = Rc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create window"),
        );
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface =
            softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        self.window = Some(window);
        self.surface = Some(surface);
        self.last_time = Instant::now();
        self.accumulator = Duration::ZERO;
        self.sync_window();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key,
                        state,
                        repeat,
                        ..
                    },
                ..
            } => {
                if state == ElementState::Pressed
                    && !repeat
                    && matches!(physical_key, PhysicalKey::Code(KeyCode::Escape))
                {
                    if self.game.is_menu() {
                        self.input.handle_key(physical_key, state, repeat);
                    } else if self.game.is_attract() {
                        event_loop.exit();
                    } else {
                        self.game.open_options();
                    }
                    return;
                }
                self.input.handle_key(physical_key, state, repeat);
            }
            WindowEvent::RedrawRequested => {
                self.game.render(&mut self.fb);
                self.present();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last_time);
        self.last_time = now;
        // Cap delta so window drags / stalls don't fast-forward the game
        self.accumulator += elapsed.min(FRAME_DURATION * 4);

        let mut stepped = false;
        let mut ticks = 0;
        while self.accumulator >= FRAME_DURATION && ticks < 3 {
            let frame_in = self.input.poll_frame();
            self.game.update(frame_in, &self.audio);
            self.accumulator -= FRAME_DURATION;
            stepped = true;
            ticks += 1;
        }
        if stepped {
            self.sync_window();
            if let Some(win) = &self.window {
                win.request_redraw();
            }
        }

        let wait = FRAME_DURATION.saturating_sub(self.accumulator);
        event_loop.set_control_flow(ControlFlow::WaitUntil(now + wait));
    }
}

fn run_headless_screenshots(opts: &CliOpts) -> bool {
    let mut handled = false;
    let audio = AudioEngine::new();
    audio.set_muted(true);

    if let Some(path) = &opts.screenshot_title {
        let mut fb = Framebuffer::new();
        let mut game = Game::new(UserSettings::default());
        for _ in 0..48 {
            game.update(FrameInput::default(), &audio);
        }
        game.render(&mut fb);
        fb.save_ppm(path).expect("failed to save title screenshot");
        println!("Saved title screenshot to {path}");
        handled = true;
    }

    if let Some(path) = &opts.screenshot_options {
        let mut fb = Framebuffer::new();
        let mut game = Game::new(UserSettings::default());
        game.start_game(false, 1, &audio);
        for _ in 0..140 {
            game.update(FrameInput::default(), &audio);
        }
        game.open_options();
        game.render(&mut fb);
        fb.save_ppm(path).expect("failed to save options screenshot");
        println!("Saved options screenshot to {path}");
        handled = true;
    }

    if let Some(path) = &opts.screenshot {
        let mut fb = Framebuffer::new();
        let mut game = Game::new(UserSettings::default());
        let area = opts.start_area.unwrap_or(1);
        game.start_game(opts.two_player, area, &audio);
        for f in 0..340 {
            let mut inp = FrameInput::default();
            if f > 120 {
                inp.right = f < 170;
                inp.left = (190..240).contains(&f);
                inp.zapper_pressed = f % 20 == 0;
                inp.blaster_pressed = f == 320;
            }
            game.update(inp, &audio);
        }
        game.render(&mut fb);
        fb.save_ppm(path)
            .expect("failed to save gameplay screenshot");
        println!("Saved gameplay screenshot to {path}");
        handled = true;
    }

    handled
}

fn main() {
    let opts = CliOpts::parse();
    if run_headless_screenshots(&opts) {
        return;
    }

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let mut app = App::new(&opts);
    event_loop.run_app(&mut app).expect("event loop error");
}
