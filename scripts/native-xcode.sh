# 在仓库根目录 source。构建和打包使用同一套选择规则，不改系统默认版本。
xcode=$(<.xcode-version)
if [[ -d "/Applications/Xcode_$xcode.app" ]]; then
  DEVELOPER_DIR="/Applications/Xcode_$xcode.app/Contents/Developer"
else
  DEVELOPER_DIR="${DEVELOPER_DIR:-$(xcode-select --print-path)}"
fi
export DEVELOPER_DIR
