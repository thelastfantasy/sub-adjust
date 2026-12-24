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
        (cd "$stage" && 7z a -tzip "$OLDPWD/dist/$name.zip" "$name" >/dev/null)
        ;;
    *apple-darwin*)
        arch=${target%%-*}
        [ "$arch" = aarch64 ] && arch=arm64
        name="sub-adjust_${version}_macos-$arch"
        app="$stage/$name/sub-adjust.app"
        mkdir -p "$app/Contents/MacOS"
        cp "$bin_dir/sub-adjust" "$app/Contents/MacOS/"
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
        tar -C "$stage" -czf "dist/$name.tar.gz" "$name"
        ;;
    *)
        echo "unknown target $target" >&2
        exit 1
        ;;
esac
ls -l dist
