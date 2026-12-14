# source script for ble.sh interactive sessions -*- mode: sh; mode: sh-bash -*-

ble-import lib/core-syntax
ble-import lib/core-test

ble/test/start-section 'ble/syntax' 44

(
  # The adapter is optional. In particular Bash 3.0 lacks nocasematch.
  ble/string#repeat x 16384
  word="\"$ret\""
  ble/test 'ble/syntax:bash/simple-word/is-simple "$word" &&
    ble/syntax:bash/simple-word/is-simple-noglob "$word" &&
    ble/syntax:bash/simple-word/evaluate-path-spec "$word" / &&
    ! ble/syntax:bash/simple-word/detect-separated-path "$word" :' stderr=
)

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
  # A comment after ;; leaves the next pattern or esac at case-item scope.
  shopt -s interactive_comments
  input=$'case x in x) : ;; # trailing )\n\n # another\n y*) : ;; # last\nesac\nprintf ok'
  prefix=${input%%'#'*} comment=${#prefix}
  prefix=${input%esac*} closer=${#prefix}
  prefix=${input%printf*} command=${#prefix}
  function check-case-state {
    [[ ${_ble_syntax_attr[comment]} == "$_ble_attr_COMMENT" &&
       ${_ble_syntax_stat[closer]} == "$_ble_ctx_CASE -1 -1 -1 "* &&
       ${_ble_syntax_attr[closer]} == "$_ble_attr_KEYWORD_END" &&
       ${_ble_syntax_attr[command]} == "$_ble_ctx_CMDI" ]]
  }
  function case-comments {
    ble/syntax/initialize-vars
    ble/syntax/parse "$input" '' && check-case-state || return 1
    local edited=${input::comment}'x'${input:comment+1}
    ble/syntax/parse "$edited" '' "$comment" "$((comment+1))" "$((comment+1))"
    ble/syntax/parse "$input" '' "$comment" "$((comment+1))" "$((comment+1))" && check-case-state
  }
  ble/test case-comments

  shopt -u interactive_comments
  input=$'case "#abc" in\n #*) : ;;\n esac'
  prefix=${input%'#*)'*} hash=${#prefix}
  prefix=${input%esac*} closer=${#prefix}
  ble/test 'ble/syntax/initialize-vars && ble/syntax/parse "$input" "" &&
    [[ ${_ble_syntax_attr[hash]} != "$_ble_attr_COMMENT" && ${_ble_syntax_attr[closer]} == "$_ble_attr_KEYWORD_END" ]]'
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

  # An unquoted heredoc keeps ordinary backslash pairs in a plain run,
  # but gives each escaped shell character its own restart and attribute.
  ble/string#repeat $'  pattern = r"\\w+\\t\\\\?\\$\\`"\n' 56
  input=$'cat <<-END\n'$ret$'\tEND\necho done'
  ble/test 'expected=$(snapshot bash "$input") && actual=$(snapshot auto "$input") && [[ $actual == "$expected" ]]'

  # Exercise lexical hints inside function bodies and conditionals with
  # both global and locally shadowed variables. Compare every restart point.
  function ble/variable#load-user-state/variable:bletest_lex {
    __ble_var_set=set __ble_var_val=custom __ble_var_att=i
  }
  ble/string#repeat $'function fn:example { local x="${bletest_lex:-word}"; if [[ $x == "a b" ]]; then printf "%s" "$x"; fi; }\n' 16
  input=$ret
  ble/test 'expected=$(snapshot bash "$input") && actual=$(snapshot auto "$input") && [[ $actual == "$expected" ]]'
  (
    shopt -s expand_aliases
    alias as_if=if
    ble/string#repeat $'as_if [[ x ]]; then printf "a"; fi # comment\n' 26
    input=$ret
    ble/test 'expected=$(snapshot bash "$input") && actual=$(snapshot auto "$input") && [[ $actual == "$expected" ]]'
  )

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
  ble/string#repeat $'if [[ $value ]]; then printf "%s" "${value:-fallback}"; fi\n' 25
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

(
  # The suffix uses the prototype at the same logical index. A parser hook
  # can observe those values before the parser replaces them with new rows.
  ble/function#copy ble/array#reserve-prototype ble/test/reserve
  function ble/array#reserve-prototype {
    ble/test/reserve "$@" || return
    if [[ $capture && ${FUNCNAME[1]} == ble/syntax/parse ]]; then
      _ble_array_prototype[0]=from-zero
      _ble_array_prototype[i1]=from-splice
    fi
    return 0
  }
  ble/function#copy ble/syntax:bash/initialize-vars ble/test/initialize
  function ble/syntax:bash/initialize-vars {
    if [[ $capture ]] && ((i1>=4096)); then
      observed=${_ble_syntax_stat[i1]}:${_ble_syntax_tree[i1]}:${_ble_syntax_nest[i1]}:${_ble_syntax_attr[i1]}
      _ble_syntax_stat[i1]= _ble_syntax_tree[i1]= _ble_syntax_nest[i1]= _ble_syntax_attr[i1]=
    fi
    ble/test/initialize "$@"
  }
  bleopt native_backend=auto
  [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope || :
  ble/string#repeat x 4200
  before="echo '$ret'"$'\n# seed '
  at=${#before}
  ble/syntax/initialize-vars
  ble/syntax/parse "$before" ''
  capture=1
  after=$before$'\necho new'
  ble/syntax/parse "$after" '' "$at" "${#after}" "$at"
  ble/test '[[ $observed == from-splice:from-splice:from-splice:from-splice ]]'
)

(
  # Editing before a closing quote converges one character from the end.
  # A sparse third table also exercises fallback after earlier dense trims.
  ble/function#copy ble/syntax/parse/nest-equals ble/test/original-nest-equals
  function ble/syntax/parse/nest-equals {
    ble/test/original-nest-equals "$@" || return 1
    [[ $sparse ]] && builtin unset -v '_ble_syntax_nest[17]'
    return 0
  }
  function ble/test/reparse-quote {
    bleopt native_backend="$1"
    ble/syntax/initialize-vars
    ble/syntax/parse "$before" '' || return 1
    ble/syntax/parse "$after" '' "$at" "$((at+${#insert}))" "$at" || return 1
    declare -p _ble_syntax_stat _ble_syntax_tree _ble_syntax_nest _ble_syntax_attr
  }
  [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope || :
  ble/string#repeat x 4190
  before='echo "'$ret' \"x\" end"'
  at=$((${#before}-1)) insert=$'\n# more '
  after=${before::at}$insert${before:at}
  for sparse in '' 1; do
    expected=$(ble/test/reparse-quote bash)
    ble/test 'actual=$(ble/test/reparse-quote auto) && [[ $actual == "$expected" ]]'
  done
)

ble/test/end-section

if ((_ble_bash>=40400)); then
  ble/test/start-section 'ble/syntax/tree#next-sibling' 1
  (
    _ble_syntax_text=abcdef
    _ble_syntax_tree=('2 1 -1 -1 -' '' '2 1 -1 -1 -' '' '' '2 1 0 -1 - n 2 -1 3 -')
    declare -A ble_highlight_tree_next=()
    ble_highlight_tree_links=3:6:5
    function sibling {
      local ret wtype wlen wbeg wend wattr
      ble/syntax/tree#next-sibling 3 "$1" || return 1
      printf '%s %s %s %s %s %s\n' "$ret" "$wtype" "$wlen" "$wbeg" "$wend" "$wattr"
    }
    ble/test 'sibling wvars:indexed && _ble_syntax_tree[5]=${_ble_syntax_tree[5]%-}42 && sibling wvars:indexed && sibling wvars' \
      stdout=$'6:5 n 2 4 6 -\n6:5 n 2 4 6 42\n6:5 n 2 4 6 42'
  )
  ble/test/end-section
fi


# A matching optional adapter must decline ambiguous bindings so the caller
# can run the original readonly/local probe, including any trap effects.
(
  if (( _ble_bash >= 40400 )) &&
      { [[ $_ble_syntax_scope_status == ready ]] || ble/syntax/.enable-native-scope; }; then
    ble/test/start-section 'ble/syntax/visible-global' 54
    declare -g bletest_scope_value=global
    function scope-shadow {
      local bletest_scope_value
      ! builtin ble/builtin/visible-global bletest_scope_value
    }
    ble/test 'builtin ble/builtin/visible-global bletest_scope_value && scope-shadow'
    function scope-missing {
      local bletest_missing=value
      builtin ble/builtin/visible-global --hidden-unset bletest_missing
    }
    function scope-readonly {
      local -r bletest_missing=hidden
      ! builtin ble/builtin/visible-global --hidden-unset bletest_missing
    }
    function scope-depth {
      local bletest_missing=value
      if (($1>1)); then
        scope-depth "$(($1-1))"
      else
        builtin ble/builtin/visible-global --hidden-unset bletest_missing
      fi
    }
    # Earlier adapters built for this Bash support only the one-argument probe.
    ble/util/assign bletest_scope_help 'builtin help ble/builtin/visible-global'
    # The shell uses short help for dispatch. A C-only adapter must omit
    # array operations from both forms of help.
    function scope-array-capabilities {
      local usage operation
      ble/util/assign usage 'builtin help -s ble/builtin/visible-global'
      if builtin ble/builtin/visible-global --import-rows 2>/dev/null; then
        [[ $usage == *--import-rows* && $bletest_scope_help == *--import-rows* ]]
      else
        for operation in --local-shadow --template-queries --parameter-face --word-ifs --word-defs --word-value --label --simple-batch --unpack-paste --read-paste --merge-operands --literal-groups --word-plan --tree-links --paint-group --word-colors --import-rows --confirm-prefix --pack-files --copy-cells --dense-color-buffers --write-color-range --paint-changed-glyphs; do
          [[ $usage != *"$operation"* && $bletest_scope_help != *"$operation"* ]] || return 1
        done
      fi
    }
    ble/test 'scope-array-capabilities'
    if [[ $bletest_scope_help == *--function-prefix* ]]; then
      function check-functions {
        local bleopt_native_backend=auto
        local -a native regular
        ble/syntax/.native-function-list native ble/cmdinfo/cmd: &&
          ble/util/compgen regular -A function -- ble/cmdinfo/cmd: || return 1
        (("${#native[@]}"=="${#regular[@]}")) || return 1
        local i
        for ((i=0;i<${#native[@]};i++)); do builtin test "${native[i]}" = "${regular[i]}" || return 1; done
      }
      ble/test '(function ble/cmdinfo/cmd:bletest2/chroma { :; }; function ble/cmdinfo/cmd:bletest/chroma { :; }; check-functions &&
                 builtin unset -f ble/cmdinfo/cmd:bletest/chroma && check-functions)'
      ble/test '(local -a hooks; builtin trap : CHLD; ! ble/syntax/.native-function-list hooks ble/cmdinfo/cmd:)'
      ble/test '(local -a hooks; function ble/util/compgen { :; }; ! ble/syntax/.native-function-list hooks ble/cmdinfo/cmd:)'
    fi
    if [[ $bletest_scope_help == *--parameter-face* ]] && builtin ble/builtin/visible-global --import-rows 2>/dev/null; then
      function scope-parameter-face {
        local bleopt_native_backend=auto ret=untouched
        local -a _ble_edit_exec_lastparams=('' value)
        builtin ble/builtin/visible-global --parameter-face "$1" "$2" &&
          [[ $ret == "$3" ]]
      }
      ble/test 'scope-parameter-face bletest_scope_value 3 "$_ble_attr_VAR" &&
                scope-parameter-face @ 0 "$_ble_attr_VAR" &&
                scope-parameter-face 1 0 "$_ble_attr_VAR_EMPTY" &&
                scope-parameter-face 2 3 "$_ble_attr_VAR" &&
                (_ble_bash_set+=u; scope-parameter-face 3 0 "$_ble_attr_ERR")'
      function scope-parameter-fallback {
        local bleopt_native_backend=auto ret=untouched bletest_scope_value=shadow
        local -a _ble_edit_exec_lastparams=('')
        ! builtin ble/builtin/visible-global --parameter-face bletest_scope_value 0 &&
          ! builtin ble/builtin/visible-global --parameter-face 1 3 &&
          ! builtin ble/builtin/visible-global --parameter-face @ 2 &&
          ! builtin ble/builtin/visible-global --parameter-face @ 42 &&
          [[ $ret == untouched ]]
      }
      function scope-template-queries {
        local bleopt_native_backend=auto _ble_local_mixed_mode=mixed _ble_local_query_index=0
        local i=1 n=4 text=abcde
        local -a queries=('1 0 bletest_scope_value' '2 1 bletest_absent' '3 2 @' '4 0 bletest_later')
        _ble_syntax_attr=(before old old old old after)
        builtin ble/builtin/visible-global --template-queries check &&
          builtin ble/builtin/visible-global --template-queries paint &&
          [[ $_ble_local_query_index == 2 &&
             ${_ble_syntax_attr[*]} == "before $_ble_attr_VAR $_ble_attr_VAR_NEW old old after" ]] || return 1
        # Arithmetic on a nonempty value belongs to Bash. The next visit
        # must see the binding established during this fallback.
        ! builtin ble/builtin/visible-global --template-queries paint || return 1
        _ble_local_query_index=3
        declare -gx bletest_later=exported
        builtin ble/builtin/visible-global --template-queries paint &&
          [[ $_ble_local_query_index == 4 && ${_ble_syntax_attr[4]} == "$_ble_attr_VAR_EXPORT" ]] || return 1
        queries[1]='2 3 d'
        ! builtin ble/builtin/visible-global --template-queries check || return 1
        queries[1]='5 0 name'
        ! builtin ble/builtin/visible-global --template-queries check || return 1
        (
          local _ble_bash_BASH_REMATCH_level=1 _ble_bash_IFS=$' \t\n' IFS=$' \t\n'
          local pattern='(b)'
          [[ abc =~ $pattern ]] || return 1
          queries=('1 0 IFS' '2 0 BASH_REMATCH')
          _ble_local_query_index=0
          builtin ble/builtin/visible-global --template-queries saved &&
            builtin ble/builtin/visible-global --template-queries check &&
            ! builtin ble/builtin/visible-global --template-queries paint &&
            [[ $_ble_local_query_index == 0 ]] || return 1
          _ble_bash_BASH_REMATCH_level=0
          ! builtin ble/builtin/visible-global --template-queries check || return 1
          _ble_bash_BASH_REMATCH_level=1
          function ble/variable#load-user-state/variable:BASH_REMATCH { return 1; }
          ! builtin ble/builtin/visible-global --template-queries check
        ) || return 1
        queries[1]='2 0 bletest_absent'
        function ble/variable#load-user-state/variable:bletest_absent { return 1; }
        ! builtin ble/builtin/visible-global --template-queries check
      }
      ble/test '(scope-template-queries)'
      ble/test 'scope-parameter-fallback'
    fi
    if [[ $bletest_scope_help == *--word-value* ]] && builtin ble/builtin/visible-global --import-rows 2>/dev/null; then
      function scope-word {
        local bleopt_native_backend=auto _ble_local_word_value= _ble_bash_IFS=$' \t\n' IFS=$' \t\n'
        builtin ble/builtin/visible-global --word-value "$1" &&
          builtin test "$_ble_local_word_value" = "$2"
      }
      function scope-word-values {
        scope-word '"$bletest_scope_value"' global && scope-word "'a b'" "a b" &&
          ! scope-word '$bletest_scope_value' global && ! scope-word '"$ext"' ""
      }
      function scope-grouped-words {
        local bleopt_native_backend=auto quoted_arguments=1 _ble_local_word_value= _ble_bash_IFS=$' \t\n' IFS=$' \t\n'
        local -a _ble_edit_exec_lastparams=()
        ! builtin ble/builtin/visible-global --word-value '"$@"' &&
          builtin ble/builtin/visible-global --word-value '"$@"' grouped &&
          builtin ble/builtin/visible-global --word-value '"$1"' grouped &&
          builtin ble/builtin/visible-global --word-value '"$BLETEST_NO_BINDING"' grouped &&
          ! builtin ble/builtin/visible-global --word-value '"$RANDOM"' grouped || return 1
        _ble_edit_exec_lastparams=('')
        local BLETEST_NO_BINDING=shadow
        function ble/variable#load-user-state/variable:BLETEST_LOADER { return 1; }
        ! builtin ble/builtin/visible-global --word-value '"$@"' grouped &&
          ! builtin ble/builtin/visible-global --word-value '"$1"' grouped &&
          ! builtin ble/builtin/visible-global --word-value '"$BLETEST_NO_BINDING"' grouped &&
          ! builtin ble/builtin/visible-global --word-value '"$BLETEST_LOADER"' grouped &&
          [[ ! $_ble_local_word_value ]]
      }
      ble/test '(scope-grouped-words)'
      ble/test 'scope-word-values'
      function scope-fields {
        local bleopt_native_backend=auto ble_highlight_native_full=1 _ble_bash_IFS=$' \t\n' IFS=$' \t\n'
        local bletest_missing=local
        local -a __ble_ret
        scope-word '"$bletest_missing"' '' &&
          ble/syntax:bash/simple-word/eval/.impl '"$bletest_missing"' noglob &&
          ((${#__ble_ret[@]}==1)) && [[ ! ${__ble_ret[0]} ]] &&
          ble/syntax:bash/simple-word/eval/.impl '$bletest_missing' noglob &&
          ((${#__ble_ret[@]}==0)) && [[ $- != *f* ]]
      }
      ble/test '(set +f; scope-fields)'
      function scope-word-loader {
        local bleopt_native_backend=auto _ble_bash_IFS=$' \t\n' IFS=$' \t\n'
        builtin ble/builtin/visible-global --word-ifs bletest_scope_value || return 1
        function ble/variable#load-user-state/variable:bletest_scope_value { return 1; }
        ! builtin ble/builtin/visible-global --word-ifs bletest_scope_value &&
          ! scope-word '"$bletest_scope_value"' global || return 1
        _ble_bash_IFS=:
        ! builtin ble/builtin/visible-global --word-ifs
      }
      function scope-word-defs {
        local bleopt_native_backend=auto _ble_bash_IFS=$' \t\n' IFS=$' \t\n'
        local __ble_user_vdefs= expected= bletest_hidden=local
        local -a bletest_list=(one two)
        declare -g BLETEST_UPPER='a b'
        local -a names=(BLETEST_UPPER BLETEST_MISSING bletest_hidden bletest_list bletest_hidden)
        ble/util/assign expected 'ble/variable#print-user-definitions --hidden-only IFS "${names[@]}"' || :
        builtin ble/builtin/visible-global --word-defs "${names[@]}" &&
          builtin test "$__ble_user_vdefs" = "$expected" || return 1
        __ble_user_vdefs=
        local BLETEST_UPPER=shadow
        ! builtin ble/builtin/visible-global --word-defs BLETEST_UPPER &&
          ! builtin ble/builtin/visible-global --word-defs bletest_hidden 'x;echo' &&
          ! builtin ble/builtin/visible-global --word-defs RANDOM &&
          [[ ! $__ble_user_vdefs ]] || return 1
        function ble/variable#load-user-state/variable:BLETEST_MISSING { return 1; }
        ! builtin ble/builtin/visible-global --word-defs BLETEST_MISSING &&
          [[ ! $__ble_user_vdefs ]]
      }
      ble/test '(scope-word-defs)'
      ble/test '(scope-word-loader)'
      ble/test '(function ble/variable#load-user-state/variable:IFS { return 1; }; ! scope-word simple simple)'
    fi
    if [[ $bletest_scope_help == *--merge-operands* ]]; then
      scope-merge-operands() (
        local bleopt_native_backend=auto stock_declarations=1
        local bletest_hidden=value
        declare -g bletest_bound=global
        function ble/variable#load-user-state/variable:bletest_loader { return 1; }
        local -a groups=('partial 1' '1:2 r0:1 0' '= 0 $bletest_bound 55' '= 0 $bletest_free 11 69'
          '= 0 $bletest_hidden 33' '= 3 $bletest_free 40' '= 3 $bletest_hidden 12'
          '= 3 $bletest_bound 24' '= 3 $bletest_loader 60' 'echo 0 echo 75')
        builtin ble/builtin/visible-global --merge-operands 2 &&
          [[ ${#groups[@]} == 8 && ${groups[1]} == '1:2 r0:1 0' &&
             ${groups[2]} == '= 0 * 11 55 69' && ${groups[3]} == '= 3 $- 12 40' &&
             ${groups[4]} == '= 0 $bletest_hidden 33' && ${groups[5]} == '= 3 $bletest_bound 24' &&
             ${groups[6]} == '= 3 $bletest_loader 60' && ${groups[7]} == 'echo 0 echo 75' ]] || return 1
        groups=('partial' '= 2 ! 7' '= 3 ! bad')
        ! builtin ble/builtin/visible-global --merge-operands 1 && [[ ${groups[1]} == '= 2 ! 7' ]]
      )
      ble/test 'scope-merge-operands'
    fi
    if [[ $bletest_scope_help == *--tree-links* ]] && builtin ble/builtin/visible-global --import-rows 2>/dev/null; then
      function scope-literal-groups {
        local bleopt_native_backend=auto iN=16 text=abcdefghijklmnop j
        local -a _ble_syntax_tree=() _ble_syntax_attr=() groups=()
        local -a args=(--literal-groups default 2 4 33 12 24 7 29 77 35 37 42)
        for ((j=0;j<iN;j++)); do
          _ble_syntax_tree[j]='77 1 -1 -1 -'
          _ble_syntax_attr[j]=
        done
        builtin ble/builtin/visible-global "${args[@]}" &&
          [[ ${#groups[@]} == 2 && ${groups[0]} == partial &&
             ${groups[1]} == '= 0 * 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16' ]] || return 1
        ! builtin ble/builtin/visible-global "${args[@]}" && [[ ${#groups[@]} == 2 ]] || return 1
        groups=()
        _ble_syntax_tree[15]='77 17 -1 -1 -'
        ! builtin ble/builtin/visible-global "${args[@]}" && [[ ${#groups[@]} == 0 ]] || return 1
        unset '_ble_syntax_attr[10]'
        ! builtin ble/builtin/visible-global "${args[@]}" && [[ ${#groups[@]} == 0 ]]
      }
      ble/test 'scope-literal-groups'
      function scope-word-plan {
        local bleopt_native_backend=auto iN=6 text= _ble_syntax_text=$'a \'b\n\''
        local -a _ble_syntax_tree=('2 1 -1 -1 d' '' '' '' '' '4 4 -1 5 -')
        local -a __ble_command_refs=() __ble_command_data=() ble_highlight_indexed_words=()
        builtin ble/builtin/visible-global --word-plan 2 4 5 6 7 &&
          [[ ${#__ble_command_refs[@]} == 7 && ${__ble_command_refs[0]} == '6 ' &&
             ${__ble_command_refs[1]} == '0 2 0' && ${__ble_command_refs[6]} == '0 2 1' &&
             ${#__ble_command_data[@]} == 4 && ${__ble_command_data[0]} == '1:0 6:0 ' &&
             ${__ble_command_data[1]} == a && ${__ble_command_data[2]} == "${_ble_syntax_text:2}" &&
             ${__ble_command_data[3]} == 'end 3' ]] || return 1
        __ble_command_refs=()
        ! builtin ble/builtin/visible-global --word-plan 2 4 5 6 7 &&
          [[ ${#__ble_command_refs[@]} == 0 && ${__ble_command_data[3]} == 'end 3' ]] || return 1
        __ble_command_data=()
        _ble_syntax_tree[5]='4 4 bad 5 -'
        ! builtin ble/builtin/visible-global --word-plan 2 4 5 6 7 &&
          [[ ${#__ble_command_refs[@]} == 0 && ${#__ble_command_data[@]} == 0 ]] || return 1
        # A short run is valid but deliberately leaves the index empty.
        _ble_syntax_tree=()
        local j
        for ((j=0;j<16;j++)); do
          text+='[1]=2'
          _ble_syntax_tree=("${_ble_syntax_tree[@]}" '' '' 'nd[ 3 -1 -1 -' '' '24 5 2 -1 -')
          iN=${#text}
          if ((j==14)); then
            builtin ble/builtin/visible-global --word-plan 24 &&
              [[ ${#ble_highlight_indexed_words[@]} == 0 ]] || return 1
          fi
        done
        builtin ble/builtin/visible-global --word-plan 24 &&
          [[ ${ble_highlight_indexed_words[0]} == '4 [1]=2' &&
             ${ble_highlight_indexed_words[31]} == s3 && ${ble_highlight_indexed_words[32]} == 'end 32' ]]
      }
      ble/test 'scope-word-plan'
      function scope-tree-links {
        local bleopt_native_backend=auto iN=7
        local -a _ble_local_index=()
        local -a _ble_syntax_tree=('2 1 -1 -1 -' '2 1 -1 -1 -' '2 1 -1 -1 -'
          '2 1 0 2 - n 1 2 2 -' '' '2 2 0 4 - n 1 -1 3 -' '4 1 -1 3 -')
        builtin ble/builtin/visible-global --tree-links &&
          [[ ${_ble_local_index[0]} == '7 6 4 3 2 1 ' && ${_ble_local_index[1]} == '3:6:5 4:7:0 ' ]] || return 1
        # Never overwrite a populated destination or publish partial rows.
        ! builtin ble/builtin/visible-global --tree-links || return 1
        _ble_local_index=()
        _ble_syntax_tree[6]='4 1 bad 3 -'
        ! builtin ble/builtin/visible-global --tree-links && ((${#_ble_local_index[@]}==0)) || return 1
        _ble_syntax_tree[6]=$'4 1 -1 3 -\n'
        ! builtin ble/builtin/visible-global --tree-links && ((${#_ble_local_index[@]}==0)) || return 1
        builtin unset -v '_ble_syntax_tree[4]'
        ! builtin ble/builtin/visible-global --tree-links && ((${#_ble_local_index[@]}==0))
      }
      ble/test 'scope-tree-links'
      function scope-word-colors {
        local bleopt_native_backend=auto iN=6
        local -a _ble_syntax_tree=('' '' '2 2 -1 -1 d' '' '2 4 0 -1 3 4 1 -1 2 8' '')
        _ble_highlight_layer_syntax2_table=(left old old old old right)
        builtin ble/builtin/visible-global --word-colors 3 5 1 5 &&
          [[ ${_ble_highlight_layer_syntax2_table[*]} == 'left   3 8 right' ]] || return 1
        _ble_syntax_tree[2]='2 2 -1 -1 m1:7,$:bad'
        ! builtin ble/builtin/visible-global --word-colors 3 5 0 6 &&
          ! builtin ble/builtin/visible-global --word-colors 3 5 0 7 &&
          [[ ${_ble_highlight_layer_syntax2_table[*]} == 'left   3 8 right' ]] || return 1
        _ble_syntax_tree[2]='2 2 -1 -1 m1:7,$:9'
        builtin ble/builtin/visible-global --word-colors 3 5 0 6 &&
          [[ ${_ble_highlight_layer_syntax2_table[*]} == ' 7 9 3 8 ' ]]
      }
      function scope-paint-group {
        local stock_declarations=1 bleopt_native_backend=auto bad
        _ble_syntax_tree=('2 1 -1 -1 - ' '2 1 -1 1 9' '' 'n 1 0 -1 - 2 1 -1 -1 -')
        for bad in '0' '1 5' '1 01' '1 2 2' '1 3 2' '1 x'; do
          ! builtin ble/builtin/visible-global --paint-group "$bad" d &&
            [[ ${_ble_syntax_tree[0]} == '2 1 -1 -1 - ' ]] || return 1
        done
        ! builtin ble/builtin/visible-global --paint-group '1 4' 'bad value' &&
          builtin ble/builtin/visible-global --paint-group '1 2 4' 'm1:3,$:d' &&
          [[ ${_ble_syntax_tree[0]} == '2 1 -1 -1 m1:3,$:d' &&
             ${_ble_syntax_tree[1]} == '2 1 -1 1 9' &&
             ${_ble_syntax_tree[3]} == 'n 1 0 -1 - 2 1 -1 -1 m1:3,$:d' ]] || return 1
        builtin unset -v '_ble_syntax_tree[2]'
        ! builtin ble/builtin/visible-global --paint-group '1 4' d
      }
      function scope-paint-quoted {
        local stock_declarations=1 bleopt_native_backend=auto
        _ble_syntax_tree=('4 5 0 -1 - nnone 5 -1 -1 - ' '4 5 0 7 - nnone 5 -1 -1 -'
          '4 5 0 2 9 nnone 5 -1 -1 -' '4 5 0 2 - nnone 3 -1 -1 -')
        ! builtin ble/builtin/visible-global --paint-group '1 2' '4 x' quoted &&
          builtin ble/builtin/visible-global --paint-group '1 2 3 4' '4 5' quoted &&
          [[ ${_ble_syntax_tree[0]} == '4 5 0 -1 d nnone 5 -1 -1 -' &&
             ${_ble_syntax_tree[1]} == '4 5 0 7 d nnone 5 -1 -1 -' &&
             ${_ble_syntax_tree[2]} == '4 5 0 2 9 nnone 5 -1 -1 -' &&
             ${_ble_syntax_tree[3]} == '4 5 0 2 - nnone 3 -1 -1 -' ]]
      }
      ble/test '(scope-paint-quoted)'
      ble/test '(scope-paint-group)'
      ble/test '(scope-word-colors)'
    fi
    if [[ $bletest_scope_help == *--simple-batch* && $_ble_util_locale_encoding == UTF-8 ]]; then
      scope-simple-batch() (
        local bleopt_native_backend=auto _ble_local_simple_header= text= seed_rex='(seed)'
        local -a args=(270 1 -1 -1 1 3 2 5 4 6 7 8 9 '$' '$' ' if ')
        [[ seed =~ $seed_rex ]] || return 1
        printf -v text "cmd '%256s\n'\n# tail" ''
        ble/array#reserve-prototype 270
        _ble_syntax_stat=("${_ble_array_prototype[@]::270}")
        _ble_syntax_tree=("${_ble_syntax_stat[@]}")
        _ble_syntax_attr=("${_ble_syntax_stat[@]}")
        _ble_syntax_attr[269]=keep
        ! builtin ble/builtin/visible-global --simple-batch "${args[@]}" &&
          [[ ! $_ble_local_simple_header && ! ${_ble_syntax_tree[2]} && ${_ble_syntax_attr[269]} == keep ]] || return 1
        _ble_syntax_attr[269]=
        builtin ble/builtin/visible-global --simple-batch "${args[@]}" &&
          [[ $_ble_local_simple_header == 'syntax-v1 270 1 263 265 3 263' &&
             ${_ble_syntax_tree[262]} == '4 259 -1 260 - ' &&
             ${_ble_syntax_attr[262]} == 7 && ${_ble_syntax_attr[264]} == 9 &&
             ${_ble_syntax_stat[0]} == '1 -1 -1 -1 -1 -1 none 1' ]]
      )
      ble/test 'scope-simple-batch'
    fi
    if [[ $bletest_scope_help == *--unpack-paste* ]]; then
      function scope-unpack-paste/read {
        local packet=$1
        builtin ble/builtin/visible-global --unpack-paste
      }
      scope-unpack-paste() (
        local bleopt_native_backend=auto _ble_util_locale_encoding=UTF-8 bleopt_decode_abort_char=28
        local ble_paste_raw= paste_codes= header='paste-raw-v2 65 10 27 91 50 48 49 126 '
        local -a ble_terminal_paste=()
        local seed_rex='(seed)'
        [[ seed =~ $seed_rex ]] || return 1
        ! scope-unpack-paste/read "$header"$'rest 97 \nA\n\036' &&
          [[ ! ${ble_terminal_paste[0]+set} && ${BASH_REMATCH[1]} == seed ]] || return 1
        paste_codes=1
        ! scope-unpack-paste/read "$header"$'\n65 10 \nA\n\036' || return 1
        paste_codes= bleopt_decode_abort_char=126
        ! scope-unpack-paste/read "$header"$'\nA\n\036' || return 1
        bleopt_decode_abort_char=28
        scope-unpack-paste/read "$header"$'\nA\n\036' &&
          [[ ${ble_terminal_paste[0]} == $'A\n' && ${BASH_REMATCH[0]} == "$header" &&
             ${BASH_REMATCH[1]} == "${header#* }" && ${#BASH_REMATCH[@]} == 2 ]]
      )
      ble/test 'scope-unpack-paste'
    fi
    if [[ $bletest_scope_help == *--quoted-literal* ]]; then
      function scope-quoted-literal {
        local bleopt_native_backend=auto _ble_local_literal= wtxt='"a\"b\\c"'
        builtin ble/builtin/visible-global --quoted-literal &&
          builtin test "$_ble_local_literal" = 'a"b\c' || return 1
        _ble_local_literal=
        for wtxt in '"$HOME"' '"x""y"' '"a\nb"' '"!event"' '"unclosed'; do
          ! builtin ble/builtin/visible-global --quoted-literal && [[ ! $_ble_local_literal ]] || return 1
        done
      }
      ble/test 'scope-quoted-literal'
    fi
    if [[ $bletest_scope_help == *--word-match* ]] && builtin ble/builtin/visible-global --import-rows 2>/dev/null; then
      scope-word-match() (
        local seed_rex='(seed)' bleopt_native_backend=auto LC_ALL=C expected status actual word mode rex tail rex_element
        local -a args
        ble/syntax:bash/simple-word/get-rex_element /
        for mode in simple noglob expanded path path; do
          case $mode in
          (simple) rex=$_ble_syntax_bash_simple_rex_word ;;
          (noglob) rex=$_ble_syntax_bash_simple_rex_noglob_word1 ;;
          (expanded) rex=$_ble_syntax_bash_simple_rex_noglob_word2 ;;
          (path)
            if [[ $rex == *'|^/' ]]; then
              rex='^'$rex_element'[/]?|^[/]'
            else
              rex='^'$rex_element'/?|^/'
            fi ;;
          esac
          for word in 'abc' '"$x"' '$var' 'a/${b}/c' 'a*' "'界'" '' 'a b' "'open"; do
            if [[ $word =~ $rex ]]; then status=0; else status=3; fi
            expected=$(builtin declare -p BASH_REMATCH)
            [[ seed =~ $seed_rex ]]
            args=("$mode" "$word")
            if [[ $mode == path ]]; then tail=$word args=(path); fi
            actual=0
            builtin ble/builtin/visible-global --word-match "${args[@]}" || actual=$?
            ((actual==status)) && builtin test "$(builtin declare -p BASH_REMATCH)" = "$expected" || return 1
          done
        done
        local _ble_syntax_bash_simple_rex_word='^(.+)$'
        [[ seed =~ $seed_rex ]] && ! builtin ble/builtin/visible-global --word-match simple abc &&
          builtin test "${BASH_REMATCH[1]}" = seed
      )
      ble/test 'scope-word-match'
    fi
    if [[ $bletest_scope_help == *'--word-match path|separated|'* ]]; then
      scope-separated-match() (
        local seed_rex='(seed)' bleopt_native_backend=auto LC_ALL=C sep expected status actual
        local head tail rex rex_nocolon rex_hascolon rex_element
        for sep in : ,; do
          ble/syntax:bash/simple-word/get-rex_element "$sep"
          rex_nocolon='^('$rex_element')?$'
          rex_hascolon='^('$rex_element')?['$sep']'
          rex='^'$rex_element'['$sep']|^['$sep']'
          for tail in '' plain "$sep" "abc${sep}def" "'a${sep}b'$sep" '"$name"'"${sep}x" '$1'"${sep}z" "'open"; do
            for head in '' dir/ "bad${sep}prefix"; do
              if [[ $head =~ $rex_nocolon && $tail =~ $rex_hascolon ]]; then status=0; else status=3; fi
              expected=$(builtin declare -p BASH_REMATCH)
              [[ seed =~ $seed_rex ]]
              actual=0
              builtin ble/builtin/visible-global --word-match separated || actual=$?
              ((actual==status)) && builtin test "$(builtin declare -p BASH_REMATCH)" = "$expected" || return 1
            done
            if [[ $tail =~ $rex ]]; then status=0; else status=3; fi
            expected=$(builtin declare -p BASH_REMATCH)
            [[ seed =~ $seed_rex ]]
            actual=0
            builtin ble/builtin/visible-global --word-match path || actual=$?
            ((actual==status)) && builtin test "$(builtin declare -p BASH_REMATCH)" = "$expected" || return 1
          done
        done
        rex_nocolon='^(.+)$'
        [[ seed =~ $seed_rex ]] && ! builtin ble/builtin/visible-global --word-match separated &&
          builtin test "${BASH_REMATCH[1]}" = seed
      )
      ble/test 'scope-separated-match'
    fi
    if [[ $bletest_scope_help == *--quoted-word-match* ]] && builtin ble/builtin/visible-global --import-rows 2>/dev/null; then
      scope-quoted-word-match() (
        local bleopt_native_backend=auto LC_ALL=C ret word expected seed_rex='(seed)'
        ble/string#repeat a 16400
        for word in "\"$ret\"\$'\\x21'\"last\"" "'${ret}界'" "\"$ret\\😀\"" "\$'$ret\\n'"; do
          [[ $word =~ $_ble_syntax_bash_simple_rex_word ]] || return 1
          expected=$(builtin declare -p BASH_REMATCH)
          [[ seed =~ $seed_rex ]] && builtin ble/builtin/visible-global --quoted-word-match simple "$word" &&
            builtin test "$(builtin declare -p BASH_REMATCH)" = "$expected" || return 1
        done

        # A custom ERE can capture the entire word in a nested group.
        local _ble_syntax_bash_simple_rex_word='^(.+)$'
        [[ seed =~ $seed_rex ]] && ! builtin ble/builtin/visible-global --quoted-word-match simple "$word" &&
          [[ ${BASH_REMATCH[1]} == seed ]] && ble/syntax:bash/simple-word/is-simple "$word" &&
          builtin test "${BASH_REMATCH[1]}" = "$word"
      )
      ble/test 'scope-quoted-word-match'
    fi
    if [[ $bletest_scope_help == *--skip-empty-parse-cells* ]] &&
        builtin ble/builtin/visible-global --skip-empty-parse-cells check 2>/dev/null; then
      function scope-empty-states {
        local shift2_j=256 limit=0
        local -a _ble_syntax_stat=("${_ble_array_prototype[@]::257}") _ble_syntax_nest=("${_ble_array_prototype[@]::256}")
        _ble_syntax_stat[40]=state _ble_syntax_nest[100]=parent
        builtin ble/builtin/visible-global --skip-empty-parse-cells states && [[ $shift2_j == 100 ]] || return 1
        shift2_j=99
        builtin ble/builtin/visible-global --skip-empty-parse-cells states && [[ $shift2_j == 40 ]] || return 1
        # The original callback must still see every empty cell after replacement.
        (function ble/syntax/parse/shift.stat { :; }
         shift2_j=39
         ! builtin ble/builtin/visible-global --skip-empty-parse-cells states && [[ $shift2_j == 39 ]])
      }
      function scope-empty-tree {
        local i=255 beg=2 tree_array=tail_syntax_tree tofs=-1
        local -a tail_syntax_tree=("${_ble_array_prototype[@]::256}") node=()
        tail_syntax_tree[40]=first
        builtin ble/builtin/visible-global --skip-empty-parse-cells tree && [[ $i == 43 ]] || return 1
        i=255 tail_syntax_tree[80]=next
        builtin ble/builtin/visible-global --skip-empty-parse-cells tree && [[ $i == 83 ]]
      }
      ble/array#reserve-prototype 257
      ble/test 'scope-empty-states && scope-empty-tree'
    fi
    if [[ $bletest_scope_help == *--save-parse-tail* ]] && builtin ble/builtin/visible-global --import-rows 2>/dev/null; then
      function scope-save-parse-tail {
        local j2=4096 i2=5000 iN=5001 bleopt_native_backend=auto
        local -a _ble_syntax_stat=("${_ble_array_prototype[@]::4098}")
        local -a _ble_syntax_tree=("${_ble_array_prototype[@]::4097}")
        local -a _ble_syntax_nest=("${_ble_syntax_tree[@]}") _ble_syntax_attr=("${_ble_syntax_tree[@]}")
        local -a tail_syntax_stat tail_syntax_tree tail_syntax_nest tail_syntax_attr
        _ble_syntax_stat[4097]=end _ble_syntax_tree[4096]=$'a\nb'
        builtin ble/builtin/visible-global --save-parse-tail &&
          [[ ${#tail_syntax_stat[@]} == 2 && ${tail_syntax_stat[1]} == end &&
             ${tail_syntax_tree[0]} == $'a\nb' && ${tail_syntax_attr[0]+set} ]] || return 1
        tail_syntax_stat=() tail_syntax_tree=() tail_syntax_nest=() tail_syntax_attr=()
        if [[ $bletest_scope_help == *--prepare-layout-tail* ]]; then
          j2=2 i2=5 iN=4100
          builtin ble/builtin/visible-global --save-parse-tail &&
            [[ ${#tail_syntax_stat[@]} == 4096 && ${tail_syntax_stat[4095]} == end &&
               ${tail_syntax_tree[4094]} == $'a\nb' && ${tail_syntax_attr[4094]+set} ]] || return 1
          tail_syntax_stat=() tail_syntax_tree=() tail_syntax_nest=() tail_syntax_attr=()
        fi
        builtin unset -v '_ble_syntax_attr[10]'
        ! builtin ble/builtin/visible-global --save-parse-tail && ((${#tail_syntax_stat[@]}==0))
      }
      ble/array#reserve-prototype 4098
      ble/test 'scope-save-parse-tail'
    fi
    if [[ $bletest_scope_help == *--dense-color-buffers* ]]; then
      scope-paint-density() (
        local iN=16384
        ble/array#reserve-prototype "$iN"
        _ble_highlight_layer_plain_buff=("${_ble_array_prototype[@]::iN}")
        _ble_highlight_layer_syntax1_table=("${_ble_highlight_layer_plain_buff[@]}")
        _ble_highlight_layer_syntax2_table=("${_ble_highlight_layer_plain_buff[@]}")
        _ble_highlight_layer_syntax3_table=("${_ble_highlight_layer_plain_buff[@]}")
        _ble_highlight_layer_syntax_buff=("${_ble_highlight_layer_plain_buff[@]}" '')
        builtin ble/builtin/visible-global --dense-color-buffers || return 1
        # Preserve the element count but move one empty cell past the end.
        builtin unset -v '_ble_highlight_layer_syntax_buff[10]'
        _ble_highlight_layer_syntax_buff[iN+2]=
        ! builtin ble/builtin/visible-global --dense-color-buffers
      )
      ble/test 'scope-paint-density'
    fi
    if [[ $bletest_scope_help == *'--write-color-range [full]'* ]]; then
      scope-write-full-colors() (
        local umin=0 len=16384 IFS=' ' expected actual
        ble/array#reserve-prototype "$len"
        _ble_highlight_layer_syntax1_table=("${_ble_array_prototype[@]::len}")
        _ble_highlight_layer_syntax2_table=("${_ble_highlight_layer_syntax1_table[@]}")
        _ble_highlight_layer_syntax3_table=("${_ble_highlight_layer_syntax1_table[@]}")
        _ble_highlight_layer_syntax1_table[0]=0 _ble_highlight_layer_syntax3_table[len-1]=42
        expected=$(builtin printf '%s\n' "${_ble_highlight_layer_syntax1_table[*]}" \
          "${_ble_highlight_layer_syntax2_table[*]}" "${_ble_highlight_layer_syntax3_table[*]}")
        actual=$(builtin ble/builtin/visible-global --write-color-range full) && [[ $actual == "$expected" ]] || return 1
        _ble_highlight_layer_syntax3_table[len]=suffix
        ! actual=$(builtin ble/builtin/visible-global --write-color-range full) && [[ ! $actual ]]
      )
      ble/test 'scope-write-full-colors'
    fi
    if [[ $bletest_scope_help == *--copy-cells* ]]; then
      function scope-copy-cells {
        local -a src=("${_ble_array_prototype[@]::1024}") dst=(keep) sparse=([1023]=last)
        src[1]=$'\n\t' src[1023]='last glyph'
        builtin ble/builtin/visible-global --copy-cells src dst 1024 &&
          [[ ${#dst[@]} == 1024 && ${dst[1]} == $'\n\t' && ${dst[1023]} == 'last glyph' ]] || return 1
        dst[0]=prefix dst[1024]=sentinel
        builtin ble/builtin/visible-global --copy-cells src dst 1024 1 1024 1023 &&
          [[ ${#dst[@]} == 1025 && ${dst[0]} == prefix && ${dst[1024]} == sentinel ]] || return 1
        ! builtin ble/builtin/visible-global --copy-cells src dst 1024 0 &&
          ! builtin ble/builtin/visible-global --copy-cells sparse dst &&
          ! builtin ble/builtin/visible-global --copy-cells src dst 1024 1 1024 1024 &&
          [[ ${dst[0]} == prefix && ${dst[1024]} == sentinel ]]
      }
      ble/array#reserve-prototype 1024
      ble/test 'scope-copy-cells'

      # A style callback may shorten the copied slice after end was computed.
      scope-compose-range() (
        local iN=1040 umin=3 umax=1038 ble_highlight_native_full= gprev=0
        local -a _ble_highlight_layer_plain_buff=("${_ble_array_prototype[@]::1040}")
        local -a _ble_highlight_layer_syntax_buff=("${_ble_array_prototype[@]::1040}")
        _ble_highlight_layer_plain_buff[3]=glyph _ble_highlight_layer_syntax_buff[1039]=tail
        function ble/util/assign-array { changes=("end $len"); }
        function ble/highlight/layer:syntax/.cached-styles { changes=(); len=1; }
        ble/highlight/layer:syntax/.native-compose cached &&
          [[ ${#_ble_highlight_layer_syntax_buff[@]} == 5 &&
            ${_ble_highlight_layer_syntax_buff[3]} == glyph && ${_ble_highlight_layer_syntax_buff[4]} == tail ]]
      )
      ble/array#reserve-prototype 1040
      ble/test 'scope-compose-range'

      # Retaining the suffix must preserve this Bash version's nameref side effects.
      function scope-plain-range {
        local iN=1024 DMIN=0 DMAX=1024 bleopt_native_backend=${2:-auto} cursor=0
        local ble_textarea_native_plain_beg=0 ble_textarea_short_locale= ble_textarea_native_plain_text=x
        local ble_textarea_native_plain_format="${bleopt_tab_width:-$_ble_term_it}:$_ble_term_el$_ble_term_nl"
        local -a offsets=(0 1024) ble_textarea_native_plain=("${_ble_array_prototype[@]::1024}")
        local -a _ble_highlight_layer_plain_buff=("${ble_textarea_native_plain[@]}")
        _ble_highlight_layer_plain_buff[1023]=tail
        case $1 in
        (nameref) local -n DMAX0='offsets[(cursor++)%2]' ;;
        (expr) local DMAX0='offsets[(cursor++)%2]' ;;
        esac
        ble/highlight/layer:plain/update x 0
        ret=$cursor
        [[ ${#_ble_highlight_layer_plain_buff[@]} == 2048 &&
          ${_ble_highlight_layer_plain_buff[2047]} == tail ]]
      }
      ble/test 'scope-plain-range nameref bash && expected=$ret &&
                scope-plain-range nameref auto && [[ $ret == "$expected" ]] &&
                scope-plain-range expr auto && [[ $ret == 1 ]]'

      # A highlighter may supply its own buffer and overwrite the local iN.
      scope-paint-buffer() (
        local text=sample umin=-1 umax=-1 bleopt_native_backend=auto
        local -a custom_rows=(a marker) _ble_textarea_buffer=() _ble_textmap_ichg=(0) _ble_textmap_glyph=(a)
        function ble/highlight/layer/update {
          HIGHLIGHT_BUFF=custom_rows HIGHLIGHT_UMIN=0 HIGHLIGHT_UMAX=2
          iN='(custom_rows[1]=1040)'
        }
        function ble/highlight/layer/getg { g=0; }
        function ble/color/g2sgr { ret=; }
        ble/textarea#update-text-buffer
        [[ ${custom_rows[1]} == marker && ${_ble_textarea_buffer[1]} == marker ]]
      )
      ble/test 'scope-paint-buffer'
    fi
    if [[ $bletest_scope_help == *--local-shadow* ]]; then
      function scope-local-shadow {
        local _ble_local_native_scope=1 bleopt_native_backend=auto bletest_missing=local
        builtin ble/builtin/visible-global --local-shadow bletest_missing &&
          ! ble/variable#is-global bletest_missing &&
          ! builtin ble/builtin/visible-global --local-shadow bletest_scope_value &&
          (builtin trap : CHLD; ! builtin ble/builtin/visible-global --local-shadow bletest_missing) &&
          (function ble/variable#is-global/.test { return 0; }
           ! builtin ble/builtin/visible-global --local-shadow bletest_missing &&
             ble/variable#is-global bletest_missing)
      }
      ble/test 'scope-local-shadow'
    fi
    if [[ $bletest_scope_help == *--hidden-unset* ]]; then
      ble/test 'scope-missing && scope-readonly && ! builtin ble/builtin/visible-global --hidden-unset bletest_scope_value'
      ble/test 'scope-depth 19 && ! scope-depth 20'
    fi
    if [[ $bletest_scope_help == *--absent-global* ]]; then
      ble/test 'builtin ble/builtin/visible-global --absent-global bletest_missing &&
                ! builtin ble/builtin/visible-global --hidden-unset bletest_missing &&
                ! builtin ble/builtin/visible-global --absent-global bletest_scope_value'
      ble/test '(local bletest_missing=local
                 builtin ble/builtin/visible-global --absent-global bletest_missing &&
                 readonly bletest_missing && ! builtin ble/builtin/visible-global --absent-global bletest_missing)'
      ble/test '(builtin trap : CHLD; ! builtin ble/builtin/visible-global --absent-global bletest_missing)'
    fi
    if [[ $bletest_scope_help == *--plan-handlers* ]]; then
      ble/test '(builtin ble/builtin/visible-global --plan-handlers "${_ble_syntax_plan_handler_names[@]}" || exit 1
                 function ble/syntax/highlight/vartype { ret=1; }
                 ! builtin ble/builtin/visible-global --plan-handlers "${_ble_syntax_plan_handler_names[@]}")'
    fi
    if [[ $bletest_scope_help == *--passive-reads* ]]; then
      ble/test 'builtin ble/builtin/visible-global --passive-reads bletest_scope_value bletest_absent 1 "?"'
      ble/test '(local -n bletest_indirect=bletest_scope_value
                 ! builtin ble/builtin/visible-global --passive-reads bletest_scope_value bletest_indirect &&
                 ! builtin ble/builtin/visible-global --passive-reads SECONDS)'
    fi
    ble/test '(builtin trap : CHLD; ! scope-missing)'
    function scope-parser-tail {
      local text=$'前😀abc\n\n' tail=untouched
      if builtin ble/builtin/visible-global --parse-tail 2; then
        [[ $tail == "${text:2}" ]] || return 1
        if [[ $bletest_scope_help == *' | --parse-tail OFFSET|resumed | '* ]]; then
          local i=1 i2=2 bleopt_native_backend=auto
          tail=untouched
          ! builtin ble/builtin/visible-global --parse-tail resumed && [[ $tail == untouched ]] || return 1
          i=2
          builtin ble/builtin/visible-global --parse-tail resumed && [[ $tail == "${text:2}" ]] || return 1
          local _ble_syntax_scope_status=unavailable
          tail=untouched
          ! builtin ble/builtin/visible-global --parse-tail resumed && [[ $tail == untouched ]] || return 1
        fi
      else
        [[ $tail == untouched ]] || return 1
      fi
      tail=untouched
      ! builtin ble/builtin/visible-global --parse-tail 010 && [[ $tail == untouched ]]
    }
    ble/test 'scope-parser-tail'
    function scope-highlight-word {
      local text=$'前😀abc\n\n' _ble_local_word_slice=untouched p0=1 p1=3
      if builtin ble/builtin/visible-global --word-slice bounds; then
        [[ $_ble_local_word_slice == "${text:p0:p1-p0}" ]] || return 1
      else
        [[ $_ble_local_word_slice == untouched ]] || return 1
      fi
      _ble_local_word_slice=untouched p0='p1-2'
      ! builtin ble/builtin/visible-global --word-slice bounds && [[ $_ble_local_word_slice == untouched ]]
    }
    ble/test 'scope-highlight-word'
    if [[ $bletest_scope_help == *' | --same-source-word | '* ]]; then
      function scope-painter-offset {
        local wbeg=$1 wlen=$2
        builtin ble/builtin/visible-global --same-source-word
      }
      function scope-painter-word {
        local bleopt_native_backend=auto ble_highlight_native_slice=1
        local text='前😀abc' _ble_syntax_text='前😀abc' wtxt='😀a'
        local p0=1 p1=3 _ble_local_word_slice
        # Under a single-byte locale the existing Rust word reader declines.
        builtin ble/builtin/visible-global --word-slice bounds || return 0
        scope-painter-offset 1 2 || return 1
        wtxt=other
        ! scope-painter-offset 1 2 || return 1
        wtxt='😀a' _ble_syntax_text=changed
        ! scope-painter-offset 1 2
      }
      ble/test 'scope-painter-word'
    fi
    if [[ $bletest_scope_help == *' | --parse-slice delimiter|word|operand|completed | '* ]]; then
      function scope-parser-token {
        local bleopt_native_backend=auto native=1 text='前😀abc' i=1 len=3 kind=v
        local _ble_local_parser_token= wbegin=2 wlen=2
        local tail
        builtin ble/builtin/visible-global --parse-tail 1 || return 0
        builtin ble/builtin/visible-global --parse-slice delimiter && [[ $_ble_local_parser_token == 😀a ]] &&
          builtin ble/builtin/visible-global --parse-slice word && [[ $_ble_local_parser_token == 😀ab ]] &&
          builtin ble/builtin/visible-global --parse-slice operand && [[ $_ble_local_parser_token == ab ]] &&
          builtin ble/builtin/visible-global --parse-slice completed && [[ $_ble_local_parser_token == ab ]] || return 1
        if [[ $bletest_scope_help == *'--parse-slice reference|operator'* ]]; then
          local off=2 name=abc __ble_after=5
          text='前😀abc:?'
          builtin ble/builtin/visible-global --parse-slice reference && [[ $_ble_local_parser_token == abc ]] &&
            builtin ble/builtin/visible-global --parse-slice operator && [[ $_ble_local_parser_token == ':?' ]] || return 1
        fi
        text='前😀XYZ' kind=r
        builtin ble/builtin/visible-global --parse-slice operand && [[ $_ble_local_parser_token == Y ]] || return 1
        i='2+1'
        ! builtin ble/builtin/visible-global --parse-slice word && [[ $_ble_local_parser_token == Y ]]
      }
      ble/test 'scope-parser-token'
    fi
    function scope-nounset {
      local bleopt_native_backend=$1 _ble_local_native_scope=1 bletest_missing=value
      local __ble_var_set __ble_var_val __ble_var_att
      set -u
      ble/variable#load-user-state bletest_missing global
      printf '%s/%s/%s' "$__ble_var_set" "$__ble_var_val" "$__ble_var_att"
    }
    ble/test 'expected=$(scope-nounset bash 2>/dev/null) && actual=$(scope-nounset auto 2>/dev/null) && [[ $actual == "$expected" ]]'

    ble/test 'declare -gn bletest_scope_ref=bletest_scope_value && ! builtin ble/builtin/visible-global bletest_scope_ref'
    ble/test '! bletest_scope_value=temporary builtin ble/builtin/visible-global bletest_scope_value'
    function observe-scope {
      local bleopt_native_backend=$1 _ble_local_native_scope=1
      bletest_scope_value=before
      builtin trap 'bletest_scope_value=after' CHLD
      ble/variable#is-global bletest_scope_value
      builtin trap - CHLD
      ret=$bletest_scope_value
    }
    # Some Bash releases deliver CHLD immediately after the scope probe.
    ble/test 'observe-scope bash && expected=$ret && observe-scope auto && [[ $ret == "$expected" ]]'

    # The last loader may make the normally silent variable lookup observable.
    function ble/variable#load-user-state/variable:bletest_install_trap {
      builtin trap 'bletest_scope_child=observed' CHLD
      __ble_var_set=set __ble_var_val=provided __ble_var_att=
    }
    function scope-after-loader {
      local bleopt_native_backend=$1 ble_highlight_native_full=1 bletest_scope_child=
      ble/variable#print-user-definitions --hidden-only bletest_scope_value bletest_install_trap >/dev/null
      builtin trap - CHLD
      ret=$bletest_scope_child
    }
    ble/test 'scope-after-loader bash && expected=$ret && scope-after-loader auto && [[ $ret == "$expected" ]]'
    ble/test/end-section
  fi
)

# Escapes in a double quote create restart points even when the entire
# embedded program is one shell word. Insert a quote inside the parsed span.
if ((_ble_bash>=40400)); then
  ble/test/start-section 'ble/syntax/quoted-escapes' 12
  (
    function quoted-tables {
      local bleopt_native_backend=$1
      ble/syntax/initialize-vars
      ble/syntax/parse "$before" ''
      declare -p "${_ble_syntax_VARNAMES[@]}"
      ble/syntax/parse "$after" '' "$at" "$((at+1))" "$at"
      declare -p "${_ble_syntax_VARNAMES[@]}"
    }
    ble/string#repeat 'row \" \\ \$ \` \q \界 '$'\\\n' 80
    before='echo "'$ret'${HOME}" tail'
    at=$((${#before}/2))
    after=${before::at}'"'${before:at}
    ble/test 'expected=$(quoted-tables bash) && actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
    # Escapes create a nested double quote. Neighboring ANSI-C and single
    # quotes are still part of the same argument after an edit at the join.
    ble/string#repeat $'row 界\n' 220
    prefix='VAR=1 python3 -c "'$ret'\"quoted\"\$x"'
    before=$prefix"\$'\\x21'"'"next\\end"'"'single' out"
    at=${#prefix}
    after=${before::at}"'"${before:at}
    ble/test 'expected=$(quoted-tables bash) && actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
    # A live expansion after the last backslash rejects the whole argument.
    before='VAR=1 python3 -c "'$ret'\"quoted\"$HOME" out'
    at=$((${#before}-12))
    after=${before::at}"'"${before:at}
    ble/test 'expected=$(quoted-tables bash) && actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
    ble/test '(function ble/syntax:bash/check-plain-with-escape { return 1; };
               ! ble/syntax/parse/.template-grammar plan)'
    # shlex.quote joins closed quoted pieces into one shell argument. Edits
    # at a piece boundary must resume with the same word and previous sibling.
    ble/string#repeat $'row 界\n' 200
    prefix="VAR=1 python3 -c '$ret'"
    before=$prefix"\"'\"''\"end\" out"
    at=${#prefix}
    after=${before::at}"'"${before:at}
    ble/test 'expected=$(quoted-tables bash) && actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
    before=$prefix'"$HOME" out'
    after=${before::at}"'"${before:at}
    ble/test 'expected=$(quoted-tables bash) && actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
    (
      # The apostrophe in an early Python string ends and reopens the
      # shell quote. Edit the join after parsing the whole word in Rust.
      ble/string#repeat $'print(label) # 界\n' 100
      join="'\"'\"'"
      prefix="python3 -c 'label = "
      before=$prefix$join"row"$join$'\n'$ret"'"
      at=${#prefix}
      after=${before::at}\\${before:at}
      ble/test 'expected=$(quoted-tables bash) && actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
    )
    (
      # A long embedded program can contain several adjacent quoted pieces.
      # Change the boundary before the final piece and compare every restart.
      ble/string#repeat 'rows.append({\"name\": \"sample\", \"count\": 42})'$'\n' 72
      quoted_body=$ret quoted_join="\"\$'\\x21'\""
      prefix='PYTHONPATH=. python3 -c "rows = []'$'\n'$quoted_body'# '$quoted_join$'\n'$quoted_body'# '
      at=${#prefix}
      before=$prefix$quoted_join$'\n'$quoted_body'print(len(rows))" out'
      after=${before::at}\\${before:at}
      ble/test '((${#before}>8192)) && expected=$(quoted-tables bash) &&
                actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
      # Reopen the same shell argument sixteen times. Edit the eighth join.
      ble/string#repeat 'row = [\"name\", 42]'$'\n' 32
      ble/string#repeat "$ret$quoted_join" 8
      middle='VAR=1 python3 -c "'$'\n'$ret
      before=$middle$ret'pass" out'
      at=$((${#middle}-${#quoted_join}))
      after=${before::at}\\${before:at}
      ble/test '((${#before}>8192&&${#before}<65536)) && expected=$(quoted-tables bash) &&
                actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
      # A shell expansion between literal pieces must leave the series before
      # calling its loader. Observe the new quote handler at subsequent offsets.
      function ble/variable#load-user-state/variable:bletest_quote_stop {
        printf 'expansion %s %s\n' "$i" "${_ble_local_quote_series:-ended}"
        _ble_syntax_context_proc[_ble_ctx_QUOT]=ble/test:syntax/after-quote
        __ble_var_set=set __ble_var_val=observed __ble_var_att=
      }
      function ble/test:syntax/after-quote {
        printf 'after-quote %s\n' "$i"
        ble/syntax:bash/ctx-quot "$@"
      }
      prefix=$prefix$quoted_join' next=${bletest_quote_stop}'$'\n'
      at=${#prefix}
      before=$prefix$quoted_body'" out'
      after=$prefix\\$quoted_body'" out'
      ble/test 'expected=$(quoted-tables bash) && actual=$(quoted-tables auto) &&
                [[ $expected == *" ended"* && $expected == *"after-quote "* && $actual == "$expected" ]]'
    )
    ble/function#copy ble/syntax:bash/check-quotes ble/test/stock-check-quotes
    function ble/syntax:bash/check-quotes {
      local start=$i
      ble/test/stock-check-quotes "$@" || return 1
      _ble_syntax_attr[start]=$_ble_attr_ERR
    }
    before=$prefix"\"'\"'' out"
    after=${before::at}"'"${before:at}
    ble/test 'expected=$(quoted-tables bash) && actual=$(quoted-tables auto) && [[ $actual == "$expected" ]]'
  )
  (
    [[ -x $_ble_base/bin/ble-native ]] || exit 0
    function quoted-frame {
      builtin printf %s "$1" |
        "$_ble_base/bin/ble-native" syntax quoted-frame ascii 0 "${#1}" -1 -1 1 >/dev/null 2>&1
    }
    # Both words cross the old 64 Ki character limit. Dense escapes stay
    # on the escaped-run path to avoid importing thousands of restart rows.
    ble/string#repeat $'plain line\n' 6600
    body='"'$ret
    ble/string#repeat "\"\$'\\x21'\"" 8
    body=$body$ret
    ble/string#repeat '\"' 4200
    sparse=$body'"' dense=$body$ret'"'
    ble/test 'quoted-frame "$sparse" && ! quoted-frame "$dense"'
  )
  ble/test/end-section
fi

# Compare a reusable function-body template, including a dirty insertion
# in front of an existing command and a callback that changes later syntax.
if ((_ble_bash>=40400)); then
  ble/test/start-section 'ble/syntax/templates' 55
  (
    function template-edit {
      local bleopt_native_backend=$1 prefix=$'echo before\n' suffix='() { echo after; }'
      ble/syntax/initialize-vars
      ble/syntax/parse "$prefix$suffix" ''
      ble/syntax/parse "$prefix$input$suffix" '' "${#prefix}" "$((${#prefix}+${#input}))" "${#prefix}"
      declare -p "${_ble_syntax_VARNAMES[@]}"
    }
    ble/string#repeat $'function f:one { if [[ "$x" == ok ]]; then echo "$x"; fi; }\nfunction ns/f { return 0; }\n' 23
    input=$ret'func '
    ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'

    (
      local _ble_bash_BASH_REMATCH_level=1 _ble_bash_IFS=$' \t\n'
      _ble_bash_BASH_REMATCH=('ab' 'b')
      ble/string#repeat $'function demo { IFS=$x; echo "$IFS" "${#BASH_REMATCH}" "${BASH_REMATCH[1]}"; }\n' 20
      input=$ret'func '
      ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'
      ble/test '(_ble_bash_IFS=; expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]])'
      ble/test '(unset _ble_bash_IFS; expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]])'
      function ble/variable#load-user-state/variable:BASH_REMATCH {
        __ble_var_set=set __ble_var_val=custom __ble_var_att=
      }
      ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'
    )

    (
      local bletest_missing=shadow
      ble/string#repeat $'function demo { local bletest_new=$bletest_missing; ((bletest_new++)); echo ${bletest_missing:-x}; }\n' 14
      input=$ret'func '
      ble/test '(_ble_bash_set+=u; expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]])'
      ble/test '(bleopt_highlight_variable=; expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]])'
    )

    (
      # Braced empty values still examine :? and record two-byte lookahead.
      declare -g bletest_empty='' bletest_scalar=present
      declare -gx bletest_export=present
      declare -gi bletest_integer=12
      local -a _ble_edit_exec_lastparams=(first '' third)
      ble/string#repeat $'function demo { echo "$@" "$$" "$1" "$2" "${3}" "${4:-fallback}" "${bletest_scalar:?}" "${bletest_empty:?}" "$bletest_export" "$bletest_integer"; }\n' 10
      input=$ret'func '
      ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'
      function ble/variable#load-user-state/variable:bletest_scalar {
        __ble_var_set=set __ble_var_val= __ble_var_att=
      }
      ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'
    )

    # The planner resumes inside a loop or after a multiline control
    # operator. Both the new interior frame and the old suffix need exact links.
    ble/string#repeat $'function seed {\n  for item in a b; do\n    echo "$item"\n  done\n  [[ -n $item ]] &&\n    ((n++))\n  [[ -z $item ]] ||\n    echo done\n}\n' 10
    input=$ret'func '
    ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'

    # Verify the initial tables and a restart inside a pattern. Spaces
    # before a newline belong to the next context in a for word list.
    (
      function compound-edit {
        local bleopt_native_backend=$1 at=${#head}
        ble/syntax/initialize-vars
        ble/syntax/parse "$input" ''
        declare -p "${_ble_syntax_VARNAMES[@]}"
        ble/syntax/parse "${input::at}z${input:at}" '' "$at" "$((at+1))" "$at"
        declare -p "${_ble_syntax_VARNAMES[@]}"
      }
      ble/string#repeat x 1100
      suffix=$'\n# '$ret$'\n'
      head=$'#!/bin/bash\nfunction demo {\n  case $key:${name%+} in\n  (vi_[x'
      input=$head$'s]map:*) out=$key ;; # comment\n  (a|b) ;;\n  (*) out= ;;\n  esac\n  [[ $key == vi_[no]map ]] && ((n!=1))\n}\n'$suffix
      ble/test 'expected=$(compound-edit bash) && actual=$(compound-edit auto) && [[ $actual == "$expected" ]]'
      head=$'#!/bin/bash\nfor item in "${arr[@]}" '
      input=$head$' \n do echo "${item%%:*}"; done\nfor arg in a b; do echo "$arg"; done\n'$suffix
      ble/test 'expected=$(compound-edit bash) && actual=$(compound-edit auto) && [[ $actual == "$expected" ]]'
      ble/test '(_ble_bash_set+=u; expected=$(compound-edit bash) && actual=$(compound-edit auto) && [[ $actual == "$expected" ]])'
      head=$'#!/bin/bash\ncase $x in (foo['
      input=$head$'a-z]|bar) echo x ;;& (x) ;; esac\n[[ $x == vi_[abc ]]\n'$suffix
      ble/test 'expected=$(compound-edit bash) && actual=$(compound-edit auto) && [[ $actual == "$expected" ]]'
      head=$'#!/bin/bash\nfunction demo {\n  arr[48+'
      input=$head$'n]=$value; local d[idx]=word; a[0]=\n  "$filter" "${data:i}"\n}\n'$suffix
      ble/test 'expected=$(compound-edit bash) && actual=$(compound-edit auto) && [[ $actual == "$expected" ]]'
      head=$'#!/bin/bash\n[[ ( $x =~ $re || $y == ["$'
      input=$head$'chars"] ) && $key == [$\' \\t\'] ]] || ((i++))\nout=${out%$\'\\n\'}\n'$suffix
      ble/test 'expected=$(compound-edit bash) && actual=$(compound-edit auto) && [[ $actual == "$expected" ]]'
      head=$'#!/bin/bash\narr[1]+=v; a[$k]=foo; arr['
      input=$head$'index]=$value; a[0]=~user; [[ $x == ["$v" ]]\n'$suffix
      ble/test 'expected=$(compound-edit bash) && actual=$(compound-edit auto) && [[ $actual == "$expected" ]]'
      # A run of comments crosses the template limit at a command boundary.
      ble/string#repeat $'# abcdefghijklmnopqrstuvwxyz\n' 320
      head=$'#!/bin/bash\necho first\n'$ret$'a[0'
      input=$head$']=second\necho "$a"\n'$suffix
      ble/test 'expected=$(compound-edit bash) && actual=$(compound-edit auto) && [[ $actual == "$expected" ]]'
    )

    # A large comment separates two functions. Check offsets and the old
    # suffix when a mixed-source paste crosses the former 64 Ki limit.
    (
      ble/string#repeat '界' 66000
      input=$'function first { echo ok; }\n#'$ret$'\nfunction second { echo "$HOME"; }\nfunc '
      ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'
    )

    # The long command prefix can trigger a mixed scan before the heredoc.
    # After the literal body the parser must resume in the enclosing script.
    ble/string#repeat $'print("$value")\n' 80
    input=$'A=1 B=2 C=3 python3 -u - <<\'PY\'\n'$ret$'PY\n'$input
    ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'
    input=$'python3 - <<"PY"\nbody'
    ble/test '(readonly header=keep word=keep; text=$input i=0 ctx=0
               ble/syntax/parse/.near-heredoc && ((_ble_local_lex_after==17)))'

    # The simple helper rejects a leading assignment. A CHLD trap can
    # observe the worker even when it rejects the input.
    function simple-worker-called {
      local text=$1 i=0 inest=-1 tprev=-1 called=
      function ble/util/assign/consume { called=1; return 1; }
      ! ble/syntax/parse/.native simple && [[ $called ]]
    }
    ble/test '(! simple-worker-called VAR=value)'
    ble/test '(simple-worker-called "echo x=y")'
    ble/test '(builtin trap : CHLD; simple-worker-called VAR+=value)'

    # Arithmetic identifiers use the active variable attributes and the expr
    # lookup mode. The function name, word fragments and nested index exercise
    # both line entry points and the parser that resumes at a frame boundary.
    local -i sample_integer=2
    local sample_expr='2+7'
    local -a sample_values=([2]=value)
    ble/string#repeat $'function example#inner() {\n  local t=$((sample_expr+(sample_integer*16#A)))\n  ((t>=0&&t++)) && echo prefix:$t*end "${sample_values[sample_integer]}"\n}\n' 16
    input=$ret'func '
    ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'

    # Paste a run of numeric indexes into an existing array. Arithmetic
    # expressions, substitutions, positional entries and adjacent quotes
    # can end the native run; all their original handlers must resume.
    function indexed-edit {
      local bleopt_native_backend=$1 prefix='f() { a=( [0]=prev ' suffix=' [12+3]=tail ); }'
      ble/syntax/initialize-vars
      ble/syntax/parse "$prefix$suffix" ''
      ble/syntax/parse "$prefix$input$suffix" '' "${#prefix}" "$((${#prefix}+${#input}))" "${#prefix}"
      declare -p "${_ble_syntax_VARNAMES[@]}"
    }
    ble/string#repeat $'[01]=one [2]= [3]+=42 [4]=\'a $x\' [5]=\'\'\n' 32
    input=$ret' [2+4]=$x [$(echo 2)]=v 17 [3]=a"b" '$ret
    ble/test 'expected=$(indexed-edit bash) && actual=$(indexed-edit auto) && [[ $actual == "$expected" ]]'

    # Quoted words, unindexed numbers, paths and designators share a
    # list. Keep the word's opening state and resume at an expansion.
    ble/string#repeat $'007 -1 path/file plain \'two words\' \'\' [8]=last\n' 27
    input=$ret' "$HOME" bare$HOME \; a"b" file* '$ret
    ble/test 'expected=$(indexed-edit bash) && actual=$(indexed-edit auto) && [[ $actual == "$expected" ]]'

    # Split the first frame inside a quoted entry, then resume at a shell
    # expansion before the original suffix of the edited array.
    ble/string#repeat "12345678 'a long positional argument' [12345]=value " 170
    input=$ret'"$HOME"'
    ble/test 'expected=$(indexed-edit bash) && actual=$(indexed-edit auto) && [[ $actual == "$expected" ]]'

    # A registry name can stay constant even when its implementation changes.
    # Record callback offsets as well as the dirty tables.
    (
      ble/function#copy ble/syntax:bash/ctx-values bletest/stock-values
      ble/function#copy ble/syntax:bash/ctx-values/check-word-end bletest/stock-value-end
      function ble/syntax:bash/ctx-values {
        printf 'value %s\n' "$i"
        bletest/stock-values "$@"
      }
      function ble/syntax:bash/ctx-values/check-word-end {
        printf 'word-end %s\n' "$i"
        bletest/stock-value-end "$@"
      }
      ble/string#repeat 'alpha beta gamma ' 100
      input=$ret
      ble/test 'expected=$(indexed-edit bash) && actual=$(indexed-edit auto) &&
                [[ $expected == *"value "* && $expected == *"word-end "* && $actual == "$expected" ]]'
    )
    (
      function bletest/value-callback {
        printf 'registered %s\n' "$i"
        ble/syntax:bash/ctx-values "$@"
      }
      function ble/variable#load-user-state/variable:bletest_registration {
        _ble_syntax_context_proc[_ble_ctx_VALX]=bletest/value-callback
        __ble_var_set=set __ble_var_val=ready __ble_var_att=
      }
      ble/string#repeat 'alpha beta gamma ' 100
      input='$bletest_registration '$ret
      ble/test 'expected=$(indexed-edit bash) && actual=$(indexed-edit auto) &&
                [[ $expected == *"registered "* && $actual == "$expected" ]]'
    )

    ble/test '(_ble_syntax_bash_chars[_ble_ctx_PWORD]+=a-z; ! ble/syntax/parse/.indexed-grammar)'
    # Paste a mixed function, including an insertion before an existing suffix. Exercise partial updates inside a
    # parameter pattern, a literal brace in a command, and an arithmetic loop.
    ble/string#repeat $'function demo() {\n  local s=${s%%["$trim"]*}; bin-{arch} "$s"\n  for ((n=0;n<10;n++)); do echo ${s%[a-z0-9]*}; done\n}\n' 16
    input=$ret
    ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $expected == "$actual" ]]'
    ble/test '(set +B; shopt -s expand_aliases; alias "bin-{arch}=[[" &&
               expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $expected == "$actual" ]])'
    (
      # The loader installs a wrapper under the registered name mid-parse.
      # Subsequent character classes must still call it at the canonical offsets.
      ble/function#copy ble/syntax:bash/ctx-bracket-expression bletest/stock-bracket
      function ble/variable#load-user-state/variable:bletest_install_bracket {
        function ble/syntax:bash/ctx-bracket-expression {
          printf 'bracket %s\n' "$i"
          bletest/stock-bracket "$@"
        }
        __ble_var_set=set __ble_var_val=ok __ble_var_att=
      }
      input=$'echo "$bletest_install_bracket"\n'$input
      ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) &&
                [[ $expected == *"bracket "* && $actual == "$expected" ]]'
    )
    (
      # Each accepted frame checks its alias list before applying variable
      # attributes. An alternate classifier can change an alias while running.
      ble/function#copy ble/syntax/highlight/vartype bletest/stock-vartype
      function ble/syntax/highlight/vartype {
        if [[ $1 == bletest_mark ]]; then alias tool=if; fi
        bletest/stock-vartype "$@"
      }
      shopt -s expand_aliases
      ble/string#repeat $'tool args; echo "$x"\n' 80
      input=$'#!/bin/bash\necho "$bletest_mark"\n'$ret
      ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $expected == "$actual" ]]'
    )

    # The canonical parser tries an argument-class match before quotes;
    # arithmetic and whitespace use separate regular expressions.
    local indexed_quote="'"
    ble/test '(local k=$_ble_ctx_ARGI; _ble_syntax_bash_chars[k]=${_ble_syntax_bash_chars[k]//"$indexed_quote"}
               ! ble/syntax/parse/.indexed-grammar)'
    ble/test '(_ble_syntax_bash_chars[_ble_ctx_EXPR]+=a-z; ! ble/syntax/parse/.indexed-grammar)'
    ble/test '(_ble_syntax_bash_RexIFSs="[ ]+"; ! ble/syntax/parse/.indexed-grammar)'

    function indexed-trace {
      local bleopt_native_backend=$2 observed=no prefix='values=( [0]=before ' input
      ble/string#repeat '[123]=word ' 120
      input=$prefix$ret')'
      local point=$((${#prefix}+7*11))
      if [[ $1 == debug ]]; then
        # Only the parse function inherits this trap.
        builtin declare -ft ble/syntax/parse
        builtin trap 'if [[ ${FUNCNAME[0]-} == ble/syntax/parse && ${i-} == "$point" ]]; then observed=yes; fi' DEBUG
      else
        builtin trap 'case " ${FUNCNAME[*]} " in (*" ble/syntax/parse/.native-indexed "*) observed=yes ;; esac' CHLD
      fi
      ble/syntax/initialize-vars
      ble/syntax/parse "$input" ''
      builtin trap - DEBUG CHLD
      printf '%s' "$observed"
    }
    ble/test '[[ $(indexed-trace debug bash) == yes && $(indexed-trace debug auto) == yes ]]'
    ble/test '[[ $(indexed-trace child bash) == no && $(indexed-trace child auto) == no ]]'

    # Alternate values include one more character of lookahead for an
    # empty or missing variable. Check both the restored parse state and
    # the coloring of the surrounding arithmetic, quotes and lists.
    local bletest_empty= bletest_full=ok
    ble/string#repeat $'function expansion() {\n  local a=(one two); echo ${#a[@]} ${bletest_empty:?why} ${bletest_full:+"$x"} ${a[0]//one/TWO}\n  [[ "$x" != foo* ]] && printf "%s" pre{a,b}post $\'\\x1b[0m\'\n}\n' 18
    input=$ret'func '
    ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'

    ble/string#repeat $'function plustest() {\n  local v=0; ((v+=42)); echo "$v"\n  echo {a+b,c+d} {a,bc+def,gt} {a,+,b} end\n}\ncase x in y) true ;; esac\n' 18
    input=$ret'func '
    ble/test '(shopt -s extglob; expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]])'

    # A variable loader can inspect the current token and rewrite a later
    # shell word in place. Every subsequent restart and color must follow it.
    (
      function ble/variable#load-user-state/variable:bletest_text_hook {
        printf 'text-hook %s %s\n' "$i" "$ctx"
        text=${text/CHANGE_IT/'# comment'}
        __ble_var_set=set __ble_var_val=ok __ble_var_att=
      }
      ble/string#repeat $'function f {\n  local a=one\n  printf "%s" "$a"\n}\n' 18
      input=$ret$'function trail {\n  echo "$bletest_text_hook"\n  echo CHANGE_IT\n}\n'$ret
      ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) &&
                [[ $expected == *"text-hook "* && $actual == "$expected" ]]'
    )

    # Changing LC_CTYPE in a variable loader changes the units of every
    # subsequent offset. Character-indexed hints must expire at that point.
    function ble/variable#load-user-state/variable:bletest_locale {
      LC_ALL=C
      __ble_var_set=set __ble_var_val=ok __ble_var_att=
    }
    ble/string#repeat $'function locale_test() {\n  local v=0; ((v+=42)); echo "$v"\n  echo x界y {one,two}\n}\ncase x in y) true ;; esac\n' 15
    input=$ret$'printf "%s" "$bletest_locale"\n'$ret'func '
    ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'

    function ble/variable#load-user-state/variable:bletest_switch {
      alias do=echo
      shopt -u interactive_comments
      function ble/variable#load-user-state/variable:bletest_new_loader {
        __ble_var_set=set __ble_var_val=15 __ble_var_att=i
      }
      __ble_var_set=set __ble_var_val=first __ble_var_att=
    }
    shopt -s expand_aliases interactive_comments
    ble/string#repeat $'function f { if [[ x == "$before" ]]; then printf "%s" "$before"; fi; }\n' 23
    input=$ret$'printf "%s" "$bletest_switch"\n'
    ble/string#repeat $'for x in a; do echo "$bletest_new_loader"; done\n# changed by the loader\n' 14
    input=$input$ret
    ble/test 'expected=$(template-edit bash) && actual=$(template-edit auto) && [[ $actual == "$expected" ]]'

    function template-valid-rows {
      local n=2
      local -a payload=('1 -1 -1 -1 -1 -1 none 1~~' '~1 2 -1 -1 - ~' '1~~' '~1 -1 -1 -1 -1 -1 none none~')
      [[ $1 != short ]] || payload[0]='1 -1 -1 -1 -1 -1 none 1~'
      [[ $1 != extra ]] || payload[3]+='~'
      ble/syntax/parse/.validate-template-rows
    }
    ble/test 'template-valid-rows'
    ble/test '! template-valid-rows short'
    ble/test '! template-valid-rows extra'
    function template-long-rows {
      local n=1024 ret zeros
      ble/string#repeat '~' "$n"; zeros=$ret
      local -a payload=("$zeros" "$zeros" "$zeros" "$zeros")
      case ${1-} in
      (short) payload[0]=${zeros%?} ;;
      (extra) payload[1]+='~' ;;
      (shift) payload[0]+='~'; payload[1]=${zeros%?} ;;
      (marker) payload[1]='!'${zeros} ;;
      esac
      ble/syntax/parse/.validate-template-rows
    }
    ble/test 'template-long-rows'
    ble/test '! template-long-rows short && ! template-long-rows extra'
    ble/test '! template-long-rows shift'
    ble/test '! template-long-rows marker'

    function template-import-rows {
      local bleopt_native_backend=auto i=1 n=1024 zeros ret
      { [[ $_ble_syntax_scope_status == ready ]] || ble/syntax/.enable-native-scope; } &&
        builtin ble/builtin/visible-global --import-rows 2>/dev/null || return 0
      ble/string#repeat '~' "$n"; zeros=$ret
      local -a payload=("$zeros" "$zeros" "bad$zeros" "$zeros")
      _ble_syntax_stat=(left stale) _ble_syntax_tree=(left stale)
      _ble_syntax_attr=(left stale) _ble_syntax_nest=(left stale)
      _ble_syntax_attr[i+n]=right
      local before
      before=$(declare -p _ble_syntax_stat _ble_syntax_tree _ble_syntax_attr _ble_syntax_nest)
      ! ble/syntax/parse/.import-native-template-rows &&
        [[ $(declare -p _ble_syntax_stat _ble_syntax_tree _ble_syntax_attr _ble_syntax_nest) == "$before" ]] || return 1
      payload[2]=7$zeros
      ble/syntax/parse/.import-native-template-rows &&
        [[ ${_ble_syntax_attr[0]} == left && ${_ble_syntax_attr[1]} == 7 &&
           ${_ble_syntax_attr[i+n]} == right && ${_ble_syntax_tree[1]} == '' &&
           ${_ble_syntax_tree[n]+set} && ${#_ble_syntax_tree[@]} -eq n+1 ]] &&
        [[ ${BASH_REMATCH[0]} == "$zeros" ]]
    }
    ble/test '(template-import-rows)'

    # A bad frame must return before changing any live row.
    function template-reject {
      local i=0 i2=2 iN=2 inest=-1
      local -a _ble_syntax_tree=(old tree)
      ! ble/syntax/parse/.template <<< 'invalid header' && [[ ${_ble_syntax_tree[*]} == "old tree" ]]
    }
    ble/test 'template-reject'
    _ble_syntax_context_proc[_ble_ctx_ARGI]=ble/test/template-context
    ble/test '! ble/syntax/parse/.template-grammar check'
  )
  ble/test/end-section
fi

ble/test/start-section 'ble/syntax/highlight' 89

# Exercise the in-process tables directly as well as through the normal
# composer. A late malformed cell must not install a partially painted frame.
(
  bleopt native_backend=auto
  if ((_ble_bash>=50200)) && { [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope; } &&
      [[ $(builtin help -s ble/builtin/visible-global) == *' | --paint-attributes | '* ]]; then
    function full-frame {
      local len=1024 iN=1024 umin=0 umax=1024 ble_highlight_native_full=1 i g
      local -a changes=() styles=(style reset)
      ble/array#reserve-prototype "$len"
      _ble_syntax_attr=("${_ble_array_prototype[@]::len}")
      _ble_highlight_layer_plain_buff=("${_ble_syntax_attr[@]}")
      _ble_highlight_layer_syntax2_table=("${_ble_syntax_attr[@]}")
      _ble_highlight_layer_syntax3_table=("${_ble_syntax_attr[@]}")
      _ble_highlight_layer_syntax1_table=(old)
      _ble_highlight_layer_syntax_buff=(old)
      ble/color/initialize-faces
      _ble_syntax_attr2iface=([0]=1 [3]=2)
      _ble_faces[1]=0 _ble_faces[2]=4
      ble/syntax/attr2g 0
      _ble_syntax_attr[1]=3 _ble_syntax_attr[3]=0 _ble_syntax_attr[1023]=bad
      ! builtin ble/builtin/visible-global --paint-attributes &&
        [[ ${_ble_highlight_layer_syntax1_table[*]} == old ]] || return 1
      _ble_syntax_attr[1023]=
      builtin ble/builtin/visible-global --paint-attributes &&
        [[ ${_ble_highlight_layer_syntax1_table[*]::4} == '0 4 4 0' ]] || return 1
      _ble_highlight_layer_plain_buff[1]=$'界\n'
      _ble_highlight_layer_plain_buff[3]=X
      _ble_color_g2sgr[4]=style _ble_color_g2sgr[0]=reset
      case $1 in
      (custom)
        function ble/syntax/attr2g { g=42; }
        ! builtin ble/builtin/visible-global --paint-attributes ;;
      (short)
        builtin ble/builtin/visible-global --color-transitions &&
          [[ ${changes[0]} == '1 4' && ${changes[1]} == '3 0' ]] || return 1
        ble/highlight/layer:syntax/.native-compose &&
          [[ ${_ble_highlight_layer_syntax_buff[1]} == $'style界\n' &&
             ${_ble_highlight_layer_syntax_buff[3]} == resetX ]] ;;
      (packed)
        for ((i=5;i<len;i+=2)); do _ble_highlight_layer_syntax2_table[i]=4; done
        _ble_highlight_layer_syntax3_table[5]=0
        builtin ble/builtin/visible-global --color-transitions &&
          [[ ${changes[0]} == 'styles 4 0' ]] || return 1
        builtin ble/builtin/visible-global --paint-styles &&
          [[ ${_ble_highlight_layer_syntax_buff[1]} == $'style界\n' &&
             ${_ble_highlight_layer_syntax_buff[7]} == style ]] || return 1
        _ble_highlight_layer_syntax_buff=(old)
        changes[1]+='1024 0 '
        ! builtin ble/builtin/visible-global --paint-styles &&
          [[ ${_ble_highlight_layer_syntax_buff[*]} == old ]] || return 1
        ble/highlight/layer:syntax/.native-compose &&
          [[ ${_ble_highlight_layer_syntax_buff[5]} == '' &&
             ${_ble_highlight_layer_syntax_buff[7]} == style &&
             ${_ble_highlight_layer_syntax_buff[8]} == reset &&
             ${_ble_highlight_layer_syntax_buff[1024]-missing} == '' ]] ;;
      esac
    }
    ble/test '(full-frame short)'
    ble/test '(full-frame packed)'
    ble/test '(full-frame custom)'
  fi
)


(
  bleopt native_backend=auto
  [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope || :
  function clear-word-colors {
    local color_umin=0 color_umax=4105
    ble/array#reserve-prototype 4105
    _ble_highlight_layer_syntax2_table=("${_ble_array_prototype[@]::4105}")
    _ble_highlight_layer_syntax2_table[2]=prefix
    _ble_highlight_layer_syntax2_table[3]=first
    _ble_highlight_layer_syntax2_table[4098]=last
    _ble_highlight_layer_syntax2_table[4099]=suffix
    if [[ $1 == sparse ]]; then
      builtin unset -v '_ble_highlight_layer_syntax2_table[5]' '_ble_highlight_layer_syntax2_table[4101]'
    fi
    ble/highlight/layer:syntax/word/.apply-attribute 3 4099 d &&
      [[ ${_ble_highlight_layer_syntax2_table[2]} == prefix &&
         ${_ble_highlight_layer_syntax2_table[3]-missing} == '' &&
         ${_ble_highlight_layer_syntax2_table[5]-missing} == '' &&
         ${_ble_highlight_layer_syntax2_table[4098]-missing} == '' &&
         ${_ble_highlight_layer_syntax2_table[4099]} == suffix ]]
  }
  ble/test 'clear-word-colors dense && ((${#_ble_highlight_layer_syntax2_table[@]}==4105))'
  ble/test 'clear-word-colors sparse && [[ ! ${_ble_highlight_layer_syntax2_table[4101]+set} ]]'
  (
    if ((_ble_bash>=40000)); then
      builtin declare -ft clear-word-colors ble/highlight/layer:syntax/word/.apply-attribute ble/array#fill-range
    else
      # Bash 3.0 rejects these function names as operands to declare -ft.
      set -T
    fi
    function observed-clear {
      local observed=
      builtin trap 'if [[ ${FUNCNAME[0]-} == ble/array#fill-range &&
        ${i_ble_highlight_layer_syntax2_table:-0} == 100 ]]; then observed=1; fi' DEBUG
      clear-word-colors dense
      builtin trap - DEBUG
      [[ $observed ]]
    }
    ble/test 'observed-clear'
  )
  ble/function#copy ble/array#fill-range bletest/word-color-fill
  function ble/array#fill-range {
    [[ $# == 4 && $1 == _ble_highlight_layer_syntax2_table && $2 == 3 && $3 == 4099 && ! $4 ]] || return 1
    ((++calls))
    bletest/word-color-fill "$@"
  }
  ble/test 'calls=0; clear-word-colors dense && ((calls==1))'
)

(
  if ((_ble_bash>=40400)) && [[ -x $_ble_base/bin/ble-native ]]; then
    bleopt native_backend=auto
    [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope || :
    function compose-partial {
      local iN=16412 umin=11 umax=16407 gprev=0 ble_highlight_native_full=
      ble/array#reserve-prototype "$iN"
      _ble_highlight_layer_plain_buff=("${_ble_array_prototype[@]::iN}")
      _ble_highlight_layer_syntax1_table=("${_ble_highlight_layer_plain_buff[@]}")
      _ble_highlight_layer_syntax2_table=("${_ble_highlight_layer_plain_buff[@]}")
      _ble_highlight_layer_syntax3_table=("${_ble_highlight_layer_plain_buff[@]}")
      _ble_highlight_layer_syntax_buff=("${_ble_highlight_layer_plain_buff[@]}" sentinel)
      _ble_highlight_layer_syntax_buff[10]=prefix _ble_highlight_layer_syntax_buff[16408]=suffix
      _ble_highlight_layer_syntax1_table[15]=4 _ble_highlight_layer_syntax2_table[16]=0
      _ble_highlight_layer_plain_buff[15]=$'Χ\n' _ble_highlight_layer_plain_buff[16]=X
      _ble_color_g2sgr[4]=style _ble_color_g2sgr[0]=reset
      if [[ ${1-} == late-miss ]]; then
        local IFS=' ' g=0 end=$((umax+1)) len=$((umax+1-umin))
        _ble_highlight_layer_syntax3_table[umax]=17
        builtin unset -v '_ble_color_g2sgr[17]'
        ! builtin ble/builtin/visible-global --paint-cached 2>/dev/null &&
          [[ ! ${_ble_highlight_layer_syntax_buff[15]} && ${_ble_highlight_layer_syntax_buff[16408]} == suffix &&
             ${_ble_highlight_layer_syntax_buff[iN]} == sentinel ]]
        return "$?"
      fi
      ble/highlight/layer:syntax/.native-compose cached &&
        [[ ${_ble_highlight_layer_syntax_buff[10]} == prefix &&
           ${_ble_highlight_layer_syntax_buff[15]} == $'styleΧ\n' &&
           ${_ble_highlight_layer_syntax_buff[16]} == resetX &&
           ${_ble_highlight_layer_syntax_buff[16408]} == suffix &&
           ${_ble_highlight_layer_syntax_buff[iN]} == sentinel ]]
    }
    ble/test 'compose-partial && compose-partial late-miss'
  fi
)

(
  function cached-styles {
    local len=8
    local -a changes _ble_color_g2sgr=([0]=reset [4]=style)
    changes=("$@")
    ble/highlight/layer:syntax/.cached-styles
  }
  ble/test 'cached-styles "0 4" "7 0" "end 8" && cached-styles "end 8"'
  ble/test '! cached-styles "0 4" && ! cached-styles "8 4" "end 8" &&
    ! cached-styles "1 4" "1 0" "end 8" && ! cached-styles "1 7" "end 8" &&
    ! cached-styles "1+1 4" "end 8" && ! cached-styles "01 4" "end 8"'
  ((_ble_bash<30100)) || shopt -s nocasematch
  ble/test '! cached-styles "0 4" "END 8"'
)

(
  ((_ble_bash<30100)) || shopt -s nocasematch
  bleopt native_backend=auto
  [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope || :
  # Distinct Bash array names can differ only in case.
  BLE_TEST_COLORS=(tail)
  ble_test_colors=()
  ble_highlight_native_full=1 DMIN=0 DMAX=1024 DMAX0=0
  ble/highlight/layer/update/shift ble_test_colors BLE_TEST_COLORS
  ble/test '((${#ble_test_colors[@]}==1025)) && [[ ${ble_test_colors[1024]} == tail ]]'
  ble/array#reserve-prototype 4097
  BLE_TEST_COLORS=("${_ble_array_prototype[@]::4097}") BLE_TEST_COLORS[0]=source
  ble_test_colors=("${_ble_array_prototype[@]::4097}") ble_test_colors[0]=target
  ble_highlight_native_full= DMIN=4096 DMAX=4097 DMAX0=4096
  ble/highlight/layer/update/shift ble_test_colors BLE_TEST_COLORS
  ble/test '((${#ble_test_colors[@]}==4098)) && [[ ${ble_test_colors[0]} == source ]]'
)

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
  (
    # A short full redraw can use the standalone transition helper even
    # before the scope adapter has been loaded. Preserve custom readers.
    ble/string#repeat $'print("前😀")\n' 32
    input="python3 -c '$ret'"
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    (
      # An escaped quote is part of one literal. A parameter still needs
      # the normal evaluator, including the user's state loader.
      ble/string#repeat $'print(\\"value\\")\n' 21
      input='python3 -c "'$ret'"'
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
      function ble/variable#load-user-state/variable:bletest_qarg {
        printf 'loader-called\n' >&2
        __ble_var_set=set __ble_var_val=foo
      }
      input=${input%?}'$bletest_qarg"'
      expected=$(snapshot bash "$input" 2>&1)
      ble/test '[[ $expected == *loader-called* && $(snapshot auto "$input" 2>&1) == "$expected" ]]'
    )
    (
      ble/function#copy ble/syntax/attr2g bletest/attr2g
      function ble/syntax/attr2g {
        printf 'read-attr %s\n' "$1"
        bletest/attr2g "$@"
      }
      expected=$(snapshot bash "$input")
      ble/test '[[ $expected == *read-attr* && $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      ble/function#copy ble/highlight/layer:syntax/getg bletest/getg
      function ble/highlight/layer:syntax/getg {
        [[ $1 != 123 ]] || printf 'custom-getg\n'
        bletest/getg "$@"
      }
      expected=$(snapshot bash "$input")
      ble/test '[[ $expected == *custom-getg* && $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      ble/string#repeat $'echo ok; ' 70
      input=$ret
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    )
  )
  ble/string#repeat $'echo word GNUmakefile\necho out word\n' 42
  input=$ret'echo final '
  expected=$(snapshot bash "$input")
  ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'

  existing=$'echo before\necho after'
  expected=$(snapshot bash "$input" "$existing" 12)
  ble/test '[[ $(snapshot auto "$input" "$existing" 12) == "$expected" ]]'

  (
    # Preserve the RHS boundary for absent files, but let Bash determine
    # the color for existing paths, bound variables and positional arguments.
    function ble/decode/has-input { return 1; }
    ble/string#repeat $'local x= p=12 q=$1 empty=$bletest_absent flag other=GNUmakefile\nlocal arg=$bletest_bound; [[ $bletest_absent == no ]]\n' 10
    input=$ret
    bletest_bound=GNUmakefile
    _ble_edit_exec_lastparams=()
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    _ble_edit_exec_lastparams=(GNUmakefile)
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    (
      bleopt highlight_filename=
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      function ble/variable#load-user-state/variable:bletest_absent {
        __ble_var_set=set __ble_var_val=GNUmakefile __ble_var_att=
      }
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      ble/cmdspec/initialize
      function ble/cmdinfo/cmd:local/chroma {
        printf 'declare-hook\n'
        ble/cmdinfo/cmd:declare/chroma "$@"
      }
      expected=$(snapshot bash "$input")
      ble/test '[[ $expected == *declare-hook* && $(snapshot auto "$input") == "$expected" ]]'
    )
  )

  (
    # Only the first option may be grouped. Respect later option stops,
    # quoted path separators, user command painters and live filenames.
    function ble/decode/has-input { return 1; }
    ble/cmdspec/initialize
    ble/string#repeat $'bletest-tool -f \'bletest-missing/with space\'\nbletest-tool -- -f \'lib/core-syntax.sh\'\nbletest-tool -f \'bletest-missing/with:colon\'\n' 10
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    ble/cmdspec/opts no-options bletest-tool
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    function ble/cmdinfo/cmd:bletest-tool/chroma {
      printf 'custom-option-painter\n'
      ble/progcolor/default
    }
    expected=$(snapshot bash "$input")
    ble/test '[[ $expected == *custom-option-painter* && $(snapshot auto "$input") == "$expected" ]]'
  )

  (
    # Commands named by path dispatch to the stock declaration painter
    # by basename. Retain quoted lengths and check the live option policy.
    function ble/decode/has-input { return 1; }
    ble/cmdspec/initialize
    declare -x bletest_decl_export=abc
    ble/string#repeat $'tool/declare -v bletest_decl_export \'\'\ntool/declare +x \'bletest_decl_export\' plain\nlocal -i count\n' 12
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    (
      ble/cmdspec/opts no-options tool/declare
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
      ble/cmdspec/opts no-options declare
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      function ble/cmdinfo/cmd:tool/declare/chroma {
        printf 'path-hook\n'
        ble/progcolor/default
      }
      expected=$(snapshot bash "$input")
      ble/test '[[ $expected == *path-hook* && $(snapshot auto "$input") == "$expected" ]]'
    )
    # Later options may consult previously evaluated words. Preserve the
    # evaluation cache as well as the rendered colors.
    function declaration-cache {
      snapshot "$1" "$2"
      builtin printf '%s\n' "${_ble_syntax_bash_simple_eval[x-v]-}" "${_ble_syntax_bash_simple_eval[xplain]-}"
    }
    ble/string#repeat $'tool/declare -v plain -x abc\ntool/declare -v plain "$var"\n' 20
    input=$ret
    expected=$(declaration-cache bash "$input")
    ble/test '[[ $(declaration-cache auto "$input") == "$expected" ]]'
  )

  (
    # Quoted literals keep their assignment boundary. Existing paths,
    # quoted separators and expansions must keep their ordinary colors.
    function ble/decode/has-input { return 1; }
    ble/string#repeat $'a=\'missing file\' b="missing/child" blank=$\' \\t\' x=\'$literal\'\n' 22
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    ble/string#repeat $'a=\'GNUmakefile\' b="lib/core-syntax.sh" x=\'a,b\' y="a:b" z="$PWD"\n' 20
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
  )

  (
    # Assignments cache the unsplit path but not the individual fields.
    # Preserve the source widths when one or more fields expand to nothing.
    function ble/decode/has-input { return 1; }
    function assignment-cache {
      snapshot "$1" "$2"
      local key ret
      for key in '$BLETEST_FIRST,$bletest_empty:$bletest_end' '$BLETEST_FIRST' '$bletest_end'; do
        ble/gdict#get _ble_syntax_bash_simple_eval "$key" && builtin printf '%s\n' "$ret"
        ble/gdict#get _ble_syntax_bash_simple_eval_full "$key" && builtin printf '%s\n' "$ret"
      done
    }
    BLETEST_FIRST=missing1 bletest_empty= bletest_end=missing2
    ble/string#repeat $'local parts=$BLETEST_FIRST,$bletest_empty:$bletest_end\nitems[12]=$bletest_end:$BLETEST_FIRST\nIFS=$_ble_term_IFS\n' 12
    input=$ret
    expected=$(assignment-cache bash "$input")
    ble/test '[[ $(assignment-cache auto "$input") == "$expected" ]]'
    BLETEST_FIRST=GNUmakefile
    expected=$(assignment-cache bash "$input")
    ble/test '[[ $(assignment-cache auto "$input") == "$expected" ]]'
    BLETEST_FIRST='two words'
    expected=$(assignment-cache bash "$input")
    ble/test '[[ $(assignment-cache auto "$input") == "$expected" ]]'
  )

  (
    # With no positional arguments "$@" has zero fields while "$1" has
    # one empty field. Later evaluations can read either cache.
    function ble/decode/has-input { return 1; }
    function quoted-cache {
      snapshot "$1" "$2"
      local key ret
      for key in '"$@"' '"$1"' '"$BLETEST_NO_BINDING"'; do
        ble/gdict#get _ble_syntax_bash_simple_eval "$key" && builtin printf '%s\n' "$ret"
        ble/gdict#get _ble_syntax_bash_simple_eval_full "$key" && builtin printf '%s\n' "$ret"
      done
    }
    ble/string#repeat $'echo "$1" "$@" "$BLETEST_NO_BINDING" "$1" "$@"\n' 24
    input=$ret
    _ble_edit_exec_lastparams=()
    expected=$(quoted-cache bash "$input")
    ble/test '[[ $(quoted-cache auto "$input") == "$expected" ]]'
    _ble_edit_exec_lastparams=('' two)
    BLETEST_NO_BINDING=present
    expected=$(quoted-cache bash "$input")
    ble/test '[[ $(quoted-cache auto "$input") == "$expected" ]]'
  )

  (
    # The assignment and the nested expression end in the same tree cell.
    # Both the child links and a shadowed RHS variable must survive grouping.
    function ble/decode/has-input { return 1; }
    ble/string#repeat $'a=() b=(x y) c=$((1+2)) d=${a[0]} e=${s:1} f=${1:-a} g=${#a[@]} h=$ret i=${s}\n' 16
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    (
      ret=GNUmakefile
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      ble/function#copy ble/syntax:bash/simple-word/is-simple bletest/is-simple
      function ble/syntax:bash/simple-word/is-simple {
        [[ $1 != '()' ]] || printf 'array-hook\n'
        bletest/is-simple "$@"
      }
      expected=$(snapshot bash "$input")
      ble/test '[[ $expected == *array-hook* && $(snapshot auto "$input") == "$expected" ]]'
    )
  )

  (
    # A declaration name refers to the user's variable, not to a local
    # inside the painter. Keep quote nodes and links when arguments repeat.
    ble/cmdspec/initialize
    function ble/decode/has-input { return 1; }
    ble/string#repeat $'local ret known empty name name; local -a items\necho "$missing" "$missing" "$known" "$ret" "$1" "$@"\n' 12
    input=$ret
    known=GNUmakefile empty=
    items=(x y)
    _ble_edit_exec_lastparams=()
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    (
      _ble_edit_exec_lastparams=(GNUmakefile src)
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      function ble/variable#load-user-state/variable:missing {
        __ble_var_set=set __ble_var_val=GNUmakefile __ble_var_att=
      }
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      ble/function#copy ble/syntax/highlight/vartype bletest/vartype
      function ble/syntax/highlight/vartype {
        [[ $1 == known ]] && printf 'live-face\n'
        bletest/vartype "$@"
      }
      expected=$(snapshot bash "$input")
      ble/test '[[ $expected == *live-face* && $(snapshot auto "$input") == "$expected" ]]'
    )
    (
      shopt -s expand_aliases
      alias bletest-decl=local
      ble/string#repeat $'bletest-decl "$missing" "$missing" "$known" "$known"\n' 24
      input=$ret
      expected=$(snapshot bash "$input")
      ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    )
  )

  (
    # A bracket child ends before the containing pattern. Keep its links,
    # and leave dynamic classes and quoted parameters to their live bindings.
    function ble/decode/has-input { return 1; }
    ble/string#repeat $'[[ $key == vi_[xs]map || $key == *$\'\\n\'* || $key == a[$class]* ]]\necho "$bletest_missing" "$bletest_missing" "$ext"\n' 14
    input=$ret
    class=x
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    bletest_missing=GNUmakefile
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
  )

  (
    # Keep nested colors, command-specific painters and real files reached
    # by joining two scalar parameters or appending quoted data.
    ble/test/chdir || exit
    function ble/decode/has-input { return 1; }
    : > foobar
    : > $'foo\nbar'
    bletest_left=foo bletest_right=bar
    ble/string#repeat $'a=$bletest_left$bletest_right b=$bletest_left$\'\\n\'$bletest_right c=$bletest_left\'x\'\necho "${arr[@]}" "$((n+1))" "${s:1}" "${#s}"\n[[ ${s:1} == x ]]; values=("${arr[@]}" "${s:2}")\n' 10
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    bletest_left='foo other'
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    function ble/cmdinfo/cmd:bletest-nested/chroma {
      printf 'nested-hook\n'
      ble/progcolor/default
    }
    input=${input//echo /bletest-nested }
    expected=$(snapshot bash "$input")
    ble/test '[[ $expected == *nested-hook* && $(snapshot auto "$input") == "$expected" ]]'
    ble/test/rmdir
  )

  (
    ble/test/chdir || exit
    function ble/decode/has-input { return 1; }
    ble/string#repeat $'local var=1\nbletest-root/keymap:vi/run arg\nbletest-root//other\nbletest-root/sub/\n' 12
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    ble/bin/mkdir bletest-root
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    ble/test/rmdir
  )

  # A closing bracket inside a nested or quoted subscript must not start
  # filename highlighting on the wrong side of an array assignment.
  ble/string#repeat $'values=([3]+=README.md [a[2]]=src ["x]y"]=lib [1]="out")\n' 24
  input=$ret
  expected=$(snapshot bash "$input" "$existing" 12)
  ble/test '[[ $(snapshot auto "$input" "$existing" 12) == "$expected" ]]'

  (
    # Keep each live filename lookup in its original place around the hook.
    ble/test/chdir || exit
    ble/bin/mkdir control candidate
    function ble/cmdinfo/cmd:bletest-array/chroma {
      : >'new:file'
      ble/progcolor/default
    }
    row="values=([0]=plain [12]+=missing [3]='new:file' [42]='x?y:z')"
    ble/string#repeat "$row"$'\n' 16
    input=$ret$'bletest-array\n'$ret
    expected=$(cd control && snapshot bash "$input" "$existing" 12)
    ble/test '[[ $(cd candidate && snapshot auto "$input" "$existing" 12) == "$expected" ]]'
    ble/test/rmdir
  )

  (
    # Locale collation can put fractions inside [0-9] while [:alnum:] still
    # rejects them. Their right-hand sides must reach the real evaluator.
    ((_ble_bash>=40400)) || exit 0
    ble/test/chdir || exit
    { LC_ALL=en_US.utf8; } 2>/dev/null
    shopt -u globasciiranges 2>/dev/null
    [[ ² == [a-zA-Z0-9] && ² != [[:alnum:]] ]] || { ble/test/rmdir; exit 0; }
    ble/function#copy ble/variable#load-user-state/variable:IFS ble/test/array-ifs
    function ble/variable#load-user-state/variable:IFS {
      builtin printf '.\n' >> "$log"
      ble/test/array-ifs "$@"
    }
    ble/string#repeat $'values=([0]=² [12]=¼ [3]=1)\n' 48
    input=$ret
    log=control.log
    (snapshot bash "$input") > /dev/null
    log=candidate.log
    (snapshot auto "$input") > /dev/null
    ble/test '[[ -s control.log && $(<control.log) == "$(<candidate.log)" ]]'
    ble/test/rmdir
  )

  (
    ((_ble_bash>=40400)) || exit 0
    ble/test/chdir || exit
    function indexed-word-state {
      local bleopt_native_backend=auto mode=$2 text
      if [[ $1 == control ]]; then
        if [[ $mode == match ]]; then
          function ble/highlight/layer:syntax/word/.missing-indexed-basename { return 1; }
        else
          bleopt_native_backend=bash
        fi
      fi
      ble/syntax/initialize-vars
      ble/highlight/layer:syntax/initialize-vars
      ble/string#repeat "arr=([0]=needle [12]+='x:y' [3]='ab c')"$'\n' 32
      text=$ret
      ble/syntax/parse "$text" ''
      case $mode in
      (word) _ble_syntax_bash_simple_rex_word='^xyz$' ;;
      (path) _ble_syntax_bash_simple_rex_squot=x ;;
      (getter)
        local bletest_calls=0
        ble/function#copy ble/gdict#get ble/test/array-cache-get
        function ble/gdict#get {
          if [[ $1 == _ble_syntax_bash_simple_eval && $2 == "'x:y'" ]]; then
            ((++bletest_calls==5)) && : > 'x:y'
          fi
          ble/test/array-cache-get "$@"
        } ;;
      (match)
        ble/function#copy ble/highlight/layer:syntax/word/.update-attributes/.proc ble/test/array-paint
        function ble/highlight/layer:syntax/word/.update-attributes/.proc {
          ble/test/array-paint "$@"; local status=$?
          if [[ ${text:wbeg:1} == '[' ]]; then builtin printf 'match %q\n' "${BASH_REMATCH[*]}"; fi
          return "$status"
        } ;;
      (trace)
        declare -ft ble/highlight/layer/update ble/highlight/layer:syntax/update \
          ble/highlight/layer:syntax/update-word-table ble/highlight/layer:syntax/word/.update-attributes \
          ble/syntax/tree-enumerate-in-range ble/highlight/layer:syntax/word/.update-attributes/.proc \
          ble/progcolor/word:default ble/progcolor/@wattr ble/progcolor/word:default/impl.wattr \
          ble/progcolor/highlight-filename.wattr ble/progcolor/highlight-filename/.single.wattr
        builtin trap 'if [[ ${FUNCNAME[0]-} == ble/progcolor/highlight-filename/.single.wattr &&
          ${text:p0:p1-p0} == needle ]]; then : >needle; fi' DEBUG ;;
      esac
      ble/highlight/layer/update "$text" '' 0 "${#text}" 0
      builtin trap - DEBUG
      [[ $mode != trace || -e needle ]] || return 1
      if [[ $mode == getter ]]; then
        [[ -e x:y ]] || return 1
        builtin printf 'cache reads %d\n' "$bletest_calls"
      fi
      declare -p _ble_syntax_tree _ble_highlight_layer_syntax2_table _ble_highlight_layer_syntax_buff
    }
    for mode in word path trace match getter; do
      ble/bin/mkdir "$mode-control" "$mode-candidate"
      expected=$(cd "$mode-control" && indexed-word-state control "$mode")
      ble/test 'actual=$(cd "$mode-candidate" && indexed-word-state auto "$mode") && [[ $actual == "$expected" ]]'
    done
    ble/test/rmdir
  )

  (
    ((_ble_bash>=40400)) && [[ -x $_ble_base/bin/ble-native ]] || exit 0
    ble/test/chdir || exit
    function indexed-run-state {
      local mode=$1
      case $mode in
      (control)
        function ble/highlight/layer:syntax/word/.indexed-run { return 1; } ;;
      (corrupt)
        ble/function#copy ble/highlight/layer:syntax/word/.indexed-run ble/test/original-indexed-run
        function ble/highlight/layer:syntax/word/.indexed-run {
          ble_highlight_indexed_words[ti+1]='400 [3]=0'
          ble/test/original-indexed-run
        } ;;
      esac
      # A cold RHS calls the user loader at this exact place. The file it
      # creates must be visible to all subsequent visits in the run.
      ble/function#copy ble/base/adjust-bash-options/.load-user-state ble/test/array-state
      function ble/base/adjust-bash-options/.load-user-state {
        if [[ $1 == IFS ]]; then
          [[ ! -e visits ]] || : >42
          builtin printf '%s\n' "${wend-}" >> visits
        fi
        ble/test/array-state "$@"
      }
      : >1
      snapshot auto "$input" "$existing" 12
      [[ ! -e visits ]] || ble/bin/cat visits
    }
    row="v=([0]=0 [1]=42 [23]='a:b' [4]+=1 [333]='x?y:z' [45]=0)"
    ble/string#repeat "$row"$'\n' 28
    input=$ret
    ble/bin/mkdir control intact corrupt
    expected=$(cd control && indexed-run-state control)
    ble/test 'actual=$(cd intact && indexed-run-state intact) && [[ $actual == "$expected" ]]'
    ble/test 'actual=$(cd corrupt && indexed-run-state corrupt) && [[ $actual == "$expected" ]]'
    ble/test/rmdir
  )

  # Quoted slashes, filenames separated by punctuation, ordinary globs
  # and conditional patterns exercise different pathname expansion rules.
  ble/string#repeat $'cmd:example \'lib/test-syntax.sh\' GNUmakefile:README.md GNUmakefile,README.md x#y\n[[ x == src/* ]] && echo lib/test-*.sh\n' 20
  input=$ret
  expected=$(snapshot bash "$input")
  ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'

  # Colons, commas and slashes in a pasted Python program belong to one
  # quoted word. Also split the quote to exercise the general path parser.
  ble/string#repeat $'    ("sensor/name", "key:value"),\n' 46
  program=$ret
  quoted="python3 -c '$program'"
  expected_quoted=$(snapshot bash "$quoted")
  ble/test '[[ $(snapshot auto "$quoted") == "$expected_quoted" ]]'
  quoted='python3 -c "'${program//\"/\\\"}'"'
  expected_quoted=$(snapshot bash "$quoted")
  ble/test '[[ $(snapshot auto "$quoted") == "$expected_quoted" ]]'
  quoted="python3 -c '$program'\$HOME'$program'"
  expected_quoted=$(snapshot bash "$quoted")
  ble/test '[[ $(snapshot auto "$quoted") == "$expected_quoted" ]]'

  (
    # Short single-quoted paths can contain separators and newlines.
    # The filename lookup must still use the entire unquoted value.
    ble/test/chdir || exit
    ble/bin/mkdir subdir
    ble/string#repeat 'abc:,' 32
    name=$ret$'\n'
    : > "$name"
    ble/string#repeat 'subdir/../' 12
    quoted="echo '$ret$name' '$name'"
    expected=$(snapshot bash "$quoted")
    ble/test '[[ $(snapshot auto "$quoted") == "$expected" ]]'
    ble/string#repeat $'print("a:b/c", 1)\n' 20
    quoted="python3 -c '$ret'"
    function ble/variable#load-user-state/variable:IFS {
      ((bletest_ifs_calls++))
      __ble_var_set=set __ble_var_val=$' \t\n' __ble_var_att=
    }
    function snapshot-short-ifs {
      local bletest_ifs_calls=0
      snapshot "$@"
      printf 'ifs %s\n' "$bletest_ifs_calls"
    }
    expected=$(snapshot-short-ifs bash "$quoted")
    ble/test '[[ $(snapshot-short-ifs auto "$quoted") == "$expected" ]]'
    ble/test/rmdir
  )

  # Basenames of the same inode type can share a color. The stored runs
  # still include source width, and suffix-specific LS_COLORS take priority.
  (
    ble/test/chdir || exit
    : > file.a
    : > file.b
    ble/bin/mkdir dir
    textfiles='file.a file.b dir missing'
    ble/string#repeat "test -e file.a && echo $textfiles 'file.a' 'file.b'; a=($textfiles)"$'\n' 20
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    bleopt filename_ls_colors='*.a=32:di=31'
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    ble/test/rmdir
  )
  (
    # Query Bash for functions shadowing builtins, external commands, and
    # disabled builtins. Check scopes nested inside shell conditionals.
    function echo { builtin echo "$@"; }
    builtin enable -n pwd
    ble/string#repeat $'if [[ $x == a* ]]; then if [[ $y ]]; then echo hi; else pwd; fi; fi\n' 24
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
  )

  (
    ble/test/chdir || exit
    ble/bin/mkdir one two
    : > one/early
    : > two/later
    dirs=$PWD
    function ble/cmdinfo/cmd:changeenv/chroma {
      cd "$dirs/two" || return
      ble-face -s filename_other fg=red
      ble/progcolor/default
    }
    shopt -s expand_aliases
    alias gochange=changeenv
    ble/string#repeat $'echo early later; gochange arg; echo later early\n' 30
    input=$ret
    cd "$dirs/one" || exit
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    ble/test/rmdir
  )

  (
    ble/test/chdir || exit
    : > 'real:pair'
    ble/bin/mkdir present
    ble/string#repeat $'echo missing/dir/{one,two}:three missing::tail,final// more,more/:end real:pair present/x:absent "$PWD/p:r"\nv=missing/x,other:empty; a=(missing/list:two); echo end\n' 16
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
    # Loading user IFS can have observable side effects during expansion.
    function ble/variable#load-user-state/variable:IFS {
      ((bletest_ifs_calls++))
      __ble_var_set=set __ble_var_val=$' \t\n' __ble_var_att=
    }
    function snapshot-calls {
      local bletest_ifs_calls=0
      snapshot "$@"
      printf 'ifs %s\n' "$bletest_ifs_calls"
    }
    expected=$(snapshot-calls bash "$input")
    ble/test '[[ $(snapshot-calls auto "$input") == "$expected" ]]'
    ble/test/rmdir
  )

  (
    # Native command groups are only imported on Bash 4.4 or later.
    ((_ble_bash>=40400)) || exit 0
    ble/test '(unset __ble_command_plan_safe; set -u
               _ble_syntax_tree=("2 1 -1 -1 -")
               ble/progcolor/load-word-data 1:0 pending && [[ $wlen:$wattr == 1:- ]])'
    function restore-command {
      local TE_i=1 TE_nofs=0 iN=4 comp_point comp_cword comp_line
      local -a comp_words tree_words __ble_command_checked=()
      local -a _ble_syntax_tree=('2 1 -1 -1 -' '' '' '4 2 -1 3 -')
      local -a __ble_command_refs=('' '0 2 0')
      local -a __ble_command_data=('1:0 4:0 ' x 'uv' 'end 3')
      case $1 in
      (cursor) __ble_command_refs[1]='0 2 2' ;;
      (offset) __ble_command_data[0]='1:0 4:5 ' ;;
      (range) __ble_command_data[0]='1:0 9:0 ' ;;
      (word) __ble_command_data[2]=u ;;
      esac
      ble/highlight/layer:syntax/word/.restore-command
    }
    ble/test 'restore-command && ! restore-command cursor && ! restore-command offset &&
              ! restore-command range && ! restore-command word'
    function restore-large-command {
      local TE_i=1 TE_nofs=0 iN=4 comp_point comp_cword comp_line
      local -a comp_words tree_words __ble_command_checked=()
      local -a _ble_syntax_tree=('2 1 -1 -1 -' '' '' '4 2 -1 3 -')
      local -a __ble_command_refs=('' '512 2 0')
      local -a __ble_command_data=({1..512} '1:0 4:0 ' x $'a\n' 'end 515')
      ble/highlight/layer:syntax/word/.restore-command &&
        [[ ${comp_words[1]} == $'a\n' ]] || return 1
      unset '__ble_command_data[514]'
      __ble_command_data[515]='* ' __ble_command_data[516]='end 516'
      ble/highlight/layer:syntax/word/.restore-command &&
        [[ ${comp_words[0]} == x && ${comp_words[1]} == '* ' ]]
    }
    ble/test 'restore-large-command'
  )

  (
    function ble/cmdinfo/cmd:bletest-command/chroma {
      builtin printf '%s %s %q ' "$comp_cword" "$comp_point" "$comp_line"
      builtin printf '%q ' "${comp_words[@]}" "${tree_words[@]}"
      builtin printf '\n'
      ble/progcolor/default
    }
    shopt -s expand_aliases
    alias bletest-alias='bletest-command --through-alias'
    ble/string#repeat $'bletest-alias "a b" "$v" "$(echo 甲)"; declare k="hello world"; printf %s "$k"\n' 18
    input=$ret
    expected=$(snapshot bash "$input")
    ble/test '[[ $(snapshot auto "$input") == "$expected" ]]'
  )

  # Custom highlighters must still run for each command in the paste.
  function ble/cmdinfo/cmd:echo/chroma {
    ble/progcolor/default
    printf 'chroma\n'
  }
  expected=$(snapshot bash "$input")
  ble/test '[[ $expected == *chroma* && $(snapshot auto "$input") == "$expected" ]]'

  # Closers can share a tree cell with the command or operand they end.
  function ble/decode/has-input { return 1; }
  function ble/cmdinfo/cmd:[[/chroma {
    ble/progcolor/default
    printf 'condition-hook\n'
  }
  ble/string#repeat $'f() { [[ left == right ]]; }\n' 40
  input=$ret
  expected=$(snapshot bash "$input")
  # Bash 4.4 can call this function but declare -F rejects the brackets
  # in its name, so the stock highlighter cannot discover it.
  condition_hook_available=
  builtin declare -F -- 'ble/cmdinfo/cmd:[[/chroma' &>/dev/null && condition_hook_available=1
  ble/test '[[ ( ! $condition_hook_available || $expected == *condition-hook* ) &&
              $(snapshot auto "$input") == "$expected" ]]'
)

(
  function ble/variable#load-user-state/variable:IFS {
    __ble_var_set=set __ble_var_val=: __ble_var_att=
  }
  function ble/variable#load-user-state/variable:bletest_loader {
    __ble_var_set=set __ble_var_val=provided __ble_var_att=
    ((calls++)); return 0
  }
  bletest_hidden_eval='one:two'
  function hidden-eval {
    local bletest_hidden_eval count
    ble/syntax:bash/simple-word/eval '$bletest_hidden_eval' count:noglob
    ret="$count:${ret[0]}:${ret[1]}"
  }
  ble/test 'hidden-eval' ret=2:one:two
  word='$bletest_loader'
  ble/test 'ble/syntax:bash/simple-word/eval "$word" noglob' ret=provided

  # A user loader may observe evaluation even in a condition.
  ble_highlight_native_full=1 bleopt_highlight_filename=1
  text=$word wtype=$_ble_ctx_CONDI highlight_eval_opts=noglob
  ble/test 'calls=0; ble/progcolor/highlight-filename.wattr 0 "${#text}"; ((calls==1))'
  text=\"$word\"
  ble/test 'calls=0; ble/progcolor/highlight-filename.wattr 0 "${#text}"; ((calls==1))'
)

(
  function ble/decode/has-input { return 0; }
  ble_highlight_native_full=1 bleopt_highlight_filename=1
  text='src/*' wtype=$_ble_ctx_CONDI highlight_eval_opts=stopcheck
  ble/test 'ble/progcolor/highlight-filename.wattr 0 "${#text}"' exit=148
)

ble/test/end-section
