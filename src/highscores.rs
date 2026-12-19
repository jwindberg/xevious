//! Persistent Hall of Fame high score table for Xevious.

#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct HighScoreEntry {
    pub initials: String,
    pub score: u32,
    pub area: u32,
}

pub struct HighScores {
    pub entries: Vec<HighScoreEntry>,
}

impl HighScores {
    fn default_entries() -> Vec<HighScoreEntry> {
        // Authentic Namco Xevious default high score table (top score 40,000!)
        vec![
            HighScoreEntry { initials: "E.E".into(), score: 40_000, area: 8 },
            HighScoreEntry { initials: "T.O".into(), score: 35_000, area: 7 },
            HighScoreEntry { initials: "M.E".into(), score: 30_000, area: 6 },
            HighScoreEntry { initials: "J.K".into(), score: 25_000, area: 5 },
            HighScoreEntry { initials: "Y.O".into(), score: 20_000, area: 4 },
            HighScoreEntry { initials: "S.M".into(), score: 15_000, area: 3 },
            HighScoreEntry { initials: "N.K".into(), score: 12_000, area: 2 },
            HighScoreEntry { initials: "T.I".into(), score: 10_000, area: 1 },
        ]
    }

    fn path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        let mut p = PathBuf::from(home);
        p.push(".config");
        p.push("xevious");
        p.push("highscores.txt");
        Some(p)
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self { entries: Self::default_entries() };
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Self { entries: Self::default_entries() };
        };
        let mut entries = Vec::new();
        for line in text.lines() {
            let parts: Vec<&str> = line.split(',').collect();
            if parts.len() >= 3 {
                if let (Ok(score), Ok(area)) = (parts[1].parse::<u32>(), parts[2].parse::<u32>()) {
                    let initials: String = parts[0]
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '.')
                        .take(3)
                        .collect();
                    entries.push(HighScoreEntry {
                        initials: if initials.is_empty() { "AAA".into() } else { initials },
                        score,
                        area,
                    });
                }
            }
        }
        if entries.is_empty() {
            entries = Self::default_entries();
        }
        entries.sort_by(|a, b| b.score.cmp(&a.score));
        entries.truncate(8);
        Self { entries }
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut out = String::new();
        for e in &self.entries {
            out.push_str(&format!("{},{},{}\n", e.initials, e.score, e.area));
        }
        let _ = fs::write(path, out);
    }

    pub fn qualifies(&self, score: u32) -> bool {
        if score == 0 {
            return false;
        }
        self.entries.len() < 8 || self.entries.last().is_some_and(|e| score > e.score)
    }

    pub fn insert(&mut self, initials: String, score: u32, area: u32) {
        self.entries.push(HighScoreEntry {
            initials,
            score,
            area,
        });
        self.entries.sort_by(|a, b| b.score.cmp(&a.score));
        self.entries.truncate(8);
        self.save();
    }

    pub fn top_score(&self) -> u32 {
        self.entries.first().map_or(40_000, |e| e.score)
    }
}
