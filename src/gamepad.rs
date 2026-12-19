//! Cross-platform zero-dependency gamepad support for Xevious.
//!
//! - On Linux: reads `/dev/input/js0..js7` directly via non-blocking `js_event` packets
//!   (zero extra crate or system library dependencies!) with automatic hotplug/reconnect.
//! - Automatically distinguishes 2-axis 10-button retro USB pads (e.g. Retro-Bit Sega/SNES /
//!   `SWITCH CO.,LTD. USB Gamepad`) from modern dual-stick Xbox/PlayStation/Switch Pro pads.

#![allow(dead_code)]

#[derive(Clone, Copy, Default)]
pub struct GamepadSnapshot {
    pub connected: bool,
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub zapper_held: bool,
    pub zapper_pressed: bool,
    pub blaster_held: bool,
    pub blaster_pressed: bool,
    pub start_pressed: bool,
    pub select_pressed: bool,
    pub menu_up: bool,
    pub menu_down: bool,
    pub menu_left: bool,
    pub menu_right: bool,
    pub menu_confirm: bool,
    pub menu_back: bool,
}

#[cfg(target_os = "linux")]
mod platform {
    use super::GamepadSnapshot;
    use std::fs::{File, OpenOptions};
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    const O_NONBLOCK: i32 = 0o4000;
    const JS_EVENT_BUTTON: u8 = 0x01;
    const JS_EVENT_AXIS: u8 = 0x02;
    const DIR_THRESH: f32 = 0.35;
    const MENU_THRESH: f32 = 0.55;

    pub struct GamepadReader {
        file: Option<File>,
        rescan_cooldown: u32,
        axes: [f32; 16],
        max_axis_seen: usize,
        buttons: [bool; 24],
        prev_buttons: [bool; 24],
        max_btn_seen: usize,
        prev_dir: (i8, i8),
        repeat_timer: u32,
    }

    impl GamepadReader {
        pub fn new() -> Self {
            let mut r = Self {
                file: None,
                rescan_cooldown: 0,
                axes: [0.0; 16],
                max_axis_seen: 0,
                buttons: [false; 24],
                prev_buttons: [false; 24],
                max_btn_seen: 0,
                prev_dir: (0, 0),
                repeat_timer: 0,
            };
            r.try_connect();
            r
        }

        fn try_connect(&mut self) {
            for i in 0..8 {
                let path = format!("/dev/input/js{i}");
                if let Ok(f) = OpenOptions::new()
                    .read(true)
                    .custom_flags(O_NONBLOCK)
                    .open(&path)
                {
                    self.file = Some(f);
                    self.axes = [0.0; 16];
                    self.max_axis_seen = 0;
                    self.buttons = [false; 24];
                    self.prev_buttons = [false; 24];
                    self.max_btn_seen = 0;
                    self.prev_dir = (0, 0);
                    self.repeat_timer = 0;
                    return;
                }
            }
        }

        pub fn poll(&mut self) -> GamepadSnapshot {
            if self.file.is_none() {
                if self.rescan_cooldown == 0 {
                    self.try_connect();
                    self.rescan_cooldown = 60; // Re-check once per second for hotplug
                } else {
                    self.rescan_cooldown -= 1;
                }
            }

            let Some(ref mut file) = self.file else {
                return GamepadSnapshot::default();
            };

            let mut buf = [0u8; 8];
            let mut disconnected = false;
            loop {
                match file.read(&mut buf) {
                    Ok(8) => {
                        let value = i16::from_le_bytes([buf[4], buf[5]]);
                        let ev_type = buf[6] & !0x80; // strip JS_EVENT_INIT
                        let number = buf[7] as usize;
                        match ev_type {
                            JS_EVENT_BUTTON => {
                                if number < self.buttons.len() {
                                    self.buttons[number] = value != 0;
                                    if number + 1 > self.max_btn_seen {
                                        self.max_btn_seen = number + 1;
                                    }
                                }
                            }
                            JS_EVENT_AXIS => {
                                if number < self.axes.len() {
                                    self.axes[number] = (value as f32 / 32767.0).clamp(-1.0, 1.0);
                                    if number + 1 > self.max_axis_seen {
                                        self.max_axis_seen = number + 1;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(0) => {
                        disconnected = true;
                        break;
                    }
                    Ok(_) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }

            if disconnected {
                self.file = None;
                self.rescan_cooldown = 60;
                return GamepadSnapshot::default();
            }

            // Combine primary stick/D-pad (axes 0,1) and optional D-pad hat (axes 6,7 on modern pads)
            let mut mx = self.axes[0];
            let mut my = self.axes[1];
            if self.max_axis_seen >= 8 {
                if self.axes[6].abs() > mx.abs() {
                    mx = self.axes[6];
                }
                if self.axes[7].abs() > my.abs() {
                    my = self.axes[7];
                }
            }

            let left = mx < -DIR_THRESH;
            let right = mx > DIR_THRESH;
            let up = my < -DIR_THRESH;
            let down = my > DIR_THRESH;

            // Detect retro 2-axis 10-button USB pad (e.g. Retro-Bit Sega/SNES / Switch USB)
            // vs modern dual-stick Xbox/PlayStation/Switch Pro controller
            let is_retro_10btn = self.max_axis_seen <= 2 && self.max_btn_seen <= 10;

            let pressed = |idx: usize| -> bool {
                idx < self.buttons.len() && self.buttons[idx] && !self.prev_buttons[idx]
            };
            let held = |idx: usize| -> bool {
                idx < self.buttons.len() && self.buttons[idx]
            };

            let (
                zapper_held,
                zapper_pressed,
                blaster_held,
                blaster_pressed,
                start_pressed,
                select_pressed,
                back_pressed,
            ) = if is_retro_10btn {
                // Retro-Bit Sega / SNES / SWITCH CO.,LTD. 10-button USB pad:
                // 2=A/B(bottom-left), 3=Y, 4=L -> Zapper (Air Fire)
                // 1=B/A(right),       0=X, 5=R/C -> Blaster (Ground Bomb)
                // 8=Select/Mode, 9=Start
                let zh = held(2) || held(3) || held(4);
                let zp = pressed(2) || pressed(3) || pressed(4);
                let bh = held(1) || held(0) || held(5);
                let bp = pressed(1) || pressed(0) || pressed(5);
                let st = pressed(9);
                let sel = pressed(8);
                let bk = pressed(1) || pressed(8);
                (zh, zp, bh, bp, st, sel, bk)
            } else {
                // Standard Xbox / PlayStation / Switch Pro layout:
                // 0=A/Cross, 2=X/Square, 4=LB -> Zapper (Air Fire)
                // 1=B/Circle, 3=Y/Triangle, 5=RB -> Blaster (Ground Bomb)
                // 6/8=Select/Back, 7/9=Start
                let zh = held(0) || held(2) || held(4);
                let zp = pressed(0) || pressed(2) || pressed(4);
                let bh = held(1) || held(3) || held(5);
                let bp = pressed(1) || pressed(3) || pressed(5);
                let st = pressed(7) || pressed(9);
                let sel = pressed(6) || pressed(8);
                let bk = pressed(1) || pressed(6) || pressed(8);
                (zh, zp, bh, bp, st, sel, bk)
            };

            // Menu direction edge detection + smooth repeat
            let dir_x: i8 = if mx < -MENU_THRESH {
                -1
            } else if mx > MENU_THRESH {
                1
            } else {
                0
            };
            let dir_y: i8 = if my < -MENU_THRESH {
                -1
            } else if my > MENU_THRESH {
                1
            } else {
                0
            };
            let cur_dir = (dir_x, dir_y);

            let mut menu_up = false;
            let mut menu_down = false;
            let mut menu_left = false;
            let mut menu_right = false;

            if cur_dir != self.prev_dir {
                menu_left = dir_x < 0;
                menu_right = dir_x > 0;
                menu_up = dir_y < 0;
                menu_down = dir_y > 0;
                self.repeat_timer = 18;
            } else if cur_dir != (0, 0) {
                if self.repeat_timer == 0 {
                    menu_left = dir_x < 0;
                    menu_right = dir_x > 0;
                    menu_up = dir_y < 0;
                    menu_down = dir_y > 0;
                    self.repeat_timer = 7;
                } else {
                    self.repeat_timer -= 1;
                }
            }
            self.prev_dir = cur_dir;
            self.prev_buttons = self.buttons;

            GamepadSnapshot {
                connected: true,
                left,
                right,
                up,
                down,
                zapper_held,
                zapper_pressed,
                blaster_held,
                blaster_pressed,
                start_pressed,
                select_pressed,
                menu_up,
                menu_down,
                menu_left,
                menu_right,
                menu_confirm: zapper_pressed || start_pressed,
                menu_back: back_pressed,
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use super::GamepadSnapshot;

    pub struct GamepadReader;

    impl GamepadReader {
        pub fn new() -> Self {
            Self
        }

        pub fn poll(&mut self) -> GamepadSnapshot {
            GamepadSnapshot::default()
        }
    }
}

pub use platform::GamepadReader;
