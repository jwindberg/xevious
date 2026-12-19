//! Namco 1982 Xevious vertical arcade raster renderer (`224 × 288`, 28×36 tiles).
//!
//! Renders:
//! - Authentic 16-area scrolling terrain decoded directly from Namco `rom2a`/`rom2b`/`rom2c`
//! - Authentic XEVIOUS title logo from `bg_data_title`
//! - All 320 authentic 16×16 sprites (and 32×32 2×2 composites) via Namco 128-CLUT tables
//! - Authentic Namco 8×8 foreground font & HUD layer

#![allow(dead_code)]

use std::fs::File;
use std::io::Write;

use crate::assets::{
    AREA_MAP_OFFSETS, BG_CLUT_RAW, BG_DATA_TITLE, BG_TILES_RAW, BgTileCell, FG_TILES_RAW,
    SPR_CLUT_RAW, SPRITES_RAW, decode_bg_attr_tile, decode_map_cell, fg_char_tile, palette_rgb,
};

pub const SCREEN_W: usize = 224;
pub const SCREEN_H: usize = 288;

// Classic Namco Xevious HUD colors
pub const RGB_WHITE: u32 = 0x00F1_F1F1;
pub const RGB_RED: u32 = 0x00FF_0000;
pub const RGB_YELLOW: u32 = 0x00FF_FF00;
pub const RGB_CYAN: u32 = 0x0000_FFFF;
pub const RGB_BLUE: u32 = 0x002D_8FFF;
pub const RGB_GREEN: u32 = 0x0000_D200;
pub const RGB_ORANGE: u32 = 0x00FF_AE00;
pub const RGB_GREY: u32 = 0x00AE_AEAE;
pub const RGB_BLACK: u32 = 0x0000_0000;

pub struct Framebuffer {
    /// RGB pixels (`0x00RRGGBB`) ready for `softbuffer` blitting.
    pub pixels: Vec<u32>,
    /// Optional subtle CRT scanline darkening on presentation.
    pub scanlines: bool,
}

impl Framebuffer {
    pub fn new() -> Self {
        Self {
            pixels: vec![0; SCREEN_W * SCREEN_H],
            scanlines: true,
        }
    }

    pub fn clear_rgb(&mut self, rgb: u32) {
        self.pixels.fill(rgb);
    }

    #[inline]
    pub fn set_pixel_rgb(&mut self, x: i32, y: i32, rgb: u32) {
        if x >= 0 && (x as usize) < SCREEN_W && y >= 0 && (y as usize) < SCREEN_H {
            self.pixels[(y as usize) * SCREEN_W + (x as usize)] = rgb;
        }
    }

    pub fn fill_rect_rgb(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = (x + w).min(SCREEN_W as i32).max(0) as usize;
        let y1 = (y + h).min(SCREEN_H as i32).max(0) as usize;
        for py in y0..y1 {
            let row = py * SCREEN_W;
            for px in x0..x1 {
                self.pixels[row + px] = rgb;
            }
        }
    }

    /// Dim a rectangular region by 50% (for crisp readable overlays/menus).
    pub fn dim_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = (x + w).min(SCREEN_W as i32).max(0) as usize;
        let y1 = (y + h).min(SCREEN_H as i32).max(0) as usize;
        for py in y0..y1 {
            let row = py * SCREEN_W;
            for px in x0..x1 {
                let c = self.pixels[row + px];
                self.pixels[row + px] = (c >> 2) & 0x003F_3F3F;
            }
        }
    }

    pub fn draw_rect_outline_rgb(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        self.fill_rect_rgb(x, y, w, 1, rgb);
        self.fill_rect_rgb(x, y + h - 1, w, 1, rgb);
        self.fill_rect_rgb(x, y, 1, h, rgb);
        self.fill_rect_rgb(x + w - 1, y, 1, h, rgb);
    }

    /// Draw one 8×8 background tile at `(x, y)` using its decoded CLUT and flip flags.
    pub fn draw_bg_tile(&mut self, cell: BgTileCell, x: i32, y: i32) {
        let tile_base = ((cell.tile_idx as usize) & 0x1FF) * 16;
        let clut_base = ((cell.clut_idx as usize) & 0x7F) * 4;
        let colors = [
            palette_rgb(BG_CLUT_RAW[clut_base]),
            palette_rgb(BG_CLUT_RAW[clut_base + 1]),
            palette_rgb(BG_CLUT_RAW[clut_base + 2]),
            palette_rgb(BG_CLUT_RAW[clut_base + 3]),
        ];

        for sy in 0..8usize {
            let dy = y + sy as i32;
            if dy < 0 || dy >= SCREEN_H as i32 {
                continue;
            }
            let src_y = if cell.flip_y { 7 - sy } else { sy };
            let b0 = BG_TILES_RAW[tile_base + src_y * 2];
            let b1 = BG_TILES_RAW[tile_base + src_y * 2 + 1];
            let dst_row = (dy as usize) * SCREEN_W;

            for sx in 0..8usize {
                let dx = x + sx as i32;
                if dx < 0 || dx >= SCREEN_W as i32 {
                    continue;
                }
                let src_x = if cell.flip_x { 7 - sx } else { sx };
                let shift = 6 - (src_x & 3) * 2;
                let byte = if src_x < 4 { b0 } else { b1 };
                let cidx = ((byte >> shift) & 3) as usize;
                self.pixels[dst_row + dx as usize] = colors[cidx];
            }
        }
    }

    /// Render the authentic 16-area scrolling Namco Xevious terrain map!
    ///
    /// `area_idx` is 0..15 (Areas 1..16).
    /// `scroll_px` advances continuously upward (increasing as Solvalou flies north)
    /// at the authentic arcade rate of **0.5 px/frame (30 px/sec)**.
    pub fn draw_scrolling_map(&mut self, area_idx: usize, scroll_px: f32) {
        let map_col_base = AREA_MAP_OFFSETS[area_idx % 16];
        let total_px = scroll_px.floor() as i32;
        let fine_y = total_px.rem_euclid(8);
        let top_tile_row = total_px.div_euclid(8);

        // Draw 37 rows (36 visible + 1 partial scrolling in at top/bottom) × 28 columns
        for scr_row in -1..=36i32 {
            // As scroll_px increases, terrain moves DOWN the screen (flying north = decreasing map_row)
            let map_row = (240i32 - top_tile_row + scr_row).rem_euclid(256) as u8;
            let py = scr_row * 8 + fine_y;
            for scr_col in 0..28i32 {
                // Columns go left-to-right across the 28-tile vertical CRT
                let map_col = map_col_base.wrapping_add((27 - scr_col) as u8);
                let cell = decode_map_cell(map_row, map_col);
                self.draw_bg_tile(cell, scr_col * 8, py);
            }
        }
    }

    /// Render the authentic Namco XEVIOUS title screen logo from `bg_data_title`!
    /// The logo occupies `col_idx` 13..=20 (8 tile rows = 64 px tall).
    pub fn draw_title_banner(&mut self, y_offset: i32) {
        if BG_DATA_TITLE.len() < 0x1000 {
            return;
        }
        let color_data = &BG_DATA_TITLE[0..0x800];
        let tile_data = &BG_DATA_TITLE[0x800..0x1000];

        for row_idx in 0..32usize {
            let scr_x = (29i32 - row_idx as i32) * 8;
            if scr_x < -8 || scr_x >= SCREEN_W as i32 {
                continue;
            }
            for col_idx in 13..=20usize {
                let off = row_idx * 64 + col_idx;
                let attr = color_data[off];
                let tile = tile_data[off];
                let cell = decode_bg_attr_tile(attr, tile);
                if cell.tile_idx == 256 {
                    continue;
                }
                let scr_y = y_offset + ((col_idx as i32 - 13) * 8);
                if scr_y >= -8 && scr_y < SCREEN_H as i32 {
                    self.draw_bg_tile_transparent_black(cell, scr_x, scr_y);
                }
            }
        }
    }

    fn draw_bg_tile_transparent_black(&mut self, cell: BgTileCell, x: i32, y: i32) {
        let tile_base = ((cell.tile_idx as usize) & 0x1FF) * 16;
        let clut_base = ((cell.clut_idx as usize) & 0x7F) * 4;
        let colors = [
            palette_rgb(BG_CLUT_RAW[clut_base]),
            palette_rgb(BG_CLUT_RAW[clut_base + 1]),
            palette_rgb(BG_CLUT_RAW[clut_base + 2]),
            palette_rgb(BG_CLUT_RAW[clut_base + 3]),
        ];

        for sy in 0..8usize {
            let dy = y + sy as i32;
            if dy < 0 || dy >= SCREEN_H as i32 {
                continue;
            }
            let src_y = if cell.flip_y { 7 - sy } else { sy };
            let b0 = BG_TILES_RAW[tile_base + src_y * 2];
            let b1 = BG_TILES_RAW[tile_base + src_y * 2 + 1];
            let dst_row = (dy as usize) * SCREEN_W;

            for sx in 0..8usize {
                let dx = x + sx as i32;
                if dx < 0 || dx >= SCREEN_W as i32 {
                    continue;
                }
                let src_x = if cell.flip_x { 7 - sx } else { sx };
                let shift = 6 - (src_x & 3) * 2;
                let byte = if src_x < 4 { b0 } else { b1 };
                let cidx = ((byte >> shift) & 3) as usize;
                let rgb = colors[cidx];
                if rgb != 0 {
                    self.pixels[dst_row + dx as usize] = rgb;
                }
            }
        }
    }

    /// Draw a 16×16 authentic Namco sprite centered or top-left at `(x, y)` (top-left).
    pub fn draw_sprite(
        &mut self,
        code: usize,
        clut: usize,
        x: i32,
        y: i32,
        flip_x: bool,
        flip_y: bool,
    ) {
        if code >= 320 || clut >= 128 {
            return;
        }
        let spr_base = code * 256;
        let clut_base = clut * 8;

        for sy in 0..16usize {
            let dy = y + sy as i32;
            if dy < 0 || dy >= SCREEN_H as i32 {
                continue;
            }
            let src_y = if flip_y { 15 - sy } else { sy };
            let src_row = spr_base + src_y * 16;
            let dst_row = (dy as usize) * SCREEN_W;

            for sx in 0..16usize {
                let dx = x + sx as i32;
                if dx < 0 || dx >= SCREEN_W as i32 {
                    continue;
                }
                let src_x = if flip_x { 15 - sx } else { sx };
                let px_val = (SPRITES_RAW[src_row + src_x] & 7) as usize;
                let pal_idx = SPR_CLUT_RAW[clut_base + px_val];
                if pal_idx >= 128 {
                    continue; // 0x80 = transparent
                }
                self.pixels[dst_row + dx as usize] = palette_rgb(pal_idx);
            }
        }
    }

    /// Draw a 32×32 (2×2 tile) Namco sprite at top-left `(x, y)`.
    /// In Namco Xevious sprite ROM, 2×2 sprites are laid out as 4 consecutive 16×16 tiles:
    /// `[base+0, base+1, base+2, base+3]` = top-right, bottom-right, top-left, bottom-left (rotated)
    /// or `[TL, TR, BL, BR]`. Let's provide explicit 2×2 drawing helper.
    pub fn draw_sprite_2x2(
        &mut self,
        tl: usize,
        tr: usize,
        bl: usize,
        br: usize,
        clut: usize,
        x: i32,
        y: i32,
    ) {
        self.draw_sprite(tl, clut, x, y, false, false);
        self.draw_sprite(tr, clut, x + 16, y, false, false);
        self.draw_sprite(bl, clut, x, y + 16, false, false);
        self.draw_sprite(br, clut, x + 16, y + 16, false, false);
    }

    /// Draw a subtle dark drop-shadow beneath flying entities (authentic Xevious depth cue!).
    pub fn draw_sprite_shadow(&mut self, code: usize, x: i32, y: i32) {
        if code >= 320 {
            return;
        }
        let spr_base = code * 256;
        for sy in 0..16usize {
            let dy = y + sy as i32;
            if dy < 0 || dy >= SCREEN_H as i32 {
                continue;
            }
            let src_row = spr_base + sy * 16;
            let dst_row = (dy as usize) * SCREEN_W;
            for sx in 0..16usize {
                let dx = x + sx as i32;
                if dx < 0 || dx >= SCREEN_W as i32 {
                    continue;
                }
                if (SPRITES_RAW[src_row + sx] & 7) != 0 {
                    // Darken terrain pixel by 50% for crisp shadow
                    let bg = self.pixels[dst_row + dx as usize];
                    self.pixels[dst_row + dx as usize] = (bg >> 1) & 0x007F_7F7F;
                }
            }
        }
    }

    /// Draw one authentic Namco 8×8 foreground font/HUD tile.
    pub fn draw_fg_tile(&mut self, tile_idx: u16, x: i32, y: i32, rgb: u32) {
        let base = ((tile_idx as usize) & 0x1FF) * 8;
        for sy in 0..8usize {
            let dy = y + sy as i32;
            if dy < 0 || dy >= SCREEN_H as i32 {
                continue;
            }
            let bits = FG_TILES_RAW[base + sy];
            if bits == 0 {
                continue;
            }
            let dst_row = (dy as usize) * SCREEN_W;
            for sx in 0..8usize {
                if (bits & (0x80 >> sx)) != 0 {
                    let dx = x + sx as i32;
                    if dx >= 0 && dx < SCREEN_W as i32 {
                        self.pixels[dst_row + dx as usize] = rgb;
                    }
                }
            }
        }
    }

    /// Draw text with 1px black drop-shadow using the authentic Namco 8×8 font.
    pub fn draw_text(&mut self, text: &str, mut x: i32, y: i32, rgb: u32) {
        for ch in text.chars() {
            let tile = fg_char_tile(ch);
            if tile != 0x24 {
                self.draw_fg_tile(tile, x + 1, y + 1, RGB_BLACK);
                self.draw_fg_tile(tile, x, y, rgb);
            }
            x += 8;
        }
    }

    pub fn draw_text_centered(&mut self, text: &str, y: i32, rgb: u32) {
        let w = (text.chars().count() as i32) * 8;
        self.draw_text(text, (SCREEN_W as i32 - w) / 2, y, rgb);
    }

    /// Save current framebuffer as binary PPM (P6) for automated screenshot verification.
    pub fn save_ppm(&self, path: &str) -> std::io::Result<()> {
        let mut f = File::create(path)?;
        write!(f, "P6\n{} {}\n255\n", SCREEN_W, SCREEN_H)?;
        let mut buf = Vec::with_capacity(SCREEN_W * SCREEN_H * 3);
        for &rgb in &self.pixels {
            buf.push(((rgb >> 16) & 0xFF) as u8);
            buf.push(((rgb >> 8) & 0xFF) as u8);
            buf.push((rgb & 0xFF) as u8);
        }
        f.write_all(&buf)?;
        Ok(())
    }
}
