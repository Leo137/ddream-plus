#!/usr/bin/env python3
"""Generate original HUD graphics and assist ticks for DDReam Plus.

These files replace the copied DDream Studio assets. Keep the sheet sizes and
grids the renderer already expects.
"""

from __future__ import annotations

import math
import wave
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
GRAPHICS = ROOT / "graphics" / "common"
SOUNDS = ROOT / "sounds"


def font(size: int) -> ImageFont.ImageFont:
    for candidate in (
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    ):
        path = Path(candidate)
        if path.is_file():
            return ImageFont.truetype(str(path), size)
    return ImageFont.load_default()


def draw_centered(draw: ImageDraw.ImageDraw, box: tuple[int, int, int, int], text: str, fill, size: int) -> None:
    face = font(size)
    left, top, right, bottom = box
    if hasattr(draw, "textbbox"):
        bbox = draw.textbbox((0, 0), text, font=face)
        width = bbox[2] - bbox[0]
        height = bbox[3] - bbox[1]
        x = left + (right - left - width) / 2 - bbox[0]
        y = top + (bottom - top - height) / 2 - bbox[1]
    else:
        width, height = draw.textsize(text, font=face)
        x = left + (right - left - width) / 2
        y = top + (bottom - top - height) / 2
    draw.text((x, y), text, font=face, fill=fill)


def write_judgement() -> None:
    image = Image.new("RGBA", (168, 168), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    rows = (
        ("MARVELOUS", (255, 236, 120, 255)),
        ("PERFECT", (255, 214, 64, 255)),
        ("GREAT", (96, 220, 120, 255)),
        ("GOOD", (80, 180, 255, 255)),
        ("BOO", (220, 120, 255, 255)),
        ("MISS", (255, 84, 84, 255)),
    )
    row_h = 28
    for index, (label, color) in enumerate(rows):
        top = index * row_h
        draw.rectangle((4, top + 3, 163, top + 25), fill=(16, 18, 28, 220))
        draw_centered(draw, (4, top + 3, 163, top + 25), label, color, 13)
    image.save(GRAPHICS / "judgement.png")


def write_combo_numbers() -> None:
    image = Image.new("RGBA", (440, 66), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    cell = 44
    for digit in range(10):
        left = digit * cell
        draw.rectangle((left + 3, 4, left + cell - 4, 61), fill=(28, 22, 48, 230))
        draw_centered(draw, (left, 0, left + cell, 66), str(digit), (255, 120, 220, 255), 36)
    image.save(GRAPHICS / "combonumbers.png")


def write_combo_label() -> None:
    image = Image.new("RGBA", (96, 32), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    draw_centered(draw, (0, 0, 96, 32), "COMBO", (230, 230, 240, 255), 16)
    image.save(GRAPHICS / "combolabel.png")


def write_animlift() -> None:
    image = Image.new("RGBA", (256, 64), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    for frame in range(4):
        left = frame * 64
        inset = 10 + frame * 2
        shade = 210 - frame * 30
        draw.rectangle(
            (left + inset, 8, left + 64 - inset, 56),
            outline=(shade, shade, 255, 255),
            width=3,
        )
        draw.polygon(
            [
                (left + 32, 16 + frame),
                (left + 46 - frame, 40),
                (left + 18 + frame, 40),
            ],
            fill=(180, 190, 255, 220 - frame * 30),
        )
    image.save(GRAPHICS / "animlift.png")


def write_animmine() -> None:
    image = Image.new("RGBA", (256, 128), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    for index in range(8):
        col = index % 4
        row = index // 4
        cx = col * 64 + 32
        cy = row * 64 + 32
        radius = 16 + (index % 4)
        draw.ellipse((cx - radius, cy - radius, cx + radius, cy + radius), fill=(40, 40, 48, 255))
        draw.ellipse((cx - 6, cy - 6, cx + 6, cy + 6), fill=(255, 72, 72, 255))
        for spoke in range(6):
            angle = math.radians(spoke * 60 + index * 12)
            x = cx + math.cos(angle) * (radius + 6)
            y = cy + math.sin(angle) * (radius + 6)
            draw.line((cx, cy, x, y), fill=(220, 220, 230, 255), width=2)
    image.save(GRAPHICS / "animmine.png")


def write_roll_parts() -> None:
    body = Image.new("RGBA", (64, 256), (0, 0, 0, 0))
    draw = ImageDraw.Draw(body)
    draw.rectangle((18, 0, 45, 255), fill=(120, 96, 220, 230))
    for y in range(0, 256, 16):
        draw.polygon([(18, y), (45, y + 8), (18, y + 16)], fill=(186, 168, 255, 230))
    body.save(GRAPHICS / "rollbody.png")

    head = Image.new("RGBA", (64, 32), (0, 0, 0, 0))
    draw = ImageDraw.Draw(head)
    draw.polygon([(8, 28), (32, 4), (56, 28)], fill=(186, 168, 255, 240))
    head.save(GRAPHICS / "rollhead.png")

    tail = Image.new("RGBA", (64, 32), (0, 0, 0, 0))
    draw = ImageDraw.Draw(tail)
    draw.polygon([(8, 4), (32, 28), (56, 4)], fill=(120, 96, 220, 240))
    tail.save(GRAPHICS / "rolltail.png")


def write_wav(path: Path, frequency: float, duration: float, volume: float) -> None:
    rate = 44100
    frames = int(rate * duration)
    with wave.open(str(path), "wb") as handle:
        handle.setnchannels(2)
        handle.setsampwidth(2)
        handle.setframerate(rate)
        samples = bytearray()
        for index in range(frames):
            t = index / rate
            envelope = math.exp(-t * 28.0)
            value = int(volume * envelope * math.sin(2.0 * math.pi * frequency * t) * 32767)
            packed = int(value).to_bytes(2, "little", signed=True)
            samples.extend(packed)
            samples.extend(packed)
        handle.writeframes(samples)


def main() -> None:
    GRAPHICS.mkdir(parents=True, exist_ok=True)
    SOUNDS.mkdir(parents=True, exist_ok=True)
    write_judgement()
    write_combo_numbers()
    write_combo_label()
    write_animlift()
    write_animmine()
    write_roll_parts()
    write_wav(SOUNDS / "beattick.wav", 880.0, 0.08, 0.35)
    write_wav(SOUNDS / "notetick.wav", 1320.0, 0.12, 0.40)


if __name__ == "__main__":
    main()
