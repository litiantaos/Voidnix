#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
xcode=$(<.xcode-version)
if [[ -d "/Applications/Xcode_$xcode.app" ]]; then
  export DEVELOPER_DIR="/Applications/Xcode_$xcode.app/Contents/Developer"
fi
selected=$(xcodebuild -version)
if [[ "$selected" != "Xcode $xcode"$'\n'* ]]; then
  echo "本项目需要 Xcode ${xcode}，请通过 DEVELOPER_DIR 指定。当前为 $selected" >&2
  exit 1
fi
MACOSX_DEPLOYMENT_TARGET="$(plutil -extract LSMinimumSystemVersion raw src/app/macos/Info.plist)"
export MACOSX_DEPLOYMENT_TARGET
mode="${1:-run}"
checks=(
  test test-host test-layout test-motion test-settings test-answers test-providers test-chat
  test-translate test-agent test-clean test-finder test-archive test-image test-video test-scroll
  test-screenshot test-windows test-proxy test-zsh test-status test-awake test-brew test-binding
  test-update test-visual bench test-memory test-surface test-heavy test-mixed
)
modes=(build run candidate verify check-build package test-package test-core test-all test-window test-notes "${checks[@]}")
if [[ "$mode" == *[[:space:]]* || " ${modes[*]} " != *" $mode "* ]]; then
  echo "可用命令：scripts/native.sh [${modes[*]}]" >&2
  exit 2
fi
case "$mode" in
  check-build|test-package|package)
    echo "$selected"
    xcrun swiftc --version
    echo "macOS SDK $(xcrun --sdk macosx --show-sdk-version)"
    failed=0
    for target in candidate verify; do
      bash scripts/native.sh "$target" || failed=1
    done
    if (( failed )); then exit 1; fi
    if [[ "$mode" == check-build ]]; then exit 0; fi
    shift
    if [[ "$mode" == test-package ]]; then
      exec python3 -B scripts/native-package.py trial "$@"
    fi
    exec python3 -B scripts/native-package.py release "$@"
    ;;
esac
output="$root/.native"
bun scripts/native-catalog.ts
if [[ "$mode" == test-core || "$mode" == test-all ]]; then
  find src/app/macos src/ui src/ai/swift src/launcher/swift src/platform/macos/swift extensions/*/swift \
    -name '*.swift' -print0 | xargs -0 xcrun swift-format lint --strict --parallel Package.swift
  find src/app/engine/src src/{launcher,platform/macos}/rust src/ai src/runtime extensions/*/rust \
    -name '*.rs' -print0 | xargs -0 rustfmt --edition 2021 --check --config skip_children=true
  for crate in src/app/engine extensions/zsh-autosuggestions/cli; do
    (cd "$crate" && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings)
  done
  cargo test --locked --manifest-path extensions/zsh-autosuggestions/cli/Cargo.toml
fi
case "$mode" in
  test|test-core|test-all) (cd src/app/engine && cargo test --locked --lib) ;;
esac
if [[ "$mode" == test-core ]]; then exit 0; fi

# 仅改发布库与随包工具中的源码路径，开发构建和测试保留原有诊断位置。
build_rust_release() {
  local sep=$'\x1f' old="${RUSTFLAGS:-}" encoded
  encoded="${CARGO_ENCODED_RUSTFLAGS:-${old// /$sep}}"
  encoded+="${encoded:+$sep}--remap-path-prefix=$HOME=~$sep--remap-path-prefix=$root=."
  CARGO_ENCODED_RUSTFLAGS="$encoded" cargo build -q --locked --release "$@"
}
flags=(-c release --manifest-cache none)
verify=0
case "$mode" in
  build|run) app="$output/Voidnix Native.app" ;;
  candidate)
    app="$output/Native Candidate.app"
    flags+=(--scratch-path .native/candidate-build -Xswiftc -DVOIDNIX_RELEASE)
    ;;
  *)
    verify=1
    app="$output/Native Verify.app"
    flags+=(--scratch-path .native/test-build -Xswiftc -DVERIFY)
    ;;
esac
resources="$app/Contents/Resources"
mkdir -p "$app/Contents/MacOS" "$resources" "$output/Engine" "$output/FFI"
(
 cd src/app/engine
 cargo build -q --locked --bin bindings --features bindings
 if (( ! verify )); then
   build_rust_release --lib
 else
   build_rust_release --lib --features fixtures
 fi
 lib=target/release/libvoidnix_engine.a
 # Cargo 切换已缓存的 features 时可能恢复更早的时间戳，SwiftPM 也不跟踪外链静态库。
 # 将输入摘要写到生成文件末尾，接口不变的 Rust 实现更新也会触发重新链接。
 swift="$output/Engine/voidnix_engine.swift"
 digest=$(shasum -a 256 "$lib" uniffi.toml target/debug/bindings | shasum -a 256 | cut -d' ' -f1)
 if [[ ! -f "$swift" || ! -f "$output/FFI/voidnix_engineFFI.h" || ! -f "$output/FFI/module.modulemap" || "$(tail -n 1 "$swift")" != "// $digest" ]]; then
   target/debug/bindings --metadata-no-deps "$lib" "$output/Engine" --swift-sources
   target/debug/bindings --metadata-no-deps "$lib" "$output/FFI" --headers --modulemap --module-name voidnix_engineFFI --modulemap-filename module.modulemap
   printf '\n// %s\n' "$digest" >> "$swift"
 fi
)
icons="$root/node_modules/@iconify-json/ri/icons.json"
if [[ ! -f "$icons" ]]; then echo '缺少图标资源，请先运行 bun install' >&2; exit 1; fi
bun scripts/native-icons.ts "$icons" "$resources"
compile_worker() {
  local binary="$app/Contents/MacOS/$1" source="$2" metrics=src/platform/macos/swift/Metrics.swift
  if [[ ! -x "$binary" || "$source" -nt "$binary" || "$0" -nt "$binary" || src/app/macos/Info.plist -nt "$binary" || ( $verify == 1 && "$metrics" -nt "$binary" ) ]]; then
    # 单文件 swiftc 可默认使用构建机版本，显式沿用主程序的最低部署版本。
    local flags=(-target "$(uname -m)-apple-macosx$MACOSX_DEPLOYMENT_TARGET" "-D$3")
    if (( verify )); then flags+=(-DVERIFY -package-name VoidnixNative "$metrics"); fi
    xcrun swiftc -parse-as-library -swift-version 6 -Osize "${flags[@]}" "$source" -o "$binary"
    codesign --force --sign - "$binary"
  fi
}
compile_worker Updater src/app/macos/Upgrade.swift UPDATER
compile_worker VisionReader extensions/screenshot/swift/VisionReader.swift VISION_READER
compile_worker Foreground extensions/image/swift/Foreground.swift FOREGROUND
cli=extensions/zsh-autosuggestions/cli
build_rust_release --manifest-path "$cli/Cargo.toml"
source_cli="$cli/target/release/zsh-autosuggestions"
target_cli="$app/Contents/MacOS/zsh-autosuggestions"
install -m 755 "$source_cli" "$target_cli"
codesign --force --sign - "$target_cli"
cp assets/bar_icon.png assets/icon.icns "$resources/"
cp src/app/macos/Info.plist "$app/Contents/"
version=$(plutil -extract version raw package.json)
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
if [[ "$mode" == candidate ]]; then
  # 未经正式签名的生产编译产物永远不能取得生产数据目录。
  plutil -replace CFBundleIdentifier -string com.litiantao.voidnix.native.candidate "$app/Contents/Info.plist"
  plutil -replace CFBundleName -string Voidnix "$app/Contents/Info.plist"
elif (( verify )); then
  plutil -replace CFBundleIdentifier -string com.litiantao.voidnix.native.verify "$app/Contents/Info.plist"
fi
product="$(swift build "${flags[@]}" --show-bin-path)/NativeLauncher"
swift build "${flags[@]}" --product NativeLauncher
# SwiftPM 原件与同 UUID 的 dSYM 留在构建目录，应用只携带运行所需的符号。
bin="$app/Contents/MacOS/NativeLauncher"
xcrun strip -S -x -o "$bin" "$product"
if LC_ALL=C grep -aFq 'Offline fixture' "$bin"; then
  (( verify )) || { echo '预览包错误链接了回放服务' >&2; exit 1; }
else
  (( ! verify )) || { echo '验证包缺少离线回放服务' >&2; exit 1; }
fi
codesign --force --sign - "$app"

run_check() {
  local name="$1" out="$2" group
  case "$name" in
    test-visual)
      mkdir -p "$out/visual"
      # 每组都从空的最近访问记录开始。
      for group in zh-CN-light zh-CN-dark en-light en-dark; do
        VOIDNIX_METRICS=0 "$bin" "$name" "$out/visual/$group"
      done
      ;;
    test-image|test-translate|test-agent|test-update)
      python3 -B "scripts/native-${name#test-}-test.py" "$bin" "$out"
      ;;
    test-heavy)
      xcrun swift scripts/native-heavy-fixture.swift "$out/heavy.png"
      "$bin" "$name" "$out"
      ;;
    *) "$bin" "$name" "$out" ;;
  esac
}

case "$mode" in
  run) open -g "$app"; exit ;;
  build|candidate|verify) echo "$app"; exit ;;
esac
export MallocSpaceEfficient="$(plutil -extract LSEnvironment.MallocSpaceEfficient raw "$app/Contents/Info.plist")"
if [[ "$mode" != test-all ]]; then
  run_check "$mode" "$output"
  exit
fi

# 一次构建，串行验收。桌面可见回放与安装包演练各自独立运行。
report="$(mktemp -d "$output/acceptance.XXXXXXXX")"
echo "原生验收记录 $report"
export VOIDNIX_VERIFY_SURFACE=1
unset VOIDNIX_SHOT_SURFACE VOIDNIX_WINDOW_SURFACE
for item in "${checks[@]}"; do
  echo "运行 $item"
  log="$report/$item.log"
  if [[ "$item" == test ]]; then export VOIDNIX_METRICS=0; else export VOIDNIX_METRICS=1; fi
  trap 'tail -n 40 "$log" >&2' EXIT
  run_check "$item" "$report" >"$log" 2>&1
  trap - EXIT
  echo "通过 $item"
done
echo "原生验收全部通过，共 ${#checks[@]} 组"
