#!/usr/bin/env python3
"""Public transport played with real input (xdotool) in the running game (`scripts/play.py launch --demo european
--env CITYSIM_DEMO_TRANSIT=1` first). Points are sim metres.

    python3 scripts/tplay.py view X Y [YAW PITCH DIST]   # camera on a point
    python3 scripts/tplay.py tool                         # the line tool (X)
    python3 scripts/tplay.py stops X1 Y1 X2 Y2 [...]      # click stops (no build)
    python3 scripts/tplay.py via X Y                      # Shift-click a point to pass
    python3 scripts/tplay.py hover X Y                    # move the pointer there
    python3 scripts/tplay.py build                        # Enter
    python3 scripts/tplay.py click X Y                    # a click (inspect: a stop, a bus)
    python3 scripts/tplay.py map                          # the buses map (Maps drawer)
    python3 scripts/tplay.py undo | esc | shot PATH

`TPLAY_FRAME` sets the seconds per input step (slower on a software renderer).
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import play  # noqa: E402

play.FRAME = float(os.environ.get("TPLAY_FRAME", play.FRAME))


def px(x, y):
    sx, sy, where = play.cmd(f"screenm {x} {y}").split()
    if where != "inside":
        raise RuntimeError(f"({x}, {y}) is off screen")
    return float(sx), float(sy)


def move(x, y):
    play.move_px(*px(x, y))
    play.wait_frames(3)


def main():
    a = sys.argv[1:]
    ph, nums = a[0], [float(v) for v in a[1:] if v.replace(".", "").replace("-", "").isdigit()]
    play.focus()
    if ph == "view":
        yaw, pitch, dist = (nums[2:] + [0.0, 1.0, 400.0][len(nums[2:]):])[:3]
        play.cmd(f"camera {nums[0]} {nums[1]} {yaw} {pitch} {dist}")
        play.wait_frames(3)
    elif ph == "tool":
        play.key("x")
        play.wait_frames(3)
    elif ph == "stops":
        for x, y in zip(nums[0::2], nums[1::2]):
            move(x, y)
            play.click()
            play.wait_frames(4)
    elif ph == "via":
        move(nums[0], nums[1])
        play.xdo("keydown", "shift")
        play.click()
        play.xdo("keyup", "shift")
        play.wait_frames(4)
    elif ph == "hover":
        move(nums[0], nums[1])
        play.wait_frames(6)
    elif ph == "click":
        move(nums[0], nums[1])
        play.click()
        play.wait_frames(6)
    elif ph == "build":
        play.key("Return")
        play.wait_frames(10)
    elif ph == "map":
        play.key("o")
        for _ in range(10):
            if play.stats().get("overlay", "") == "Transit":
                break
            play.key("o")
            play.wait_frames(2)
    elif ph == "undo":
        play.key("ctrl+z")
        play.wait_frames(10)
    elif ph == "esc":
        play.key("Escape")
        play.wait_frames(3)
    elif ph == "shot":
        play.shot(a[1])
    else:
        print(__doc__)
        sys.exit(2)
    s = play.stats()
    print(f"money={s.get('money')} tool={s.get('tool')} overlay={s.get('overlay')}", flush=True)


if __name__ == "__main__":
    main()
