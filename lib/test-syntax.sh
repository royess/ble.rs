# source script for ble.sh interactive sessions -*- mode: sh; mode: sh-bash -*-

ble-import lib/core-syntax
ble-import lib/core-test

ble/test/start-section 'ble/syntax' 34

(
  bletest_hidden_name=outer
  function hidden-variable {
    local bletest_hidden_name __ble_var_set __ble_var_val __ble_var_att
    ble/variable#load-user-state bletest_hidden_name global
    ret=$__ble_var_val
  }
  ble/test 'hidden-variable' ret=outer
)

(
  # Compare every restart point, tree link and attribute before and after an
  # incremental edit inside a native batch.
  function snapshot {
    local bleopt_native_backend=$1 input=$2 mid=$((${#2}/2))
    ble/syntax/initialize-vars
    ble/syntax/parse "$input" ''
    declare -p "${_ble_syntax_VARNAMES[@]}"
    input=${input::mid}'$x'${input:mid}
    ble/syntax/parse "$input" '' "$mid" "$((mid+2))" "$mid"
    declare -p "${_ble_syntax_VARNAMES[@]}"
  }
  ble/string#repeat $'  ex:ample --path "two words" |\n cat && echo \'$literal\'\n' 24
  input=$'function testname {\n'$ret$'}\n'
  ble/test 'expected=$(snapshot bash "$input") && actual=$(snapshot auto "$input") && [[ $actual == "$expected" ]]'
  ble/string#repeat $'\t长文本 ${literal} text\n' 120
  input=$'cat <<-\'DELIMITER\'\n'$ret$'\tDELIMITER\necho done'
  ble/test 'expected=$(snapshot bash "$input") && actual=$(snapshot auto "$input") && [[ $actual == "$expected" ]]'

  # The original suffix changes the last pasted command into a function name.
  function snapshot-insert {
    local bleopt_native_backend=$1 prefix=$'true\n' suffix='() { echo after; }'
    ble/syntax/initialize-vars
    ble/syntax/parse "$prefix$suffix" ''
    ble/syntax/parse "$prefix$input$suffix" '' "${#prefix}" "$((${#prefix}+${#input}))" "${#prefix}"
    declare -p "${_ble_syntax_VARNAMES[@]}"
  }
  ble/string#repeat $'echo hello\n' 100
  input=$ret'func '
  ble/test 'expected=$(snapshot-insert bash) && actual=$(snapshot-insert auto) && [[ $actual == "$expected" ]]'
)

(
  func=ble/syntax:bash/simple-word/evaluate-last-brace-expansion
  collect='ret=$simple_ibrace/$ret'
  ble/test "$func 'a{b,c}x'    ; $collect" ret='6:2/acx'
  ble/test "$func 'a{b,{c,d}x' ; $collect" ret='9:2/adx'
  ble/test "$func 'a{b,{c,d}}x'; $collect" ret='10:2/adx'
  ble/test "$func 'a{{c,dx'    ; $collect" ret='5:1/adx'
  ble/test "$func 'a{b{c,dx'   ; $collect" ret='6:2/abdx'
  ble/test "$func 'a{b,c}{d}x' ; $collect" ret='7:2/acd}x'
)

(
  func=ble/syntax:bash/simple-word/reconstruct-incomplete-word
  collect='ret=$?:$simple_flags:[$simple_ibrace]:$ret'
  ble/test "$func 'hello-word'           ; $collect" ret='0::[0:0]:hello-word'
  ble/test "$func 'hello word'           ; $collect" ret='1::[0:0]:hello'
  ble/test "$func 'hello-word\"a'        ; $collect" ret='0:D:[0:0]:hello-word"a"'
  ble/test "$func 'a{b,c}x'              ; $collect" ret='0::[6:2]:acx'
  ble/test "$func 'a{b,{c,d}x'           ; $collect" ret='0::[9:2]:adx'
  ble/test "$func 'a{b,{c,d}}x'          ; $collect" ret='0::[10:2]:adx'
  ble/test "$func 'a{{c,dx'              ; $collect" ret='0::[5:1]:adx'
  ble/test "$func 'a{b{c,dx'             ; $collect" ret='0::[6:2]:abdx'
  ble/test "$func 'a{b,c}{d}x'           ; $collect" ret='0::[7:2]:acd}x'
  ble/test "$func 'a{b,c}x\"hello, world'; $collect" ret='0:D:[6:2]:acx"hello, world"'
  ble/test "$func 'a{b,{c,d}x'\''a'      ; $collect" ret='0:S:[9:2]:adx'\''a'\'
  ble/test "$func 'a{b,{c,d}}x\$'\''\e[m'; $collect" ret='0:E:[10:2]:adx$'\''\e[m'\'
  ble/test "$func 'a{{c,dx\$\"aa'        ; $collect" ret='0:I:[5:1]:adx$"aa"'
)

(
  func=ble/syntax:bash/simple-word/evaluate-path-spec
  collect='ret="${spec[*]} >>> ${path[*]}"'
  ble/test "$func '~/a/b/c'            ; $collect" ret="~ ~/a ~/a/b ~/a/b/c >>> $HOME $HOME/a $HOME/a/b $HOME/a/b/c"
  ble/test "$func '~/a/b/c' / after-sep; $collect" ret="~/ ~/a/ ~/a/b/ ~/a/b/c >>> $HOME/ $HOME/a/ $HOME/a/b/ $HOME/a/b/c"
  ble/test "$func '/x/y/z' / after-sep ; $collect" ret="/ /x/ /x/y/ /x/y/z >>> / /x/ /x/y/ /x/y/z"
)

# Regression test for #698: nested brace contexts (e.g. "{{{") used to send
# ble/syntax/completion-context/prefix:brace into an infinite loop.
(
  function ble/test:syntax/completion-context {
    local input=$1
    ble/syntax/initialize-vars
    ble/syntax/parse "$input" ''
    sources=()
    ble/util/conditional-sync '
      ble/syntax/completion-context/generate "$input" "${#input}"
      ble/util/print "${sources[*]}"
    ' true '' timeout=100
  }
  func=ble/test:syntax/completion-context
  ble/test "$func '{'           " exit=0 stdout='command 0'
  ble/test "$func '{{'          " exit=0 stdout='argument 0'
  ble/test "$func '{{{'         " exit=0 stdout='argument 0'
  ble/test "$func '{{{{'        " exit=0 stdout='argument 0'
  ble/test "$func 'a{b,'        " exit=0 stdout='argument 0'
  ble/test "$func 'a{{b,'       " exit=0 stdout='argument 0'
  ble/test "$func 'a{{{b,'      " exit=0 stdout='argument 0'
  ble/test "$func 'a{b,{c,{d,'  " exit=0 stdout='argument 0'
)

ble/test/end-section

ble/test/start-section 'ble/syntax/highlight' 3

(
  function snapshot {
    local bleopt_native_backend=$1 text=$2
    ble/syntax/initialize-vars
    ble/highlight/layer:syntax/initialize-vars
    if [[ $3 ]]; then
      local existing=$3 at=$4 end=$(($4+${#text}))
      ble/syntax/parse "$existing" ''
      ble/highlight/layer/update "$existing" '' 0 "${#existing}" 0
      text=${existing::at}$text${existing:at}
      ble/syntax/parse "$text" '' "$at" "$end" "$at"
      ble/highlight/layer/update "$text" '' "$at" "$end" "$at"
    else
      ble/syntax/parse "$text" ''
      ble/highlight/layer/update "$text" '' 0 "${#text}" 0
    fi
    declare -p _ble_syntax_tree _ble_highlight_layer_syntax_buff \
      _ble_highlight_layer_syntax{1,2,3}_table _ble_highlight_layer_syntax3_list
  }
  ble/string#repeat $'echo word GNUmakefile\necho out word\n' 42
  input=$ret'echo final '
  expected=$(snapshot bash "$input")
  ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'

  existing=$'echo before\necho after'
  expected=$(snapshot bash "$input" "$existing" 12)
  ble/test '[[ $(snapshot auto "$input" "$existing" 12) == "$expected" ]]'

  # Custom highlighters must still run for each command in the paste.
  function ble/cmdinfo/cmd:echo/chroma {
    ble/progcolor/default
    printf 'chroma\n'
  }
  expected=$(snapshot bash "$input")
  ble/test '[[ $expected == *chroma* && $(snapshot auto "$input") == "$expected" ]]'
)

ble/test/end-section
