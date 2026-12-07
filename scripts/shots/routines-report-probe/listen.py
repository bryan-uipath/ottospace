#!/usr/bin/env python3
"""Prints the first hit on each of the probe report's ports: 47881 (WebSocket), 47883 (preconnect) and 47885 (TURN) over TCP,
47882 (STUN) and 47884 (ICE check) over UDP. Run it beside `scripts/shot routines-report-probe`."""
import selectors
import socket

sel = selectors.DefaultSelector()
for port, kind in ((47881, socket.SOCK_STREAM), (47883, socket.SOCK_STREAM), (47885, socket.SOCK_STREAM), (47882, socket.SOCK_DGRAM), (47884, socket.SOCK_DGRAM)):
    s = socket.socket(socket.AF_INET, kind)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", port))
    if kind == socket.SOCK_STREAM:
        s.listen()
    sel.register(s, selectors.EVENT_READ, (port, kind))
print("listening", flush=True)
seen = set()
while True:
    for key, _ in sel.select():
        port, kind = key.data
        if kind == socket.SOCK_STREAM:
            conn, _ = key.fileobj.accept()
            conn.close()
        else:
            key.fileobj.recvfrom(2048)
        if port not in seen:
            seen.add(port)
            print(f"HIT {'tcp' if kind == socket.SOCK_STREAM else 'udp'} {port}", flush=True)
