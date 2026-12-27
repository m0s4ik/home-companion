<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Build from source

The release bundle, on any arm64 machine with Docker, as GitHub builds the releases:

```sh
docker run --rm -v "$PWD:/src" debian:13 /src/tools/release/container.sh 0.6.0
```

Cross-compiled from an amd64 Debian 13 with the arm64 multiarch libraries:

```sh
cargo build --release --target aarch64-unknown-linux-gnu -p home-companion --no-default-features --features fbdev,gpu
cargo run -p home-companion -- --simulator          # the screen in a window on a laptop
tools/release/build-bundle.sh 0.6.0                 # the release bundle
```

There the bundle also needs the web helper built for arm64 (`WEB_HELPER=<file>`), and `npm` (Debian's package `npm`) to
fetch the board's icons, or `MDI_JS=<file>`, the `mdi.js` of `@mdi/js` 7.4.47, instead:
[packaging/README.md](../packaging/README.md#the-release-bundle).
