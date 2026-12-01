#!/usr/bin/env python3
"""The public transport video, played with real input (xdotool) in the running game and captured from the screen:
a new bus line drawn through the stops of an existing one (from the houses at the edge to the centre), its first
bus leaving the depot, a bus followed into the centre, then a tram followed along its strip in the avenue, and the
buses map over the town.

    python3 scripts/vplay.py launch            # the avenue city with buses and a tram line, frame-stepped
    python3 scripts/vplay.py record OUT.mp4    # plays the scenes while capturing, then joins the frames

`CITYSIM_FRAME_STEP=30` makes every frame 1/30 s of game time, so the capture (a few frames a second on a software
renderer) plays smoothly at 30 fps once repeated frames are dropped (`rplay.join`).
"""

import os
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import play  # noqa: E402
import rplay  # noqa: E402

# `VPLAY_DISPLAY=:7`: a bare Xvfb display (no window frame or panel in the capture).
play.DISPLAY = os.environ.get("VPLAY_DISPLAY", play.DISPLAY)


def view(x, y, yaw=0.0, pitch=0.9, dist=160.0):
    play.cmd(f"camera {x} {y} {yaw} {pitch} {dist}")
    play.wait_frames(2)


def screen(x, y):
    sx, sy, where = play.cmd(f"screenm {x} {y}").split()
    return float(sx), float(sy), where == "inside"


def click_sim(x, y):
    sx, sy, inside = screen(x, y)
    if not inside:
        raise RuntimeError(f"({x}, {y}) is off screen")
    play.move_px(sx, sy)
    play.wait_frames(2)
    play.click()
    play.wait_frames(3)


def launch():
    play.launch(
        False,
        "low",
        "hierarchy",
        [
            "CITYSIM_DEMO_TRANSIT=1",
            "CITYSIM_DEMO_TRAMS=1",
            "CITYSIM_DEMO_HOUR=11",
            "CITYSIM_SHOT_SIZE=1920x1080",
            "CITYSIM_FRAME_STEP=30",
        ],
    )
    play.cmd("window 1920 1080")
    time.sleep(3)


def follow(kind, seconds, dist=60.0):
    """Click a vehicle `find-bus kind` names and follow it (F) for `seconds` of game time."""
    for _ in range(60):
        try:
            hit = play.cmd(f"find-bus {kind}")
            break
        except RuntimeError:
            rplay.wait_game(0.5)
    else:
        return False
    x, y, h = (float(v) for v in hit.split()[:3])
    view(x, y, h + 1.2, 0.75, dist)
    click_sim(x, y)
    play.key("f")
    play.move_px(1300, 20)
    rplay.wait_game(seconds)
    play.key("Escape")
    play.wait_frames(2)
    return True


def scene():
    play.FRAME = 0.9
    play.focus()
    # Line 2's stops, from its far end towards the centre: a new line drawn through the first four.
    fleet, *pts = play.cmd("line-stops 2").split(";")
    stops = [tuple(float(v) for v in p.split()) for p in pts][:4]
    cx = sum(p[0] for p in stops) / len(stops)
    cy = sum(p[1] for p in stops) / len(stops)
    span = max(abs(p[0] - cx) + abs(p[1] - cy) for p in stops)
    view(cx, cy, 0.0, 1.15, max(260.0, span * 2.6))
    rplay.wait_game(2)
    play.key("x")
    play.wait_frames(3)
    for x, y in stops:
        click_sim(x, y)
        rplay.wait_game(0.6)
    rplay.wait_game(2)
    play.key("Return")
    rplay.wait_game(1.5)
    play.key("Escape")
    play.move_px(1300, 20)
    # The depot: the new line's first bus comes out.
    dx, dy = (float(v) for v in play.cmd("find-depot").split())
    view(dx, dy, 0.6, 0.6, 70.0)
    play.move_px(1300, 20)
    rplay.wait_game(8)
    # A bus followed from the houses into the centre (at 3x), then a tram along its strip.
    play.key("2")
    follow("riders", 16)
    play.key("1")
    # A tram along its strip: the camera on the avenue ahead of one, which drives through the view.
    hit = play.cmd("find-bus tram")
    x, y, h = (float(v) for v in hit.split()[:3])
    import math
    ax, ay = x + math.cos(h) * 45.0, y + math.sin(h) * 45.0
    view(ax, ay, h + 2.4, 0.55, 60.0)
    play.move_px(1300, 20)
    rplay.wait_game(12)
    # The town with its lines: the buses map (O cycles the maps).
    view(cx, cy, 0.0, 1.0, 900.0)
    for _ in range(10):
        if play.stats().get("overlay", "") == "Transit":
            break
        play.key("o")
        play.wait_frames(2)
    rplay.wait_game(4)


def record(out):
    raw = out + ".raw.mkv"
    ff = subprocess.Popen(
        ["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-framerate", "6", "-video_size", "1920x1080",
         "-draw_mouse", "1", "-i", play.DISPLAY + ".0", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "16",
         raw],
        stdin=subprocess.PIPE,
    )
    try:
        scene()
    finally:
        ff.communicate(b"q")
    rplay.join(raw, out)


if __name__ == "__main__":
    a = sys.argv[1:]
    if a[0] == "launch":
        launch()
    elif a[0] == "record":
        record(a[1])
    elif a[0] == "scene":
        scene()
