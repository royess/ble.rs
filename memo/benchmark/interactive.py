#!/usr/bin/env python3
"""Time Bash vs. Rust in one build, or compare two builds, in a Bash PTY."""

import argparse
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import shlex
import signal
import struct
import tempfile
import termios
import time


PROMPT = b"BENCH-work>"
SCENARIOS = {
    "paste": (b"\x1b[200~" + b"echo word value\n" * 512 + b"TAILENDPASTE \x1b[201~", b"TAILENDPASTE"),
    "heredoc": (b"\x1b[200~cat <<'EOF'\n" + b"The quick brown fox jumps over the lazy dog.\n" * 450
                + b"EOF\nTAILENDPASTE \x1b[201~", b"TAILENDPASTE"),
    "chinese": (b"\x1b[200~cat <<'EOF'\n" + "这是中文测试。\n".encode() * 512
                + b"EOF\nTAILENDPASTE \x1b[201~", b"TAILENDPASTE"),
    "cd-tab": (b"cd wide/\t", b"dir00001"),
    "ls-tab": (b"ls wide/\t", b"dir00001"),
    "cd": (b"cd wide\r", b"BENCH-wide>"),
    "ls": (b"ls wide\r", b"file09999.*" + PROMPT),
}


def wait_for(fd, pattern):
    """Wait for visible output, answering the terminal queries ble.sh sends."""
    output = bytearray()
    deadline = time.monotonic() + 60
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


def measure(work, home, build, scenario, backend=None):
    rc = home / "bashrc"
    init = f"PS1='START>'\nsource {shlex.quote(str(build))} --norc || exit 1\n"
    if backend is not None:
        init += f"bleopt native_backend={backend} || exit 1\n"
    rc.write_text(init)
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(work)
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
        os.execvpe("bash", ["bash", "--noprofile", "--rcfile", str(rc), "-i"], {
            "HOME": str(home), "PATH": os.environ["PATH"], "TERM": "xterm-256color",
            "LC_ALL": "C.UTF-8", "XDG_RUNTIME_DIR": str(home),
            "INPUTRC": "/dev/null", "HISTFILE": "/dev/null",
        })
    try:
        wait_for(fd, b"START>")
        # Wait for a completed shell command and a fresh prompt before timing.
        os.write(fd, b"PS1='BENCH-${PWD##*/}>'\r")
        wait_for(fd, PROMPT)
        payload, marker = SCENARIOS[scenario]
        start = time.monotonic()
        while payload:
            payload = payload[os.write(fd, payload):]
        wait_for(fd, marker)
        return time.monotonic() - start
    finally:
        os.kill(pid, signal.SIGKILL)
        os.close(fd)
        os.waitpid(pid, 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("modified", type=Path, nargs="?",
                        help="second build (omit to compare Bash and Rust in the same build)")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--scenario", choices=SCENARIOS, action="append")
    args = parser.parse_args()
    builds = [(path.resolve() / "ble.sh") for path in (args.baseline, args.baseline, args.modified or args.baseline)]
    backends = (None, None, None) if args.modified else ("bash", "bash", "auto")
    if not args.modified and not os.access(args.baseline / "bin/ble-native", os.X_OK):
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
        print("scenario\tround\tbaseline_s\tcontrol_s\tmodified_s", flush=True)
        for scenario in args.scenario or SCENARIOS:
            for r in range(args.rounds):
                row = [0.0] * 3
                for j in range(3):
                    side = (j + r) % 3
                    with tempfile.TemporaryDirectory(dir=tmp) as home:
                        row[side] = measure(work, Path(home), builds[side], scenario, backends[side])
                print(scenario, r + 1, *(f"{s:.6f}" for s in row), sep="\t", flush=True)


if __name__ == "__main__":
    main()
