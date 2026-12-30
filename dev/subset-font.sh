#!/usr/bin/env bash
# 生成 Linux 版内置的界面字体子集：
#   assets/fonts/SubAdjustUI-Regular.otf      ← Noto Sans CJK SC Regular
#   assets/fonts/SubAdjustUIMono-Regular.otf  ← Noto Sans Mono CJK SC Regular
#   assets/fonts/ui-chars.txt                 ← 子集包含的字（ASCII 之外）
#
# 新增或修改界面文案后运行；CI 的测试（gui::fonts::tests）会检查界面上的文字都在子集里。
#   CARGO="dev/run.sh cargo" dev/subset-font.sh   # 本机没有编译 GUI 所需的系统库时，在开发容器里提取界面用字
#
# 需要 uv（用 uvx 运行 fontTools），或者 PATH 里有 pyftsubset 和装了 fontTools 的 python3。
# 字体按 SIL Open Font License 1.1 发布，许可证见 assets/fonts/LICENSE-OFL.txt；改名是 OFL 对修改版本的要求。
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

tag=Sans2.004
base="https://github.com/notofonts/noto-cjk/raw/$tag"
src="target/fonts-src"
out="assets/fonts"
mkdir -p "$src" "$out"

# 1. 界面用字：各 crate 字符串字面量中的非 ASCII 字符 + 命令行帮助 + 常用全角标点
${CARGO:-cargo} test -q -p sub-adjust --lib gui::fonts::tests::write_ui_chars -- --ignored --exact >/dev/null
echo "界面用字 $(tr -d '\n' <"$out/ui-chars.txt" | wc -m) 个"

# 2. 下载固定版本的原字体并校验
fetch() {
    local path=$1 sha=$2 file
    file="$src/$(basename "$path")"
    if ! echo "$sha  $file" | sha256sum -c --quiet >/dev/null 2>&1; then
        curl -fsSL -o "$file" "$base/$path"
        echo "$sha  $file" | sha256sum -c --quiet >&2
    fi
    echo "$file"
}
sans=$(fetch Sans/OTF/SimplifiedChinese/NotoSansCJKsc-Regular.otf \
    2c76254f6fc379fddfce0a7e84fb5385bb135d3e399294f6eeb6680d0365b74b)
mono=$(fetch Sans/Mono/NotoSansMonoCJKsc-Regular.otf \
    ec04cc376b34887cedbdf84074e2e226ed2761eeabdcb9173fc1dd7bfd153ef7)

if command -v uvx >/dev/null; then
    pyftsubset() { uvx --from fonttools pyftsubset "$@"; }
    python() { uv run -q --no-project --with fonttools python "$@"; }
else
    python() { python3 "$@"; }
fi

# 3. 子集化（ASCII + 界面用字），并把字族改名为 Sub Adjust UI / Sub Adjust UI Mono
subset() {
    local input=$1 output=$2 family=$3
    pyftsubset "$input" --output-file="$output" \
        --unicodes=U+0020-007E --text-file="$out/ui-chars.txt" \
        --layout-features='*' --no-hinting --desubroutinize --name-languages=0x409
    python - "$output" "$family" <<'EOF'
import sys
from fontTools.ttLib import TTFont

path, family = sys.argv[1], sys.argv[2]
ps = family.replace(" ", "") + "-Regular"
font = TTFont(path)
name = font["name"]
for rec in list(name.names):
    if rec.nameID in (16, 17, 21, 22):
        name.removeNames(nameID=rec.nameID)
for name_id, value in {1: family, 2: "Regular", 3: f"{ps};subset", 4: f"{family} Regular", 6: ps}.items():
    name.setName(value, name_id, 3, 1, 0x409)
    name.setName(value, name_id, 1, 0, 0)
if "CFF " in font:
    cff = font["CFF "].cff
    cff.fontNames = [ps]
    top = cff.topDictIndex[0]
    for attr, value in (("FullName", f"{family} Regular"), ("FamilyName", family)):
        if hasattr(top, attr):
            setattr(top, attr, value)
    if hasattr(top, "CIDFontName"):
        top.CIDFontName = ps
font.save(path)
EOF
    echo "$output：$(stat -c %s "$output") 字节"
}
subset "$sans" "$out/SubAdjustUI-Regular.otf" "Sub Adjust UI"
subset "$mono" "$out/SubAdjustUIMono-Regular.otf" "Sub Adjust UI Mono"
