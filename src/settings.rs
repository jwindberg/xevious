//! Persistent user settings & Arcade DIP-switch options for Xevious.

#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    Normal,
    Hard,
}

impl Difficulty {
    pub fn label(self) -> &'static str {
        match self {
            Difficulty::Easy => "EASY",
            Difficulty::Normal => "ARCADE",
            Difficulty::Hard => "HARD",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Difficulty::Easy => Difficulty::Normal,
            Difficulty::Normal => Difficulty::Hard,
            Difficulty::Hard => Difficulty::Easy,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Difficulty::Easy => Difficulty::Hard,
            Difficulty::Normal => Difficulty::Easy,
            Difficulty::Hard => Difficulty::Normal,
        }
    }

    pub fn ai_rank_mult(self) -> f32 {
        match self {
            Difficulty::Easy => 0.78,
            Difficulty::Normal => 1.0,
            Difficulty::Hard => 1.25,
        }
    }
}

#[derive(Clone, Debug)]
pub struct UserSettings {
    pub starting_lives: u8,
    pub bonus_first: u32,
    pub bonus_every: u32,
    pub difficulty: Difficulty,
    pub scanlines: bool,
    pub fullscreen: bool,
    pub audio_volume: f32,
    pub muted: bool,
    pub auto_fire: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            starting_lives: 3, // Authentic Namco arcade default: 3 Solvalou
            bonus_first: 20_000,
            bonus_every: 60_000,
            difficulty: Difficulty::Normal,
            scanlines: true,
            fullscreen: false,
            audio_volume: 0.75,
            muted: false,
            auto_fire: false,
        }
    }
}

impl UserSettings {
    fn config_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        let mut p = PathBuf::from(home);
        p.push(".config");
        p.push("xevious");
        p.push("settings.cfg");
        Some(p)
    }

    pub fn load() -> Self {
        let mut s = Self::default();
        let Some(path) = Self::config_path() else {
            return s;
        };
        let Ok(text) = fs::read_to_string(path) else {
            return s;
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k.trim() {
                "starting_lives" => {
                    if let Ok(n) = v.trim().parse::<u8>() {
                        s.starting_lives = n.clamp(1, 5);
                    }
                }
                "bonus_first" => {
                    if let Ok(n) = v.trim().parse::<u32>() {
                        if matches!(n, 0 | 20_000 | 30_000) {
                            s.bonus_first = n;
                        }
                    }
                }
                "bonus_every" => {
                    if let Ok(n) = v.trim().parse::<u32>() {
                        if matches!(n, 0 | 60_000 | 70_000 | 80_000) {
                            s.bonus_every = n;
                        }
                    }
                }
                "difficulty" => {
                    s.difficulty = match v.trim() {
                        "EASY" => Difficulty::Easy,
                        "HARD" => Difficulty::Hard,
                        _ => Difficulty::Normal,
                    };
                }
                "scanlines" => s.scanlines = v.trim() == "true",
                "fullscreen" => s.fullscreen = v.trim() == "true",
                "audio_volume" => {
                    if let Ok(f) = v.trim().parse::<f32>() {
                        s.audio_volume = f.clamp(0.0, 1.0);
                    }
                }
                "muted" => s.muted = v.trim() == "true",
                "auto_fire" => s.auto_fire = v.trim() == "true",
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let body = format!(
            "starting_lives={}\nbonus_first={}\nbonus_every={}\ndifficulty={}\nscanlines={}\nfullscreen={}\naudio_volume={:.2}\nmuted={}\nauto_fire={}\n",
            self.starting_lives,
            self.bonus_first,
            self.bonus_every,
            self.difficulty.label(),
            self.scanlines,
            self.fullscreen,
            self.audio_volume,
            self.muted,
            self.auto_fire,
        );
        let _ = fs::write(path, body);
    }
}
