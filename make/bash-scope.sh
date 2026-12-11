# Build the optional Linux adapter against the development headers of the
# Bash installed in the same prefix. Other shells use the existing probe.
set -eu
mode=$1 compiler=$2
command -v "$compiler" >/dev/null && command -v sha256sum >/dev/null || exit 1
[[ -r /proc/self/exe && $(uname -s) == Linux ]] || exit 1
prefix=$(pkg-config --variable=prefix bash)
headers=$(pkg-config --variable=headersdir bash)
target=$prefix/bin/bash
[[ -x $target ]] || exit 1
for header in "$headers"/{config,variables,builtins,hashlib,version}.h; do
  [[ -r $header ]] || exit 1
done
version=$("$target" --noprofile --norc -c '((BASH_VERSINFO[0]*100+BASH_VERSINFO[1]>=404)) && printf %s "$BASH_VERSION"')
[[ $(< "$headers/version.h") == *"\"@(#)Bash version ${version%-*} ${version##*-} GNU\""* ]] || exit 1
if [[ $mode == inputs ]]; then
  printf '%s\n' "$target" "$headers"/{config,variables,builtins,hashlib,version}.h
  exit
fi

output=$3
digest=$(sha256sum "$target")
symbol=ble_scope_${digest%% *}
read -r -a cflags <<< "$(pkg-config --cflags bash)"
tmp=$output.$$
trap 'rm -f -- "$tmp" "$tmp.a"' EXIT
text_args=()
if command -v "${RUSTC:-rustc}" >/dev/null; then
  "${RUSTC:-rustc}" --edition=2021 --crate-type=staticlib -C opt-level=3 -C panic=abort \
    native/bash-text.rs -o "$tmp.a"
  text_args=(-DBLE_RUST_TEXT "$tmp.a" -Wl,--exclude-libs,ALL -Wl,--gc-sections -Wl,--strip-debug)
fi
"$compiler" -std=c99 -fPIC -shared -O2 -Wl,-z,now "${cflags[@]}" \
  "-DBLE_SCOPE_STRUCT=${symbol}_struct" native/bash-scope.c "${text_args[@]}" -o "$tmp"
mv -f -- "$tmp" "$output"
