#!/usr/bin/env python3
"""Land value video: real play on the `works_upwind` demo with real OS input.

The town's works stand upwind of its homes (`scenarios::works_and_homes`):
the air map shows their smoke over the town. The player dezones and clears
the works, zones homes in their place, builds a new industrial quarter east
of the town (downwind), and the days run on: the air over the old works
clears, the smoke now blows out of town, and the land value map shows the
district recovering. Recorded with a screen capture on a slow software
renderer; `join` keeps one frame in `--keep` and plays them at 30 fps.

    python3 scripts/lplay.py [--display :N] all OUT.mp4   # launch, play, record, quit
    python3 scripts/lplay.py join RAW OUT [SECONDS]
"""

import os
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import play  # noqa: E402

SIZE = (1600, 900)
# The town's grid (cells): columns 20..80, rows 113..143; the works are the
# first column, the shops the last.
WORKS = ((21, 114), (29, 142))
EAST_X = 92


def stat(name):
    for part in play.cmd("stats").split():
        if part.startswith(name + "="):
            return part.split("=", 1)[1]
    return None


def wait_real(s):
    time.sleep(s)


def overview():
    play.look(52, 130, 0.25, 0.95, 820)


def scene():
    play.FRAME = 0.5
    play.focus()
    overview()
    play.key("2")
    # The air map: the works' smoke over the homes.
    play.key("h")
    wait_real(14)
    play.key("l")
    wait_real(10)
    play.key("l")
    # Move the works: dezone and clear them, homes in their place.
    play.frame(WORKS[0], WORKS[1])
    try:
        play.cmd("money 400000")
    except RuntimeError:
        pass
    play.zone_rect(WORKS[0], WORKS[1], "none")
    play.bulldoze_rect(WORKS[0], WORKS[1])
    play.zone_rect(WORKS[0], WORKS[1], "r")
    play.key("Escape")
    # A new industrial quarter east of the town, downwind.
    play.frame((80, 113), (EAST_X, 143))
    for a, b in [((80, 113), (EAST_X, 113)), ((EAST_X, 113), (EAST_X, 143)), ((80, 143), (EAST_X, 143)),
                 ((80, 128), (EAST_X, 128))]:
        play.build_road(a, b)
    play.frame((80, 113), (EAST_X, 143))
    play.zone_rect((81, 114), (EAST_X - 1, 127), "i")
    play.zone_rect((81, 129), (EAST_X - 1, 142), "i")
    play.key("Escape")
    play.select_tool("inspect")
    play.move_px(SIZE[0] - 60, 120)
    # The days run on, the air map on, then land value.
    overview()
    play.key("h")
    play.key("4")
    for hour in (18, 2, 10):
        play.cmd(f"until-hour {hour} 20", timeout=900)
    play.key("h")
    play.key("l")
    for hour in (18, 2, 10):
        play.cmd(f"until-hour {hour} 20", timeout=900)
    wait_real(6)
    play.key("l")
    play.key("h")
    wait_real(8)


def run_all(out):
    play.launch(False, "low", "works_upwind",
                ["CITYSIM_DEMO_HOUR=10.5", f"CITYSIM_SHOT_SIZE={SIZE[0]}x{SIZE[1]}"])
    play.cmd(f"window {SIZE[0]} {SIZE[1]}")
    time.sleep(3)
    raw = out + ".raw.mkv"
    ff = subprocess.Popen(
        ["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-framerate", "5", "-video_size",
         f"{SIZE[0]}x{SIZE[1]}", "-draw_mouse", "1", "-i", play.DISPLAY + ".0", "-c:v", "libx264", "-preset",
         "ultrafast", "-crf", "16", raw],
        stdin=subprocess.PIPE,
    )
    try:
        scene()
    finally:
        ff.communicate(b"q")
        try:
            play.cmd("quit", timeout=5)
        except Exception:
            pass
    join(raw, out, 55.0)


def join(raw, out, seconds=55.0):
    """Squeeze the capture into `seconds` at 30 fps (repeated frames dropped
    first)."""
    probe = subprocess.run(
        ["ffprobe", "-v", "error", "-count_frames", "-select_streams", "v:0", "-show_entries",
         "stream=nb_read_frames", "-of", "csv=p=0", raw],
        capture_output=True, text=True, check=True)
    frames = int(probe.stdout.strip() or 1)
    speed = max(1.0, frames / 5.0 / seconds)
    subprocess.run(
        ["ffmpeg", "-loglevel", "error", "-y", "-i", raw, "-vf",
         f"setpts=PTS/{speed:.3f},fps=30,scale=1600:900", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "21",
         "-movflags", "+faststart", out],
        check=True,
    )


def main():
    args = sys.argv[1:]
    if args and args[0] == "--display":
        play.DISPLAY = args[1]
        args = args[2:]
    if args and args[0] == "--ctl":
        play.CTL = args[1]
        args = args[2:]
    phase = args[0]
    if phase == "all":
        run_all(args[1])
    elif phase == "join":
        join(args[1], args[2], float(args[3]) if len(args) > 3 else 55.0)


if __name__ == "__main__":
    main()
