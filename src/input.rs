//! Keyboard + Gamepad input handler for Xevious (8-way flight, Zapper air fire, Blaster ground bomb, menus).

use winit::event::ElementState;
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::game::FrameInput;
use crate::gamepad::GamepadReader;

pub struct InputState {
    gamepad: GamepadReader,
    // 8-way flight
    left_a: bool,
    left_arrow: bool,
    right_d: bool,
    right_arrow: bool,
    up_w: bool,
    up_arrow: bool,
    down_s: bool,
    down_arrow: bool,

    // Zapper (air shot)
    zapper_space: bool,
    zapper_z: bool,
    zapper_j: bool,
    zapper_lctrl: bool,
    zapper_pressed: bool,

    // Blaster (ground bomb)
    blaster_x: bool,
    blaster_k: bool,
    blaster_lshift: bool,
    blaster_rshift: bool,
    blaster_rctrl: bool,
    blaster_pressed: bool,

    // One-shot UI / system triggers
    start_1p: bool,
    start_2p: bool,
    menu_up: bool,
    menu_down: bool,
    menu_left: bool,
    menu_right: bool,
    menu_confirm: bool,
    menu_back: bool,
    open_options: bool,
    pause: bool,
    toggle_mute: bool,
    toggle_scanlines: bool,
    toggle_fullscreen: bool,
    alt_held: bool,
}

impl InputState {
    pub fn new() -> Self {
        Self {
            gamepad: GamepadReader::new(),
            left_a: false,
            left_arrow: false,
            right_d: false,
            right_arrow: false,
            up_w: false,
            up_arrow: false,
            down_s: false,
            down_arrow: false,
            zapper_space: false,
            zapper_z: false,
            zapper_j: false,
            zapper_lctrl: false,
            zapper_pressed: false,
            blaster_x: false,
            blaster_k: false,
            blaster_lshift: false,
            blaster_rshift: false,
            blaster_rctrl: false,
            blaster_pressed: false,
            start_1p: false,
            start_2p: false,
            menu_up: false,
            menu_down: false,
            menu_left: false,
            menu_right: false,
            menu_confirm: false,
            menu_back: false,
            open_options: false,
            pause: false,
            toggle_mute: false,
            toggle_scanlines: false,
            toggle_fullscreen: false,
            alt_held: false,
        }
    }

    pub fn handle_key(&mut self, key: PhysicalKey, state: ElementState, repeat: bool) {
        let PhysicalKey::Code(code) = key else {
            return;
        };
        let down = state == ElementState::Pressed;
        let fresh = down && !repeat;

        if matches!(code, KeyCode::AltLeft | KeyCode::AltRight) {
            self.alt_held = down;
        }

        if fresh && (code == KeyCode::F11 || (code == KeyCode::Enter && self.alt_held)) {
            self.toggle_fullscreen = true;
            return;
        }

        match code {
            // 8-way flight + menu nav
            KeyCode::KeyA => {
                self.left_a = down;
                if fresh { self.menu_left = true; }
            }
            KeyCode::ArrowLeft => {
                self.left_arrow = down;
                if fresh { self.menu_left = true; }
            }
            KeyCode::KeyD => {
                self.right_d = down;
                if fresh { self.menu_right = true; }
            }
            KeyCode::ArrowRight => {
                self.right_arrow = down;
                if fresh { self.menu_right = true; }
            }
            KeyCode::KeyW => {
                self.up_w = down;
                if fresh { self.menu_up = true; }
            }
            KeyCode::ArrowUp => {
                self.up_arrow = down;
                if fresh { self.menu_up = true; }
            }
            KeyCode::KeyS => {
                self.down_s = down;
                if fresh { self.menu_down = true; }
            }
            KeyCode::ArrowDown => {
                self.down_arrow = down;
                if fresh { self.menu_down = true; }
            }

            // Zapper (air cannon)
            KeyCode::Space => {
                self.zapper_space = down;
                if fresh {
                    self.zapper_pressed = true;
                    self.menu_confirm = true;
                }
            }
            KeyCode::KeyZ => {
                self.zapper_z = down;
                if fresh { self.zapper_pressed = true; }
            }
            KeyCode::KeyJ => {
                self.zapper_j = down;
                if fresh { self.zapper_pressed = true; }
            }
            KeyCode::ControlLeft => {
                self.zapper_lctrl = down;
                if fresh { self.zapper_pressed = true; }
            }

            // Blaster (ground bomb)
            KeyCode::KeyX => {
                self.blaster_x = down;
                if fresh { self.blaster_pressed = true; }
            }
            KeyCode::KeyK => {
                self.blaster_k = down;
                if fresh { self.blaster_pressed = true; }
            }
            KeyCode::ShiftLeft => {
                self.blaster_lshift = down;
                if fresh { self.blaster_pressed = true; }
            }
            KeyCode::ShiftRight => {
                self.blaster_rshift = down;
                if fresh { self.blaster_pressed = true; }
            }
            KeyCode::ControlRight => {
                self.blaster_rctrl = down;
                if fresh { self.blaster_pressed = true; }
            }

            // System & Menus
            KeyCode::Digit1 => if fresh { self.start_1p = true; },
            KeyCode::Digit2 => if fresh { self.start_2p = true; },
            KeyCode::Enter => if fresh { self.menu_confirm = true; },
            KeyCode::Escape => if fresh { self.menu_back = true; },
            KeyCode::KeyO | KeyCode::Tab => if fresh { self.open_options = true; },
            KeyCode::KeyP => if fresh { self.pause = true; },
            KeyCode::KeyM => if fresh { self.toggle_mute = true; },
            KeyCode::KeyG | KeyCode::F2 => if fresh { self.toggle_scanlines = true; },
            _ => {}
        }
    }

    pub fn poll_frame(&mut self) -> FrameInput {
        let gp = self.gamepad.poll();

        let out = FrameInput {
            left: self.left_a || self.left_arrow || gp.left,
            right: self.right_d || self.right_arrow || gp.right,
            up: self.up_w || self.up_arrow || gp.up,
            down: self.down_s || self.down_arrow || gp.down,
            zapper_held: self.zapper_space
                || self.zapper_z
                || self.zapper_j
                || self.zapper_lctrl
                || gp.zapper_held,
            zapper_pressed: self.zapper_pressed || gp.zapper_pressed,
            blaster_held: self.blaster_x
                || self.blaster_k
                || self.blaster_lshift
                || self.blaster_rshift
                || self.blaster_rctrl
                || gp.blaster_held,
            blaster_pressed: self.blaster_pressed || gp.blaster_pressed,
            start_1p: self.start_1p || gp.start_pressed,
            start_2p: self.start_2p,
            menu_up: self.menu_up || gp.menu_up,
            menu_down: self.menu_down || gp.menu_down,
            menu_left: self.menu_left || gp.menu_left,
            menu_right: self.menu_right || gp.menu_right,
            menu_confirm: self.menu_confirm || gp.menu_confirm,
            menu_back: self.menu_back || gp.menu_back,
            open_options: self.open_options || gp.select_pressed,
            pause: self.pause || gp.start_pressed,
            toggle_mute: self.toggle_mute,
            toggle_scanlines: self.toggle_scanlines,
            toggle_fullscreen: self.toggle_fullscreen,
            gamepad_connected: gp.connected,
        };

        self.zapper_pressed = false;
        self.blaster_pressed = false;
        self.start_1p = false;
        self.start_2p = false;
        self.menu_up = false;
        self.menu_down = false;
        self.menu_left = false;
        self.menu_right = false;
        self.menu_confirm = false;
        self.menu_back = false;
        self.open_options = false;
        self.pause = false;
        self.toggle_mute = false;
        self.toggle_scanlines = false;
        self.toggle_fullscreen = false;

        out
    }
}
