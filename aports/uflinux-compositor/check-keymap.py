"""Run as the sole client of a disposable headless setup compositor."""
import os
import socket

with socket.socket(fileno=int(os.environ["UFLINUX_SETUP_KEYMAP_FD"])) as channel:
    channel.settimeout(3)
    for request in (b"us:", b"cz:", b"cz:qwerty", b"de:", b"us:"):
        channel.sendall(request)
        assert channel.recv(2) == b"1", request
    for request in (b"invalid", b":", b"us:..", b"de:\0", b"us:" + b"a" * 65, b"nonexistent:"):
        channel.sendall(request)
        assert channel.recv(2) == b"0", request
    channel.sendall(b"cz:qwerty")
    assert channel.recv(2) == b"1"
