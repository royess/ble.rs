#!/usr/bin/env python3
"""Replay bracketed-paste streams in the actual editor on Linux (Bash 4.4+)."""

import argparse
import os
from pathlib import Path
import shlex
import tempfile
import time

from interactive import PASTE_END, PASTE_START, bash_session, wait_for


MARK = b"PASTETESTEND"


def replay(build, name, chunks, expected, *, vi=False, setup="", helper_failure=None, locale="C.UTF-8"):
    """A None chunk ends a read window. With expected=None, return the buffer and cursor."""
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        init = "set -o vi\n" if vi else ""
        init += f"source {shlex.quote(str(build / 'ble.sh'))} --norc || exit 1\n"
        if helper_failure:
            # The helper consumed real terminal bytes and emitted its backup,
            # then failed. Its cooked frame must be ignored and the bytes replayed.
            bindir = home / "bin"
            bindir.mkdir()
            helper = bindir / "ble-native"
            capture = f"{shlex.quote(str(build / 'bin/ble-native'))} \"$@\"\n" if helper_failure == "after read" else ""
            helper.write_text("#!/bin/sh\n" + capture + "exit 1\n")
            helper.chmod(0o755)
            init += """
ble/function#copy ble/decode/.read-terminal-paste test-read-paste
function ble/decode/.read-terminal-paste {
  local _ble_base=$HOME
  test-read-paste
}
"""
        init += setup + """
function ble/widget/capture-paste {
  printf '%s' "$_ble_edit_str" > "$HOME/received"
  printf '%s' "$_ble_edit_ind" > "$HOME/cursor"
  printf 'PASTE-CAPTURED' > /dev/tty
}
"""
        keymap = "vi_imap" if vi else "emacs"
        init += f"ble-bind -m {keymap} -f 'C-x C-g' capture-paste || exit 1\nPS1='PASTE-TEST>'\n"
        with bash_session(home, home, init, locale=locale) as fd:
            wait_for(fd, b"PASTE-TEST>")
            # Finish terminal initialization before sending the test stream.
            os.write(fd, b"\x18\x07")
            wait_for(fd, b"PASTE-CAPTURED")
            for chunk in chunks:
                if chunk is None:
                    time.sleep(0.1)
                else:
                    while chunk:
                        chunk = chunk[os.write(fd, chunk):]
            wait_for(fd, MARK)
            os.write(fd, b"\x18\x07")
            wait_for(fd, b"PASTE-CAPTURED")
        received = (home / "received").read_bytes()
        cursor = int((home / "cursor").read_bytes())
        if expected is None:
            return received, cursor
        if isinstance(expected, bytes):
            expected = expected, len(expected.decode())
        expected, expected_cursor = expected
        if received != expected:
            offset = next((i for i, (a, b) in enumerate(zip(received, expected)) if a != b),
                          min(len(received), len(expected)))
            raise AssertionError(f"{name}: at byte {offset}, got {received[offset:offset+24]!r}, "
                                 f"expected {expected[offset:offset+24]!r} "
                                 f"({len(received)} vs {len(expected)} bytes)")
        if cursor != expected_cursor:
            raise AssertionError(f"{name}: cursor {cursor}, expected {expected_cursor}")
        print(f"ok {name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    build = parser.parse_args().build.resolve()
    start, end = PASTE_START, PASTE_END
    text = ("中文🌲".encode() + b"x" * 24 + b"\r\n") * 200
    lines = text.replace(b"\r\n", b"\n")
    replay(build, "long CRLF", [start + text + MARK + end], lines + MARK)
    replay(build, "two pastes with queued input",
           [start + b"one" + end, None, b" " + start + b"two" + end + MARK],
           b"one two" + MARK)
    replay(build, "repeat after an incomplete UTF-8 frame",
           [start + b"abc\xe4", None, b"\xb8\xad" + end, None, start + b"xyz" + MARK + end],
           "abc中xyz".encode() + MARK)
    replay(build, "split UTF-8, CRLF and terminator",
           [start[:4], None, start[4:] + b"\xe4", None, b"\xb8\xad\r", None,
            b"\n" + text + MARK + end[:3], None, end[3:]], "中\n".encode() + lines + MARK)
    replay(build, "NUL and C1 terminator", [start + b"A\r\0\nB\0C" + MARK + b"\xc2\x9b201~"],
           b"A\n\nBC" + MARK)
    replay(build, "adjacent frames and following keys", [start + b"a" + end + start + b"b" + end + MARK],
           b"ab" + MARK)
    # A cursor movement following the terminator must act on the inserted
    # text. The last two UTF-8 bytes arrive after the first terminal read.
    replay(build, "large paste with queued cursor movement and split UTF-8",
           [start + text + b"xy" + end + b"\x02\xe4", None, b"\xb8\xad\x05" + MARK],
           lines + b"x" + "中".encode() + b"y" + MARK)
    paced = [start + text + b"\r", None, b"\n" + text + end[:3], None, end[3:] + MARK]
    paced_text = lines + b"\n" + lines + MARK
    replay(build, "paced paste with a CRLF boundary and a split end marker", paced, paced_text)
    replay(build, "paced CRLF with the Bash reader", paced, paced_text, setup="bleopt native_backend=bash\n")
    replay(build, "paced CRLF after a failed native read", paced, paced_text, helper_failure="after read")
    replay(build, "undo a paced paste as a single edit",
           [start + text, None, text + end, None, b"\x1f", None, MARK], MARK)
    replay(build, "queued abort discards the whole buffered paste",
           [start + text + end + b"z", None, MARK], MARK, setup="bleopt decode_abort_char=122\n")
    replay(build, "failed native reader", [start + text + MARK + end], lines + MARK, helper_failure="after read")
    replay(build, "unavailable native reader", [start + b"a\n\n" + end, None, MARK],
           b"a\n\n" + MARK, helper_failure="before read")
    replay(build, "nounset before first prompt", [start + text + MARK + end], lines + MARK, setup="set -u\n")
    replay(build, "readonly b before first prompt", ["中".encode() + start + MARK + end],
           "中".encode() + MARK, setup="declare -r b=yes\n")
    replay(build, "Emacs undo", [start + b"insert" + end, None, b"\x1f", None, MARK], MARK)
    replay(build, "Vi insert and repeat", [start + b"insert." + end, None, b"\x1b", None,
                                          b".", None, b"A" + MARK], b"insertinsert.." + MARK, vi=True)
    setup = """
function ble/widget/custom-paste { ble/widget/bracketed-paste; _ble_edit_bracketed_paste_proc=record-paste; return 147; }
function record-paste { ble/widget/insert-string "<$#:$1>"; }
ble-bind -m emacs -f paste_begin custom-paste
"""
    replay(build, "custom keymap callback", [start + b"\0A\r\n" + end, None, MARK], b"<3:0>" + MARK, setup=setup)

    # Bash's C-locale insertion can represent a Unicode code point using
    # multiple bytes. Compare the exact output and cursor to its own decoder.
    callback = """
function ble/widget/emacs/bracketed-paste.proc {
  local IFS=,
  ble/widget/insert-string "<$#:$*>"
}
"""
    for name, body, setup in (("valid UTF-8", b"\xc3\xa9", ""),
                              ("invalid UTF-8", b"\xff", ""),
                              ("custom callback", b"\xc3\xa9", callback)):
        chunks = [start + b"one\r\n\0" + body + b"two" + end + b"\x02x\x05" + MARK]
        reference = replay(build, name, chunks, None, locale="C", setup="bleopt native_backend=bash\n" + setup)
        replay(build, "C locale " + name, chunks, reference, locale="C", setup=setup)


if __name__ == "__main__":
    main()
