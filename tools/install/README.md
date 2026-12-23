<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->
# Device installer (draft)

**Not tried on a device yet.** It is tested against a file that stands for the eMMC, with a stand-in for `edl`.

`install.py` puts the system home-companion runs on,
[thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian), onto a Lenovo ThinkSmart View (CD-18781Y)
over EDL, from Lenovo's Android or from an earlier install:

```bash
python3 tools/install/install.py --image IMAGE.img.gz --lk2nd lk2nd.img --dry-run   # reads only, says what it would do
python3 tools/install/install.py --image IMAGE.img.gz --lk2nd lk2nd.img
python3 tools/install/install.py --restore backup-<date>                             # back to what was there
```

It needs Python 3.9+, [bkerler/edl](https://github.com/bkerler/edl), about 8 GB free for the backup, and the device in
EDL mode (power off, hold Vol+ and Vol−, plug the power in). It refuses a device whose partition table is not a
ThinkSmart View's, copies the whole eMMC to the computer before it writes anything, and asks before writing.

After the restart the device opens its Wi-Fi setup: join `thinksmart-setup-...` with a phone, give it the network and
a login, tick **Install home-companion**. Alfred then asks for the language and Home Assistant on the screen.

Tests: `python3 -B -m unittest discover -s tools/install/tests`.
