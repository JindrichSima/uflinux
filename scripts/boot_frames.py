"""Sample actual QEMU scanout before login. Pixel counts are diagnostic only."""
import hashlib
import json
import threading
import time
from contextlib import contextmanager

from vm_control import qmp


def describe(frame):
    magic, size, maximum, data = frame.split(b"\n", 3)
    width, height = map(int, size.split())
    if magic != b"P6" or maximum != b"255" or len(data) != width * height * 3:
        raise ValueError("Invalid QEMU scanout")
    # Sample whole RGB triples at a stride relatively prime to common widths.
    pixels = list(zip(data[::291], data[1::291], data[2::291]))
    return dict(width=width, height=height, black=all(max(p) < 16 for p in pixels),
                blue=sum(b > 120 and g > 50 and r < 80 for r, g, b in pixels),
                white=sum(min(p) > 200 for p in pixels))


@contextmanager
def trace(state, out, name):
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
                    saved = False
                    while not stop.is_set():
                        request("screendump", {"filename": str(path)})
                        frame = path.read_bytes()
                        item = describe(frame)
                        item["ms"] = round((time.monotonic() - start) * 1000)
                        item["sha256"] = hashlib.sha256(frame).hexdigest()
                        frames.append(item)
                        if not saved and item["blue"] and item["white"] >= 3:
                            (out / (name + "-candidate.ppm")).write_bytes(frame)
                            saved = True
                        stop.wait(0.2)
            except (OSError, ValueError, RuntimeError) as error:
                if len(errors) < 5:
                    errors.append(str(error))
                stop.wait(0.2)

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
        report = dict(frames=frames, mode_changes=changes, errors=errors)
        (out / (name + "-frames.json")).write_text(json.dumps(report, indent=2) + "\n")
