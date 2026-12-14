#!/usr/bin/env python3
"""Time Bash vs. Rust in one build, or compare two builds, in a Bash PTY."""

import argparse
from contextlib import contextmanager
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import shlex
import shutil
import signal
import struct
import subprocess
import tempfile
import termios
import time


PROMPT = b"BENCH-work>"
PASTE_START = b"\x1b[200~"
PASTE_END = b"\x1b[201~"
REPO_ROOT = Path(__file__).resolve().parents[2]
PYTHON_SOURCE = (REPO_ROOT / "memo/benchmark/test_paste.py").read_bytes()
# Python -c supplies no __file__. Let the pasted driver locate its fixtures.
PYTHON_DRIVER = b"__file__ = 'memo/benchmark/interactive.py'\n" + Path(__file__).read_bytes()

# A complete clipboard-sized command with one literal Python argument.
PYTHON_SHORT = b"""from collections import Counter
from pathlib import Path

counts = Counter()
sizes = Counter()
for path in Path(".").iterdir():
    if path.is_file():
        suffix = path.suffix or "(none)"
        counts[suffix] += 1
        sizes[suffix] += path.stat().st_size

for suffix, count in counts.most_common():
    print(f"{suffix:12} {count:6} {sizes[suffix]:10}")
"""

# All three shell quoting forms pass the same program to Python.
PYTHON_PROGRAM = (
    b"rows = [\n"
    + b"".join(f'    ("sensor-{i % 16:02d}", {i}),\n'.encode("ascii") for i in range(384))
    + b"]\n\ntotals = {}\n"
      b"for name, value in rows:\n"
      b"    totals[name] = totals.get(name, 0) + value\n"
      b"print(sorted(totals.items()))\n"
)


def multiline(body, *, comment_marker=False, marker=b"TAILENDPASTE"):
    # A final shell comment keeps single-command fixtures executable as written.
    last_line = (b"\n# " if comment_marker else b"\n") + marker + b" "
    return (PASTE_START + body + last_line + PASTE_END, marker)


def bash_double_quote(source):
    escaped = re.sub(rb'(["\\$`])', rb'\\\1', source)
    # Older interactive Bash versions also scan multiline input for history
    # expansion. Spell ! as an adjacent ANSI-C string without a history marker.
    return b'"' + escaped.replace(b"!", br'''"$'\x21'"''') + b'"'


def status_program(symbols, count=160):
    rows = "".join(f'    ("作业-{i:03}", "{symbols[i % len(symbols)]}"),\n' for i in range(count))
    program = f"statuses = [\n{rows}]\nfor job, status in statuses:\n    print(status, job)\n"
    return program.encode("utf-8")


PYTHON_SHORT_PASTE = multiline(b"python3 -c '" + PYTHON_SHORT + b"'", comment_marker=True)
PYTHON_SHORT_TABS = re.sub(rb"(?m)^(?:    )+", lambda m: b"\t" * (len(m[0]) // 4), PYTHON_SHORT)
STATUS_SYMBOLS = ("⚠️", "✈︎", "✅", "❤️")
PYTHON_STATUS_REPORT = status_program(STATUS_SYMBOLS)
PYTHON_MIXED_STATUS_REPORT = status_program(("🚀", "⚠️", "👩‍💻", "✈︎", "🛰️"))
# The last Korean status spells 오류 with separate jamo.
PYTHON_HANGUL_STATUS_REPORT = status_program(("대기", "처리 중", "완료", "오류"))
PYTHON_COMPACT_STATUS_REPORT = status_program((
    "订单等待确认，正在检查收货信息。", "处理完成，已经发送结果通知。",
    "库存不足，请稍后重试。", "地址格式有误，请核对后重新提交。",
), 12)
PYTHON_THAI_STATUS_REPORT = status_program(("กำลังดำเนินการ", "รอตรวจสอบสถานะ", "ทำรายการสำเร็จ"))
PYTHON_INDIC_STATUS_REPORT = status_program(("अनुरोध की स्थिति", "उत्तर की प्रतीक्षा", "कार्य पूरा हुआ", "पुष्टि आवश्यक है"), 16)
PYTHON_PREFILLS = {}
PREFILL_MARKER = b"PYTHONPREFILLREADY"

SCENARIOS = {
    "paste": (b"\x1b[200~" + b"echo word value\n" * 512 + b"TAILENDPASTE \x1b[201~", b"TAILENDPASTE"),
    # Distinct unset names exercise cold expansion caches. Repeated positional
    # parameters share those caches across command groups.
    "quoted-options": multiline(b"".join(
        b'worker_%d "$OPTION_%d" "$ARG_%d" "$@" "$1" "$2" "$*"\n' % (i, i, i)
        for i in range(32)), comment_marker=True),
    "quoted-assignments": multiline(
        b"""local message='no file' file="dir/child" blank=$' \\t' label='$literal'\n""" * 20,
        comment_marker=True),
    # These names overlap locals in the syntax painter.
    "conditional-words": multiline(
        b"if [[ $cmd && $type && $rex && $index ]]; then echo ok; fi\n" * 20,
        comment_marker=True),
    "heredoc": (b"\x1b[200~cat <<'EOF'\n" + b"The quick brown fox jumps over the lazy dog.\n" * 450
                + b"EOF\nTAILENDPASTE \x1b[201~", b"TAILENDPASTE"),
    "chinese": (b"\x1b[200~cat <<'EOF'\n" + "这是中文测试。\n".encode() * 512
                + b"EOF\nTAILENDPASTE \x1b[201~", b"TAILENDPASTE"),
    "python-c-short": PYTHON_SHORT_PASTE,
    "python-c-argv": multiline(
        b"python3 -c 'import sys\n"
        b"from pathlib import Path\n\n"
        b"for name in sys.argv[1:]:\n"
        b"    path = Path(name)\n"
        b"    if path.is_file():\n"
        b"        print(name, len(path.read_bytes().splitlines()))\n"
        b"' README.md \"notes copy.txt\"", comment_marker=True),
    "python-c-short-paced": PYTHON_SHORT_PASTE,
    "python-c-short-double": multiline(b"python3 -c " + bash_double_quote(PYTHON_SHORT), comment_marker=True),
    "python-c-short-tabs": multiline(b"python3 -c '" + PYTHON_SHORT_TABS + b"'", comment_marker=True),
    "python-heredoc-short": multiline(b"python3 - <<'PY'\n" + PYTHON_SHORT + b"PY", comment_marker=True),
    "python-c-short-first": PYTHON_SHORT_PASTE,
    "python-c-short-calibrating": PYTHON_SHORT_PASTE,
    "python-c": multiline(b"python3 -c '" + PYTHON_PROGRAM + b"'", comment_marker=True),
    "python-c-double": multiline(
        b"python3 -c " + bash_double_quote(PYTHON_PROGRAM), comment_marker=True),
    "python-c-status": multiline(b"python3 -c " + bash_double_quote(PYTHON_STATUS_REPORT), comment_marker=True),
    "python-c-status-mixed": multiline(b"python3 -c " + bash_double_quote(PYTHON_MIXED_STATUS_REPORT), comment_marker=True),
    "python-c-status-hangul": multiline(b"python3 -c " + bash_double_quote(PYTHON_HANGUL_STATUS_REPORT), comment_marker=True),
    "python-c-status-short": multiline(b"python3 -c " + bash_double_quote(PYTHON_COMPACT_STATUS_REPORT), comment_marker=True),
    "python-c-status-thai": multiline(b"python3 -c " + bash_double_quote(PYTHON_THAI_STATUS_REPORT), comment_marker=True),
    "python-c-status-indic": multiline(b"python3 -c " + bash_double_quote(PYTHON_INDIC_STATUS_REPORT), comment_marker=True),
    "python-heredoc": multiline(b"python3 - <<'PY'\n" + PYTHON_PROGRAM + b"PY", comment_marker=True),
    "python-source": multiline(
        b"PYTHONPATH=memo/benchmark python3 - out <<'BLE_PYTHON_SOURCE'\n"
        + PYTHON_SOURCE + (b"" if PYTHON_SOURCE.endswith(b"\n") else b"\n") + b"BLE_PYTHON_SOURCE", comment_marker=True),
    "python-source-c": multiline(
        b"PYTHONPATH=memo/benchmark python3 -c " + shlex.quote(PYTHON_SOURCE.decode("utf-8")).encode("utf-8")
        + b" out", comment_marker=True),
    "python-source-c-double": multiline(
        b"PYTHONPATH=memo/benchmark python3 -c " + bash_double_quote(PYTHON_SOURCE) + b" out", comment_marker=True),
    "python-driver-c": multiline(
        b"python3 -c " + shlex.quote(PYTHON_DRIVER.decode("utf-8")).encode("utf-8") + b" --help", comment_marker=True,
        marker=f"DRIVER-PASTE-{len(PYTHON_DRIVER)}".encode()),
    "python-driver-c-double": multiline(
        b"python3 -c " + bash_double_quote(PYTHON_DRIVER) + b" --help", comment_marker=True,
        marker=f"DRIVER-PASTE-{len(PYTHON_DRIVER)}".encode()),
    "unique": multiline(b"".join(f"echo line-{i} part-{i} value-{i}\n".encode() for i in range(256))),
    "file-args": multiline(b"".join(f"echo file{i:05} missing{i:05}\n".encode("ascii") for i in range(256))),
    "middle": multiline(b"echo word value\n" * 512),
    "queued": multiline(b"echo word value\n" * 512),
    "paced": multiline(b"echo word value\n" * 512),
    "graphemes": multiline("请检查界面宽度，混合 e\u0301 和 👩‍💻 以及 UTF-8。\n".encode() * 160),
    "graphemes-flags": multiline(b"cat <<'LOG'\n"
                               + "界 e\u0301 👩‍💻 🇯🇵 A🇦🇧🇨🇩 Z🇪\n".encode() * 90 + b"LOG",
                               comment_marker=True),
    # Isolate conditional operand painting from mixed real-source replays.
    "source-conditions": multiline(
        b"[[ $_ble_edit_ind == *foo* && $unbound != ?a && $_ble_attached ]]\n" * 100,
        comment_marker=True),
    "source": multiline(b"".join((REPO_ROOT / "lib/keymap.emacs.sh")
                                 .read_bytes().splitlines(keepends=True)[:160])),
    # Vi completion setup includes variable assignments, first options,
    # quoted paths with spaces and arguments containing path separators.
    "source-bindings": multiline(b"".join((REPO_ROOT / "lib/keymap.vi.sh")
                                          .read_bytes().splitlines(keepends=True)[312:368]), comment_marker=True),
    "source-large": multiline(b"".join((REPO_ROOT / "lib/keymap.vi.sh")
                                       .read_bytes().splitlines(keepends=True)[:2200]), comment_marker=True),
    "source-stress": multiline(b"".join((REPO_ROOT / "lib/keymap.vi.sh")
                                        .read_bytes().splitlines(keepends=True)[:4571]), comment_marker=True),
    "source-array": multiline((REPO_ROOT / "src/canvas.emoji.sh").read_bytes(), comment_marker=True),
    "cd-tab": (b"cd wide/\t", b"dir00001"),
    "ls-tab": (b"ls wide/\t", b"dir00001"),
    "cd": (b"cd wide\r", b"BENCH-wide>"),
    "ls": (b"ls wide\r", b"file09999.*" + PROMPT),
}
# Exercise the same input with fewer columns available for editing.
SCENARIOS.update({case + "-rprompt": SCENARIOS[case] for case in ("python-c-short", "python-c", "python-c-double")})


def wait_for(fd, pattern, *, timeout=60):
    """Wait for visible output, answering the terminal queries ble.sh sends."""
    output = bytearray()
    deadline = time.monotonic() + timeout
    while (remaining := deadline - time.monotonic()) > 0:
        if not select.select([fd], [], [], remaining)[0]:
            break
        chunk = os.read(fd, 65536)
        if not chunk:
            break
        recent = output[-3:] + chunk  # a four-byte query can straddle reads
        for query, reply in [(b"\x1b[6n", b"\x1b[1;1R"), (b"\x1b[>c", b"\x1b[>0;1;0c")]:
            if count := recent.count(query):
                os.write(fd, reply * count)
        output.extend(chunk)
        if re.search(pattern, output, re.DOTALL):
            return
    raise RuntimeError(f"waiting for {pattern!r}, last output {output[-250:]!r}")


@contextmanager
def bash_session(work, home, init, *, locale="C.UTF-8"):
    """Open an interactive Bash in a fresh home and reap it after the replay."""
    rc = home / "bashrc"
    rc.write_text(init)
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(work)
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
        os.execvpe("bash", ["bash", "--noprofile", "--rcfile", str(rc), "-i"], {
            "HOME": str(home), "PATH": os.environ["PATH"], "TERM": "xterm-256color",
            "LC_ALL": locale, "XDG_RUNTIME_DIR": str(home),
            "INPUTRC": "/dev/null", "HISTFILE": "/dev/null",
        })
    try:
        yield fd
    finally:
        os.kill(pid, signal.SIGKILL)
        os.close(fd)
        os.waitpid(pid, 0)


PASTE_PHASES = {
    "parser": "ble/syntax/parse",
    "highlight": "ble/highlight/layer:syntax/update",
    "layout": "ble/textmap#update",
    "buffer_edit": "ble-edit/content/replace",
    "render": "ble/textarea#render",
}
# Older builds and the Bash reader can replay the same paste without these.
NATIVE_INPUT_PHASES = {
    "native_read": "ble/decode/.read-terminal-paste",
    "native_dispatch": "ble/widget/bracketed-paste/consume-native",
}
# Consecutive intervals observed by the PTY driver, using one monotonic clock.
PTY_PHASES = ("write_input", "wait_for_marker", "followup_key")


def phase_probes():
    init = 'exec {benchmark_fd}> "$HOME/phases"\n'
    syntax_probes = []
    for label, fn in {**PASTE_PHASES, **NATIVE_INPUT_PHASES}.items():
        probe = f"""ble/function#copy {fn} benchmark/{label} || exit 1
function {fn} {{
  local benchmark_started=$EPOCHREALTIME
  benchmark/{label} "$@"
  local benchmark_status=$?
  builtin printf '%s %s %s\\n' {label} "$benchmark_started" "$EPOCHREALTIME" >&"$benchmark_fd"
  return "$benchmark_status"
}}
"""
        if label in ("parser", "highlight"):
            syntax_probes.append(probe)
        elif label in NATIVE_INPUT_PHASES:
            init += f"if ble/is-function {fn}; then\n{probe}fi\n"
        else:
            init += probe
    # The first paste may finish before idle loading of the syntax module.
    # Register its probes at load time to preserve the editor's startup path.
    return (init + "function benchmark/install-syntax-probes {\n" + "".join(syntax_probes) +
            "}\nble-import lib/core-syntax -C benchmark/install-syntax-probes || exit 1\n")


def write_all(fd, data):
    while data:
        data = data[os.write(fd, data):]


def measure(work, home, build, scenario, backend=None, *, phases=None):
    init = f"PS1='START>'\nsource {shlex.quote(str(build))} --norc || exit 1\n"
    if scenario.endswith("-rprompt"):
        init += "bleopt prompt_rps1=right || exit 1\n"
    if backend is not None:
        init += f"bleopt native_backend={backend} || exit 1\n"
    if phases is not None:
        init += phase_probes()
    during_calibration = scenario == "python-c-short-calibrating"
    if during_calibration:
        init += r"""
ble/function#copy ble/util/msleep/calibrate benchmark/calibrate || exit 1
function ble/util/msleep/calibrate {
  if [[ ! ${benchmark_calibrating-} ]]; then
    benchmark_calibrating=1
    builtin printf '\e]2;BENCH-CALIBRATING\a' > /dev/tty
  fi
  benchmark/calibrate "$@"
}
"""
    payload, marker = SCENARIOS[scenario]
    is_paste = payload.startswith(PASTE_START)
    if is_paste:
        # A bound follow-up key distinguishes a painted frame from a shell
        # that can actually accept the next edit. Capture the buffer verbatim.
        init += """
function ble/widget/benchmark-ready {
  printf '%s' "$_ble_edit_str" > "$HOME/received"
  printf '%s' "$_ble_edit_ind" > "$HOME/cursor"
  printf 'BENCH-PASTE-READY' > /dev/tty
}
ble-bind -m emacs -f 'C-x C-g' benchmark-ready || exit 1
"""
    if scenario == "python-c-in-contextlib-start":
        init += "ble-bind -m emacs -f 'C-x C-v' beginning-of-text || exit 1\n"
    with bash_session(work, home, init) as fd:
        wait_for(fd, b"BENCH-CALIBRATING" if during_calibration else b"START>")
        if scenario != "python-c-short-first" and not during_calibration:
            # Start the regular scenarios after a command has completed.
            os.write(fd, b"PS1='BENCH-${PWD##*/}>'\r")
            wait_for(fd, PROMPT)
        if scenario == "file-args":
            # The fixture directory contains file00000..file09999.
            os.write(fd, b"cd wide\r")
            wait_for(fd, b"BENCH-wide>")
        prefix = suffix = b""
        if scenario == "middle":
            prefix, suffix = b"echo ", b" old-tail"
            # Start with a real command and move the cursor between its words.
            os.write(fd, prefix + suffix + b"\x01" + b"\x06" * len(prefix) + b"\x18\x07")
            wait_for(fd, b"BENCH-PASTE-READY")
            assert (home / "received").read_bytes() == prefix + suffix
            assert int((home / "cursor").read_text()) == len(prefix)
        if scenario in PYTHON_PREFILLS:
            prefix, suffix = PYTHON_PREFILLS[scenario]
            write_all(fd, PASTE_START + prefix + suffix + PASTE_END)
            wait_for(fd, PREFILL_MARKER)
            if scenario == "python-c-in-contextlib-start":
                movement = b"\x18\x16" + b"\x06" * len(prefix.decode())
            else:
                movement = b"\x02" * len(suffix.decode())
            os.write(fd, movement + b"\x18\x07")
            wait_for(fd, b"BENCH-PASTE-READY")
            assert (home / "received").read_bytes() == prefix + suffix
            assert int((home / "cursor").read_text()) == len(prefix.decode())
        following = b"z" if scenario == "queued" else b""
        chunks = [payload + following]
        if scenario in ("paced", "python-c-short-paced"):
            # The short case resumes an incomplete native packet; its first
            # 280 body bytes exceed the reader's 256-byte partial threshold.
            mid = len(PASTE_START) + 280 if scenario == "python-c-short-paced" else len(payload) // 2
            chunks = [payload[:mid], payload[mid:]]
        if phases is not None:
            wall_start = time.time()
        start = time.monotonic()
        for index, chunk in enumerate(chunks):
            if index:
                time.sleep(0.060)
            write_all(fd, chunk)
        if phases is not None:
            sent = time.monotonic()
        wait_for(fd, marker, timeout=240 if scenario == "source-stress" else 60)
        if is_paste:
            if phases is not None:
                visible = time.monotonic()
            os.write(fd, b"\x18\x07")
            wait_for(fd, b"BENCH-PASTE-READY")
        finished = time.monotonic()
        elapsed = finished - start
        if phases is not None:
            wall_end = time.time()
            if is_paste:
                phases.update(write_input=sent - start, wait_for_marker=visible - sent,
                              followup_key=finished - visible)
            for sample in (home / "phases").read_text().splitlines():
                label, entered, exited = sample.split()
                phases[label] += max(0.0, min(float(exited), wall_end) - max(float(entered), wall_start))
        if is_paste:
            expected = payload[len(PASTE_START):-len(PASTE_END)].replace(b"\r\n", b"\n").replace(b"\r", b"\n")
            cursor = int((home / "cursor").read_text())
            inserted = prefix + expected + following
            if (home / "received").read_bytes() != inserted + suffix or cursor != len(inserted.decode()):
                raise ValueError(f"{scenario}: pasted text or cursor differs from the input")
        return elapsed


def measure_with_cache(work, home, build, scenario, backend=None, *, phases=None, install_cache):
    if install_cache == "existing":
        return measure(work, home, build, scenario, backend, phases=phases)

    # An out/ build keeps generated keymaps and Readline binders beside ble.sh.
    # Isolate those files even when the supplied build has already been used.
    with tempfile.TemporaryDirectory() as install:
        out = Path(install) / "out"

        def skip_install_state(directory, names):
            if Path(directory) == build.parent:
                return set(names).intersection(("cache.d", "cache", "run", "state.d"))
            return set()

        shutil.copytree(build.parent, out, symlinks=True, ignore=skip_install_state)
        if install_cache == "warm":
            with tempfile.TemporaryDirectory() as warm_home:
                measure(work, Path(warm_home), out / "ble.sh", "python-c-short-first", backend)
        return measure(work, home, out / "ble.sh", scenario, backend, phases=phases)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("modified", type=Path, nargs="?",
                        help="second build (omit to compare Bash and Rust in the same build)")
    parser.add_argument("--rounds", type=int, default=3)
    library_cases = {
        "python-dataclasses-c-double": "dataclasses",
        "python-dataclasses-heredoc": "dataclasses",
        "python-json-encoder-heredoc": "json.encoder",
        "python-c-after-dataclasses": "dataclasses",
        "python-c-in-dataclasses": "dataclasses",
        "python-c-in-contextlib": "contextlib",
        "python-c-in-contextlib-start": "contextlib",
        "python-contextlib-c-double-rprompt": "contextlib",
        "python-mock-c-double": "unittest.mock",
    }
    parser.add_argument("--scenario", choices=(*SCENARIOS, *library_cases), action="append")
    parser.add_argument("--profile-paste", action="store_true",
                        help="time parsing, highlighting, layout, buffer edits and rendering (one build, Bash 5+)")
    parser.add_argument("--install-cache", choices=("existing", "cold", "warm"), default="existing",
                        help="use the supplied install cache, start each sample with an empty copy, "
                             "or prime that copy in a separate shell before timing")
    args = parser.parse_args()
    builds = [(path.resolve() / "ble.sh") for path in (args.baseline, args.baseline, args.modified or args.baseline)]
    backends = (None, None, None) if args.modified else ("bash", "bash", "auto")
    # Calibration targets a specific idle task. The large source
    # replays can take tens of seconds on the reference build. They are opt-in.
    default_cases = [name for name in SCENARIOS if name not in ("python-c-short-calibrating", "python-c-short-paced", "source-large", "source-stress")]
    scenarios = args.scenario or default_cases
    for name, module in library_cases.items():
        if name not in scenarios:
            continue
        import importlib
        import inspect
        try:
            library = importlib.import_module(module)
            source = inspect.getsource(library).encode("utf-8")
            if name == "python-json-encoder-heredoc":
                # Replay the module setup and its string encoder functions.
                class_line = inspect.getsourcelines(library.JSONEncoder)[1]
                source = b"".join(source.splitlines(keepends=True)[:class_line - 1])
                source += b'print(py_encode_basestring_ascii("level " + str(level)))\n'
        except (ImportError, OSError, TypeError) as error:
            parser.error(f"{name} requires the installed {module} source ({error})")
        if name == "python-c-after-dataclasses":
            prefix = b"python3 -c " + bash_double_quote(source) + b"\n# " + PREFILL_MARKER + b" "
            PYTHON_PREFILLS[name] = (prefix, b"")
            SCENARIOS[name] = multiline(b"\npython3 -c '" + PYTHON_SHORT + b"'", comment_marker=True)
            continue
        if name.startswith("python-c-in-"):
            command = b"python3 -c " + bash_double_quote(source + b"\n# " + PREFILL_MARKER + b" ")
            marker = b"TAILENDPASTE"
            snippet = b"\n" + PYTHON_SHORT + b"\n# " + marker + b" "
            if name == "python-c-in-contextlib-start":
                split = len(b'python3 -c "')
                snippet += b"\n"
            else:
                split = len(command) - 1
            PYTHON_PREFILLS[name] = (command[:split], command[split:])
            body = bash_double_quote(snippet)[1:-1]
            SCENARIOS[name] = (PASTE_START + body + PASTE_END, marker)
            continue
        if name.endswith("-heredoc"):
            delimiter = b"PY" if name == "python-json-encoder-heredoc" else b"BLE_BENCH_PYTHON"
            while delimiter in source.splitlines():
                delimiter += b"_"
            if name == "python-json-encoder-heredoc":
                # Bash expands the level and passes the original source to Python.
                escaped = re.sub(rb'([\\$`])', rb'\\\1', source)
                command = b"python3 - <<" + delimiter + b'\nlevel = int("${BENCH_LEVEL:-3}")\n' + escaped + delimiter
                SCENARIOS[name] = multiline(command, comment_marker=True)
                continue
            command = (b"python3 - <<'" + delimiter + b"'\n" + source
                       + (b"" if source.endswith(b"\n") else b"\n") + delimiter)
            marker = "DATACLASSES-STDIN"
        else:
            command = b"python3 -c " + bash_double_quote(source)
            marker = module.rsplit(".", 1)[-1].upper() + "-PASTE"
        SCENARIOS[name] = multiline(command, comment_marker=True, marker=f"{marker}-{len(source)}".encode())
    if "python-c-short-calibrating" in scenarios and subprocess.run(
            ["bash", "--noprofile", "--norc", "-c", "((BASH_VERSINFO[0] >= 4))"]).returncode:
        parser.error("python-c-short-calibrating needs the Bash 4+ idle scheduler")
    if args.profile_paste:
        paste_cases = [name for name, (data, _) in SCENARIOS.items() if data.startswith(PASTE_START)]
        scenarios = args.scenario or [name for name in default_cases if name in paste_cases]
        if args.modified or any(name not in paste_cases for name in scenarios):
            parser.error("--profile-paste takes one build directory and paste scenarios")
        if subprocess.run(["bash", "--noprofile", "--norc", "-c", '[[ ${EPOCHREALTIME-} == *.* ]]']).returncode:
            parser.error("--profile-paste needs a Bash with EPOCHREALTIME (5.0 or later)")
    elif not args.modified and not os.access(args.baseline / "bin/ble-native", os.X_OK):
        parser.error("same-build comparison requires the executable from 'make native'")
    if args.rounds < 1 or not all(path.is_file() for path in builds):
        parser.error("supply built directories containing ble.sh and a positive number of rounds")
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp) / "work"
        wide = work / "wide"
        wide.mkdir(parents=True)
        for i in range(10000):
            (wide / f"file{i:05}").touch()
        for i in range(2999):
            (wide / f"dir{i:05}").mkdir()
        # Without a distinct prefix the first cd Tab can just insert "dir0".
        (wide / "other").mkdir()
        columns = (["elapsed", *PASTE_PHASES, *NATIVE_INPUT_PHASES, *PTY_PHASES] if args.profile_paste
                   else ["baseline", "control", "modified"])
        print("scenario", "round", *(f"{name}_s" for name in columns), sep="\t", flush=True)
        for scenario in scenarios:
            for r in range(args.rounds):
                if args.profile_paste:
                    phases = dict.fromkeys(columns[1:], 0.0)
                    with tempfile.TemporaryDirectory(dir=tmp) as home:
                        elapsed = measure_with_cache(work, Path(home), builds[0], scenario, phases=phases,
                                                     install_cache=args.install_cache)
                    print(scenario, r + 1, *(f"{s:.6f}" for s in (elapsed, *phases.values())), sep="\t", flush=True)
                    continue
                row = [0.0] * 3
                for j in range(3):
                    side = (j + r) % 3
                    with tempfile.TemporaryDirectory(dir=tmp) as home:
                        row[side] = measure_with_cache(work, Path(home), builds[side], scenario, backends[side],
                                                       install_cache=args.install_cache)
                print(scenario, r + 1, *(f"{s:.6f}" for s in row), sep="\t", flush=True)


if __name__ == "__main__":
    main()
