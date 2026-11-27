"""Renders a `rex capture --format=vt` file to a PNG with Charm's freeze, without opening a window.

Usage: python scripts/vt-to-png.py CAPTURE.vt OUTPUT.png

The 16 terminal colors are replaced with the Gruvbox Dark Hard palette, the theme of the user's
terminal, so the PNG shows the colors the user sees. freeze doesn't read cursor-forward
sequences, so they are replaced with spaces.
"""

import re
import subprocess
import sys

PALETTE = [
    "1d2021", "cc241d", "98971a", "d79921", "458588", "b16286", "689d6a", "a89984",
    "928374", "fb4934", "b8bb26", "fabd2f", "83a598", "d3869b", "8ec07c", "ebdbb2",
]
BACKGROUND = "1d2021"
FOREGROUND = "ebdbb2"
# freeze measures the text with its own font, so the width for 80 columns of the font below is set here.
WIDTH = 1540
FONT = "/Users/gregory.orton/Library/Fonts/MonoLisaCodeNerdFont-Regular.ttf"


def rgb(index: int) -> str:
    """Returns the `r;g;b` of a 256-color index."""
    if index < 16:
        hex_color = PALETTE[index]
        return ";".join(str(int(hex_color[i : i + 2], 16)) for i in (0, 2, 4))
    if index < 232:
        index -= 16
        level = lambda v: 0 if v == 0 else 55 + v * 40
        return f"{level(index // 36)};{level(index // 6 % 6)};{level(index % 6)}"
    grey = 8 + (index - 232) * 10
    return f"{grey};{grey};{grey}"


def convert(vt: str) -> str:
    foreground = f"\x1b[38;2;{rgb_hex(FOREGROUND)}m"
    text = re.sub(r"\x1b\[(\d*)C", lambda m: " " * int(m.group(1) or 1), vt).replace("\r\n", "\n")
    text = re.sub(r"\x1b\[(38|48);5;(\d+)m", lambda m: f"\x1b[{m.group(1)};2;{rgb(int(m.group(2)))}m", text)
    # A reset returns to freeze's own text color, so the terminal foreground is set again after it.
    return foreground + text.replace("\x1b[0m", "\x1b[0m" + foreground)


def rgb_hex(hex_color: str) -> str:
    return ";".join(str(int(hex_color[i : i + 2], 16)) for i in (0, 2, 4))


def main() -> None:
    source, output = sys.argv[1], sys.argv[2]
    with open(source, encoding="utf-8") as f:
        ansi = convert(f.read())
    subprocess.run(
        ["freeze", "-l", "ansi", "-o", output, "--window", "--padding", "40", "--margin", "0", "--width", str(WIDTH),
         "--background", f"#{BACKGROUND}", "--font.size", "28", "--line-height", "1.2",
         "--font.family", "MonoLisaCode Nerd Font", "--font.file", FONT],
        input=ansi, text=True, check=True, stdout=subprocess.DEVNULL,
    )


if __name__ == "__main__":
    main()
