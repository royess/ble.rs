#!/bin/bash

ble-import lib/core-test

_ble_test_canvas_contra=
if [[ -x ext/contra ]]; then
  _ble_test_canvas_contra=ext/contra
elif [[ $(printf 'hello world' | contra test 5 2 2>/dev/null) == $' worl\nd    ' ]]; then
  _ble_test_canvas_contra=contra
fi

## @fn ble/test:canvas/.contra opts esc
##   @var[in] test_display
##
function ble/test:canvas/.contra {
  local opts=$1 esc=$2
  local expect=$(sed 's/\$$//')

  local w=80 h=20 x=0 y=0 ret
  ble/opts#extract-last-optarg "$opts" w && w=$ret
  ble/opts#extract-last-optarg "$opts" h && h=$ret
  ble/opts#extract-last-optarg "$opts" x && x=$ret
  ble/opts#extract-last-optarg "$opts" y && y=$ret
  ble/test --depth=2 --display-code="$test_display" \
           '{ printf "\e['"$((y+1))"';'"$((x+1))"'H"; ble/util/put "$esc";} | "$_ble_test_canvas_contra" test "$w" "$h"' \
           stdout="$expect"
}

function ble/test:canvas/trace.contra {
  [[ $_ble_test_canvas_contra ]] || return 0 # skip
  local w=${1%%:*} h=${1#*:} esc=$2 opts=$3 contra_opts=$4

  local termw=$w termh=$h termx=0 termy=0 ret
  ble/opts#extract-last-optarg "$contra_opts" w && termw=$ret
  ble/opts#extract-last-optarg "$contra_opts" h && termh=$ret
  ble/opts#extract-last-optarg "$contra_opts" x && termx=$ret
  ble/opts#extract-last-optarg "$contra_opts" y && termy=$ret

  local ret x=$termx y=$termy g=0
  LINES=$h COLUMNS=$w ble/canvas/trace "$esc" "$opts"
  local out=$ret

  ble/string#quote-word "$esc"; local q_esc=$ret
  ble/string#quote-word "$opts"; local q_opts=$ret
  local test_display="trace $q_esc $q_opts"

  ble/test:canvas/.contra "w=$termw:h=$termh:x=$termx:y=$termy" "$out"
}

#------------------------------------------------------------------------------
ble/test/start-section 'ble/canvas' 52

# ble/util/c2w
(
  ble/test 'ble/util/c2w:musl     0' ret=0
  ble/test 'ble/util/c2w:musl     1' ret=1
  ble/test 'ble/util/c2w:musl     9' ret=1 # HT
  ble/test 'ble/util/c2w:musl    10' ret=1 # LF
  ble/test 'ble/util/c2w:musl    13' ret=1 # CR
  ble/test 'ble/util/c2w:musl    31' ret=1
  ble/test 'ble/util/c2w:musl    32' ret=1 # SP
  ble/test 'ble/util/c2w:musl  4717' ret=1
  ble/test 'ble/util/c2w:musl  9703' ret=1
  ble/test 'ble/util/c2w:musl 11492' ret=1
  ble/test 'ble/util/c2w:musl 12529' ret=2
  ble/test 'ble/util/c2w:musl 13055' ret=1 # "令和" 文字
  ble/test 'ble/util/c2w:musl 13481' ret=2
  ble/test 'ble/util/c2w:musl 24486' ret=2
  ble/test 'ble/util/c2w:musl 25480' ret=2
  ble/test 'ble/util/c2w:musl 26427' ret=2
  ble/test 'ble/util/c2w:musl 29463' ret=2
  ble/test 'ble/util/c2w:musl 31323' ret=2

  ble/test 'ble/util/c2w:emacs     0' ret=1
  ble/test 'ble/util/c2w:emacs     1' ret=1
  ble/test 'ble/util/c2w:emacs     9' ret=1 # HT
  ble/test 'ble/util/c2w:emacs    10' ret=1 # LF
  ble/test 'ble/util/c2w:emacs    13' ret=1 # CR
  ble/test 'ble/util/c2w:emacs    31' ret=1
  ble/test 'ble/util/c2w:emacs    32' ret=1 # SP
  ble/test 'ble/util/c2w:emacs  4717' ret=1
  ble/test 'ble/util/c2w:emacs  9703' ret=1
  ble/test 'ble/util/c2w:emacs 11492' ret=1
  ble/test 'ble/util/c2w:emacs 12529' ret=2
  ble/test 'ble/util/c2w:emacs 13055' ret=2 # "令和" 文字
  ble/test 'ble/util/c2w:emacs 13481' ret=2
  ble/test 'ble/util/c2w:emacs 24486' ret=2
  ble/test 'ble/util/c2w:emacs 25480' ret=2
  ble/test 'ble/util/c2w:emacs 26427' ret=2
  ble/test 'ble/util/c2w:emacs 29463' ret=2
  ble/test 'ble/util/c2w:emacs 31323' ret=2
)

# ble/canvas/put-clear-lines.draw
(
  esc_fill=$'0123456789\r
abcdefghij\r
klmnopqrst\r
uvwxyz[|]_\r
ABCDEFGHIJ\r
KLMNOPQRST\r
UVWXYZ{\\}?\r
壱弐参肆伍\r
陸柒捌玖拾\r
あいうえお'

  function ble/test:canvas/put-clear-lines.contra {
    [[ $_ble_test_canvas_contra ]] || return 0 # skip
    local y=$1 old=$2 new=$3

    local -a DRAW_BUFF=()
    ble/canvas/put.draw "$esc_fill"
    ble/canvas/put-cup.draw "$((y+1))" 1
    ble/canvas/put-clear-lines.draw "$old" "$new"
    local esc
    ble/canvas/sflush.draw -v esc

    ble/string#quote-word "$esc"; local q_esc=$ret
    ble/string#quote-word "$opts"; local q_opts=$ret
    local test_display="put-clear-lines.draw: CUD($y)DL($old)IL($new)"

    ble/test:canvas/.contra "w=10:h=10:x=0:y=0" "$esc"
  }

  ble/test:canvas/put-clear-lines.contra 1 0 0 <<EOF
0123456789$
abcdefghij$
klmnopqrst$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
EOF

  ble/test:canvas/put-clear-lines.contra 1 0 1 <<EOF
0123456789$
          $
abcdefghij$
klmnopqrst$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
EOF

  ble/test:canvas/put-clear-lines.contra 1 0 2 <<EOF
0123456789$
          $
          $
abcdefghij$
klmnopqrst$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
EOF

  ble/test:canvas/put-clear-lines.contra 1 0 4 <<EOF
0123456789$
          $
          $
          $
          $
abcdefghij$
klmnopqrst$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
EOF

  ble/test:canvas/put-clear-lines.contra 1 1 0 <<EOF
0123456789$
klmnopqrst$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
          $
EOF

  ble/test:canvas/put-clear-lines.contra 1 1 1 <<EOF
0123456789$
          $
klmnopqrst$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
EOF

  ble/test:canvas/put-clear-lines.contra 1 1 2 <<EOF
0123456789$
          $
          $
klmnopqrst$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
EOF

  ble/test:canvas/put-clear-lines.contra 1 1 4 <<EOF
0123456789$
          $
          $
          $
          $
klmnopqrst$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
EOF

  ble/test:canvas/put-clear-lines.contra 1 2 0 <<EOF
0123456789$
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
          $
          $
EOF

  ble/test:canvas/put-clear-lines.contra 1 2 1 <<EOF
0123456789$
          $
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
          $
EOF

  ble/test:canvas/put-clear-lines.contra 1 2 2 <<EOF
0123456789$
          $
          $
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
EOF

  ble/test:canvas/put-clear-lines.contra 1 2 4 <<EOF
0123456789$
          $
          $
          $
          $
uvwxyz[|]_$
ABCDEFGHIJ$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
EOF

  ble/test:canvas/put-clear-lines.contra 1 4 0 <<EOF
0123456789$
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
          $
          $
          $
          $
EOF

  ble/test:canvas/put-clear-lines.contra 1 4 1 <<EOF
0123456789$
          $
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
          $
          $
          $
EOF

  ble/test:canvas/put-clear-lines.contra 1 4 2 <<EOF
0123456789$
          $
          $
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
          $
          $
EOF

  ble/test:canvas/put-clear-lines.contra 1 4 4 <<EOF
0123456789$
          $
          $
          $
          $
KLMNOPQRST$
UVWXYZ{\}?$
壱弐参肆伍$
陸柒捌玖拾$
あいうえお$
EOF
)

#------------------------------------------------------------------------------
# from lib/test-canvas.sh

ble/test/start-section 'ble/canvas/trace (relative:confine:measure-bbox)' 30

# test1

ble/test:canvas/trace.contra 10:10 'hello world this is a flow world' relative x=3:y=3:w=20 << EOF
                    $
                    $
                    $
   hello w          $
orld this           $
is a flow           $
world               $
                    $
                    $
                    $
EOF

ble/test:canvas/trace.contra 20:1 '12345678901234567890hello' confine << EOF
12345678901234567890$
EOF

ble/test:canvas/trace.contra 10:1 $'hello\nworld' confine << EOF
helloworld$
EOF
ble/test:canvas/trace.contra 10:2 $'hello\nworld check' confine << EOF
hello     $
world chec$
EOF

# ble/test:ble/canvas/trace

ble/test:canvas/trace.contra 10:6 $'hello\e[B\e[4D123' measure-bbox x=3:y=2 << EOF
          $
          $
   hello  $
    123   $
          $
          $
EOF
[[ $_ble_test_canvas_contra ]] &&
  ble/test 'echo "$x1-$x2:$y1-$y2"' stdout='3-8:2-4'

ble/test:canvas/trace.contra 10:2 日本語 measure-bbox << EOF
日本語    $
          $
EOF
[[ $_ble_test_canvas_contra ]] &&
  ble/test 'echo "$x1-$x2:$y1-$y2"' stdout='0-6:0-1'

ble/test:canvas/trace.contra 10:2 $'hello\eDworld' measure-bbox << EOF
hello     $
     world$
EOF
[[ $_ble_test_canvas_contra ]] &&
  ble/test 'echo "$x1-$x2:$y1-$y2"' stdout='0-10:0-2'

ble/test:canvas/trace.contra 10:2 $'hello\eMworld' measure-bbox << EOF
     world$
hello     $
EOF
[[ $_ble_test_canvas_contra ]] &&
  ble/test 'echo "$x1-$x2:$y1-$y2"' stdout='0-10:-1-1'

(
  LINES=10 COLUMNS=10 _ble_term_xenl=1
  ble/test 'x=0 y=0; ble/canvas/trace "HelloWorld"; ret=$x,$y' ret=10,0
  ble/test 'x=0 y=0; ble/canvas/trace "HelloWorldH"; ret=$x,$y' ret=1,1
  ble/test 'x=0 y=0; ble/canvas/trace "HelloWorldHello"; ret=$x,$y' ret=5,1
  ble/test 'x=0 y=0; ble/canvas/trace "HelloWorldHelloWorldHello"; ret=$x,$y' ret=5,2
  ble/test 'x=0 y=0; ble/canvas/trace "HelloWorldHelloWorldHelloWorldHello"; ret=$x,$y' ret=5,3
)

#------------------------------------------------------------------------------
# left-char requests the full scanner. Compare both the emitted bytes and
# the final cursor and color, including cases that resume in the scanner.
function ble/test:canvas/label {
  local COLUMNS=$1 LINES=2 x=1 y=0 g=0 lc lg ret expected
  ble/canvas/trace "$2" "$3:left-char"
  expected=$x,$y,$g,$ret
  x=1 y=0 g=0
  ble/canvas/trace "$2" "$3"
  [[ $x,$y,$g,$ret == "$expected" ]]
}
(
  label=$'\e[1mMULTI\e[m (\e[35mRET\e[m)'
  opts=truncate:relative:noscrc:ansi:prompt
  ble/test 'ble/test:canvas/label 80 "$label" "$opts"' exit=0
  ble/test 'ble/test:canvas/label 7 "$label" "$opts"' exit=0
  ble/test 'ble/test:canvas/label 4 "$label" truncate' exit=0
  label=$'A\e[0;38:5:5mB\e(B\e[mC\e[31m'
  ble/test 'ble/test:canvas/label 80 "$label" truncate' exit=0
  label=$'\e[1mA\e[1DB\e[m'
  ble/test 'ble/test:canvas/label 80 "$label" truncate' exit=0
  label=$'\e[1mA\e[31'
  ble/test 'ble/test:canvas/label 80 "$label" truncate' exit=0
  label=$'\e[1mA\tB\nC\e[m'
  ble/test 'ble/test:canvas/label 80 "$label" truncate' exit=0
  label=$'\e[1m中文\e[m'
  ble/test 'ble/test:canvas/label 80 "$label" truncate' exit=0
)

(
  # Compare the actual drawing cells as well as both cold color caches.
  function label-state {
    local bleopt_native_backend=$1 bleopt_term_index_colors=auto x=0 y=0 g=0 COLUMNS=$2 LINES=2
    local -a DRAW_BUFF=() _ble_color_g2sgr=() _ble_color_g2sgr_ansi=()
    ble/canvas/trace.draw "$3" "$4"
    builtin declare -p DRAW_BUFF x y g _ble_color_g2sgr _ble_color_g2sgr_ansi
  }
  function label-compare {
    local expected
    expected=$(label-state bash "$@")
    [[ $(label-state auto "$@") == "$expected" ]]
  }
  if ((_ble_bash>=40400)) && [[ ! ${_ble_syntax_scope_status-} ]]; then
    ble/syntax/.enable-native-scope || :
  fi
  label=$'\e[1mMULTI\e[m (\e[35mRET\e[m)'
  second=$'\e[0;1mMULTI\e(B\e[m (\e[0;38:5:5mRET\e(B\e[m)'
  ble/test 'label-compare 80 "$label" truncate:relative:noscrc:ansi:prompt'
  ble/test 'label-compare 80 "$second" truncate'
  ble/test 'label-compare 11 "$second" truncate'
  ble/test '(_ble_term_sgr_term2ansi[1]=4; label-compare 80 "$second" truncate)'
  ble/test '(function ble/color/read-sgrspec { g=8; }; label-compare 80 "$label" truncate:ansi)'
)

# from test/check-trace.sh

ble/test/start-section 'ble/canvas/trace (cfuncs)' 18

function ble/test:canvas/check-trace-1 {
  local input=$1 ex=$2 ey=$3
  ble/canvas/trace.draw "$input"
  ble/test --depth=1 '((x==ex&&y==ey))'
}

function ble/test:canvas/check-trace {
  local -a DRAW_BUFF=()
  ble/canvas/put.draw "$_ble_term_clear"
  local x=0 y=0

  # 0-9
  ble/test:canvas/check-trace-1 "abc" 3 0
  ble/test:canvas/check-trace-1 $'\n\n\nn' 1 3
  ble/test:canvas/check-trace-1 $'\e[3BB' 2 6
  ble/test:canvas/check-trace-1 $'\e[2AA' 3 4
  ble/test:canvas/check-trace-1 $'\e[20CC' 24 4
  ble/test:canvas/check-trace-1 $'\e[8DD' 17 4
  ble/test:canvas/check-trace-1 $'\e[9EE' 1 13
  ble/test:canvas/check-trace-1 $'\e[6FF' 1 7
  ble/test:canvas/check-trace-1 $'\e[28GG' 28 7
  ble/test:canvas/check-trace-1 $'\e[II' 33 7

  ble/test:canvas/check-trace-1 $'\e[3ZZ' 17 7
  ble/test:canvas/check-trace-1 $'\eDD' 18 8
  ble/test:canvas/check-trace-1 $'\eMM' 19 7
  ble/test:canvas/check-trace-1 $'\e77\e[3;3Hexcur\e8\e[C8' 21 7
  ble/test:canvas/check-trace-1 $'\eEE' 1 8
  ble/test:canvas/check-trace-1 $'\e[10;24HH' 24 9
  ble/test:canvas/check-trace-1 $'\e[1;94mb\e[m' 25 9

  local expect=$(sed 's/\$$//' << EOF
abc                                     $
                                        $
  excur                                 $
n                                       $
  A             D      C                $
                                        $
 B                                      $
F               Z M78      G    I       $
E                D                      $
                       Hb               $
                                        $
                                        $
                                        $
E                                       $
                                        $
EOF
)
  [[ $_ble_test_canvas_contra ]] &&
    ble/test --depth=1 \
             'ble/canvas/flush.draw | $_ble_test_canvas_contra test 40 15' \
             stdout="$expect"
}
ble/test:canvas/check-trace

#------------------------------------------------------------------------------
# test-trace.sh

ble/test/start-section 'ble/canvas/trace (justify)' 30

ble/test:canvas/trace.contra 30:1 'a b c' justify << EOF
a             b              c$
EOF
ble/test:canvas/trace.contra 30:1 ' center ' justify << EOF
            center            $
EOF
ble/test:canvas/trace.contra 30:1 ' right-aligned' justify << EOF
                 right-aligned$
EOF
ble/test:canvas/trace.contra 30:1 'left-aligned' justify << EOF
left-aligned                  $
EOF
ble/test:canvas/trace.contra 30:1 ' 日本語' justify << EOF
                        日本語$
EOF
ble/test:canvas/trace.contra 30:1 'a b c d e f' justify << EOF
a    b     c     d     e     f$
EOF
ble/test:canvas/trace.contra 30:2 $'hello center world\na b c d e f' justify << EOF
hello       center       world$
a    b     c     d     e     f$
EOF
ble/test:canvas/trace.contra 30:3 'A brown fox jumped over the lazy dog. A brown fox jumped over the lazy dog.' justify << EOF
A brown fox jumped over the la$
zy dog. A brown fox jumped ove$
r      the      lazy      dog.$
EOF

# ' ' による分割点は最低幅1を保持しつつ空白の分配が均等に行われるかのテスト。
ble/test:canvas/trace.contra 30:2 $'hello blesh world\rHELLO WORLD\nhello world HELLO BLESH WORLD' justify=$' \r' << EOF
hello blesh  worldHELLO  WORLD$
hello world HELLO BLESH  WORLD$
EOF

# justify & measure-bbox
COLUMNS=10 LINES=10 x=3 y=2 ble/canvas/trace $'a b c\n' justify:measure-bbox
# ble/string#quote-word "$ret"
# ble/util/print "ret=$ret"
ble/test 'echo "$x1,$y1:$x2,$y2"' stdout:'0,2:10,4'
COLUMNS=10 LINES=10 x=3 y=2 ble/canvas/trace $' hello ' justify:measure-bbox
ble/test 'echo "$x1,$y1:$x2,$y2"' stdout:'2,2:7,3'

# フィールドの x1:x2 がそのまま出力すると画面外に出るという時に正しくシフトでき
# ているか。
ble/test:canvas/trace.contra 30:1 $'\e[3Dhello\rblesh\rworld\e[1D' justify=$'\r' x=5 << EOF
hello      blesh         world$
EOF

# justify x clip のテスト
ble/test:canvas/trace.contra \
  30:5 $'hello world\nfoo bar buzz\nA quick brown fox\nLorem ipsum\n1 1 2 3 5 8 13 21 34 55 89 144' \
  justify:clip=2,1+24,5 << EOF
o          bar                $
    quick     brown           $
rem                    i      $
1 2 3 5 8 13 21 34 55 89      $
                              $
EOF

ble/test:canvas/trace.contra 30:1 $'hello1 world long long word quick brown' justify:confine << EOF
hello1 world long long word qu$
EOF

ble/test:canvas/trace.contra 30:1 $'hello2 world long long word quick brown' justify:truncate << EOF
hello2 world long long word qu$
EOF

ble/test:canvas/trace.contra 60:2 $'-- INSERT --\r/home/murase\r2021-01-01 00:00:00' justify << EOF
--           INSERT           2021-01-01            00:00:00$
                                                            $
EOF

ble/test:canvas/trace.contra 30:3 $'hello\r\vquick check\v\rtest \e[2Afoo\r\vbar' justify:truncate << EOF
hello                      foo$
quick         check        bar$
              test            $
EOF

ble/test:canvas/trace.contra 30:3 $'hello\n2021-01-01\nA' right:measure-bbox:measure-gbox << EOF
                         hello$
                    2021-01-01$
                             A$
EOF
if [[ $_ble_test_canvas_contra ]]; then
  ble/test 'echo "bbox:$x1,$y1-$x2,$y2"' stdout='bbox:0,0-30,3'
  ble/test 'echo "gbox:$gx1,$gy1-$gx2,$gy2"' stdout='gbox:20,0-30,3'
fi

ble/test:canvas/trace.contra 30:3 $'hello\n2021-01-01\nA' center:measure-bbox:measure-gbox << EOF
            hello             $
          2021-01-01          $
              A               $
EOF
if [[ $_ble_test_canvas_contra ]]; then
  ble/test 'echo "bbox:$x1,$y1-$x2,$y2"' stdout='bbox:0,0-20,3'
  ble/test 'echo "gbox:$gx1,$gy1-$gx2,$gy2"' stdout='gbox:10,0-20,3'
fi

ble/test:canvas/trace.contra 10:1 $'xyz\e[4Daxyz' relative:measure-bbox x=3 << EOF
  axyz    $
EOF
if [[ $_ble_test_canvas_contra ]]; then
  ble/test 'echo "bbox:$x1,$y1-$x2,$y2"' stdout='bbox:2,0-6,1'
fi


# regression tests for https://github.com/akinomyoga/ble.sh/issues/239
ble/test:canvas/trace.contra 30:3 $'\n2022-11-28' right:measure-bbox:measure-gbox << EOF
                              $
                    2022-11-28$
                              $
EOF
if [[ $_ble_test_canvas_contra ]]; then
  ble/test 'echo "bbox:$x1,$y1-$x2,$y2"' stdout='bbox:0,0-30,2'
  ble/test 'echo "gbox:$gx1,$gy1-$gx2,$gy2"' stdout='gbox:20,1-30,2'
fi
ble/test:canvas/trace.contra 30:3 $'\n\n2022-11-28' right:measure-bbox:measure-gbox << EOF
                              $
                              $
                    2022-11-28$
EOF
if [[ $_ble_test_canvas_contra ]]; then
  ble/test 'echo "bbox:$x1,$y1-$x2,$y2"' stdout='bbox:0,0-30,3'
  ble/test 'echo "gbox:$gx1,$gy1-$gx2,$gy2"' stdout='gbox:20,2-30,3'
fi

#------------------------------------------------------------------------------
# trace-text

ble/test/start-section 'ble/canvas/trace-text' 11

(
  sgr0= sgr1=

  # truncate
  lines=1 cols=10 _ble_term_xenl=1 x=0 y=0
  ble/test 'ble/canvas/trace-text "Hello World";ret="$x,$y,$ret"' ret='10,0,Hello Worl'
  lines=1 cols=10 _ble_term_xenl= x=0 y=0
  ble/test 'ble/canvas/trace-text "Hello World";ret="$x,$y,$ret"' ret='9,0,Hello Wor'
  lines=1 cols=10 _ble_term_xenl=1 x=3 y=0
  ble/test 'ble/canvas/trace-text "Hello World";ret="$x,$y,$ret"' ret='10,0,Hello W'

  # 折返し
  lines=3 cols=10 _ble_term_xenl=1 x=3 y=0
  ble/test 'ble/canvas/trace-text "Hello Bash World";ret="$x,$y,$ret"' ret='9,1,Hello Bash World'

  # 全角文字の折返し (nonewline on/off)
  lines=3 cols=10 _ble_term_xenl=1 x=3 y=0
  ble/test 'ble/canvas/trace-text "これは日本語の文章";ret="$x,$y,$ret"' ret=$'2,2,これは\n日本語の文章'
  lines=3 cols=10 _ble_term_xenl=1 x=3 y=0
  ble/test 'ble/canvas/trace-text "これは日本語の文章" nonewline;ret="$x,$y,$ret"' ret='2,2,これは 日本語の文章'

  # 行末での改行 (nonewline)
  lines=3 cols=10 _ble_term_xenl=1 x=0 y=0
  ble/test 'ble/canvas/trace-text "これは日本";ret="$x,$y,$ret"' ret=$'0,1,これは日本\n'
  lines=3 cols=10 _ble_term_xenl=0 x=0 y=0
  ble/test 'ble/canvas/trace-text "これは日本";ret="$x,$y,$ret"' ret=$'0,1,これは日本'
  lines=3 cols=10 _ble_term_xenl=1 x=0 y=0
  ble/test 'ble/canvas/trace-text "これは日本" nonewline;ret="$x,$y,$ret"' ret=$'10,0,これは日本'
  lines=3 cols=10 _ble_term_xenl=0 x=0 y=0
  ble/test 'ble/canvas/trace-text "これは日本" nonewline;ret="$x,$y,$ret"' ret=$'0,1,これは日本'

  # 改行は ^J と表示
  lines=1 cols=12 _ble_term_xenl=1 x=0 y=0
  ble/test $'ble/canvas/trace-text "あ\nい\nう" external-sgr;ret="$x,$y,$ret"' ret=$'10,0,あ^Jい^Jう'
)

ble/test/end-section

#------------------------------------------------------------------------------

ble/test/start-section 'ble/canvas/textmap' 69

function ble/test:canvas/textmap {
  local text=$1
  x=0 y=0
  _ble_textmap_length=
  _ble_textmap_pos=()
  _ble_textmap_glyph=()
  _ble_textmap_ichg=()
  _ble_textmap_dbeg=0
  _ble_textmap_dend=${#text}
  _ble_textmap_dend0=0
  ble/textmap#update "$text" "${2-}"
  [[ :$opts: == *:stderr:* ]] &&
    declare -p _ble_textmap_pos >&2
}
(
  ble/test:canvas/textmap $'hello\nworld\ncheck'
  ble/test 'ble/textmap#getxy.out 5; ret=$x,$y' ret='5,0'
  ble/test 'ble/textmap#getxy.out 6; ret=$x,$y' ret='0,1'
  ble/test 'ble/textmap#getxy.out 11; ret=$x,$y' ret='5,1'
  ble/test 'ble/textmap#getxy.out 12; ret=$x,$y' ret='0,2'
  ble/test 'ble/textmap#getxy.out 17; ret=$x,$y' ret='5,2'
)

# Exercise the adapter directly so an unnoticed fallback cannot pass the
# comparison. The CLI and the adapter must retain the initial prompt cell.
if ((_ble_bash>=50200)) && [[ -x $_ble_base/bin/ble-native ]] &&
    { [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope; } &&
    [[ $(builtin help -s ble/builtin/visible-global) == *' --layout-frame '* ]]; then (
  function frame-layout {
    local bleopt_native_backend=auto ret span size iN dbeg=0 x y expected
    local ble_textarea_native_plain_beg=-1
    local -a ble_textarea_native_plain=() args=(17 2 3 1 8 0 NL CR E)
    local -a names=(_ble_textmap_pos _ble_textmap_glyph ble_textarea_native_plain _ble_textmap_ichg)
    if [[ $1 == unicode ]]; then
      ble/string#repeat $'a\u0301\u754c\t\n0123456789abcdef' 64
      (("${#ret}"==21*64)) || return 0
      args[9]=769:e args[10]=30028:2
    else
      ble/string#repeat $'abcd\t!\n\nabcdefgh' 16
    fi
    span=$ret size=${#ret} iN=${#ret}
    _ble_textmap_pos=('2 3') _ble_textmap_glyph=() _ble_textmap_ichg=()
    ble/util/assign/consume '"$_ble_base/bin/ble-native" layout --here-string "${args[@]}" <<< "$span"' \
      'ble/textmap#update/.read-native-records' || return 1
    expected=$(builtin declare -p "${names[@]}")
    _ble_textmap_pos=('2 3') _ble_textmap_glyph=() _ble_textmap_ichg=() ble_textarea_native_plain=()
    builtin ble/builtin/visible-global --layout-frame "${args[@]}" &&
      builtin test "$(builtin declare -p "${names[@]}")" = "$expected" || return 1

    # A wrong frame length must leave every destination untouched.
    ble_textarea_native_plain=()
    expected=$(builtin declare -p "${names[@]}")
    ((size++))
    ! builtin ble/builtin/visible-global --layout-frame "${args[@]}" &&
      builtin test "$(builtin declare -p "${names[@]}")" = "$expected"
  }
  ble/test 'frame-layout ascii'
  ble/test 'frame-layout unicode'
); fi

# A right prompt must survive both an explicit newline and a soft wrap.
# Compare every glyph and position, including a Tab in the final column.
if ((_ble_bash>=40400)) && [[ -x $_ble_base/bin/ble-native ]] &&
    { [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope; }; then (
  function relative-layout {
    local bleopt_native_backend=$1 _ble_term_cub='left(%d,%d)' _ble_term_cud='down(%d)' _ble_term_ech=$2
    local ble_textarea_short_locale= ble_textarea_native_plain_beg=-1
    local -a ble_textarea_native_plain=()
    COLUMNS=5 ble/test:canvas/textmap "$input" relative
    result=$(builtin declare -p _ble_textmap_pos _ble_textmap_glyph _ble_textmap_ichg x y BASH_REMATCH)
    route=$ble_textarea_native_plain_beg
  }
  ble/string#repeat $'abcd\t!\n\nabcdefgh' 120
  input=$ret
  for clear in 'erase(%d)' ''; do
    relative-layout bash "$clear"; expected=$result
    relative-layout auto "$clear"
    ble/test 'builtin test "$result" = "$expected" && [[ $route == 0 ]]'
  done
  # The scalar layout checks the next grapheme when a printable run fills
  # its 256-character window and the following character is a newline.
  ble/string#repeat x 256
  input=$ret$'\n'$input
  relative-layout bash 'erase(%d)'; expected=$result
  relative-layout auto 'erase(%d)'
  ble/test 'builtin test "$result" = "$expected"'
  relative-readonly() (
    builtin readonly move='custom cursor movement'
    relative-layout bash 'erase(%d)' 2>/dev/null; expected=$result
    relative-layout auto 'erase(%d)' 2>/dev/null
    builtin test "$result" = "$expected" && [[ $route == -1 ]]
  )
  ble/test 'relative-readonly'
); fi

# A cached suffix changes screen rows when the preceding edit moves the
# cursor vertically, even when its columns and wrapping already agree.
if ((_ble_bash>=40400)) && { [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope; } &&
    [[ $(builtin help -s ble/builtin/visible-global) == *' | --shift-layout-rows | '* ]] &&
    builtin ble/builtin/visible-global --import-rows 2>/dev/null; then (
  scope-shift-layout-rows() (
    local i=1 iN=1025 ydelta=3 k IFS=$' \t\n' bleopt_native_backend=auto
    local -a pos
    _ble_textmap_pos=('0 0' '7 2 0')
    for ((k=2;k<=iN;k++)); do _ble_textmap_pos[k]='12 9 1'; done
    builtin ble/builtin/visible-global --shift-layout-rows &&
      [[ ${_ble_textmap_pos[1]} == '7 2 0' && ${_ble_textmap_pos[2]} == '12 12 1' &&
         ${_ble_textmap_pos[iN]} == '12 12 1' ]] || return 1
    ydelta=-3
    builtin ble/builtin/visible-global --shift-layout-rows &&
      [[ ${_ble_textmap_pos[2]} == '12 9 1' && ${_ble_textmap_pos[iN]} == '12 9 1' ]] || return 1
    _ble_textmap_pos[iN]='12 09 1'
    ! builtin ble/builtin/visible-global --shift-layout-rows &&
      [[ ${_ble_textmap_pos[2]} == '12 9 1' && ${_ble_textmap_pos[iN]} == '12 09 1' ]] || return 1
    _ble_textmap_pos[iN]='12 9 1'
    unset '_ble_textmap_pos[iN-1]'
    ! builtin ble/builtin/visible-global --shift-layout-rows &&
      [[ ! ${_ble_textmap_pos[iN-1]+set} && ${_ble_textmap_pos[2]} == '12 9 1' ]]
  )
  scope-layout-marker() (
    local bleopt_native_backend=auto COLUMNS=80 ret
    ble/string#repeat x 4500
    local text=$ret _ble_textmap_native_layout=keep
    ble/test:canvas/textmap "$text"
    [[ $_ble_textmap_native_layout == keep && ${#_ble_textmap_pos[@]} == 4501 ]]
  )
  ble/test 'scope-layout-marker'
  ble/test 'scope-shift-layout-rows'
  if [[ $(builtin help -s ble/builtin/visible-global) == *' | --prepare-layout-tail | '* ]]; then
    scope-prepare-layout-tail() (
      local dbeg=1 dend0=2 dend=4 iN=1028 bleopt_native_backend=auto
      local -a old_pos
      ble/array#reserve-prototype "$((iN+1))"
      _ble_textmap_glyph=("${_ble_array_prototype[@]::1026}")
      _ble_textmap_pos=("${_ble_array_prototype[@]::1027}")
      _ble_textmap_pos[2]=convergence _ble_textmap_pos[1026]=last
      _ble_textmap_glyph[2]=$'first\nsuffix' _ble_textmap_glyph[1025]=tail
      unset '_ble_textmap_glyph[16]'
      ! builtin ble/builtin/visible-global --prepare-layout-tail &&
        [[ ! ${old_pos[0]+set} && ${_ble_textmap_pos[2]} == convergence ]] || return 1
      _ble_textmap_glyph[16]=
      builtin ble/builtin/visible-global --prepare-layout-tail &&
        [[ ${old_pos[0]} == convergence && ${old_pos[1024]} == last &&
           ${_ble_textmap_glyph[4]} == $'first\nsuffix' && ${_ble_textmap_glyph[1027]} == tail &&
           ${_ble_textmap_pos[1028]} == last && ${#_ble_textmap_pos[@]} == 1029 ]]
    )
    ble/test 'scope-prepare-layout-tail'
  fi
); fi

# A complete native layout of one literal can leave the Bash adapter cold.
# Its next incremental edit should still finish if the loader's local name
# would collide with a user's readonly variable.
if ((_ble_bash>=40400)) && [[ -x $_ble_base/bin/ble-native && -s $_ble_base/bin/ble-native-scope.so ]]; then (
  if builtin type -t ble/builtin/visible-global &>/dev/null; then
    builtin enable -d ble/builtin/visible-global || exit
  fi
  unset _ble_syntax_scope_loaded
  _ble_syntax_scope_loaded= _ble_syntax_scope_status=
  (ble/syntax/.enable-native-scope) || exit 0
  bleopt native_backend=auto
  ble/string#repeat x 4500
  text=$ret
  COLUMNS=80 ble/test:canvas/textmap "$text"
  function cold-layout-edit {
    local x=0 y=0 COLUMNS=80
    _ble_textmap_dbeg=4490 _ble_textmap_dend0=4490 _ble_textmap_dend=4491
    ble/textmap#update "${text::4490}Y${text:4490}" '' &&
      [[ ${_ble_textmap_glyph[4490]} == Y && ${#_ble_textmap_glyph[@]} == 4501 ]]
  }
  ble/test '(builtin readonly digest=original; cold-layout-edit && [[ ! $_ble_syntax_scope_status ]])'
  ble/test 'cold-layout-edit && [[ $_ble_syntax_scope_status == ready ]]'
); fi

# The Unicode layout can also provide the plain cells on the first paint.
# A later callback can replace a Unicode face between geometry and coloring.
if ((_ble_bash>=50300)) && [[ -x $_ble_base/bin/ble-native ]] &&
    { [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope; }; then (
  ble/string#repeat $'a⚠️漢\tend\n' 160
  input=$ret
  function plain-cluster-frame {
    local bleopt_native_backend=$1 LC_ALL= LANG=C.UTF-8 LC_CTYPE=C.UTF-8
    local ble_textarea_native_plain_beg=-1 ble_textarea_cluster_locale= ble_textarea_cluster_format= ble_textarea_cluster_text=
    local -a ble_textarea_native_plain=() ble_textarea_plain_codes=()
    local iN=${#input} DMIN=0 DMAX=${#input} DMAX0=0 x=0 y=0
    local -a _ble_unicode_GraphemeCluster_ControlRepresentation=() _ble_highlight_layer_plain_buff=()
    COLUMNS=80 ble/test:canvas/textmap "$input"
    [[ $2 != replace ]] || _ble_unicode_GraphemeCluster_ControlRepresentation[0x6f22]=CUSTOM
    ble/highlight/layer:plain/update "$input"
    result=$(declare -p _ble_highlight_layer_plain_buff _ble_unicode_GraphemeCluster_ControlRepresentation)
  }
  for mutation in stock replace; do
    plain-cluster-frame bash "$mutation"; expected=$result
    plain-cluster-frame auto "$mutation"
    ble/test 'builtin test "$result" = "$expected"'
  done
); fi

(
  # A wide glyph at index 1 moves to the next line before it is drawn.
  _ble_textmap_pos=('2 0' '3 0 0' '2 1 1' '3 1 0')
  _ble_textmap_length=3 _ble_textmap_begy=0 _ble_textmap_endy=1 _ble_textmap_dbeg=-1
  ble/test 'ble/textmap#get-index-at -v ret 3 0; ((ret==0))'
  ble/test 'ble/textmap#get-index-at -v ret 0 1; ((ret==1))'
)

(
  function snapshot {
    local bleopt_native_backend=$1 bleopt_tab_width=${bleopt_tab_width-} _ble_term_el=$_ble_term_el
    local _ble_string_prototype=$_ble_string_prototype
    ble_textarea_native_plain_beg=-1
    COLUMNS=9 ble/test:canvas/textmap "$2"
    layout_match=$(declare -p BASH_REMATCH)
    case ${3-} in
    (tab) bleopt_tab_width=3 ;;
    (padding) _ble_string_prototype=${_ble_string_prototype// /~} ;;
    (newline) _ble_term_el=$'\e[k' ;;
    esac
    local DMIN=0 DMAX=${#2} DMAX0=0
    _ble_highlight_layer_plain_buff=()
    ble/highlight/layer:plain/update "$2"
    result=$(declare -p _ble_textmap_pos _ble_textmap_glyph _ble_textmap_ichg _ble_highlight_layer_plain_buff x y)
  }
  ble/string#repeat $'\t~a"\047\\ 12345678\n' 96
  input=$ret
  snapshot bash "$input"; expected=$result
  snapshot auto "$input"
  ble/test '[[ $result == "$expected" ]]'
  ble/test '(( _ble_bash<40400 )) || [[ ! -x $_ble_base/bin/ble-native ]] || ((ble_textarea_native_plain_beg==0))'
  (
    shopt -s nocasematch
    bleopt_tab_width=8 _ble_term_el=$'\e[K'
    for format in tab newline; do
      snapshot bash "$input" "$format"; expected=$result
      snapshot auto "$input" "$format"
      ble/test 'builtin test "$result" = "$expected"'
    done
  )
  snapshot auto "$input"$'\001'
  ble/test '((ble_textarea_native_plain_beg<0))'
  (
    # Direct textmap callers may opt into the existing long plain cache.
    # Only the textarea opts into the additional checks on short cache reuse.
    ble/string#repeat a 254
    input=$ret$'\nb'
    unset ble_textarea_short_locale
    snapshot auto "$input"
    ble/test '((ble_textarea_native_plain_beg<0))'
    ble_textarea_short_locale=
    snapshot bash "$input"; expected=$result
    snapshot auto "$input"
    ble/test 'builtin test "$result" = "$expected"'
    ble/test '((_ble_bash<40400)) || [[ ! -x $_ble_base/bin/ble-native ]] || ((ble_textarea_native_plain_beg==0))'
    # A here-string adds one LF even when the pasted text already ends in LFs.
    snapshot bash "$input"$'ab\n\n'; expected=$result
    snapshot auto "$input"$'ab\n\n'
    ble/test 'builtin test "$result" = "$expected"'
    ble/test '((_ble_bash<40400)) || [[ ! -x $_ble_base/bin/ble-native ]] || ((ble_textarea_native_plain_beg==0))'
    snapshot auto "${input%?}"
    ble/test '((ble_textarea_native_plain_beg<0))'
    snapshot bash "$input"$'\t'; expected=$result expected_match=$layout_match
    snapshot auto "$input"$'\t'
    ble/test 'builtin test "$result" = "$expected" && builtin test "$layout_match" = "$expected_match"'
    ble/test '((ble_textarea_native_plain_beg<0))'
    # Consecutive controls on either side of index 256 leave the next
    # printable run in BASH_REMATCH. Tabs can also wrap at the right margin.
    ble/string#repeat a 255
    input=$ret$'\n\tword\tlast'
    snapshot bash "$input"; expected=$result expected_match=$layout_match
    snapshot auto "$input"
    ble/test 'builtin test "$result" = "$expected" && builtin test "$layout_match" = "$expected_match"'
    ble/test '((_ble_bash<40400)) || [[ ! -x $_ble_base/bin/ble-native ]] || ((ble_textarea_native_plain_beg==0))'
    for format in tab padding; do
      snapshot bash "$input" "$format"; expected=$result
      snapshot auto "$input" "$format"
      ble/test 'builtin test "$result" = "$expected"'
    done
    ( _ble_string_prototype=${_ble_string_prototype// /~}
      snapshot auto "$input"
      ble/test '((ble_textarea_native_plain_beg<0))' )
    ble/string#repeat a 256
    snapshot auto "$ret"$'\nb'
    ble/test '((ble_textarea_native_plain_beg<0))'
  )
  ble/string#repeat $'abcdefgh界中\t\n' 96
  input=$ret
  snapshot bash "$input"; expected=$result
  snapshot auto "$input"
  ble/test '[[ $result == "$expected" ]]'
  snapshot bash "$input"$'e\u0301'; expected=$result
  snapshot auto "$input"$'e\u0301'
  ble/test '[[ $result == "$expected" ]]'
  ble/string#repeat $'👩‍💻\t文\u0301e\u0301\n' 180
  input=$ret
  snapshot bash "$input"; expected=$result
  snapshot auto "$input"
  ble/test '[[ $result == "$expected" ]]'
  original_input=$input
  # RI runs pair from the left. An intervening mark separates the next
  # indicator, and a cluster can extend beyond the Bash layout window.
  bleopt emoji_opts=ri:zwj
  ble/string#repeat a 255
  prefix=$ret
  ble/string#repeat $'🇯🇵🇺🇸🇨🇦🇬\t🇮\u0301🇳🇩\n' 90
  input=$prefix$ret'last'
  snapshot bash "$input"; expected=$result expected_match=$layout_match
  snapshot auto "$input"
  ble/test '[[ $result == "$expected" && $layout_match == "$expected_match" ]]'
  input=$input'🇯🇵'
  snapshot bash "$input"; expected=$result expected_match=$layout_match
  snapshot auto "$input"
  ble/test '[[ $result == "$expected" && $layout_match == "$expected_match" ]]'
  (
    bleopt emoji_opts=epvs:tpvs char_width_mode=west char_width_version=14.0
    ble/string#repeat $'A\uFE0F ⚠\uFE0F\uFE0E ✈\uFE0E\uFE0F 界\uFE0F\uFE0E ❤\uFE0E\u0301\t\n' 90
    sample=$ret'tail'
    for width in 1 2; do
      bleopt emoji_width="$width"
      snapshot bash "$sample"; expected=$result expected_match=$layout_match
      snapshot auto "$sample"
      ble/test '[[ $result == "$expected" && $layout_match == "$expected_match" ]]'
    done

    # The first emoji selector can supply a width without caching the base.
    # A subsequent text selector on that base must still see its text width.
    function two-presentations {
      ble/util/c2w/clear-cache
      snapshot "$1" "$prefix"$'🙂\uFE0Fend'
      builtin printf '%s\n' "$result" "$layout_match" "${_ble_util_c2w_cache[128578]-}"
      snapshot "$1" "$prefix"$'🙂\uFE0Eend'
      builtin printf '%s\n' "$result" "$layout_match" "${_ble_util_c2w_cache[128578]-}"
    }
    bleopt emoji_width=1
    for length in 1200 1023 1024; do
      # At offset 1023 the first scalar lookup sees the base in the last
      # cell of its window, before the emoji selector in the next window.
      ble/string#repeat x "$length"; prefix=$ret
      expected=$(two-presentations bash)
      ble/test 'actual=$(two-presentations auto) && [[ $actual == "$expected" ]]'
    done
    function ascii-lookahead {
      # LF is just outside the 256-character window. The remaining ASCII
      # lookaheads follow both a non-ASCII base and an extended ASCII base.
      ble/util/is-unicode-output || return 1
      builtin unset -v '_ble_unicode_GraphemeClusterBreak[10]' '_ble_unicode_GraphemeClusterBreak[45]' \
        '_ble_unicode_GraphemeClusterBreak[66]' '_ble_unicode_GraphemeClusterBreak[92]'
      case $2 in
      (custom) _ble_unicode_GraphemeClusterBreak_custom[66]=$_ble_unicode_GraphemeClusterBreak_Extend ;;
      (cached) _ble_unicode_GraphemeClusterBreak[66]=$_ble_unicode_GraphemeClusterBreak_Extend ;;
      esac
      snapshot "$1" "$prefix"$'\n🙂\uFE0F-a\u0301\\🙂\uFE0EB\tend'
      builtin printf '%s\n' "$result" "$layout_match"
      builtin declare -p _ble_unicode_GraphemeClusterBreak
    }
    ble/string#repeat x 1024; prefix=$ret
    for mode in stock custom cached; do
      expected=$(ascii-lookahead bash "$mode")
      ble/test 'actual=$(ascii-lookahead auto "$mode") && [[ $actual == "$expected" ]]'
    done
    function cluster-frame {
      local bleopt_grapheme_cluster=$2 ble_textarea_short_locale=
      ble/util/is-unicode-output || return 1
      ble/util/c2w/clear-cache
      snapshot "$1" "$3"
      builtin printf '%s\n' "$result" "$layout_match"
      builtin declare -p _ble_util_c2w_cache _ble_unicode_GraphemeClusterBreak
    }
    # The first decomposed syllable crosses the Bash layout window.
    ble/string#repeat x 1023; prefix=$ret
    ble/string#repeat $'각 가ᅡᆨ 각ᆨ 맑음\t끝\n' 8; hangul=$ret'각'
    for mode in extended legacy; do
      expected=$(cluster-frame bash "$mode" "$prefix$hangul")
      ble/test 'actual=$(cluster-frame auto "$mode" "$prefix$hangul") && [[ $actual == "$expected" ]]'
    done
    # A Thai spacing mark starts the second 256-character window. Check
    # the width and break caches as well as every rendered cell.
    ble/string#repeat x 255; spacing_text=$ret
    ble/string#repeat $'กำลังดำเนินการ\tดำ\n' 19; spacing_text=$spacing_text$ret'จบ'
    for mode in extended legacy; do
      expected=$(cluster-frame bash "$mode" "$spacing_text")
      ble/test 'actual=$(cluster-frame auto "$mode" "$spacing_text") && [[ $actual == "$expected" ]]'
    done
    ble/string#repeat $'请在发货前核对订单数量和地址。\n' 9; compact=$ret'end'
    expected=$(cluster-frame bash extended "$compact")
    ble/test 'actual=$(cluster-frame auto extended "$compact") && [[ $actual == "$expected" ]]'
    (
      # GB9c joins the second consonant starting with Unicode 15.1. The first
      # conjunct crosses a window, and an emoji selector follows a linker.
      ble/string#repeat x 255; prefix=$ret
      ble/string#repeat $'क्ष क़्‍ख क्‌ख क्️ख क्ाख\n' 65; conjunct=$prefix$ret'क'
      for version in 15.0 15.1; do
        bleopt char_width_version="$version"
        for mode in extended legacy; do
          expected=$(cluster-frame bash "$mode" "$conjunct")
          ble/test 'actual=$(cluster-frame auto "$mode" "$conjunct") && [[ $actual == "$expected" ]]'
        done
      done
    )
    if ((_ble_bash>=40400)); then
      # A nameref subscript may change the width on every read.
      function changing-width {
        local reads=0
        local -a choices=(1 2)
        local -n bleopt_emoji_width='choices[(reads++)%2]'
        two-presentations "$1"
        builtin printf '%s\n' "$reads"
      }
      expected=$(changing-width bash)
      ble/test 'actual=$(changing-width auto) && [[ $actual == "$expected" ]]'
    fi
  )
  (
    # A tailored break table and a case-folded ASCII range both require the
    # Bash character loop. U+017F case-folds to the ASCII letter s.
    _ble_unicode_GraphemeClusterBreak_rule[_ble_unicode_GraphemeClusterBreak_Regional_Indicator*(_ble_unicode_GraphemeClusterBreak_Count+1)]=0
    snapshot bash "$input"; expected=$result expected_match=$layout_match
    snapshot auto "$input"
    ble/test '[[ $result == "$expected" && $layout_match == "$expected_match" ]]'
  )
  (
    shopt -s nocasematch
    input=$input'ſ'
    snapshot bash "$input"; expected=$result expected_match=$layout_match
    snapshot auto "$input"
    ble/test '[[ $result == "$expected" && $layout_match == "$expected_match" ]]'
  )
  input=$original_input
  bleopt emoji_opts=''
  snapshot bash "$input"; expected=$result
  snapshot auto "$input"
  ble/test '[[ $result == "$expected" ]]'
)

(
  # The process exits successfully with a malformed frame. Its positions
  # match the new cursor column at the splice, so Bash will reuse the old
  # tail, including its glyphs, after rejecting the footer.
  function ble/textmap#update/.native {
    attempted=1
    local size=$((iN-dbeg)) j
    ble/textmap#update/.read-native < <(
      for ((j=0;j<size;j++)); do builtin printf '0 0 0\0'; done
      for ((j=0;j<size;j++)); do builtin printf '!\0'; done)
  }
  function after-replacement {
    local bleopt_native_backend=bash COLUMNS=11
    local prefix=$'p\n' tail=$'tail\txyz\nline'
    ble/test:canvas/textmap "$prefix$2$tail"
    local x=0 y=0
    _ble_textmap_dbeg=${#prefix}
    _ble_textmap_dend0=$((${#prefix}+${#2}))
    _ble_textmap_dend=$((${#prefix}+${#inserted}))
    bleopt_native_backend=$1
    attempted=
    ble/textmap#update "$prefix$inserted$tail"
    result=$(declare -p _ble_textmap_pos _ble_textmap_glyph _ble_textmap_ichg x y)
  }
  ble/string#repeat $'x\n' 600
  inserted=$ret
  for old in '' "$inserted$inserted"; do
    after-replacement bash "$old"; expected=$result
    after-replacement auto "$old"
    ble/test '[[ $result == "$expected" ]] && { ((_ble_bash<40400)) || [[ ! -x $_ble_base/bin/ble-native || $attempted ]]; }'
  done
)

(
  function splice-near-end {
    local bleopt_native_backend=auto x=0 y=0
    local old=$prefix$'\ntail' insert=$'a\tb\n'
    ble/test:canvas/textmap "$old"
    # A stale trailing cell rejects one table. The other table can still
    # shift independently, and both must preserve the original suffix.
    builtin printf -v "$2" '%s' stale
    _ble_textmap_dbeg=${#prefix} _ble_textmap_dend0=${#prefix}
    _ble_textmap_dend=$(("${#prefix}"+"${#insert}"))
    bleopt_native_backend=$1 x=0 y=0
    ble/textmap#update "$prefix$insert${old:${#prefix}}"
    result=$(declare -p _ble_textmap_pos _ble_textmap_glyph _ble_textmap_ichg x y)
  }
  ble-import lib/core-syntax && { [[ ${_ble_syntax_scope_status-} == ready ]] || ble/syntax/.enable-native-scope; } || :
  ble/string#repeat abcdefgh 520
  prefix=$ret
  for stale in '_ble_textmap_pos[${#old}+3]' '_ble_textmap_glyph[${#old}+3]'; do
    splice-near-end bash "$stale"; expected=$result
    splice-near-end auto "$stale"
    ble/test '[[ $result == "$expected" ]]'
  done
)

#------------------------------------------------------------------------------
# Grapheme_Cluster_Break

ble/test/start-section 'ble/canvas/GraphemeCluster/c2break' 80

if (LC_ALL=C.UTF-8 builtin eval "s=\$'\\U1F6D1'"; ((${#s}==2))) 2>/dev/null; then
  function ble/test:canvas/GraphemeCluster/.locate-code-point {
    local s=$1 k=$2 len=${#1} i=0 shift
    while ((k-->=1&&i<len)); do
      ble/unicode/GraphemeCluster/s2break-right "$s" "$i" shift
      ((i+=shift))
    done
    ret=$i
  }
else
  function ble/test:canvas/GraphemeCluster/.locate-code-point {
    ret=$2
  }
fi

(
  bleopt grapheme_cluster=extended
  # Disable terminal-specific tailored grapheme cluster for testing purpose.
  _ble_unicode_GraphemeClusterBreak_custom=()

  bleopt emoji_opts=ri:tpvs:epvs:zwj
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x20))"' ret="$_ble_unicode_GraphemeClusterBreak_Other"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x41))"' ret="$_ble_unicode_GraphemeClusterBreak_Other"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x7E))"' ret="$_ble_unicode_GraphemeClusterBreak_Other"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x00))"' ret="$_ble_unicode_GraphemeClusterBreak_Control"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x0d))"' ret="$_ble_unicode_GraphemeClusterBreak_Control"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x0a))"' ret="$_ble_unicode_GraphemeClusterBreak_Control"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x1F))"' ret="$_ble_unicode_GraphemeClusterBreak_Control"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x80))"' ret="$_ble_unicode_GraphemeClusterBreak_Control"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x9F))"' ret="$_ble_unicode_GraphemeClusterBreak_Control"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x0308))"' ret="$_ble_unicode_GraphemeClusterBreak_InCB_Extend"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x200C))"' ret="$_ble_unicode_GraphemeClusterBreak_Extend" # ZWNJ
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x200D))"' ret="$_ble_unicode_GraphemeClusterBreak_ZWJ"    # ZWJ
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x0600))"' ret="$_ble_unicode_GraphemeClusterBreak_Prepend"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x0605))"' ret="$_ble_unicode_GraphemeClusterBreak_Prepend"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x06DD))"' ret="$_ble_unicode_GraphemeClusterBreak_Prepend"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x110BD))"' ret="$_ble_unicode_GraphemeClusterBreak_Prepend"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xE33))"' ret="$_ble_unicode_GraphemeClusterBreak_SpacingMark" # THAI CHARACTER SARA AM
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xEB3))"' ret="$_ble_unicode_GraphemeClusterBreak_SpacingMark" # LAO VOWEL SIGN AM
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x1100))"' ret="$_ble_unicode_GraphemeClusterBreak_L"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x115F))"' ret="$_ble_unicode_GraphemeClusterBreak_L"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xA960))"' ret="$_ble_unicode_GraphemeClusterBreak_L"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xA97C))"' ret="$_ble_unicode_GraphemeClusterBreak_L"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x1160))"' ret="$_ble_unicode_GraphemeClusterBreak_V"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x11A2))"' ret="$_ble_unicode_GraphemeClusterBreak_V"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xD7B0))"' ret="$_ble_unicode_GraphemeClusterBreak_V"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xD7C6))"' ret="$_ble_unicode_GraphemeClusterBreak_V"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x11A8))"' ret="$_ble_unicode_GraphemeClusterBreak_T"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x11F9))"' ret="$_ble_unicode_GraphemeClusterBreak_T"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xD7CB))"' ret="$_ble_unicode_GraphemeClusterBreak_T"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xD7FB))"' ret="$_ble_unicode_GraphemeClusterBreak_T"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xAC00))"' ret="$_ble_unicode_GraphemeClusterBreak_LV"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xAC1C))"' ret="$_ble_unicode_GraphemeClusterBreak_LV"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xAC38))"' ret="$_ble_unicode_GraphemeClusterBreak_LV"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xAC01))"' ret="$_ble_unicode_GraphemeClusterBreak_LVT"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0xAC04))"' ret="$_ble_unicode_GraphemeClusterBreak_LVT"
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x1F1E6))"' ret="$_ble_unicode_GraphemeClusterBreak_Regional_Indicator" # RI A
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x1F1FF))"' ret="$_ble_unicode_GraphemeClusterBreak_Regional_Indicator" # RI Z
  ble/test 'ble/unicode/GraphemeCluster/c2break "$((0x1F32B))"' ret="$_ble_unicode_GraphemeClusterBreak_Pictographic"

  if ((_ble_bash>=40200)); then
    function ble/test:canvas/GraphemeClusterBreak/find-previous-boundary {
      local str=$1 index=$2 ans=$3 ret=
      ble/test:canvas/GraphemeCluster/.locate-code-point "$str." "$index"; index=$ret
      ble/test:canvas/GraphemeCluster/.locate-code-point "$str" "$ans"; ans=$ret
      ble/test "ble/unicode/GraphemeCluster/find-previous-boundary '$str' $index" ret="$ans"
    }

    # Regional_Indicator
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F1E6\U1F1FF\U1F1E6\U1F1FF' 1 0
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F1E6\U1F1FF\U1F1E6\U1F1FF' 2 0
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F1E6\U1F1FF\U1F1E6\U1F1FF' 3 2
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F1E6\U1F1FF\U1F1E6\U1F1FF' 4 2
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F1E6\U1F1FF\U1F1E6\U1F1FF' 5 4
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'A\U1F1E6\U1F1FF\U1F1E6\U1F1FF\U1F1E6' 2 1
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'B\U1F1E6\U1F1FF\U1F1E6\U1F1FF\U1F1E6' 3 1
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'C\U1F1E6\U1F1FF\U1F1E6\U1F1FF\U1F1E6' 4 3
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'D\U1F1E6\U1F1FF\U1F1E6\U1F1FF\U1F1E6' 5 3
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'E\U1F1E6\U1F1FF\U1F1E6\U1F1FF\U1F1E6' 6 5
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'F\U1F1E6\U1F1FF\U1F1E6\U1F1FF\U1F1E6' 7 6
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'G\U1F1E6\U1F1FF\U1F1E6\U1F1FF\U1F1E6Z' 7 6
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'H\u600\u600\u600\u600\U1F1E6\U1F1FF' 7 1
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'I\u600\u600\u600\u600\U1F1E6\U1F1FF' 6 1
    bleopt_grapheme_cluster=legacy ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'J\u600\u600\u600\u600\U1F1E6\U1F1FF' 7 5
    bleopt_grapheme_cluster=legacy ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'K\u600\u600\u600\u600\U1F1E6\U1F1FF' 6 5

    # ZWJ sequence
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F636\U200D\U1F32B\UFE0F' 1 0
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F636\U200D\U1F32B\UFE0F' 2 0
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F636\U200D\U1F32B\UFE0F' 3 0
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F636\U200D\U1F32B\UFE0F' 4 0
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'\U1F636\U200D\U1F32B\UFE0F' 5 4
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'a\U1F636\U200D\U1F32B\UFE0F' 2 1
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'b\U1F636\U200D\U1F32B\UFE0F' 3 1
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'c\U1F636\U200D\U1F32B\UFE0F' 4 1
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'d\U1F636\U200D\U1F32B\UFE0F' 5 1
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'e\U1F636\U200D\U1F32B\UFE0F' 6 5
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'f\U200D\U1F32B\UFE0F' 2 0
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'g\U200D\U1F32B\UFE0F' 3 2
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'h\U200D\U1F32B\UFE0F' 4 2
    ble/test:canvas/GraphemeClusterBreak/find-previous-boundary $'i\U200D\U1F32B\UFE0F' 5 4

    ble/test "ble/test:canvas/textmap \$'@@'                   stderr; ble/textmap#get-index-at -v ret 1 0" ret=1
    ble/test "ble/test:canvas/textmap \$'@\u0308@'             stderr; ble/textmap#get-index-at -v ret 1 0" ret=2
    ble/test "ble/test:canvas/textmap \$'@\u0308\u0308@'       stderr; ble/textmap#get-index-at -v ret 1 0" ret=3
    ble/test "ble/test:canvas/textmap \$'@\u0308\u0308\u0308@' stderr; ble/textmap#get-index-at -v ret 1 0" ret=4

    # A grapheme can span multiple windows of the text map.
    ble/string#reserve-prototype 300
    pad=${_ble_string_prototype::255} marks=${_ble_string_prototype::300}
    marks=${marks// /$'\u0308'}
    cluster=$'\u754c'$marks
    COLUMNS=1000 ble/test:canvas/textmap "$pad$cluster"$'\n'
    ble/test '[[ ${_ble_textmap_glyph[255]} == "$cluster" ]]'
    ble/test '[[ ${_ble_textmap_pos[256]} == "${_ble_textmap_pos[556]}" ]]'
    COLUMNS=1000 ble/test:canvas/textmap "${pad}a${marks}b"
    ble/test 'ble/textmap#getxy.out 556; ret=$x,$y' ret=256,0

    # s2break-{right,left}
    ble/test 'ble/util/is-unicode-output'
    c1=$'\uFE0F'
    ble/test code:'code=; ble/unicode/GraphemeCluster/s2break-right "$c1" 0 code; ret=$code' ret="$((0xFE0F))"
    ble/test code:'code=; ble/unicode/GraphemeCluster/s2break-left "$c1" "${#c1}" code; ret=$code' ret="$((0xFE0F))"
    c2=$'\U1F6D1'
    ble/test code:'code=; ble/unicode/GraphemeCluster/s2break-right "$c2" 0 code; ret=$code' ret="$((0x1F6D1))"
    ble/test code:'code=; ble/unicode/GraphemeCluster/s2break-left "$c2" "${#c2}" code; ret=$code' ret="$((0x1F6D1))"
  fi
)

ble/test/start-section 'ble/canvas/GraphemeCluster/c2break (GraphemeBreakTest.txt)' 5783
(
  bleopt grapheme_cluster=extended
  _ble_unicode_c2w_version=18 # Test cases contain 15.1.0 features
  # Disable terminal-specific tailored grapheme cluster for testing purpose.
  _ble_unicode_GraphemeClusterBreak_custom=()

  bleopt emoji_opts=ri:tpvs:epvs:zwj
  tests_cases=(
#%< test-canvas.GraphemeClusterTest.sh
  )

  function ble/test:canvas/GraphemeClusterBreak/find-previous-boundary {
    local ans=${1%%:*} str=${1#*:}
    builtin eval "local s=\$'$str'"
    ble/string#split ans , "$ans"
    local k=0 b=0
    for k in "${!ans[@]}"; do
      ble/test:canvas/GraphemeCluster/.locate-code-point "$s." "$((k+1))"; local i=$ret
      ble/test:canvas/GraphemeCluster/.locate-code-point "$s" "${ans[k]}"; local a=$ret
      ble/test "ble/unicode/GraphemeCluster/find-previous-boundary \$'$str' $i" ret="$a"
      if ((a>b)); then
        local ret= c= w= cs= extend=
        ble/test "ble/unicode/GraphemeCluster/match \$'$str' $b && ((ret=b+1+extend))" ret="$a"
        ((b=a))
      fi
    done
  }

  if ((_ble_bash>=40200)); then
    for spec in "${tests_cases[@]}"; do
      ble/test:canvas/GraphemeClusterBreak/find-previous-boundary "$spec"
    done
  fi
)

#------------------------------------------------------------------------------
ble/test/end-section
