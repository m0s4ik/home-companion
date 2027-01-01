#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Regenerates fonts/NotoSansJP-Regular-subset.otf, the signs Inter does not have when the screen is in Japanese:
# Noto Sans JP Regular 2.004 (SIL Open Font License 1.1) with the signs of JIS X 0208, kana and full-width forms,
# 1.5 MB instead of 4.5 (Debian's fonts-noto-cjk takes 91). Needs curl and fontTools (python3 -m fontTools.subset).
#
#   tools/make-font-ja.sh
set -euo pipefail

dest="$(cd "$(dirname "$0")/.." && pwd)/fonts"
url=https://raw.githubusercontent.com/notofonts/noto-cjk/Sans2.004
sum=dff723ba59d57d136764a04b9b2d03205544f7cd785a711442d6d2d085ac5073
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

curl -fsSL -o "$work/full.otf" "$url/Sans/SubsetOTF/JP/NotoSansJP-Regular.otf"
echo "$sum  $work/full.otf" | sha256sum -c --quiet
curl -fsSL -o "$dest/NotoSansJP-LICENSE.txt" "$url/LICENSE"
python3 -I - >"$work/unicodes" <<'PY'
signs = set(range(0x3000, 0x3100)) | set(range(0xFF00, 0xFFF0)) | {0x2212}
for a in range(0xA1, 0xFF):
    for b in range(0xA1, 0xFF):
        try:
            signs.add(ord(bytes([a, b]).decode("euc_jp")))
        except UnicodeDecodeError:
            pass
print("\n".join(f"U+{c:04X}" for c in sorted(signs) if c > 0xFF))
PY
python3 -m fontTools.subset "$work/full.otf" --unicodes-file="$work/unicodes" --no-hinting --layout-features= \
    --output-file="$dest/NotoSansJP-Regular-subset.otf"
ls -l "$dest"
