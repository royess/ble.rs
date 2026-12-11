#!/bin/bash

ble-import lib/core-test

ble/test/start-section 'ble/edit' 14

(
  ble/test "_ble_edit_str=$'echo\nhello\nworld' ble-edit/content/find-logical-eol 13 -1" exit=0 ret=10
  ble/test "_ble_edit_str=$'echo\nhello\nworld' ble-edit/content/find-logical-bol 13 -1" exit=0 ret=5
)

(
  TERM=xterm ble_decode_char_sync=1
  # Split the CR LF pair and the end marker across decoder calls.  An
  # incomplete end marker ending in a literal tilde is part of the text.
  ble-edit/content/reset ''
  ble/widget/bracketed-paste
  ble-decode-char 65 13
  ble-decode-char 10 13 13 66 27 91 50 48 126 0 67 27 91 50
  ble-decode-char 48 49 126
  ble/test code:'ret=$_ble_edit_str' ret:$'A\n\n\nB\e[20~C'

  # A character following the terminator in the same batch must be dispatched
  # by the decoder. Exercise the CSI form with an empty paste.
  function ble/test:edit/after-paste { following=$1; }
  function ble/test:edit/end-paste {
    count=$#
    _ble_decode_char__hook=ble/test:edit/after-paste
  }
  ble/widget/bracketed-paste
  _ble_edit_bracketed_paste_proc=ble/test:edit/end-paste
  ble-decode-char 155 50 48 49 126 90
  ble/test code:'ret=$count' ret=0
  ble/test code:'ret=$following' ret=90
)

(
  TERM=xterm ble_decode_char_sync=1 _ble_decode_show_progress_hook=:
  codes=() expected=
  for ((i=0;i<520;i++)); do
    ble/array#push codes 120 126 0 13 10
    expected=$expected$'x~\n'
  done
  for backend in bash auto; do
    bleopt native_backend="$backend"
    ble-edit/content/reset ''
    ble/widget/bracketed-paste
    ble-decode-char "${codes[@]}" 27 91 50 48 49 126
    ble/test '[[ $_ble_edit_str == "$expected" && ! $_ble_decode_char__hook ]]'
  done

  # An empty decoder argument behaves as NUL and separates CR from LF.
  ble-edit/content/reset ''
  ble/widget/bracketed-paste
  ble-decode-char 65 13 '' 10 66 "${codes[@]}" 155 50 48 49 126
  expected_with_empty=$'A\n\nB'$expected
  ble/test '[[ $_ble_edit_str == "$expected_with_empty" ]]'

  # The first terminator must win even when the batch ends in another tilde.
  function ble/test:edit/next-char { following=$1; }
  function ble/test:edit/paste-done {
    _ble_decode_char__hook=ble/test:edit/next-char
    ble/widget/bracketed-paste.proc "$@"
  }
  ble-edit/content/reset ''
  ble/widget/bracketed-paste
  _ble_edit_bracketed_paste_proc=ble/test:edit/paste-done
  ble-decode-char "${codes[@]}" 155 50 48 49 126 126
  ble/test '[[ $_ble_edit_str == "$expected" && $following == 126 ]]'
)

(
  # Bash >= 4.0 has a bug that "${array[@]}" is wrongly split by IFS=$'\001'
  # (#D2436).
  function ble/test:ble/builtin/read {
    local vIFS="$IFS" input="$1" expect=$2 IFS=$_ble_term_IFS
    shift 2

    # To forcibly make "ble/builtin/read" use its own processing, we need to
    # set _ble_decode_bind_state to mimic the bind state where ble/decode is
    # attached.
    local _ble_decode_bind_state=emacs

    local a= b=
    IFS="$vIFS" ble/builtin/read -r "$@" a b <<< "$input"
    local ext=$?

    local ret
    ble/string#quote-word "$vIFS"; local wIFS=$ret
    ble/string#quote-word "$input"; local winput=$ret
    local title="IFS=$wIFS ble/builtin/read -r a b <<< $winput"

    ble/test code:'ret=$a/$b; ble/util/setexit "$ext"' ret:"$expect" \
      --depth=1 --display-code="$title"
  }
  IFS=' '     ble/test:ble/builtin/read 'x y'          x/y
  IFS=','     ble/test:ble/builtin/read 'x,y'          x/y
  IFS=','     ble/test:ble/builtin/read $'x,y\001tail' x/y -d $'\001'
  if ((_ble_bash<40000)); then
    # In Bash 3.2, builtin read has a bug, so the behavior is different.
    IFS=$'\001' ble/test:ble/builtin/read $'x\001y'      $'x\001y/'
    IFS=$'\001' ble/test:ble/builtin/read $'x\001y;tail' $'x\001y/' -d ';'
  else
    IFS=$'\001' ble/test:ble/builtin/read $'x\001y'      x/y
    IFS=$'\001' ble/test:ble/builtin/read $'x\001y;tail' x/y -d ';'
  fi
)

ble/test/end-section
