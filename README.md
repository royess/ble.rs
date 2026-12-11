# ble.rs

**Bash Line Editor with an optional Rust backend.**

`ble.rs` is an experimental fork of [ble.sh](https://github.com/akinomyoga/ble.sh). The goal is to make interactive Bash editing more responsive by moving measured bottlenecks to Rust, while keeping Bash as the shell. The name keeps the original **B**ash **L**ine **E**ditor and swaps `.sh` for `.rs`.

## What runs in Rust

- Large bracketed pastes use Rust to normalize buffered input and recognize the end of the paste. Bash inserts the result through the active Vi or Emacs keymap.
- Rust lays out long spans of text, computing cursor positions, wraps, tab stops and glyphs for the base highlighting layer. It uses ble.sh's configured character widths for supported Unicode text. Bash handles complex grapheme clusters.
- When Tab completion produces many candidates, Rust packs their names and quoted insertions and computes their common prefix. Bash still generates the candidates and runs the selected command.

The editor chooses the backend automatically. Small edits, unsupported inputs, and installations without the helper use Bash. Native text layout and completion require Bash 4.4 or later.

## Build and try it

You'll need Bash, Git, GNU Make, and GNU awk. Install Rust 1.74 or later with Cargo to build the native helper. These commands build the fork and load it in a disposable Bash session without editing your startup files.

```bash
git clone https://github.com/royess/ble.rs.git
cd ble.rs
git config --local submodule.contrib.url https://github.com/akinomyoga/blesh-contrib.git
git submodule update --init --recursive
make NATIVE=yes
bash --noprofile --norc -i
source ./out/ble.sh
```

The submodule override points the fork's relative `contrib` URL back to the upstream repository. The build puts the helper at `out/bin/ble-native`. A plain `make` detects Cargo automatically. The resulting installation runs without a Rust toolchain.

In the trial session, use `bleopt native_backend=bash` to select Bash and `bleopt native_backend=auto` to re-enable the helper. Run `exit` to leave the session.

## Reproduce the measurements

Run `python3 memo/benchmark/interactive.py out` on Linux after building the helper. It times pastes until their last line is displayed, times Tab completion until the menu appears, and measures running `cd` and `ls` separately. Its test directory contains 10,000 files and 3,000 subdirectories.

Each round rotates a Bash baseline, a second Bash run to measure noise, and a native run in fresh terminal sessions. The tab-separated output gives the three elapsed times in seconds for the paired comparison used by [fast-anything](https://github.com/EL4CTEO/fast-anything).

For configuration and inherited behavior, see the [upstream README](https://github.com/akinomyoga/ble.sh#readme) and [manual](https://github.com/akinomyoga/ble.sh/wiki/Manual-%C2%A71-Introduction).

## Credits and license

Based on [ble.sh](https://github.com/akinomyoga/ble.sh) by Koichi Murase ([@akinomyoga](https://github.com/akinomyoga)) and its contributors. Licensed under the [BSD 3-Clause License](LICENSE.md).
