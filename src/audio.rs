//! Authentic Namco Xevious (1982) PCM audio engine over `cpal`.
//!
//! Plays all 17 authentic arcade sound effects and the looping main theme extracted
//! from `reference/xevious/assets/sounds/*.wav` (22,050 Hz mono 16-bit PCM).

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

const SRC_RATE: f64 = 22050.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sfx {
    MainTheme,
    HighestScore,
    HighScore,
    ExtraSolvalou,
    FlyingEnemyHit,
    GaruZakato,
    AndorGenesis,
    Sheonite,
    Teleport,
    BacuraHit,
    Shot,
    Bomb,
    BonusFlag,
    Solvalou,
    Coin,
    GroundExplosion,
    SolvalouExplosion,
}

static PCM_MAIN_THEME: &[u8] = include_bytes!("../assets/sfx_main_theme.pcm");
static PCM_HIGHEST_SCORE: &[u8] = include_bytes!("../assets/sfx_highest_score.pcm");
static PCM_HIGH_SCORE: &[u8] = include_bytes!("../assets/sfx_high_score.pcm");
static PCM_EXTRA_SOLVALOU: &[u8] = include_bytes!("../assets/sfx_extra_solvalou.pcm");
static PCM_FLYING_HIT: &[u8] = include_bytes!("../assets/sfx_flying_enemy_hit.pcm");
static PCM_GARU_ZAKATO: &[u8] = include_bytes!("../assets/sfx_garu_zakato.pcm");
static PCM_ANDOR_GENESIS: &[u8] = include_bytes!("../assets/sfx_andor_genesis.pcm");
static PCM_SHEONITE: &[u8] = include_bytes!("../assets/sfx_sheonite.pcm");
static PCM_TELEPORT: &[u8] = include_bytes!("../assets/sfx_teleport.pcm");
static PCM_BACURA_HIT: &[u8] = include_bytes!("../assets/sfx_bacura_hit.pcm");
static PCM_SHOT: &[u8] = include_bytes!("../assets/sfx_shot.pcm");
static PCM_BOMB: &[u8] = include_bytes!("../assets/sfx_bomb.pcm");
static PCM_BONUS_FLAG: &[u8] = include_bytes!("../assets/sfx_bonus_flag.pcm");
static PCM_SOLVALOU: &[u8] = include_bytes!("../assets/sfx_solvalou.pcm");
static PCM_COIN: &[u8] = include_bytes!("../assets/sfx_coin.pcm");
static PCM_GROUND_EXPLOSION: &[u8] = include_bytes!("../assets/sfx_ground_explosion.pcm");
static PCM_SOLVALOU_EXPLOSION: &[u8] = include_bytes!("../assets/sfx_solvalou_explosion.pcm");

fn sfx_bytes(sfx: Sfx) -> &'static [u8] {
    match sfx {
        Sfx::MainTheme => PCM_MAIN_THEME,
        Sfx::HighestScore => PCM_HIGHEST_SCORE,
        Sfx::HighScore => PCM_HIGH_SCORE,
        Sfx::ExtraSolvalou => PCM_EXTRA_SOLVALOU,
        Sfx::FlyingEnemyHit => PCM_FLYING_HIT,
        Sfx::GaruZakato => PCM_GARU_ZAKATO,
        Sfx::AndorGenesis => PCM_ANDOR_GENESIS,
        Sfx::Sheonite => PCM_SHEONITE,
        Sfx::Teleport => PCM_TELEPORT,
        Sfx::BacuraHit => PCM_BACURA_HIT,
        Sfx::Shot => PCM_SHOT,
        Sfx::Bomb => PCM_BOMB,
        Sfx::BonusFlag => PCM_BONUS_FLAG,
        Sfx::Solvalou => PCM_SOLVALOU,
        Sfx::Coin => PCM_COIN,
        Sfx::GroundExplosion => PCM_GROUND_EXPLOSION,
        Sfx::SolvalouExplosion => PCM_SOLVALOU_EXPLOSION,
    }
}

struct Voice {
    sfx: Sfx,
    data: &'static [u8],
    pos: f64,
    gain: f32,
    looping: bool,
}

impl Voice {
    fn sample_count(&self) -> usize {
        self.data.len() / 2
    }

    fn read_sample(&self, idx: usize) -> f32 {
        let off = idx * 2;
        if off + 1 >= self.data.len() {
            return 0.0;
        }
        let s = i16::from_le_bytes([self.data[off], self.data[off + 1]]);
        (s as f32) / 32768.0
    }
}

struct MixerState {
    voices: Vec<Voice>,
    volume: f32,
    muted: bool,
    step: f64,
}

impl MixerState {
    fn new(out_rate: f64) -> Self {
        Self {
            voices: Vec::with_capacity(16),
            volume: 0.75,
            muted: false,
            step: SRC_RATE / out_rate.max(8000.0),
        }
    }

    fn next_sample(&mut self) -> f32 {
        if self.muted || self.voices.is_empty() {
            // Still advance voices when muted? No, just output silence and advance so SFX finish
            for v in &mut self.voices {
                v.pos += self.step;
                let n = v.sample_count() as f64;
                if v.looping && n > 1.0 && v.pos >= n {
                    v.pos -= n;
                }
            }
            self.voices.retain(|v| v.looping || (v.pos as usize) < v.sample_count());
            return 0.0;
        }

        let mut mix = 0.0f32;
        for v in &mut self.voices {
            let n = v.sample_count();
            if n == 0 {
                continue;
            }
            let idx = v.pos as usize;
            if idx >= n {
                continue;
            }
            let frac = (v.pos - idx as f64) as f32;
            let s0 = v.read_sample(idx);
            let s1 = if idx + 1 < n {
                v.read_sample(idx + 1)
            } else if v.looping {
                v.read_sample(0)
            } else {
                0.0
            };
            mix += (s0 + (s1 - s0) * frac) * v.gain;

            v.pos += self.step;
            if v.looping && v.pos >= n as f64 {
                v.pos -= n as f64;
            }
        }
        self.voices
            .retain(|v| v.looping || (v.pos as usize) < v.sample_count());

        (mix * self.volume).clamp(-0.95, 0.95)
    }
}

pub struct AudioEngine {
    state: Arc<Mutex<MixerState>>,
    _stream: Option<cpal::Stream>,
}

impl AudioEngine {
    pub fn new() -> Self {
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            return Self {
                state: Arc::new(Mutex::new(MixerState::new(44100.0))),
                _stream: None,
            };
        };
        let Ok(config) = device.default_output_config() else {
            return Self {
                state: Arc::new(Mutex::new(MixerState::new(44100.0))),
                _stream: None,
            };
        };

        let sample_rate = config.sample_rate().0 as f64;
        let channels = config.channels() as usize;
        let state = Arc::new(Mutex::new(MixerState::new(sample_rate)));
        let cb_state = state.clone();

        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => device
                .build_output_stream(
                    &config.into(),
                    move |out: &mut [f32], _| {
                        let Ok(mut st) = cb_state.lock() else {
                            out.fill(0.0);
                            return;
                        };
                        for frame in out.chunks_mut(channels) {
                            let s = st.next_sample();
                            for ch in frame {
                                *ch = s;
                            }
                        }
                    },
                    |_err| {},
                    None,
                )
                .ok(),
            cpal::SampleFormat::I16 => device
                .build_output_stream(
                    &config.into(),
                    move |out: &mut [i16], _| {
                        let Ok(mut st) = cb_state.lock() else {
                            out.fill(0);
                            return;
                        };
                        for frame in out.chunks_mut(channels) {
                            let s = (st.next_sample() * 32767.0) as i16;
                            for ch in frame {
                                *ch = s;
                            }
                        }
                    },
                    |_err| {},
                    None,
                )
                .ok(),
            cpal::SampleFormat::U16 => device
                .build_output_stream(
                    &config.into(),
                    move |out: &mut [u16], _| {
                        let Ok(mut st) = cb_state.lock() else {
                            out.fill(32768);
                            return;
                        };
                        for frame in out.chunks_mut(channels) {
                            let s = ((st.next_sample() * 0.5 + 0.5) * 65535.0) as u16;
                            for ch in frame {
                                *ch = s;
                            }
                        }
                    },
                    |_err| {},
                    None,
                )
                .ok(),
            _ => None,
        };

        if let Some(s) = &stream {
            let _ = s.play();
        }

        Self {
            state,
            _stream: stream,
        }
    }

    pub fn set_volume(&self, volume: f32) {
        if let Ok(mut st) = self.state.lock() {
            st.volume = volume.clamp(0.0, 1.0);
        }
    }

    pub fn set_muted(&self, muted: bool) {
        if let Ok(mut st) = self.state.lock() {
            st.muted = muted;
        }
    }

    /// Play a one-shot arcade sound effect.
    pub fn play(&self, sfx: Sfx) {
        let gain = match sfx {
            Sfx::MainTheme => 0.42,
            Sfx::AndorGenesis => 0.45,
            Sfx::Shot => 0.50,
            Sfx::Bomb => 0.55,
            _ => 0.65,
        };
        if let Ok(mut st) = self.state.lock() {
            // Avoid stacking identical rapid SFX (e.g. shot/bomb)
            if matches!(sfx, Sfx::Shot | Sfx::Bomb | Sfx::BacuraHit | Sfx::FlyingEnemyHit) {
                st.voices.retain(|v| v.sfx != sfx);
            }
            if st.voices.len() >= 14 {
                if let Some(idx) = st.voices.iter().position(|v| !v.looping) {
                    st.voices.remove(idx);
                }
            }
            st.voices.push(Voice {
                sfx,
                data: sfx_bytes(sfx),
                pos: 0.0,
                gain,
                looping: false,
            });
        }
    }

    /// Start a looping sound (e.g. `MainTheme`, `AndorGenesis`) if not already playing.
    pub fn start_loop(&self, sfx: Sfx) {
        let gain = match sfx {
            Sfx::MainTheme => 0.40,
            Sfx::AndorGenesis => 0.48,
            _ => 0.50,
        };
        if let Ok(mut st) = self.state.lock() {
            if st.voices.iter().any(|v| v.sfx == sfx && v.looping) {
                return;
            }
            st.voices.push(Voice {
                sfx,
                data: sfx_bytes(sfx),
                pos: 0.0,
                gain,
                looping: true,
            });
        }
    }

    /// Stop all voices playing a specific `Sfx`.
    pub fn stop(&self, sfx: Sfx) {
        if let Ok(mut st) = self.state.lock() {
            st.voices.retain(|v| v.sfx != sfx);
        }
    }

    /// Stop all currently playing sounds and music.
    pub fn stop_all(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.voices.clear();
        }
    }
}
