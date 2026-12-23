#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Put home-companion on a Lenovo ThinkSmart View (CD-18781Y) in one go: the system image over EDL.

The image is thinksmart-view-debian (https://github.com/m0s4ik/thinksmart-view-debian), the Debian system
home-companion runs on, with or without home-companion already inside.

The device is in EDL mode (unplug the power, hold Vol+ and Vol-, plug it in, release after 5-10 s) and connected
with a USB-A to USB-C cable. What is on it does not matter: Lenovo's Android, or an earlier install.

    install.py --image IMAGE.img.gz --lk2nd lk2nd.img [--splash PICTURE.splash]
    install.py --dry-run ...        reads the partition table and prints every step, writes nothing
    install.py --restore DIR        writes a backup made by this script back (the whole eMMC)

Steps: read the partition table and refuse anything that is not this device; copy the whole eMMC to the computer
(8 GB, resumable, the only way back to Lenovo's firmware); write lk2nd, the new partition table, the image and
the boot picture; restart. The device then opens its Wi-Fi setup: join "thinksmart-setup-..." with a phone, give it
the network and a login; home-companion then starts and asks for the language and Home Assistant on its screen.

Needs Python 3.9+ and bkerler/edl (https://github.com/bkerler/edl) as `edl` in PATH, or --edl. Every step by hand,
and what to do when something stops half way: docs/flashing.md of thinksmart-view-debian.
"""
import argparse
import base64
import gzip
import hashlib
import os
import shutil
import struct
import subprocess
import sys
import time
import zlib

SECTOR = 512
TOTAL = 15269888                 # sectors of the eMMC of every unit seen (7,818,182,656 bytes)
SYSTEM_START = 923648
SYSTEM_SECTORS = 14280671        # after repartitioning; the image must fit
STOCK_SYSTEM_SECTORS = 3145728
PART = 1048576                   # backup in parts of 512 MiB: a part that fails is read again, the others stay
SPLASH_OFFSET = 8                # sectors: the picture starts 4096 bytes into the splash partition
FIXED = 23                       # partitions 1-23 (modem ... boot, recovery, devinfo) are never moved

# The partition table after repartitioning, as it is on every device installed so far: `system` grown to the end,
# a new `persist` in the last 32 MiB. Byte for byte the table published by rickx/ubuntu-thinksmart
# (partitions/gpt_ubuntu_main.bin and the entries + header of gpt_ubuntu_backup.bin); zlib + base85.
GPT_MAIN_SHA = "c62e6b310ff0550a7adff647babdcad69ecb264095d4af67f1061c10023d8682"
GPT_BACKUP_SHA = "686f76bd992aa954a039877a637912defc29d96f0669b3463c0821e02579d49b"
GPT_MAIN = (
    "c-rlk3rrJt7{LFPs^w{MV|N6kO%ZH(Y(in^wqmIuD8z0&hH>h^%0sq-qfD*SDAUOv*${#8R6AS%8<;XmSz%)oosR$$7L~^U9SC*0p|T=4#qN"
    "M3qZOBocFC4~zsu!%y~i)#|GxkC-"
    "5~`0mzjeGwOTEO_@&j}_}f=U$O2ZaX1?qf8jcVJZ6N+RbviD4{0N0SW9qIfa=(Y%_q3zu_SOysOA}oyxyXV!hdk~@tow+SUaDck)A{#PByG9"
    "XujKfr)yFHUo%7Ds_*~kgbbX;HedK~>-"
    "_4O_;~6%Q2gj(>FQbc4654`dkjOy)GiJ)j3#=FW(l=VA#wWx#X18W!uuojQt>_b0)KR;BL}(tG%*S~;*To_+5*i_XzWSisrj%~Mx9y6OGGSW"
    "s^~2vq?QLPWHy$n9X|{2X361n(dVVpnY%zl0tw!3@-8eT$eqY0OviHq>Dx1y1-BpLq$IiKNhf&YPr~FiX|7P?i@-"
    "X`IcPL0Of7D!_vrsZ{Y;D$(ew_4Tw3+>zQ8aqP0DtDl$EFM0xPC|0e$ZyUgT)TCk=3fJo>dGDr>=J9)JEc@7qigyC!=i!=iW^5-"
    "#@bM(QZpqm*NKg;Daxh?ZinhMxV)VX!Ho}m4!*a;@Jn+(4LDgd+T$JTXjh4IgzqCR=_My39+T&q!(lA`cu%Ze`Nl<v+g>Lc(838sJ*Wih97X"
    "iNiVkaalhfw6Z1cK<2|mI(^}cXx;#Zhg6Qp-P(hmDwZ`FxU$efTmJQ;h7xUEhkJp~<L<NXNaYpr1s%Ty#tEe=0aq|uj4qt|oUd-"
    "#senZAVfBZT9=hHc%$78dUMNc36p7j$>dNH}aUrc16;hZe5yEVQ3hFmMZxbG(7QTU|}ww$^1ang&`>-"
    "zt!|6(E+W?zRGAF<7*`>Te#cT0S=&x`C9D^IPG3vtqmHT{*}bJqSsm6Vyl{+(Z_z8B)@T#{vF-xYwO8Uz8p_6;h_woehFO`Nxa+)njBf8>us"
    "jWGVbqv^uw@mHU%yPQSsVF)&jc3HQZyYi;|7P|iN{ugHi|LFwZr8XzSLyi`7ls@=HL&+Ep^*)|sr6}GJW;$|5RL3K|uj~26#Mm37{~p|H&3y"
    "0Y$d$@LpI}vc&>p)k&5A(HuiG;>RJwb&$~zD;n|%L>G}G%p+lc-XO>E;0@;8qy;9X;>1M?m4CUz`yd|xK0X}Tu4z~H$mn$oqA`3PA|`sZ8d#"
    "2-z}`XpjWF>?LAtzidB`>(XnQ^yWx*Detv8tGr~B)?%*SbzLY0<h0kR)_j8&ylaUez;~oqEGoPb^OMO9--"
    "@(l8>y*>*SX?*Oi<wr+P({9m{zq>P&B#Pd?jmc>ODgZb|yBbo|K^`Iki0;25G8OJ?mKP^a2i4j1^9EO!|k?c{jBo1J0n_s!*_7hT4FFv&fnM"
    ")XOq7Sr`l*8i<2k>~(P2E=cDsx7B8+&if9OvbJ&YHrGJRTc8mTZ@>Kfkg)xo~`!~Zbg1~srBZcWTNuL809VK|I114*#-"
    "L#BnN&X;cjgY+;hF}CDrH<U$rJP->2e3v{-VL9QPi*uj_3Sc_$_^Kx~9r000000000000000000000000000000000000000000000001-"
    "d2TOwly8"
)
GPT_BACKUP = (
    "c-mXE;KJ*tJB?l14`giHt~T@dF7qpKJGHGA^?yJ4rQy|g3kC)z1`zl^pM?Pl2;?&4Go&!2GUPH)2E@2_hM!cje%v3+*O-x&aeC^-i4!$e-"
    "haRCaq`A}EO%}*FtCBuF+yn=NMk5wNM@iMI6ZIEi7UD5zyHRz<!h4Li=Iq6noxg1Uib98H5FX3wagq)d&SZ0F9yOCD%h{HYr(y{r&&F={QRP"
    "!Dq}Z8c&dhygzmu!C(@W+e2_n2D*>~g1>OE6h8zY%itS&77XNayv$+4AT{~T<^4Wa9De6xpp!SM$V7EVsA(0`Q0{bU_@8uM_ZtFPLuk*TKxs"
    "ryv=&Ie%x9V;C^tI7b&3JdX1k_$}9#s2_7z!v(d)WN{b8f`H8eUGVWrv*J{oZ6zApx~lTmYN>l=_~5p?+2Hf*lSr-"
    "n%&TGu9L?`J%Jkr}231&a-L$3d>4-BsnCY_KGW@+F!y@#lS!V|LZD!RQ+zKAu7l6C~Qthi<|`1UU36V`ziN5F#mhUezP@E^;`94-^^{HS-"
    "GXDLH_Oj(Wk%u*`u_MWz9PYsJ-GwsP==(o-$wwkj9WsRr?vYa+rK~W8u&(K3i^R?6gV(YOlBnZu=<-"
    "2lVhaetM$cIB0R&l%0!2+RiCGlz`eRz6IU>VqglS9IRiv?=^Dy>+@jk`G!{v4vbDK<Rpz**(IR%iXT9=A5s1n1JeTe<&b>01{bpZTfg3|skH"
    "lVmMg8YbA#KKWC^If;%D&LZ$!5Ja}F+0$kO=bH0Sv@A0xHpQ}|@=xH2Rh@^`h9IdqWs`ZNXx4zN0VC=ILsTo_y!f~XMwkACzgBl~~*v3*yku"
    "-udPkNa^)@CLWG1I&INRQo~oUpf`+Kb&P}Ai6%pXWs0aD}KNE!Z`73km=&-"
    "eA||l2XlV^kh{+TYHvK6{l&nrr$+tTRxhZ~`ZC;k=R0%ngEu^CrSE*PcmMLXY;w$IUDJzOZZa@%LE0bTTxj)A0kHl_1kxE4*?;ygzrzEi=kB"
    "wVKjz)EQ0`dezw69{%9HXA+S|_b{|}$Vz`z5spPdKA|B1j{pAUp3R4#wtf6;JX@buaRfyTd+rtVfxX5fI@&yUM~%1UAM@Mm@vU+BC&$i;H{m"
    "MFnLUd;>wF#CB??5B?J85o{iDViHG^On;ZwSCK1a<iC(u9-"
    "i*I^oEpVDniT%3q@b83cHt_Vc0GUj$Bn`M@$b6<8Nnl5PL9=Z(_5UuQcmx72#~<Cd{$)6|KQj(e}pJFoTk67!4+&lv<D_Wl<~wI5RcXENjgY"
    "k+(T{4coS`t(~NrXHJ*Osu;0+_vQN){R?Myp~m9d?wo>Z*=h+g9OChd;g!K<-baB$(Kr%R?x@=>urzmH@6hI_f^_v-"
    "f*vd^4R9!k55hqy(Z5x-`K^VQh6U5?)Uz`K+#tKPItw?6i`fsTrdho!6+C7qhJ(_f>AIEM!_f;1+)jQZk`GOjzJ-"
    "y8I~9z|4??)KX88++TUS>s#Ai}uzrw{w7`r<yFYm^$kX0z%fO@X2`X*^#0{Vh>WVKKqoF(a0RS9||IP"
)


class Stop(Exception):
    """Something is not as expected: said in one line, nothing more is done."""


def blob(text, sha):
    data = zlib.decompress(base64.b85decode(text))
    if hashlib.sha256(data).hexdigest() != sha:
        raise Stop("this script is damaged (partition table checksum)")
    return data


def parse_gpt(primary):
    """34 sectors from LBA 0 -> (total sectors, {number: (name, start, sectors)})."""
    h = primary[SECTOR:2 * SECTOR]
    if h[:8] != b"EFI PART":
        raise Stop("no GPT on the device: not a ThinkSmart View, or the eMMC is empty")
    other = struct.unpack_from("<Q", h, 32)[0]
    entries_lba, count, size = struct.unpack_from("<QII", h, 72)
    parts = {}
    for i in range(count):
        e = primary[entries_lba * SECTOR + i * size:entries_lba * SECTOR + (i + 1) * size]
        if len(e) < size or e[:16] == bytes(16):
            continue
        first, last = struct.unpack_from("<QQ", e, 32)
        name = e[56:128].decode("utf-16-le").split("\0")[0]
        parts[i + 1] = (name, first, last - first + 1)
    return other + 1, parts


def classify(primary):
    """'installed' (our table already), 'stock' (Lenovo's table), or Stop."""
    ours = blob(GPT_MAIN, GPT_MAIN_SHA)
    total, parts = parse_gpt(primary)
    if total != TOTAL:
        raise Stop(f"the eMMC has {total} sectors, not {TOTAL}: an unknown variant, nothing written")
    _, want = parse_gpt(ours)
    for n in range(1, FIXED + 1):
        if parts.get(n) != want[n]:
            raise Stop(f"partition {n} is {parts.get(n)}, expected {want[n]}: not the layout of a ThinkSmart View")
    if primary[:len(ours)] == ours:
        return "installed", parts
    system = parts.get(24)
    if system and system[0] == "system" and system[1] == SYSTEM_START:
        return ("stock" if system[2] == STOCK_SYSTEM_SECTORS else "other"), parts
    raise Stop("no `system` partition where it should be: an unknown layout, nothing written")


def by_name(parts, name):
    for p in parts.values():
        if p[0] == name:
            return p
    raise Stop(f"no `{name}` partition")


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def say(msg):
    print(msg, flush=True)


class Edl:
    """bkerler/edl, one command at a time. It reconnects to the device at every call."""

    def __init__(self, cmd, dry=False, ask=input):
        self.cmd, self.dry, self.ask = cmd, dry, ask

    def run(self, *args, grows=None, timeout=1800):
        """Run one command; with `grows` (a file being read) a stall of 90 s ends it. True if it worked."""
        p = subprocess.Popen([*self.cmd, *map(str, args)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        start = moved = time.monotonic()
        size = -1
        while p.poll() is None:
            time.sleep(0.5)
            now = time.monotonic()
            if grows:
                s = os.path.getsize(grows) if os.path.exists(grows) else 0
                if s != size:
                    size, moved = s, now
            if now - start > timeout or (grows and now - moved > 90):
                p.kill()                 # edl does not always exit by itself when the connection drops
                p.wait()
                return False
        return p.returncode == 0

    def retry(self, what, *args, check=lambda: True, **kw):
        """Until it works: the device leaves EDL after a few idle minutes, and USB connections drop."""
        while True:
            if self.run(*args, **kw) and check():
                return
            say(f"\n{what} did not work. Is the device still in EDL mode? If not: unplug the power, hold Vol+ and\n"
                "Vol-, plug it in, release after 5-10 s. Nothing is lost: the steps done stay done.")
            if self.ask("Enter to try again, q to stop: ").strip().lower() == "q":
                raise Stop("stopped; run the script again to go on")

    def read(self, start, count, path, what):
        tmp = path + ".part"

        def whole():
            return os.path.exists(tmp) and os.path.getsize(tmp) == count * SECTOR

        if os.path.exists(tmp):
            os.remove(tmp)
        self.retry(what, "rs", start, count, tmp, check=whole, grows=tmp)
        os.replace(tmp, path)

    def write(self, start, path, what):
        say(f"  write {what}: {os.path.getsize(path)} bytes at sector {start}")
        if not self.dry:
            self.retry(what, "ws", start, path)

    def reset(self):
        if not self.dry:
            self.run("reset", timeout=30)        # may print USBError(5); the device restarts anyway


def backup(edl, folder, total=TOTAL, part=PART):
    """The whole eMMC into folder/emmc.bin, with its checksum. Parts already read are kept between runs."""
    out = os.path.join(folder, "emmc.bin")
    if os.path.exists(out) and os.path.getsize(out) == total * SECTOR and os.path.exists(out + ".sha256"):
        say(f"Backup: {out} is already complete.")
        return out
    free = shutil.disk_usage(folder).free
    done = sum(os.path.getsize(os.path.join(folder, f)) for f in os.listdir(folder) if f.startswith("part-") and f.endswith(".bin"))
    if free + done < (total + part) * SECTOR:
        raise Stop(f"the backup needs {(total + part) * SECTOR >> 30} GB in {folder}, {free >> 30} GB are free")
    starts = list(range(0, total, part))
    for n, start in enumerate(starts, 1):
        count = min(part, total - start)
        path = os.path.join(folder, f"part-{start:08d}.bin")
        if not (os.path.exists(path) and os.path.getsize(path) == count * SECTOR):
            say(f"Backup: part {n} of {len(starts)}")
            edl.read(start, count, path, f"Reading part {n}")
    h = hashlib.sha256()
    with open(out + ".tmp", "wb") as o:              # one part at a time, so that 8 GB more are not needed
        for start in starts:
            path = os.path.join(folder, f"part-{start:08d}.bin")
            with open(path, "rb") as f:
                for chunk in iter(lambda: f.read(1 << 20), b""):
                    h.update(chunk)
                    o.write(chunk)
            os.remove(path)
    os.replace(out + ".tmp", out)
    with open(out + ".sha256", "w") as f:
        f.write(f"{h.hexdigest()}  emmc.bin\n")
    say(f"Backup: {out} ({total * SECTOR} bytes). Keep it: it is the only way back to what was on the device.")
    return out


def unpacked(path, folder):
    """An .img.gz as an .img next to the backup; an .img as it is."""
    if not path.endswith(".gz"):
        return path
    out = os.path.join(folder, os.path.basename(path)[:-3])
    if not os.path.exists(out):
        say(f"Unpacking {os.path.basename(path)}")
        with gzip.open(path, "rb") as src, open(out + ".tmp", "wb") as dst:
            for chunk in iter(lambda: src.read(1 << 20), b""):       # empty stretches stay holes: ~1 GB on disk
                if chunk.count(0) == len(chunk):
                    dst.seek(len(chunk), 1)
                else:
                    dst.write(chunk)
            dst.truncate()
        os.replace(out + ".tmp", out)
    return out


def check_files(image, lk2nd, splash, boot_sectors, splash_sectors):
    with open(image, "rb") as f:
        mbr = f.read(SECTOR)
    if mbr[510:] != b"\x55\xaa":
        raise Stop(f"{image} is not a disk image (no partition table inside)")
    if os.path.getsize(image) > SYSTEM_SECTORS * SECTOR:
        raise Stop(f"{image} is larger than the system partition")
    with open(lk2nd, "rb") as f:
        if f.read(8) != b"ANDROID!":
            raise Stop(f"{lk2nd} is not a boot image (lk2nd)")
    if os.path.getsize(lk2nd) > boot_sectors * SECTOR:
        raise Stop(f"{lk2nd} is larger than the boot partition")
    if splash:
        with open(splash, "rb") as f:
            if f.read(8) != b"SPLASH!!":
                raise Stop(f"{splash} is not a boot picture (thinksmart-view-debian's make-splash.py makes one)")
        if os.path.getsize(splash) > (splash_sectors - SPLASH_OFFSET) * SECTOR:
            raise Stop(f"{splash} is larger than the splash partition")


def install(args, edl, ask=input):
    os.makedirs(args.backup_dir, exist_ok=True)
    say("Reading the partition table (the device must be in EDL mode)")
    gpt_path = os.path.join(args.backup_dir, "gpt-before.bin")
    saved, edl.dry = edl.dry, False                   # reading is always real
    edl.read(0, 34, gpt_path, "Reading the partition table")
    edl.dry = saved
    with open(gpt_path, "rb") as f:
        primary = f.read()
    state, parts = classify(primary)
    say({"installed": "The device already has the partition table of this system: a new install over the old one.",
         "stock": "The device has Lenovo's partition table (Android).",
         "other": "The device has another system on the ThinkSmart View's layout."}[state])
    boot, splash_part = by_name(parts, "boot"), by_name(parts, "splash")
    image = args.image if args.dry_run and args.image.endswith(".gz") else unpacked(args.image, args.backup_dir)
    if not (args.dry_run and image.endswith(".gz")):
        check_files(image, args.lk2nd, args.splash, boot[2], splash_part[2])

    say("\nWhat happens now:")
    say(f"  1. the whole eMMC is copied to {args.backup_dir} (about 20 minutes)" if not args.skip_backup
        else "  1. NO backup (--skip-backup): what is on the device cannot be brought back")
    say("  2. lk2nd goes into `boot`" + ("" if state == "installed" else ", the partition table is replaced"))
    say("  3. the image goes into `system` (about 5 minutes)" + (", the boot picture into `splash`" if args.splash else ""))
    say("  4. the device restarts and opens its Wi-Fi setup")
    if args.dry_run:
        say("\n--dry-run: the writes below are only printed")
    elif not args.yes and ask("\nEverything on the device is replaced. Type yes to go on: ").strip().lower() != "yes":
        raise Stop("nothing written")

    full = None
    if not args.skip_backup and not args.dry_run:
        full = backup(edl, args.backup_dir)

    edl.write(boot[1], args.lk2nd, "lk2nd")
    if state != "installed":
        main, tail = blob(GPT_MAIN, GPT_MAIN_SHA), blob(GPT_BACKUP, GPT_BACKUP_SHA)
        files = []
        for name, data in (("gpt-main.bin", main), ("gpt-backup.bin", tail)):
            files.append(os.path.join(args.backup_dir, name))
            with open(files[-1], "wb") as f:
                f.write(data)
        edl.write(0, files[0], "partition table")
        edl.write(TOTAL - len(tail) // SECTOR, files[1], "partition table (second copy)")
        old = [p for p in parts.values() if p[0] == "persist"]
        _, new = parse_gpt(main)
        if full and old:
            # the old persist (calibration files of Android) lies inside the new `system`: carried over
            keep = os.path.join(args.backup_dir, "persist-original.bin")
            with open(full, "rb") as f, open(keep, "wb") as o:
                f.seek(old[0][1] * SECTOR)
                o.write(f.read(old[0][2] * SECTOR))
            edl.write(by_name(new, "persist")[1], keep, "the original persist")
    edl.write(SYSTEM_START, image, "the image")
    if args.splash:
        edl.write(splash_part[1] + SPLASH_OFFSET, args.splash, "the boot picture")
    edl.reset()
    say("\nDone. The device restarts; its screen shows a QR code: join its setup network with a phone."
        if not args.dry_run else "\n--dry-run: nothing was written.")


def restore(args, edl, ask=input):
    full = os.path.join(args.restore, "emmc.bin")
    if not os.path.exists(full) or os.path.getsize(full) != TOTAL * SECTOR:
        raise Stop(f"{full} is not a complete backup")
    with open(full + ".sha256") as f:
        want = f.read().split()[0]
    say("Checking the backup")
    if sha256(full) != want:
        raise Stop(f"{full} does not match its checksum: not written")
    if not args.yes and ask("The whole eMMC is replaced by the backup. Type yes to go on: ").strip().lower() != "yes":
        raise Stop("nothing written")
    edl.write(0, full, "the backup (about 5 minutes)")
    edl.reset()


def main(argv=None, ask=input):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--image", help="the system image (.img or .img.gz)")
    ap.add_argument("--lk2nd", help="lk2nd for this device (from the release, or thinksmart-view-debian's build-lk2nd.sh)")
    ap.add_argument("--splash", help="boot picture to put in place of the Lenovo logo (optional)")
    ap.add_argument("--backup-dir", default="thinksmart-backup", help="where the backup of the device goes")
    ap.add_argument("--skip-backup", action="store_true", help="do not copy the eMMC first (no way back)")
    ap.add_argument("--restore", metavar="DIR", help="write the backup in DIR back to the device")
    ap.add_argument("--edl", default="edl", help="the edl command (default: edl)")
    ap.add_argument("--dry-run", action="store_true", help="read the partition table, print the steps, write nothing")
    ap.add_argument("--yes", action="store_true", help="do not ask before writing")
    args = ap.parse_args(argv)
    cmd = args.edl.split()
    if not shutil.which(cmd[0]):
        ap.error(f"`{cmd[0]}` not found: install bkerler/edl (https://github.com/bkerler/edl) or give --edl")
    edl = Edl(cmd, dry=args.dry_run, ask=ask)
    try:
        if args.restore:
            restore(args, edl, ask)
        else:
            if not (args.image and args.lk2nd):
                ap.error("--image and --lk2nd are needed")
            for f in (args.image, args.lk2nd, args.splash):
                if f and not os.path.isfile(f):
                    ap.error(f"{f}: no such file")
            install(args, edl, ask)
    except Stop as e:
        say(f"install: {e}")
        return 1
    except KeyboardInterrupt:
        say("\ninstall: interrupted; run the script again to go on")
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(main())
