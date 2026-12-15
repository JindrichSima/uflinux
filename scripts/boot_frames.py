"""Sample actual QEMU scanout before login. Match the moving blue arc, independently of firmware artwork."""
import hashlib
import json
import threading
import time
from contextlib import contextmanager

from vm_control import qmp


def spinner(width, height, data):
    """Recognize the 48px two-step throbber and return its angular position."""
    import math
    for scale in (1, 2):
        x0, y0 = width // 2, round(height * .60)
        radius = 24 * scale
        if radius >= min(x0, y0, height - y0):
            continue
        points = []
        for y in range(-radius, radius):
            offset = ((y0 + y) * width + x0 - radius) * 3
            row = data[offset:offset + 6 * radius]
            for i in range(0, len(row), 3):
                if row[i] < 60 and 70 < row[i+1] < 175 and row[i+2] > 140:
                    points.append((i // 3 - radius, y))
        if not 30 * scale**2 <= len(points) <= 165 * scale**2:
            continue
        ring = [(x, y) for x, y in points if (14*scale)**2 <= x*x+y*y <= (22*scale)**2]
        if len(ring) >= .9 * len(points):
            return round(math.degrees(math.atan2(sum(y for _, y in ring), sum(x for x, _ in ring))))
    return None


def animated(frames):
    previous = None
    for frame in frames:
        angle = frame.get("spinner")
        if angle is None:
            continue
        if previous and (frame["width"], frame["height"]) == previous[:2]:
            diff = (angle - previous[2]) % 360
            if 10 <= diff <= 350:
                return True
        previous = frame["width"], frame["height"], angle
    return False


def describe(frame):
    magic, size, maximum, data = frame.split(b"\n", 3)
    width, height = map(int, size.split())
    if magic != b"P6" or maximum != b"255" or len(data) != width * height * 3:
        raise ValueError("Invalid QEMU scanout")
    # Sample whole RGB triples at a stride relatively prime to common widths.
    pixels = list(zip(data[::291], data[1::291], data[2::291]))
    return dict(width=width, height=height, spinner=spinner(width, height, data), black=all(max(p) < 16 for p in pixels),
                blue=sum(b > 120 and g > 50 and r < 80 for r, g, b in pixels),
                white=sum(min(p) > 200 for p in pixels))


@contextmanager
def trace(state, out, name, *, require_animation=False):
    stop = threading.Event()
    start = time.monotonic()
    path = (state / "scanout.ppm").resolve()
    frames = []
    errors = []

    def sample():
        while not stop.is_set():
            if not (state / "qmp.sock").exists():
                stop.wait(0.05)
                continue
            try:
                with qmp(state) as request:
                    saved = set()
                    while not stop.is_set():
                        request("screendump", {"filename": str(path)})
                        frame = path.read_bytes()
                        item = describe(frame)
                        item["ms"] = round((time.monotonic() - start) * 1000)
                        item["sha256"] = hashlib.sha256(frame).hexdigest()
                        frames.append(item)
                        if item["spinner"] is not None and len(saved) < 2 and item["spinner"] not in saved:
                            (out / (name + ("-second.ppm" if saved else "-candidate.ppm"))).write_bytes(frame)
                            saved.add(item["spinner"])
                        stop.wait(0.1)
            except (OSError, ValueError, RuntimeError) as error:
                if len(errors) < 5:
                    errors.append(str(error))
                stop.wait(0.1)

    thread = threading.Thread(target=sample, daemon=True)
    thread.start()
    try:
        yield
    finally:
        stop.set()
        thread.join()
        path.unlink(missing_ok=True)
        changes = sum((a["width"], a["height"]) != (b["width"], b["height"])
                      for a, b in zip(frames, frames[1:]))
        report = dict(animated=animated(frames), frames=frames, mode_changes=changes, errors=errors)
        (out / (name + "-frames.json")).write_text(json.dumps(report, indent=2) + "\n")
    if require_animation and not report["animated"]:
        raise RuntimeError(f"No moving Plymouth spinner during {name} boot. See {out}/{name}-frames.json")
