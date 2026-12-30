#!/usr/bin/env bash
# 在虚拟显示中启动 GUI，切换各个页面并截图，输出到 target/screenshots/。
# 页面切换通过 gpui-kit driver（按标签文字点击），截图用 ImageMagick 截取虚拟屏幕。
# 需要 Xvfb、xdotool、ImageMagick。在开发容器中运行：dev/run.sh dev/screenshot.sh
# （CI 的 Linux 预览也用这个脚本）
#
# 也可以传入自定义操作序列文件（每行一条 driver 命令，`shot <名字>` 表示截图，`sleep <秒>` 表示等待）：
#   dev/run.sh dev/screenshot.sh dev/shots/adjust-run.txt
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
commands="$(realpath "${1:-dev/shots/default.txt}")"
cargo build -p sub-adjust --features preview --quiet
bin="$(realpath "${CARGO_TARGET_DIR:-target}")/debug/sub-adjust"
out="$root/target/screenshots"
mkdir -p "$out"
width=${WIDTH:-880} height=${HEIGHT:-640}

export DISPLAY=:99 XDG_RUNTIME_DIR=/tmp/xdg
mkdir -p -m 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 "${width}x${height}x24" >/dev/null 2>&1 &
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
sleep 1

# 在示例目录中启动，让"找到 N 个文件"有内容可显示
# DEMO_DIR 可指定已准备好的示例目录（例如用于宣传截图），否则使用临时目录和仓库里的示例字幕
if [ -n "${DEMO_DIR:-}" ]; then
    demo=$DEMO_DIR
else
    demo=$(mktemp -d)
    cp example.ass example.srt example.ssa "$demo"/
fi

fifo=$(mktemp -u)
mkfifo "$fifo"
exec 3<>"$fifo"
(cd "$demo" && GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE="${width}x${height}" "$bin" <&3 >"$out/driver.log" 2>"$out/app.log") &

for _ in $(seq 1 60); do
    win=$(xdotool search --name 'sub-adjust' 2>/dev/null | head -1 || true)
    [ -n "$win" ] && break
    sleep 0.5
done
[ -n "${win:-}" ] || { echo "窗口未出现，日志："; cat "$out/app.log"; exit 1; }
xdotool windowmove "$win" 0 0
sleep 1.5

run() {
    case "$1" in
        # sleep <秒>：在脚本里等待（driver 的 wait 期间程序的计时器不走，等通知、后台检查更新时用这个）
        sleep\ *)
            sleep "${1#sleep }"
            ;;
        shot\ *)
            name=${1#shot }
            import -window root "$out/$name.png"
            echo "$out/$name.png"
            ;;
        *)
            echo "$1" >&3
            sleep 0.6
            ;;
    esac
}

while IFS= read -r line; do
    line=${line%$'\r'}
    [[ -z "$line" || "$line" == \#* ]] || run "$line"
done <"$commands"

if grep -q '"ok":false' "$out/driver.log"; then
    echo "driver 报错：" >&2
    grep '"ok":false' "$out/driver.log" >&2
fi
