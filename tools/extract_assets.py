#!/usr/bin/env python3
"""
Extract authentic Namco Xevious (1982) graphics, 16-area map ROMs, title banner,
and arcade sound effects from reference/xevious/ into compact embedded assets/
and generate packaging/icon.png + packaging/icon.ico.
"""

import os
import re
import struct
import wave

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REF_DIR = os.path.join(ROOT, "reference", "xevious")
ASSETS_DIR = os.path.join(ROOT, "assets")
PKG_DIR = os.path.join(ROOT, "packaging")

TARGET_SAMPLE_RATE = 22050

SOUND_NAMES = [
    "main_theme",
    "highest_score",
    "high_score",
    "extra_solvalou",
    "flying_enemy_hit",
    "garu_zakato",
    "andor_genesis",
    "sheonite",
    "teleport",
    "bacura_hit",
    "shot",
    "bomb",
    "bonus_flag",
    "solvalou",
    "coin",
    "ground_explosion",
    "solvalou_explosion",
]


def parse_c_array(text: str, marker: str, expected_len: int) -> bytes:
    start = text.find(marker)
    if start < 0:
        raise RuntimeError(f"Could not find {marker} in xevious_gfx.c")
    brace = text.find("{", start)
    # Find matching closing brace before ';'
    end = text.find("};", brace)
    if end < 0:
        raise RuntimeError(f"Could not find end of {marker}")
    chunk = text[brace:end]
    # Strip // comments first so ASCII art doesn't confuse regex
    chunk = re.sub(r"//[^\n]*", "", chunk)
    vals = [int(m, 16) for m in re.findall(r"0x[0-9A-Fa-f]+", chunk)]
    if len(vals) != expected_len:
        raise RuntimeError(f"{marker}: expected {expected_len} bytes, got {len(vals)}")
    return bytes(vals)


def extract_gfx():
    gfx_path = os.path.join(REF_DIR, "assets", "amiga", "xevious_gfx.c")
    with open(gfx_path, "r", encoding="utf-8", errors="ignore") as f:
        text = f.read()

    fg_raw = parse_c_array(text, "uint8_t fg_tile[NUM_FG_TILES][64]", 512 * 64)
    bg_raw = parse_c_array(text, "uint8_t bg_tile[NUM_BG_TILES][64]", 512 * 64)
    spr_raw = parse_c_array(text, "uint8_t sprite[NUM_SPRITES][256]", 320 * 256)
    pal_raw = parse_c_array(text, "uint8_t palette[NUM_COLOURS][3]", 128 * 3)
    bg_clut = parse_c_array(text, "uint8_t bg_tile_clut[NUM_BG_TILE_CLUTS][4]", 128 * 4)
    spr_clut = parse_c_array(text, "uint8_t sprite_clut[NUM_SPRITE_CLUTS][8]", 128 * 8)

    # Pack fg_tiles as 1bpp (8 bytes per 8x8 tile, MSB = leftmost pixel)
    fg_packed = bytearray(512 * 8)
    for t in range(512):
        for y in range(8):
            b = 0
            for x in range(8):
                if fg_raw[t * 64 + y * 8 + x] & 1:
                    b |= 1 << (7 - x)
            fg_packed[t * 8 + y] = b

    # Pack bg_tiles as 2bpp (16 bytes per 8x8 tile, 4 pixels per byte, MSB first)
    bg_packed = bytearray(512 * 16)
    for t in range(512):
        for y in range(8):
            for half in range(2):
                b = 0
                for k in range(4):
                    px = bg_raw[t * 64 + y * 8 + half * 4 + k] & 3
                    b |= px << (6 - k * 2)
                bg_packed[t * 16 + y * 2 + half] = b

    with open(os.path.join(ASSETS_DIR, "palette.bin"), "wb") as f:
        f.write(pal_raw)
    with open(os.path.join(ASSETS_DIR, "bg_clut.bin"), "wb") as f:
        f.write(bg_clut)
    with open(os.path.join(ASSETS_DIR, "spr_clut.bin"), "wb") as f:
        f.write(spr_clut)
    with open(os.path.join(ASSETS_DIR, "fg_tiles.bin"), "wb") as f:
        f.write(fg_packed)
    with open(os.path.join(ASSETS_DIR, "bg_tiles.bin"), "wb") as f:
        f.write(bg_packed)
    with open(os.path.join(ASSETS_DIR, "sprites.bin"), "wb") as f:
        f.write(spr_raw)

    print("Extracted GFX: 128 colors, 512 FG tiles, 512 BG tiles, 320 sprites")
    return pal_raw, spr_clut, spr_raw


def extract_map_roms():
    map_path = os.path.join(REF_DIR, "src", "map_rom.68k")
    with open(map_path, "r", encoding="utf-8", errors="ignore") as f:
        text = f.read()

    def parse_rom(label: str, next_label: str | None, expected: int) -> bytes:
        s = text.find(label + ":")
        if s < 0:
            raise RuntimeError(f"Missing {label}")
        e = text.find(next_label + ":", s) if next_label else len(text)
        chunk = text[s:e]
        vals = [int(m, 16) for m in re.findall(r"0x[0-9A-Fa-f]+", chunk)]
        if len(vals) != expected:
            raise RuntimeError(f"{label}: expected {expected} bytes, got {len(vals)}")
        return bytes(vals)

    rom2a = parse_rom("rom2a", "rom2b", 0x1000)
    rom2b = parse_rom("rom2b", "rom2c", 0x2000)
    rom2c = parse_rom("rom2c", None, 0x1000)

    with open(os.path.join(ASSETS_DIR, "rom2a.bin"), "wb") as f:
        f.write(rom2a)
    with open(os.path.join(ASSETS_DIR, "rom2b.bin"), "wb") as f:
        f.write(rom2b)
    with open(os.path.join(ASSETS_DIR, "rom2c.bin"), "wb") as f:
        f.write(rom2c)

    title_src = os.path.join(REF_DIR, "assets", "amiga", "bg_data_title")
    with open(title_src, "rb") as f:
        title_data = f.read()
    with open(os.path.join(ASSETS_DIR, "bg_data_title.bin"), "wb") as f:
        f.write(title_data)

    print("Extracted Map ROMs (rom2a/2b/2c = 16KB) and bg_data_title (4KB)")


def resample_linear(samples: list[int], src_rate: int, dst_rate: int) -> list[int]:
    if src_rate == dst_rate:
        return samples
    n_src = len(samples)
    n_dst = max(1, int(round(n_src * dst_rate / src_rate)))
    ratio = src_rate / dst_rate
    out = []
    for i in range(n_dst):
        pos = i * ratio
        idx = int(pos)
        frac = pos - idx
        s0 = samples[idx] if idx < n_src else 0
        s1 = samples[idx + 1] if idx + 1 < n_src else s0
        val = int(round(s0 + (s1 - s0) * frac))
        out.append(max(-32768, min(32767, val)))
    return out


def extract_sounds():
    sfx_dir = os.path.join(REF_DIR, "assets", "sounds")
    total_bytes = 0
    for name in SOUND_NAMES:
        wav_path = os.path.join(sfx_dir, f"{name}.wav")
        with wave.open(wav_path, "rb") as w:
            ch = w.getnchannels()
            sw = w.getsampwidth()
            sr = w.getframerate()
            raw = w.readframes(w.getnframes())
        if sw != 2:
            raise RuntimeError(f"{wav_path}: expected 16-bit WAV, got {sw*8}-bit")
        count = len(raw) // 2
        ints = list(struct.unpack(f"<{count}h", raw))
        if ch > 1:
            ints = ints[::ch]
        resampled = resample_linear(ints, sr, TARGET_SAMPLE_RATE)
        out_bytes = struct.pack(f"<{len(resampled)}h", *resampled)
        out_path = os.path.join(ASSETS_DIR, f"sfx_{name}.pcm")
        with open(out_path, "wb") as f:
            f.write(out_bytes)
        total_bytes += len(out_bytes)
    print(f"Extracted {len(SOUND_NAMES)} arcade sounds at {TARGET_SAMPLE_RATE} Hz ({total_bytes / 1024:.1f} KB)")


def generate_icons(pal_raw: bytes, spr_clut: bytes, spr_raw: bytes):
    try:
        from PIL import Image, ImageDraw
    except ImportError:
        print("PIL not installed; skipping icon generation")
        return

    os.makedirs(PKG_DIR, exist_ok=True)
    # Render Solvalou (sprite 80, CLUT 1) centered on a crisp arcade badge
    img = Image.new("RGBA", (512, 512), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    # Rounded square arcade bezel with Xevious forest/sky gradient
    draw.rounded_rectangle([16, 16, 496, 496], radius=72, fill=(14, 24, 52, 255), outline=(90, 175, 255, 255), width=12)
    draw.rounded_rectangle([36, 36, 476, 476], radius=56, fill=(18, 58, 30, 255), outline=(45, 143, 255, 255), width=4)

    # Subtle targeting reticle behind Solvalou
    cx, cy = 256, 256
    draw.rectangle([cx - 120, cy - 160, cx + 120, cy + 160], outline=(0, 210, 210, 90), width=4)

    # Draw 16x16 Solvalou sprite at 22x scale = 352x352 centered
    scale = 22
    ox = (512 - 16 * scale) // 2
    oy = (512 - 16 * scale) // 2
    clut_base = 1 * 8
    spr_base = 80 * 256
    for sy in range(16):
        for sx in range(16):
            px_val = spr_raw[spr_base + sy * 16 + sx] & 7
            pal_idx = spr_clut[clut_base + px_val]
            if pal_idx >= 128:
                continue
            r = pal_raw[pal_idx * 3]
            g = pal_raw[pal_idx * 3 + 1]
            b = pal_raw[pal_idx * 3 + 2]
            x0 = ox + sx * scale
            y0 = oy + sy * scale
            draw.rectangle([x0, y0, x0 + scale - 1, y0 + scale - 1], fill=(r, g, b, 255))

    png_path = os.path.join(PKG_DIR, "icon.png")
    ico_path = os.path.join(PKG_DIR, "icon.ico")
    img.save(png_path)
    img.save(ico_path, format="ICO", sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    print(f"Generated {png_path} and {ico_path}")


def main():
    os.makedirs(ASSETS_DIR, exist_ok=True)
    pal_raw, spr_clut, spr_raw = extract_gfx()
    extract_map_roms()
    extract_sounds()
    generate_icons(pal_raw, spr_clut, spr_raw)
    print("Asset extraction complete.")


if __name__ == "__main__":
    main()
