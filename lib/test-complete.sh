# source script for ble.sh interactive sessions -*- mode: sh; mode: sh-bash -*-

ble-import lib/core-complete
ble-import lib/core-test

ble/test/start-section 'ble/complete' 34

(
  ## @fn _collect
  ##   @arr[in] args ret
  ##   @var[out] ret
  function _collect {
    local text=${args[1]} p0=0 i out=
    for ((i=0;i<${#ret[@]};i++)); do
      ((p=ret[i]))
      if ((i%2==0)); then
        out=$out${text:p0:p-p0}'['
      else
        out=$out${text:p0:p-p0}']'
      fi
      p0=$p
    done
    ((p0<${#text})) && out=$out${text:p0}
    ret=$out
  }
  ble/test 'args=(akf Makefile 0); ble/complete/candidates/filter:hsubseq/match "${args[@]}"; _collect' ret='M[ak]e[f]ile'
  ble/test 'args=(akf Makefile 1); ble/complete/candidates/filter:hsubseq/match "${args[@]}"; _collect' ret='Makefile'
  ble/test 'args=(Mkf Makefile 1); ble/complete/candidates/filter:hsubseq/match "${args[@]}"; _collect' ret='[M]a[k]e[f]ile'
  ble/test 'args=(Maf Makefile 1); ble/complete/candidates/filter:hsubseq/match "${args[@]}"; _collect' ret='[Ma]ke[f]ile'
  ble/test 'args=(Mak Makefile 1); ble/complete/candidates/filter:hsubseq/match "${args[@]}"; _collect' ret='[Mak]efile'
  ble/test 'args=(ake Makefile 0); ble/complete/candidates/filter:hsubseq/match "${args[@]}"; _collect' ret='M[ake]file'
  ble/test 'args=(afe Makefile 0); ble/complete/candidates/filter:hsubseq/match "${args[@]}"; _collect' ret='M[a]ke[f]il[e]'
)

(
  ble/test/chdir || exit
  ble/bin/mkdir -p cdpath/entry cdpath/entry- cdpath/entry.
  > cdpath/entry-file
  > entry-a
  > entry-b
  > entry-c
  function ble/decode/has-input { return 1; }

  function complete-files {
    local comp_type=$1 COMPV=$2 COMPS=$2 comps_flags=v COMP_PREFIX=
    local cand_count=0 cand_iloop=0 cand_limit_reached=
    local -a cand_pack cand_word cand_cand
    local comp_filter_type=none
    cand_pack=() cand_word=() cand_cand=()
    ble/complete/source:file
    local ext=$? selected=$3
    if [[ $selected ]]; then
      ble/complete/candidates/filter-by-command '[[ ${cand_cand[i]} == "$selected" ]]'
    fi
    printf '%s %s %s %s' "$ext" "$cand_limit_reached" "${cand_cand[0]}" "$cand_count"
  }
  FIGNORE= bleopt_complete_limit_auto=3 bleopt_complete_limit_auto_menu=2
  ble/test 'complete-files auto:match-hidden entry-' stdout='0  entry-a 3'
  ble/test 'complete-files auto:match-hidden entry- entry-c' stdout='0  entry-c 1'
  ble/test 'complete-files auto:match-hidden entry-b' stdout='0  entry-b 1'
  ble/test 'complete-files sync:match-hidden entry-' stdout='0  entry-a 3'
  ble/test 'complete-files auto_menu entry-' stdout='1 cancel  0'
  bleopt_complete_limit_auto=2
  ble/test 'complete-files auto:match-hidden entry-' stdout='1 1  0'
  ble/test 'complete-files auto:sync:match-hidden entry-' stdout='1 1  0'
  ble/test 'comp_type=auto ble/complete/source:file/generate entry- && ((${#ret[@]}==3))'

  CDPATH=cdpath bleopt_complete_limit=1
  comp_type=sync:match-hidden COMPV=entry COMPS=entry comps_flags=v
  cand_count=0 cand_iloop=0 cand_cand=() cand_pack=() cand_word=()
  ble/test 'ble/cmdinfo/complete:cd' exit=1
  bleopt_complete_limit=
  LC_ALL=C ble/test 'ble/cmdinfo/complete:cd && [[ ${cand_cand[*]} == "entry entry- entry." ]]'
  ble/test/rmdir
)

(
  if ((_ble_bash>=40400)) && ble/util/is-unicode-output &&
      { [[ $_ble_syntax_scope_status == ready ]] || ble/syntax/.enable-native-scope; } &&
      ble/syntax/parse/.can-use-operation --pack-files; then
    function check-file-packing {
      local bleopt_native_backend=auto ACTION=file DATA= COMP_PREFIX=路/ n=500 i
      local -a cands=() inserts=() cand_cand=() cand_word=() cand_pack=()
      for ((i=0;i<n;i++)); do cands[i]=路/$i inserts[i]=$i; done
      # A late failure must leave every table untouched for the worker.
      inserts[499]=$'\xff'
      ! builtin ble/builtin/visible-global --pack-files &&
        ((${#cand_cand[@]}+${#cand_word[@]}+${#cand_pack[@]}==0)) || return 1
      inserts[499]=499
      builtin ble/builtin/visible-global --pack-files &&
        ((${#cand_cand[@]}==n&&${#cand_word[@]}==n&&${#cand_pack[@]}==n)) &&
        [[ ${cand_cand[0]} == 路/0 && ${cand_word[499]} == 499 &&
           ${cand_pack[499]} == file:5,3,2:路/499499 ]] &&
        ! builtin ble/builtin/visible-global --pack-files
    }
    ble/test 'check-file-packing'
  fi
)

(
  # Compare the full candidate list, quoted insertions, packed lengths and
  # common prefix. Include an embedded newline and multibyte characters.
  function render-batch {
    local bleopt_native_backend=$1 comp_type=sync comps_flags=v
    local flag_source_filter=1 flag_force_fignore= COMPS=${2-} COMPV=${3-} COMP_PREFIX=dir/
    local cand_count=0 cand_iloop=0
    local -a cand_cand cand_word cand_pack
    cand_cand=() cand_word=() cand_pack=()
    local "${_ble_complete_yield_varnames[@]/%/=}"
    ble/complete/cand/yield.initialize file
    ble/complete/cand/yield.batch file || return 1
    ble/complete/candidates/determine-common-prefix || return 1
    declare -p cand_cand cand_word cand_pack ret
  }
  cands=()
  for ((i=0;i<510;i++)); do
    cands[i]=$'dir/路 a\n'"$i"
  done
  ble/test 'expected=$(render-batch bash) && actual=$(render-batch auto) && [[ $expected == "$actual" ]]'

  for ((i=0;i<510;i++)); do cands[i]=dir/plain-$i; done
  ble/test 'expected=$(render-batch bash) && actual=$(render-batch auto) && [[ $expected == "$actual" ]]'
  # A literal FS inside a filename must retry NUL-delimited packing.
  cands[17]=$'dir/field\034separator'
  ble/test 'expected=$(render-batch bash) && actual=$(render-batch auto) && [[ $expected == "$actual" ]]'
  # The first and last insertions may agree beyond the true common prefix.
  cands[17]=dir/other
  ble/test 'expected=$(render-batch bash) && actual=$(render-batch auto) && [[ $expected == "$actual" ]]'
  # The last element and an arbitrary interior element can each be empty.
  cands[17]= cands[509]=
  ble/test 'expected=$(render-batch bash) && actual=$(render-batch auto) && [[ $expected == "$actual" ]]'
  # A prefix ending within a multibyte character must keep the native/Bash fallback.
  cands[0]=$'dir/\xC3' cands[17]=$'dir/\xC3\xA9' cands[509]=$'dir/\xC3'
  ble/test 'expected=$(render-batch bash) && actual=$(render-batch auto) && [[ $expected == "$actual" ]]'
  for ((i=0;i<510;i++)); do cands[i]=dir/plain-$i; done
  # Quote text in the prefix is preserved even when every suffix is plain.
  cands[17]=dir/original
  quoted_prefix="'dir'/"
  ble/test 'expected=$(render-batch bash "$quoted_prefix" dir/) && actual=$(render-batch auto "$quoted_prefix" dir/) && [[ $expected == "$actual" ]]'

)

(
  ble/test/chdir || exit
  ble/bin/mkdir -p dir/one
  > dir/two
  local menu_class=ble/complete/menu-complete.class menu_style=align
  local comp_type=:menu-color:menu-color-match menu_construct_opts=sync
  local _ble_complete_menu_common_part=dir/ bleopt_menu_align_prefix= bleopt_menu_prefix=
  local menu_items=() i
  for ((i=0;i<80;i++)); do
    menu_items[i]=file:7,7,4:dir/onedir/one
  done
  menu_items[1]=file:7,7,4:dir/twodir/two
  function render-page {
    local bleopt_native_backend=$1 begin=0 end=0 menu_iloop=0 menu_interval=10
    local x y esc cols=${test_cols:-70} lines=${test_lines:-12}
    local _ble_complete_menu_style_measure=() _ble_complete_menu_style_icons=()
    ble/complete/menu-style:align/construct-page || return 1
    declare -p end x y esc menu_iloop _ble_complete_menu_style_measure _ble_complete_menu_style_icons
  }
  function compare-page {
    local expected actual
    expected=$(render-page bash) && actual=$(render-page auto) && [[ $expected == "$actual" ]]
  }
  ble/test 'compare-page'
  menu_items[3]=file:5,5,4:dir/路dir/路
  ble/test 'compare-page'
  menu_items[3]=${menu_items[0]}
  # The first rejected item still belongs in the measurement cache.
  # A later width increase must not change the visible columns.
  menu_items[8]=file:15,15,4:dir/longer-namedir/longer-name
  ble/test 'test_lines=1 bleopt_menu_align_max=20 compare-page'
  menu_items[8]=${menu_items[0]}
  ble/test 'test_cols=12 test_lines=2 menu_style=align-nowrap bleopt_menu_align_min=4 compare-page'
  function ble/complete/candidates/filter:head/match { ret=(0 1); }
  ble/test 'compare-page'
)

(
  ble/test/chdir || exit
  ble/bin/mkdir -p scan/a scan/a- scan/a. scan/.hidden
  for ((i=0;i<500;i++)); do > "scan/file$i"; done
  function directory-result {
    local LC_ALL=C ble_decode_char_sync=1 bleopt_native_backend=$1
    local comp_type=match-hidden comps_flags=v COMPS=scan/ COMPV=scan/ COMP_PREFIX= comps_fixed=
    local cand_count=0 cand_iloop=0 cand_limit_reached= bleopt_complete_limit=${3-}
    local -a cand_cand=() cand_word=() cand_pack=()
    ble/complete/source:file "$2"
    printf '%s\n' "$? $cand_limit_reached $cand_count $cand_iloop"
    declare -p cand_cand cand_word cand_pack
  }
  function compare-directory {
    local expected actual
    expected=$(directory-result bash "$@") && actual=$(directory-result auto "$@") &&
      [[ $actual == "$expected" ]]
  }
  ble/test 'compare-directory'
  ble/test 'compare-directory directory:'
  ble/test 'compare-directory "" 50'
  > 'scan/with space'
  > $'scan/line\nbreak'
  > scan/路
  ble/test 'compare-directory'
  ble/test/rmdir
)

ble/test/end-section
