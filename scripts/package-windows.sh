#!/usr/bin/env bash
# Package a desktop build for use outside the MSYS2 UCRT64 shell.
set -euo pipefail
[[ ${MSYSTEM:-} == UCRT64 ]] || { echo 'Open the MSYS2 UCRT64 shell first.' >&2; exit 1; }
cd "$(dirname "$0")/.."
profile=${1:-release}
case $profile in debug|release) ;; *) echo 'Usage: bash scripts/package-windows.sh [debug|release]' >&2; exit 2 ;; esac
exe="target/x86_64-pc-windows-gnu/$profile/snepit-desktop.exe"
header=$(objdump -f "$exe")
[[ $header == *'file format pei-x86-64'* ]] || { echo "Expected an x64 Windows executable: $exe" >&2; exit 1; }

stage=$(mktemp -d target/pilot-XXXXXXXX)
trap 'rm -rf -- "$stage"' EXIT
cp "$exe" "$stage/"
system32="$(cygpath -u "$SYSTEMROOT")/System32"
queue=(snepit-desktop.exe)
for ((i=0; i<${#queue[@]}; i++)); do
    imports=$(objdump -p "$stage/${queue[i]}" | awk '/DLL Name:/ {sub(/\r$/, "", $3); print $3}')
    while IFS= read -r dll; do
        [[ -n $dll ]] || continue
        case ${dll,,} in msys-*) echo "Unexpected MSYS runtime: $dll" >&2; exit 1 ;; esac
        if [[ -f $stage/$dll ]]; then continue; fi
        if [[ -f /ucrt64/bin/$dll ]]; then
            cp "/ucrt64/bin/$dll" "$stage/"
            queue+=("$dll")
        elif [[ ! -f $system32/$dll && ${dll,,} != api-ms-win-* && ${dll,,} != ext-ms-win-* ]]; then
            echo "Cannot locate imported DLL: $dll" >&2; exit 1
        fi
    done <<< "$imports"
done
font_dir=assets/fonts/IosevkaTermSlab
bsdtar -cf "$stage/package.zip" --format zip -C "$stage" "${queue[@]}" \
    -C "$PWD" "$font_dir/LICENSE.md" "$font_dir/README.md"
# Check the distributable itself before replacing the previous package.
expected=$(sha256sum < "$font_dir/LICENSE.md")
packaged=$(bsdtar -xOf "$stage/package.zip" "$font_dir/LICENSE.md" | sha256sum)
[[ $packaged == "$expected" ]] || { echo 'Packaged Iosevka license differs from source.' >&2; exit 1; }
mv -f "$stage/package.zip" target/snepit-windows-x64.zip
printf 'Packaged target/snepit-windows-x64.zip\n'
