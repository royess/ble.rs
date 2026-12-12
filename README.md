# ble.rs

**Bash Line Editor with an optional Rust backend.**

`ble.rs` is an experimental fork of [ble.sh](https://github.com/akinomyoga/ble.sh). The goal is to make interactive Bash editing more responsive by moving measured bottlenecks to Rust, while keeping Bash as the shell. The name keeps the original **B**ash **L**ine **E**ditor and swaps `.sh` for `.rs`.

## What runs in Rust

- On supported Linux terminals, Rust reads a bracketed paste in batches and normalizes line endings. With a matching adapter, Bash can read UTF-8 pastes in process. Rust extracts the text and byte backup directly for complete text-only packets. Both readers keep the original bytes for replay if decoding fails. The active Vi or Emacs keymap handles insertion, undo and repeat.
- Rust parses ordinary shell words, separators and literal heredoc bodies into the editor's incremental syntax tables. It can also record backslash escapes inside a complete, unquoted heredoc when the shell has enabled mixed-source parsing. It handles common arithmetic, parameter expansions, brace lists and ANSI-C quoting. With the matching Bash adapter, it can parse longer sections of mixed shell source, including arithmetic `for` headers and bracket patterns such as `${name%%[a-z]*}`. Bash checks the live grammar and aliases and resumes parsing at unsupported tokens.
- For highlighting, Rust groups words from the syntax tree and combines colors with the displayed text. With the matching adapter, Rust reads the live Bash syntax tree and attribute table directly and groups static loop and case operands. It also groups simple quoted assignments when the first component of the path is missing. A short edit inside a long quoted argument can also use Rust to recompute color transitions across the argument. Bash resolves shell variables, colors existing paths and runs custom highlighters.
- With the matching adapter, Rust measures short ASCII labels such as the multiline editing hint and parses common bold, foreground color and reset sequences. Bash renders the colors using the current terminal settings and handles labels that wrap or use other styles.
- On Bash 5.3 with the matching adapter, the plain highlighter can reuse glyphs from Rust's layout pass when a full paste contains Unicode grapheme clusters. It checks the current locale, control-character representations and rendering callbacks before reusing the glyphs.
- Rust lays out long spans of text using ble.sh's character widths, tab stops, wrapping and emoji settings. With the matching Bash adapter, a full multiline paste can also use the terminal's relative cursor movements to keep the right prompt visible. It handles supported combining marks and ZWJ emoji sequences. On a full paste with the stock width and grapheme functions, it can also lay out pairs of regional indicators such as 🇯🇵, and text or emoji presentation selectors such as those in ✈︎ and ⚠️. With the matching Bash adapter, a paste can mix presentation selectors and characters above U+FE0F. Rust identifies which base widths the editor needs, and Bash supplies them in display order. For a complete multiline paste under 1,024 characters, Rust can lay out ASCII from 256 characters and text with many multibyte characters from 128. In extended-grapheme mode, spacing marks such as Thai ำ share a display cell with their base. Rust also groups Indic conjuncts when the active Bash Unicode tables enable that rule.
- When Tab completion produces many candidates, Rust packs their names and quoted insertions and computes their common prefix. Bash still generates the candidates and runs the selected command.

The editor chooses the backend automatically. Bash handles ordinary keystrokes, unsupported inputs and installations without the helper. Native syntax processing, text layout and completion require Bash 4.4 or later.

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

On Linux, a C compiler and matching Bash development headers discoverable through `pkg-config bash` also build `ble-native-scope.so`. This adapter lets the editor check Bash's live variable table and find registered syntax and highlighting hooks during a large paste. With Rust available at build time, it also extracts text from large UTF-8 buffers for the Bash parser and filename highlighter using their current character offsets. On a fresh paste, the adapter can run the Rust literal command parser in the current Bash process and fill only nonempty syntax records. This also covers short commands with a single multiline quoted argument from 256 characters onward. Rust can also read the syntax tree directly and replace the word color layer after validating the new colors. For quoted arguments of at least 65,536 characters, it can copy changed entries from the Rust parser into Bash's syntax tables. When a small edit changes a long quoted argument, the adapter can shift existing Bash arrays in place and clear obsolete word colors. If an edit moves the remaining text to different screen rows while preserving its columns, Rust can translate those cached positions in a batch. It loads only in the exact Bash executable used for the build. Other Bash builds use the shell's usual parser and variable access for these operations. For a long literal argument, Rust identifies which quoted segments determine the filename highlighter's regex captures. If a single pair of quotes encloses the argument, only the final literal character or escape is needed for the nested captures. The adapter restores the full captures before Bash evaluates the word and checks the filesystem.

For full pastes of 256 to 262,144 characters on Bash 5.2 or later, the adapter can run the Rust layout engine in the shell process. Short multiline pastes can reuse the loaded adapter for syntax coloring and tree traversal. Rust also decodes literal double-quoted arguments while Bash handles parameter expansions. It stages cursor positions, display glyphs, plain glyphs and changed indices together. Unsupported inputs use the standalone helper.

During redraw the adapter also copies large, densely indexed glyph arrays directly between editor layers. For color updates of at least 16,384 characters, it can stream the three color tables to Rust. A full paste streams whole tables, and a subsequent edit can stream just the affected range. When a short edit recolors a long argument and its terminal styles are cached, Rust can compose the highlighted glyphs directly from the Bash arrays in the same process. With the standard highlight layers, Rust can also restore cached styles to changed glyphs in a batch, including newlines beside a right prompt. On Bash 5.1 or later, the filename highlighter can reuse a word far into a large buffer after Rust verifies its range against the current source.

In the trial session, use `bleopt native_backend=bash` to select Bash and `bleopt native_backend=auto` to re-enable the helper. Run `exit` to leave the session.

## Reproduce the measurements

Run `python3 memo/benchmark/interactive.py out` on Linux after building the helper. A paste measurement ends when the last line is visible and the editor responds to a follow-up key. The benchmark verifies the entire buffer and cursor position, including the original suffix for a paste in the middle of a command. It also times Tab completion, `cd` and `ls` in a directory with 10,000 files and 3,000 subdirectories.

With one build directory, each round rotates two Bash runs and one native run in fresh terminal sessions. Supply two directories to compare revisions with their default backends, including an earlier Rust-enabled build. This example compares a block of commands, a paste in the middle of a command, and 160 lines from the editor's own shell source.

```bash
python3 memo/benchmark/interactive.py /path/to/previous/out out \
  --rounds 3 --scenario paste --scenario middle --scenario source
```

Use `--scenario queued` to send the next keystroke together with the end of the paste. Use `--scenario paced` to send a paste in two pieces with a 60 ms gap. The reported time includes that gap.

`python-c-short` pastes a 13-line Python snippet that groups files by extension. The entire program fits in one single-quoted `python3 -c` argument under 1 KiB. `python-c-short-first` sends the same bytes as soon as the first prompt appears in a new shell. The regular case waits for one shell command to finish first. Both measure through the next editing key, before Python starts. Use `python-c-short-paced` to split the same paste after 280 command bytes with a 60 ms gap.

For first-prompt measurements, use `--scenario python-c-short-first --install-cache cold` to start each sample with an empty installation cache. Use `--install-cache warm` to generate the keymap and Readline bindings in a separate shell before each sample. Both modes time a fresh shell with its own home. The default uses the cache already present in the supplied build.

`python-c-short-double` puts the same 13 lines in a single double-quoted argument and escapes the embedded Python quotation marks. `python-c-short-tabs` uses a literal tab at each indentation level. `python-heredoc-short` pastes the space-indented snippet in a `python3 - <<'PY'` command.

`python-c-argv` pastes a seven-line `python3 -c` program followed by two filename arguments. The second filename contains a space. This exercises the editor returning from the quoted Python source to ordinary shell arguments.

Use `python-c-short-rprompt`, `python-c-rprompt` and `python-c-double-rprompt` to replay the same programs with a visible right prompt. Use `--scenario python-contextlib-c-double-rprompt` to paste the installed Python standard library's entire `contextlib` module into a single double-quoted argument with the right prompt visible.

On Bash 4 or later, use `--scenario python-c-short-calibrating` to send the same paste when the editor begins its first idle sleep calibration. The calibrator yields to pending input between timing samples and retries the interrupted round when the editor is idle again. Each fresh shell signals the start of calibration through the PTY.

Three larger cases paste the same 391-line Python program in one shell command. `python-c` uses a single-quoted argument, `python-c-double` uses a double-quoted argument with escaped quotation marks, and `python-heredoc` uses a quoted heredoc.

`python-c-status` pastes a single double-quoted `python3 -c` command that prints 160 job statuses. The job names include CJK characters, and symbols such as ⚠️ and ✈︎ use Unicode variation selectors. This exercises terminal layout inside a Python argument with little shell syntax. `python-c-status-mixed` uses the same 160 jobs with supplementary characters, ZWJ sequences and presentation selectors, including 🚀, 👩‍💻 and 🛰️.

`python-c-status-hangul` pastes the same report with Korean status labels. Some use precomposed syllables and one uses separate Hangul letters (jamo). The Rust layout worker groups the letters into display cells and uses Bash's width for the first letter of each syllable.

`python-c-status-short` pastes a 12-job report with Chinese status messages. `python-c-status-thai` uses 160 Thai status messages, including words with the spacing mark ำ. `python-c-status-indic` pastes 16 Hindi job statuses with Devanagari consonants, linkers and combining marks.

Three cases paste the full `memo/benchmark/test_paste.py` script, including Unicode text and embedded shell snippets. `python-source` uses a quoted heredoc. `python-source-c` uses `shlex.quote` to pass the script as one `python3 -c` argument. `python-source-c-double` passes the same bytes in a double-quoted argument with shell metacharacters escaped and exclamation marks quoted separately for interactive Bash. All three use the same terminal and buffer checks as the generated cases.

`python-driver-c` and `python-driver-c-double` paste the benchmark driver itself as a single argument exceeding 15 KB. A leading Python assignment supplies the script path normally provided by `__file__`. Its apostrophes exercise an early join in the `shlex.quote` version.

For a larger paste, compare `--scenario python-dataclasses-c-double` and `--scenario python-dataclasses-heredoc`. Both use the installed Python standard library's entire `dataclasses` module. The first passes the source to `python3 -c` in a double-quoted argument. The second feeds it to `python3 -` through a quoted heredoc. Use the same Python interpreter for both builds so the source bytes match. The benchmark verifies the buffer and cursor after the next keypress, before executing the command.

`--scenario python-mock-c-double` uses the full `unittest.mock` module in a single double-quoted argument. On CPython 3.14 the program exceeds 100 KB.

Use `--scenario python-json-encoder-heredoc` for a command with an unquoted heredoc. Bash expands `${BENCH_LEVEL:-3}` and passes the standard library's JSON string encoder, including its backslashes, to Python. The timed replay ends while the command is still editable.

Two cases time a second paste after the editor has displayed the full `dataclasses` command. `python-c-after-dataclasses` appends a new 13-line Python command. `python-c-in-dataclasses` inserts that snippet just before the existing argument's closing quote. Both verify the complete buffer and cursor after each paste.

`--scenario python-c-in-contextlib` performs the same insertion in the standard library's `contextlib` source. On CPython 3.14 the source fits in a single double-quoted shell token. Use `--scenario python-c-in-contextlib-start` to insert just after its opening quote and measure the cost of moving the remaining text down the screen.

```bash
python3 memo/benchmark/interactive.py out --rounds 5 \
  --scenario python-c-short --scenario python-heredoc-short --scenario python-c-short-first --scenario python-c --scenario python-c-double --scenario python-heredoc \
  --scenario python-source --scenario python-source-c --scenario python-source-c-double --scenario python-driver-c --scenario python-driver-c-double
```

The tab-separated output reports the baseline, control and modified times in seconds for the paired comparison used by [fast-anything](https://github.com/EL4CTEO/fast-anything).

Use `--scenario source-array` to paste the editor's 100-line emoji data file. Its indexed array includes numeric values and quoted strings.

Use `--scenario quoted-options` to replay 32 synthetic shell commands with distinct unset variables and repeated quoted positional parameters. This exercises both the first expansion of each name and later reads from the highlighter's cache.

Use `--scenario quoted-assignments` to time literal strings, quoted paths and escaped whitespace in assignments. Use `--scenario conditional-words` to check the cost of resolving variable names that also occur as locals in the highlighter.

Use `--scenario graphemes-flags` to paste a quoted heredoc with flag pairs, an unpaired regional indicator, combining accents, CJK text and ZWJ emoji.

Use `--scenario source-large` to paste the first 2,200 lines of `lib/keymap.vi.sh`, including its Japanese comments. This opt-in case exercises parser fallback beyond 65,536 characters and measures readiness for the next key. Use `--scenario source-stress` for the first 4,571 lines of the same file (150 KiB), with up to four minutes to repaint.

To see where a paste spends its time on Bash 5 or later, profile one build in its default configuration. The columns time the parser, syntax highlighting, text layout, edit-buffer replacement and the full textarea render during the same paste-to-ready interval. The profiler installs syntax probes when the editor loads its syntax module. A first-prompt paste that finishes before that module loads records zero syntax time. Render time includes work done by the parser, highlighter and layout during redraw, so these columns overlap. The elapsed time also includes terminal I/O and key handling. Use the regular benchmark for speedup comparisons, since the probes add overhead.

For multiline Python commands, `native_read_s` measures the time the native paste reader spends reading and decoding the terminal packet. `native_dispatch_s` measures delivery of that packet to the editor's paste widget, including the buffer edit. Each column reads zero when that path is unused.

Three terminal-side intervals add up to `elapsed_s`. `write_input_s` covers sending the paste bytes, including any wait for the terminal to accept them. `wait_for_marker_s` runs from the last write until the benchmark sees the final line in the terminal output. `followup_key_s` measures how long the editor then takes to answer the bound key that captures the buffer and cursor. The editor can already be processing input while the benchmark is writing.

```bash
python3 memo/benchmark/interactive.py out --profile-paste --rounds 3 \
  --scenario source --scenario python-c-short --scenario python-c-short-first \
  --scenario python-c-status-mixed --scenario python-dataclasses-c-double
```

For configuration and inherited behavior, see the [upstream README](https://github.com/akinomyoga/ble.sh#readme) and [manual](https://github.com/akinomyoga/ble.sh/wiki/Manual-%C2%A71-Introduction).

## Credits and license

Based on [ble.sh](https://github.com/akinomyoga/ble.sh) by Koichi Murase ([@akinomyoga](https://github.com/akinomyoga)) and its contributors. Licensed under the [BSD 3-Clause License](LICENSE.md).
