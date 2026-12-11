# ble.rs

**Bash Line Editor, with a Rust fast path in the works.**

`ble.rs` is an experimental fork of [ble.sh](https://github.com/akinomyoga/ble.sh). The goal is to make interactive Bash editing more responsive by moving measured bottlenecks to Rust, while keeping Bash as the shell. The name keeps the original **B**ash **L**ine **E**ditor and swaps `.sh` for `.rs`.

## Project status

The current checkout runs the inherited Bash implementation. It provides syntax highlighting, autosuggestions, menu completion, and Vi and Emacs editing modes. The Rust backend is planned. There is no Rust build step or benchmarked speedup yet.

## Development direction

- Measure end-to-end editing latency on long commands, multiline pastes, and large completion menus.
- Start with a self-contained hot path, such as filtering completion candidates after Bash has generated them. Keep shell integration in Bash and retain the existing implementation as a baseline.
- Compare behavior and latency against that baseline before deciding whether to move more of the editor to Rust.

## Try the current baseline

You'll need Bash, Git, GNU Make, and GNU awk. These commands build the fork and load it in a disposable Bash session without editing your startup files.

```bash
git clone https://github.com/royess/ble.rs.git
cd ble.rs
git config --local submodule.contrib.url https://github.com/akinomyoga/blesh-contrib.git
git submodule update --init --recursive
make
bash --noprofile --norc -i
source ./out/ble.sh
```

The submodule override points the fork's relative `contrib` URL back to the upstream repository. Run `exit` to leave the trial session.

For configuration and inherited behavior, see the [upstream README](https://github.com/akinomyoga/ble.sh#readme) and [manual](https://github.com/akinomyoga/ble.sh/wiki/Manual-%C2%A71-Introduction).

## Credits and license

Based on [ble.sh](https://github.com/akinomyoga/ble.sh) by Koichi Murase ([@akinomyoga](https://github.com/akinomyoga)) and its contributors. Licensed under the [BSD 3-Clause License](LICENSE.md).
