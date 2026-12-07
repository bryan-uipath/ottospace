#!/usr/bin/env python3
"""Prints the first hit on each of the probe report's ports: 47881 (WebSocket), 47883 (preconnect),
47885 (TURN, ICE over TCP), 47886 (images, fetch and the rest, also on ::1) and 47887 (a public
redirect's target) over TCP, 47882 (STUN) and 47884 (ICE check) over UDP. Run it beside
`scripts/shot routines-report-probe`."""
import selectors
import socket

sel = selectors.DefaultSelector()
for host, port, kind in (
    ("127.0.0.1", 47881, socket.SOCK_STREAM),
    ("127.0.0.1", 47883, socket.SOCK_STREAM),
    ("127.0.0.1", 47885, socket.SOCK_STREAM),
    ("127.0.0.1", 47886, socket.SOCK_STREAM),
    ("::1", 47886, socket.SOCK_STREAM),
    ("127.0.0.1", 47887, socket.SOCK_STREAM),
    ("127.0.0.1", 47882, socket.SOCK_DGRAM),
    ("127.0.0.1", 47884, socket.SOCK_DGRAM),
):
    s = socket.socket(socket.AF_INET6 if ":" in host else socket.AF_INET, kind)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind((host, port))
    if kind == socket.SOCK_STREAM:
        s.listen()
    sel.register(s, selectors.EVENT_READ, (host, port, kind))
print("listening", flush=True)
seen = set()
while True:
    for key, _ in sel.select():
        host, port, kind = key.data
        if kind == socket.SOCK_STREAM:
            conn, _ = key.fileobj.accept()
            conn.close()
        else:
            key.fileobj.recvfrom(2048)
        if (host, port) not in seen:
            seen.add((host, port))
            print(f"HIT {'tcp' if kind == socket.SOCK_STREAM else 'udp'} {host} {port}", flush=True)
