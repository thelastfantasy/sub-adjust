#!/usr/bin/env bash
# macOS / Windows 上的界面截图：用 gpui-kit driver 的 screenshot 命令在程序内渲染。
# （Linux 版 gpui 未实现 render_to_image，改用 dev/screenshot.sh + Xvfb。）
# 用法：screenshot-native.sh [操作序列文件]，格式同 dev/shots/*.txt
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
commands="$root/${1:-dev/shots/default.txt}"
cargo build -p sub-adjust --features preview --quiet

exe=target/debug/sub-adjust
[ -f "$exe.exe" ] && exe="$exe.exe"
exe="$root/$exe"
out="$root/target/screenshots"
mkdir -p "$out"

# driver 在双引号内把反斜杠当转义符，Windows 上用正斜杠形式（D:/a/...）
native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi; }

demo=$(mktemp -d)
cp example.ass example.srt example.ssa "$demo"/

# 把 `shot <名字>` 翻译成 driver 的 screenshot 命令；先等待窗口完成首帧
script="wait 2000"$'\n'
while IFS= read -r line; do
    line=${line%$'\r'}
    [[ -z "$line" || "$line" == \#* ]] && continue
    if [[ "$line" == shot\ * ]]; then
        script+="wait 500"$'\n'"screenshot \"$(native "$out/${line#shot }.png")\""$'\n'
    else
        script+="$line"$'\n'
    fi
done <"$commands"

cd "$demo"
# stdin 结束后 driver 会退出程序
printf '%s' "$script" | GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE=880x640 "$exe" | tee "$out/driver.log"
if grep -q '"ok":false' "$out/driver.log"; then
    echo "driver 报错" >&2
    exit 1
fi
ls -l "$out"
