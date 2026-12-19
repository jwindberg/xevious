//! Embedded authentic Namco Xevious (1982) graphics, palette, CLUTs, 16-area map ROMs,
//! and title screen tilemap extracted from `reference/xevious/`.

#![allow(dead_code)]

pub const PALETTE_RAW: &[u8] = include_bytes!("../assets/palette.bin");
pub const BG_CLUT_RAW: &[u8] = include_bytes!("../assets/bg_clut.bin");
pub const SPR_CLUT_RAW: &[u8] = include_bytes!("../assets/spr_clut.bin");
pub const FG_TILES_RAW: &[u8] = include_bytes!("../assets/fg_tiles.bin");
pub const BG_TILES_RAW: &[u8] = include_bytes!("../assets/bg_tiles.bin");
pub const SPRITES_RAW: &[u8] = include_bytes!("../assets/sprites.bin");

pub const ROM2A: &[u8] = include_bytes!("../assets/rom2a.bin");
pub const ROM2B: &[u8] = include_bytes!("../assets/rom2b.bin");
pub const ROM2C: &[u8] = include_bytes!("../assets/rom2c.bin");
pub const BG_DATA_TITLE: &[u8] = include_bytes!("../assets/bg_data_title.bin");

/// Authentic `area_offset_in_map_tbl` from `reference/xevious/src/xevious_sub.68k` ($07BD).
/// Each of the 16 Areas starts at this horizontal column offset in the world map ROM!
pub const AREA_MAP_OFFSETS: [u8; 16] = [
    0x24, 0x00, 0x54, 0x0E, 0x40, 0x1A, 0x64, 0x04,
    0x2A, 0x5C, 0x0E, 0x04, 0x38, 0x54, 0x1A, 0x00,
];

/// Look up RGB888 color (`0x00RRGGBB`) from the 128-entry Namco Xevious palette.
#[inline]
pub fn palette_rgb(idx: u8) -> u32 {
    let i = ((idx & 0x7F) as usize) * 3;
    let r = PALETTE_RAW[i] as u32;
    let g = PALETTE_RAW[i + 1] as u32;
    let b = PALETTE_RAW[i + 2] as u32;
    (r << 16) | (g << 8) | b
}

/// Decoded background tile attributes for one 8×8 tile on the scrolling terrain map.
#[derive(Clone, Copy, Debug)]
pub struct BgTileCell {
    pub tile_idx: u16,
    pub clut_idx: u8,
    pub flip_x: bool,
    pub flip_y: bool,
}

/// Decode Namco `(attr, tile)` pair into `(tile_idx, clut_idx, flip_x, flip_y)`.
#[inline]
pub fn decode_bg_attr_tile(attr: u8, tile: u8) -> BgTileCell {
    let mut tile_idx = tile as u16;
    if (attr & 1) != 0 {
        tile_idx += 0x100;
    }
    let mut clut_idx = ((attr & 0x3F) >> 2) | ((attr & 0x03) << 5);
    if (tile_idx & 0x80) != 0 {
        clut_idx |= 0x10;
    }
    BgTileCell {
        tile_idx,
        clut_idx: clut_idx & 0x7F,
        flip_x: (attr & 0x80) != 0,
        flip_y: (attr & 0x40) != 0,
    }
}

/// Exact Rust port of `xevious_bb_r` from `reference/xevious/src/xevious_sub.68k`.
/// Decodes any `(map_row, map_col)` cell from `rom2a`, `rom2b`, `rom2c` into a `BgTileCell`.
#[inline]
pub fn decode_map_cell(map_row: u8, map_col: u8) -> BgTileCell {
    let adr_2b = (((map_col & 0x7E) as usize) << 6) | ((map_row >> 1) as usize);
    let b2a = ROM2A[adr_2b >> 1];
    let hi = if (adr_2b & 1) != 0 {
        ((b2a & 0xF0) as u16) << 4
    } else {
        ((b2a & 0x0F) as u16) << 8
    };
    let dat1 = hi | (ROM2B[adr_2b] as u16);

    let mut adr_2c = (((dat1 & 0x1FF) as usize) << 2)
        | (((map_col & 1) as usize) << 1)
        | ((map_row & 1) as usize);
    if (dat1 & 0x400) != 0 {
        adr_2c ^= 1;
    }
    if (dat1 & 0x200) != 0 {
        adr_2c ^= 2;
    }

    let tile = ROM2C[adr_2c | 0x800];
    let dat2 = ROM2C[adr_2c];
    let mut attr = ((dat2 & 0x40) << 1) | ((dat2 & 0x80) >> 1) | (dat2 & 0x3F);
    if (dat1 & 0x400) != 0 {
        attr ^= 0x40;
    }
    if (dat1 & 0x200) != 0 {
        attr ^= 0x80;
    }
    decode_bg_attr_tile(attr, tile)
}

/// Map an ASCII character to the authentic Namco Xevious foreground font tile index.
#[inline]
pub fn fg_char_tile(ch: char) -> u16 {
    match ch {
        '0'..='9' => (ch as u16) - ('0' as u16),
        'A'..='Z' => 0x0A + (ch as u16) - ('A' as u16),
        'a'..='z' => 0x0A + (ch as u16) - ('a' as u16),
        ' ' => 0x24,
        '@' => 0x28, // copyright symbol
        '.' => 0x2A,
        '-' => 0x2E,
        '!' => 0x27,
        '/' => 0x29,
        _ => 0x24,
    }
}
