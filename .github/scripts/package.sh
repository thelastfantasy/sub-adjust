#!/usr/bin/env bash
# 打包 release 产物：package.sh <rust-target> <version>
# 输出 dist/sub-adjust_<version>_<平台>.(zip|tar.gz)
set -euo pipefail
target=$1
version=$2
bin_dir="target/$target/release"
stage=$(mktemp -d)
mkdir -p dist

common_files=(README.md LICENSE sub_adjust.lua)

case "$target" in
    *windows*)
        name="sub-adjust_${version}_windows-x64"
        mkdir "$stage/$name"
        cp "$bin_dir/sub-adjust.exe" "${common_files[@]}" "$stage/$name/"
        # 控制台版改名为 .com：终端中输入 sub-adjust 时优先运行它（PATHEXT 中 .COM 在 .EXE 之前）
        cp "$bin_dir/sub-adjust-cli.exe" "$stage/$name/sub-adjust.com"
        (cd "$stage" && 7z a -tzip "$OLDPWD/dist/$name.zip" "$name" >/dev/null)
        ;;
    *apple-darwin*)
        arch=${target%%-*}
        [ "$arch" = aarch64 ] && arch=arm64
        name="sub-adjust_${version}_macos-$arch"
        app="$stage/$name/sub-adjust.app"
        mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
        cp "$bin_dir/sub-adjust" "$app/Contents/MacOS/"
        cp assets/icon.icns "$app/Contents/Resources/sub-adjust.icns"
        sed "s/@VERSION@/${version#v}/g" .github/scripts/Info.plist >"$app/Contents/Info.plist"
        # 无开发者证书时做 ad-hoc 签名，Apple Silicon 上未签名的程序无法运行
        codesign --force --deep --sign - "$app"
        cp "${common_files[@]}" "$stage/$name/"
        (cd "$stage" && ditto -c -k --keepParent "$name" "$OLDPWD/dist/$name.zip")
        ;;
    *linux*)
        name="sub-adjust_${version}_linux-x64"
        mkdir "$stage/$name"
        cp "$bin_dir/sub-adjust" "${common_files[@]}" "$stage/$name/"
        cp assets/icon.png "$stage/$name/sub-adjust.png"
        tar -C "$stage" -czf "dist/$name.tar.gz" "$name"
        ;;
    *)
        echo "unknown target $target" >&2
        exit 1
        ;;
esac
ls -l dist
