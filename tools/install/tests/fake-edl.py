#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Stand-in for bkerler/edl in the tests: the eMMC is the file named by FAKE_EMMC. Knows rs, ws and reset, and
fails the first FAKE_FAIL calls (a counter file next to the eMMC) as a dropped connection does."""
import os
import sys

emmc = os.environ["FAKE_EMMC"]
with open(emmc + ".log", "a") as log:
    log.write(" ".join(sys.argv[1:]) + "\n")
fails = int(os.environ.get("FAKE_FAIL", "0"))
counter = emmc + ".calls"
n = int(open(counter).read()) if os.path.exists(counter) else 0
open(counter, "w").write(str(n + 1))
if n < fails:
    sys.exit(1)
cmd = sys.argv[1]
if cmd == "rs":
    start, count, out = int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
    with open(emmc, "rb") as f, open(out, "wb") as o:
        f.seek(start * 512)
        o.write(f.read(count * 512))
elif cmd == "ws":
    start, src = int(sys.argv[2]), sys.argv[3]
    with open(emmc, "r+b") as f, open(src, "rb") as s:
        f.seek(start * 512)
        while chunk := s.read(1 << 20):
            f.write(chunk)
elif cmd != "reset":
    sys.exit(2)
