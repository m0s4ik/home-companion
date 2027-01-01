<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Install

[ThinkSmart View](#thinksmart-view) · [Echo Show 5](#echo-show-5) · [From a phone](#then-on-both-from-a-phone) ·
[Already on its Debian](#already-on-its-debian-one-command-on-the-device) · [Updating, and the Wi-Fi](#updating-and-the-wi-fi)

Two steps, from a Linux or macOS computer: the device's own Debian, then home-companion, which the device downloads by
itself.

| | Lenovo ThinkSmart View | Amazon Echo Show 5, 1st generation |
|---|---|---|
| Before you start | nothing: it is written as it comes from Lenovo | the **bootloader unlocked** by you, by hand |
| What happens to the device | everything on it is replaced, after a copy to the computer | the unlock erases it; Debian then goes beside what is on it |
| You need | its power supply, a USB-A to USB-C cable, about 11 GB free, Python 3.10 or later | a micro-USB cable that carries data, `adb` and `fastboot`, Python 3.9 or later |

**Already running its Debian?** Go to [one command on the device](#already-on-its-debian-one-command-on-the-device).

## ThinkSmart View

On the computer:

```sh
curl -fsSL https://raw.githubusercontent.com/m0s4ik/thinksmart-view-debian/main/image/tools/install.sh | sh -s -- --app home-companion
```

It puts [thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian) on the device over USB (Qualcomm's
EDL mode), with home-companion chosen in its setup. It says which buttons to press and asks before writing. ⚠️ It
**replaces everything on the device**: it first copies all of it to the computer (8 GB), the only way back to Lenovo's
software, so keep that copy (the folder `thinksmart-backup`, where you ran the command). It talks to the device with
[edl](https://github.com/bkerler/edl), and offers to install it when it is missing: that takes `git`, and Homebrew on
macOS. Add `--dry-run` to go through the steps with nothing written to the device, `--demo` to try it without a device.
The details, and what Linux needs to reach the USB device, are in the system's
[flashing guide](https://github.com/m0s4ik/thinksmart-view-debian/blob/main/docs/flashing.md#in-one-command).

Then [finish from a phone](#then-on-both-from-a-phone).

## Echo Show 5

1. **Unlock it**, following
   [the guide of the people who made the unlock](https://xdaforums.com/t/unlock-root-twrp-unbrick-amazon-echo-show-5-1st-gen-2019-checkers.4762900/).
   ⚠️ It is not ours and no script of ours does it. It erases the device, can leave it dead for good if it is
   interrupted, and does not work with every version of Fire OS: read all of it first.
2. **Install [echo-show-debian](https://github.com/m0s4ik/echo-show-debian)**, on the computer:

   ```sh
   curl -fsSL https://raw.githubusercontent.com/m0s4ik/echo-show-debian/main/tools/install.sh | sh
   ```

   It asks before writing and first copies the partition `boot` to the computer; `--restore` puts it back. Every step:
   [its installation guide](https://github.com/m0s4ik/echo-show-debian/blob/main/docs/install.md).

Then [finish from a phone](#then-on-both-from-a-phone).

## Then, on both, from a phone

The device restarts and shows a QR code and a six-digit code: scan the first with a phone, type the second in the
page that opens, give it the Wi-Fi and a login. Alfred is already ticked: the device downloads and installs
home-companion by itself. Then follow the screen: language → Home Assistant (found on the network) → QR code.

Once linked, Settings → Home Assistant shows which AI model Alfred thinks with (**Model**) and changes it: the setup takes
the one Home Assistant proposes that day, and does not follow it when Home Assistant later recommends another.

## Already on its Debian: one command, on the device

The same on a ThinkSmart View with thinksmart-view-debian and on an Echo Show 5 with echo-show-debian, over ssh:

```sh
curl -fsSL https://raw.githubusercontent.com/m0s4ik/home-companion/main/packaging/get.sh | sh
```

It downloads the latest release, checks it against its `SHA256SUMS` and runs its installer, which finds out which of
the two devices it is on and stops on any other. Nothing is asked (but your password, for `sudo`, if you are not
root): it installs the programs and the services, downloads the speech models of every language and starts; on the
ThinkSmart View it never lets apt replace the image's Mesa. Then follow the screen, as above. The same command again
upgrades, and keeps the configuration; a release candidate newer than the latest release stays. To remove it:
`/opt/home-companion/install.sh --uninstall`, as root (`--uninstall --purge` for the configuration too).

Options go after `| sh -s --`: `--release <tag>` for another release than the latest (a release candidate, which may
need the script of its own branch in place of `main`), and the installer's (`--language`, `--ha-url`, `--no-airplay`,
`--dry-run`…). They, and how to do it without this command, are in
[packaging/README.md](../packaging/README.md).

## Updating, and the Wi-Fi

**Updating**: Settings → About says when a newer release is out, and **Install** installs it (the
device restarts by itself, its settings stay; if the new version does not start, the one before comes back). It
looks once a day at the releases of `[update] repo` in `/etc/home-companion/home-companion.toml`, this repository by
default: point it at your fork to get your own builds. Release candidates are offered too with **Release candidates too** on the same page. The
repository is read from that root-owned file only, never from the screen. Or run the command above again.

To change the Wi-Fi later: `nmcli device wifi connect "<ssid>" password "<password>"` on the device.
