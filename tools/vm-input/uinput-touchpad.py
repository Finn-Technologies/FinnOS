#!/usr/bin/env python3
"""Exercise libinput with a two-slot touchpad on the Linux development VM."""

import argparse
import time

from evdev import AbsInfo, UInput, ecodes as e


def axis(maximum, resolution=0):
    return AbsInfo(0, 0, maximum, 0, 0, resolution)


CAPABILITIES = {
    e.EV_KEY: [e.BTN_TOUCH, e.BTN_TOOL_FINGER, e.BTN_TOOL_DOUBLETAP, e.BTN_LEFT],
    e.EV_ABS: [(e.ABS_X, axis(1200, 12)), (e.ABS_Y, axis(800, 12)),
               (e.ABS_MT_SLOT, axis(1)), (e.ABS_MT_TRACKING_ID, axis(65535)),
               (e.ABS_MT_POSITION_X, axis(1200, 12)), (e.ABS_MT_POSITION_Y, axis(800, 12))],
}


def frame(pad, fingers, previous, tracking_id):
    # Type B keeps each contact alive across frames until its tracking ID is -1.
    if bool(fingers) != bool(previous):
        pad.write(e.EV_KEY, e.BTN_TOUCH, int(bool(fingers)))
    for slot in range(max(previous, len(fingers))):
        pad.write(e.EV_ABS, e.ABS_MT_SLOT, slot)
        if slot >= len(fingers):
            pad.write(e.EV_ABS, e.ABS_MT_TRACKING_ID, -1)
            continue
        if slot >= previous:
            pad.write(e.EV_ABS, e.ABS_MT_TRACKING_ID, tracking_id + slot)
        x, y = fingers[slot]
        pad.write(e.EV_ABS, e.ABS_MT_POSITION_X, x)
        pad.write(e.EV_ABS, e.ABS_MT_POSITION_Y, y)
        if slot == 0:
            pad.write(e.EV_ABS, e.ABS_X, x)
            pad.write(e.EV_ABS, e.ABS_Y, y)
    pad.write(e.EV_KEY, e.BTN_TOOL_FINGER, int(len(fingers) == 1))
    pad.write(e.EV_KEY, e.BTN_TOOL_DOUBLETAP, int(len(fingers) == 2))
    pad.syn()


def exercise(pad, gesture, tracking_id):
    fingers = [(480, 300), (720, 300)] if gesture == "scroll" else [(480, 300)]
    frame(pad, fingers, 0, tracking_id)
    if gesture in ("motion", "scroll"):
        for _ in range(24):
            time.sleep(0.012)
            fingers = [(x + (8 if gesture == "motion" else 0),
                        y + (9 if gesture == "scroll" else 0)) for x, y in fingers]
            frame(pad, fingers, len(fingers), tracking_id)
    elif gesture == "click":
        # Hold past the tap timeout so the mechanical press is independently observable.
        time.sleep(0.3)
        pad.write(e.EV_KEY, e.BTN_LEFT, 1)
        pad.syn()
        time.sleep(0.07)
        pad.write(e.EV_KEY, e.BTN_LEFT, 0)
        pad.syn()
    else:
        time.sleep(0.06)
    frame(pad, [], len(fingers), tracking_id)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gesture", choices=("motion", "tap", "click", "scroll", "all"))
    parser.add_argument("--wait", action="store_true", help="keep the device attached until Enter")
    args = parser.parse_args()
    with UInput(CAPABILITIES, name="FinnOS virtual touchpad", bustype=e.BUS_I8042,
                input_props=[e.INPUT_PROP_POINTER, e.INPUT_PROP_BUTTONPAD]) as device:
        print(device.device.path, flush=True)
        if args.wait:
            input("Press Enter when the receiving client is ready. ")
        else:
            time.sleep(2)
        gestures = ("motion", "tap", "click", "scroll") if args.gesture == "all" else [args.gesture]
        for index, gesture in enumerate(gestures):
            print(f"{time.time():.3f} {gesture}", flush=True)
            exercise(device, gesture, index * 2 + 1)
            time.sleep(0.6)
