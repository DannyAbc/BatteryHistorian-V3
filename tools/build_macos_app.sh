#!/usr/bin/env bash
# Copyright 2026 CXL
# SPDX-License-Identifier: Apache-2.0
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BH_DIR="$ROOT/bhistorian"
MACOS_DIR="$ROOT/macos"
DIST_DIR="$ROOT/dist/macos"
APP_NAME="BH-V3"
BUNDLE_ID="io.github.dannyabc.bhv3"
ARCHIVE_LABEL="${BHV3_ARCHIVE_LABEL:-}"

HOST_ARCH="$(uname -m)"
case "$HOST_ARCH" in
  arm64|x86_64) DEFAULT_ARCH="$HOST_ARCH" ;;
  *) echo "Unsupported host architecture: $HOST_ARCH" >&2; exit 1 ;;
esac

ARCH="$DEFAULT_ARCH"
UNIVERSAL=0
SKIP_RUST_BUILD=0
OPEN_APP=0
MAKE_ZIP=1
MAKE_DMG=0
IDENTITY=""
NOTARIZE_PROFILE=""
NOTARY_KEY=""
NOTARY_KEY_ID=""
NOTARY_ISSUER=""

usage() {
  cat <<'EOF'
Usage: bash tools/build_macos_app.sh [options]

Options:
  --arch <arm64|x86_64>      Build a single architecture (default: host architecture)
  --universal                Build a universal2 (arm64 + x86_64) .app and CLI binaries
  --skip-rust-build          Reuse already built Rust release binaries
  --identity <identity>      codesign identity, e.g. "Developer ID Application: Name (TeamID)"
  --notarize-profile <name>  Keychain profile for `xcrun notarytool` (requires --identity)
  --notary-key <file.p8>     App Store Connect API key file (requires key id, issuer, identity)
  --notary-key-id <id>       App Store Connect API Key ID
  --notary-issuer <uuid>     App Store Connect API Issuer ID
  --no-zip                   Do not create a distributable zip archive
  --dmg                      Create a DMG with Applications shortcut and license/readme docs
  --open                     Open BH-V3.app after building
  -h, --help                 Show this help

Uses only Xcode Command Line Tools (swiftc, lipo, codesign, iconutil, notarytool, stapler).
Full Xcode is not required on a local Mac. Output under dist/macos/.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch) ARCH="${2:-}"; shift 2 ;;
    --universal) UNIVERSAL=1; shift ;;
    --skip-rust-build) SKIP_RUST_BUILD=1; shift ;;
    --identity) IDENTITY="${2:-}"; shift 2 ;;
    --notarize-profile) NOTARIZE_PROFILE="${2:-}"; shift 2 ;;
    --notary-key) NOTARY_KEY="${2:-}"; shift 2 ;;
    --notary-key-id) NOTARY_KEY_ID="${2:-}"; shift 2 ;;
    --notary-issuer) NOTARY_ISSUER="${2:-}"; shift 2 ;;
    --no-zip) MAKE_ZIP=0; shift ;;
    --dmg) MAKE_DMG=1; shift ;;
    --open) OPEN_APP=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

for tool in cargo rustc swiftc lipo codesign iconutil xcrun ditto plutil python3 shasum; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Missing required tool: $tool" >&2
    if [[ "$tool" == "swiftc" ]]; then
      echo "Install Xcode Command Line Tools with: xcode-select --install (full Xcode is not needed)" >&2
    fi
    exit 1
  fi
done

if ! xcode-select -p >/dev/null 2>&1; then
  echo "Xcode Command Line Tools path is not configured." >&2
  exit 1
fi

if [[ "$ARCH" != "arm64" && "$ARCH" != "x86_64" ]]; then
  echo "--arch must be arm64 or x86_64" >&2
  exit 2
fi

HAS_API_KEY=0
if [[ -n "$NOTARY_KEY" || -n "$NOTARY_KEY_ID" || -n "$NOTARY_ISSUER" ]]; then
  HAS_API_KEY=1
fi
if [[ "$HAS_API_KEY" -eq 1 && ( -z "$NOTARY_KEY" || -z "$NOTARY_KEY_ID" || -z "$NOTARY_ISSUER" ) ]]; then
  echo "API-key notarization requires --notary-key, --notary-key-id and --notary-issuer together" >&2
  exit 2
fi
if [[ -n "$NOTARIZE_PROFILE" && "$HAS_API_KEY" -eq 1 ]]; then
  echo "Choose either --notarize-profile or API-key notarization, not both" >&2
  exit 2
fi
if [[ ( -n "$NOTARIZE_PROFILE" || "$HAS_API_KEY" -eq 1 ) && -z "$IDENTITY" ]]; then
  echo "Notarization requires --identity with a Developer ID Application certificate" >&2
  exit 2
fi
if [[ -n "$NOTARY_KEY" && ! -f "$NOTARY_KEY" ]]; then
  echo "Notary key file does not exist: $NOTARY_KEY" >&2
  exit 2
fi

VERSION="$(grep -m1 '^version = ' "$BH_DIR/Cargo.toml" | cut -d'"' -f2)"
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Cannot read numeric semantic version from $BH_DIR/Cargo.toml: '$VERSION'" >&2
  exit 1
fi
ARCHIVE_LABEL="${ARCHIVE_LABEL:-$VERSION}"

NOTARIZATION_REQUESTED=0
SIGNING_MODE="adhoc"
if [[ -n "$IDENTITY" ]]; then SIGNING_MODE="developer-id"; fi
if [[ -n "$NOTARIZE_PROFILE" || "$HAS_API_KEY" -eq 1 ]]; then NOTARIZATION_REQUESTED=1; fi

SDK_PATH="$(xcrun --sdk macosx --show-sdk-path)"
mkdir -p "$DIST_DIR"

triple_for_arch() {
  case "$1" in
    arm64) echo "aarch64-apple-darwin" ;;
    x86_64) echo "x86_64-apple-darwin" ;;
  esac
}

is_host_arch() { [[ "$1" == "$(uname -m)" ]]; }

rust_release_dir() {
  local arch="$1"
  if is_host_arch "$arch"; then
    echo "$BH_DIR/target/release"
  else
    echo "$BH_DIR/target/$(triple_for_arch "$arch")/release"
  fi
}

ensure_rust_target_installed() {
  local arch="$1"
  is_host_arch "$arch" && return 0
  local triple libdir
  triple="$(triple_for_arch "$arch")"
  libdir="$(rustc --print target-libdir --target "$triple")"
  if ! compgen -G "$libdir/libstd-*.rlib" >/dev/null; then
    echo "Rust standard library for $triple is not installed." >&2
    echo "Install it first with: rustup target add $triple" >&2
    exit 1
  fi
}

build_rust_arch() {
  local arch="$1"
  ensure_rust_target_installed "$arch"
  [[ "$SKIP_RUST_BUILD" -eq 1 ]] && return 0
  if is_host_arch "$arch"; then
    (cd "$BH_DIR" && cargo build --release --bin bhistorian --bin bh-vendor-convert)
  else
    local triple
    triple="$(triple_for_arch "$arch")"
    (cd "$BH_DIR" && cargo build --release --target "$triple" --bin bhistorian --bin bh-vendor-convert)
  fi
}

copy_rust_pair() {
  local arch="$1"
  local dest_dir="$2"
  local src_dir
  src_dir="$(rust_release_dir "$arch")"
  for bin in bhistorian bh-vendor-convert; do
    if [[ ! -f "$src_dir/$bin" ]]; then
      echo "Missing Rust binary: $src_dir/$bin (omit --skip-rust-build to compile)" >&2
      exit 1
    fi
  done
  mkdir -p "$dest_dir"
  cp "$src_dir/bhistorian" "$dest_dir/bhistorian"
  cp "$src_dir/bh-vendor-convert" "$dest_dir/bh-vendor-convert"
  chmod 755 "$dest_dir/bhistorian" "$dest_dir/bh-vendor-convert"
}

SOURCES=("$MACOS_DIR"/Sources/*.swift)
compile_swift_arch() {
  local arch="$1"
  local output="$2"
  xcrun swiftc \
    -swift-version 5 \
    -O \
    -module-name BHV3 \
    -target "${arch}-apple-macos12.0" \
    -sdk "$SDK_PATH" \
    "${SOURCES[@]}" \
    -framework AppKit \
    -framework WebKit \
    -framework CryptoKit \
    -o "$output"
}

run_notary_submit() {
  local artifact="$1"
  if [[ -n "$NOTARIZE_PROFILE" ]]; then
    xcrun notarytool submit "$artifact" --keychain-profile "$NOTARIZE_PROFILE" --wait
  else
    xcrun notarytool submit "$artifact" --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" --wait
  fi
}

echo "==> Building Rust release binaries (version $VERSION)"
if [[ "$UNIVERSAL" -eq 1 ]]; then
  build_rust_arch arm64
  build_rust_arch x86_64
else
  build_rust_arch "$ARCH"
fi

TMP_BUILD="$(mktemp -d "${TMPDIR:-/tmp}/bhv3-build.XXXXXX")"
trap 'rm -rf "$TMP_BUILD"' EXIT

APP_PATH="$DIST_DIR/${APP_NAME}.app"
rm -rf "$APP_PATH"
mkdir -p "$APP_PATH/Contents/MacOS" "$APP_PATH/Contents/Resources"

echo "==> Building BH-V3 native AppKit shell"
if [[ "$UNIVERSAL" -eq 1 ]]; then
  copy_rust_pair arm64 "$TMP_BUILD/rust-arm64"
  copy_rust_pair x86_64 "$TMP_BUILD/rust-x86_64"
  lipo -create "$TMP_BUILD/rust-arm64/bhistorian" "$TMP_BUILD/rust-x86_64/bhistorian" -output "$APP_PATH/Contents/MacOS/bhistorian"
  lipo -create "$TMP_BUILD/rust-arm64/bh-vendor-convert" "$TMP_BUILD/rust-x86_64/bh-vendor-convert" -output "$APP_PATH/Contents/MacOS/bh-vendor-convert"
  compile_swift_arch arm64 "$TMP_BUILD/swift-arm64"
  compile_swift_arch x86_64 "$TMP_BUILD/swift-x86_64"
  lipo -create "$TMP_BUILD/swift-arm64" "$TMP_BUILD/swift-x86_64" -output "$APP_PATH/Contents/MacOS/$APP_NAME"
  ARCH_LABEL="universal"
else
  copy_rust_pair "$ARCH" "$APP_PATH/Contents/MacOS"
  compile_swift_arch "$ARCH" "$APP_PATH/Contents/MacOS/$APP_NAME"
  ARCH_LABEL="$ARCH"
fi
chmod 755 "$APP_PATH/Contents/MacOS/$APP_NAME" "$APP_PATH/Contents/MacOS/bhistorian" "$APP_PATH/Contents/MacOS/bh-vendor-convert"

echo "==> Rendering app icon, license bundle and metadata"
xcrun swiftc -O "$MACOS_DIR/Tools/RenderIcon.swift" -o "$TMP_BUILD/render-icon"
"$TMP_BUILD/render-icon" "$APP_PATH/Contents/Resources/AppIcon.icns" >/dev/null
cp "$MACOS_DIR/Resources/Info.plist" "$APP_PATH/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$VERSION" "$APP_PATH/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$VERSION" "$APP_PATH/Contents/Info.plist"
cp "$ROOT/LICENSE" "$APP_PATH/Contents/Resources/LICENSE"
cp "$ROOT/NOTICE" "$APP_PATH/Contents/Resources/NOTICE"

LICENSE_TARGETS=(--target "$(triple_for_arch arm64)")
if [[ "$UNIVERSAL" -eq 1 ]]; then
  LICENSE_TARGETS=(--target aarch64-apple-darwin --target x86_64-apple-darwin)
elif [[ "$ARCH" == "x86_64" ]]; then
  LICENSE_TARGETS=(--target x86_64-apple-darwin)
fi
python3 "$ROOT/tools/collect_third_party_licenses.py" "${LICENSE_TARGETS[@]}" --output "$APP_PATH/Contents/Resources/THIRD-PARTY-LICENSES.txt"

GIT_COMMIT="${BHV3_GIT_COMMIT:-$(git -C "$ROOT" rev-parse --short=12 HEAD 2>/dev/null || echo unknown)}"
RELEASE_TAG="${BHV3_RELEASE_TAG:-}"
BUILD_TIME="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
RUST_VERSION="$(rustc --version)"
cat > "$APP_PATH/Contents/Resources/BUILD-INFO.json" <<EOF
{
  "app": "BH-V3",
  "version": "$VERSION",
  "release_tag": "$RELEASE_TAG",
  "git_commit": "$GIT_COMMIT",
  "build_time_utc": "$BUILD_TIME",
  "architecture": "$ARCH_LABEL",
  "signing_mode": "$SIGNING_MODE",
  "notarization_requested": $([ "$NOTARIZATION_REQUESTED" -eq 1 ] && echo true || echo false),
  "rust_version": "$RUST_VERSION"
}
EOF
cp "$APP_PATH/Contents/Resources/BUILD-INFO.json" "$DIST_DIR/BUILD-INFO.json"
plutil -lint "$APP_PATH/Contents/Info.plist"

echo "==> Code signing ($SIGNING_MODE; inner helpers first, then app bundle)"
if command -v xattr >/dev/null 2>&1; then
  xattr -cr "$APP_PATH"
fi

if [[ -z "$IDENTITY" ]]; then
  SIGN_FLAGS=(--force --sign - --timestamp=none)
else
  SIGN_FLAGS=(--force --sign "$IDENTITY" --options runtime --timestamp)
fi

codesign "${SIGN_FLAGS[@]}" --identifier "${BUNDLE_ID}.bhistorian" "$APP_PATH/Contents/MacOS/bhistorian"
codesign "${SIGN_FLAGS[@]}" --identifier "${BUNDLE_ID}.vendor-convert" "$APP_PATH/Contents/MacOS/bh-vendor-convert"
codesign "${SIGN_FLAGS[@]}" "$APP_PATH"
codesign --verify --deep --strict --verbose=2 "$APP_PATH"

if [[ "$NOTARIZATION_REQUESTED" -eq 1 ]]; then
  echo "==> Submitting app for Apple notarization and stapling"
  NOTARY_ZIP="$TMP_BUILD/notary-app.zip"
  ditto -c -k --sequesterRsrc --keepParent "$APP_PATH" "$NOTARY_ZIP"
  run_notary_submit "$NOTARY_ZIP"
  xcrun stapler staple "$APP_PATH"
  xcrun stapler validate "$APP_PATH"
fi

echo "==> Exporting full CLI binaries to dist/macos/cli"
CLI_DIR="$DIST_DIR/cli"
rm -rf "$CLI_DIR"
mkdir -p "$CLI_DIR"
cp "$APP_PATH/Contents/MacOS/bhistorian" "$CLI_DIR/bhistorian"
cp "$APP_PATH/Contents/MacOS/bh-vendor-convert" "$CLI_DIR/bh-vendor-convert"
chmod 755 "$CLI_DIR/bhistorian" "$CLI_DIR/bh-vendor-convert"
"$CLI_DIR/bhistorian" --help >/dev/null
"$CLI_DIR/bh-vendor-convert" --help >/dev/null
"$CLI_DIR/bhistorian" --version

ZIP_PATH=""
DMG_PATH=""

if [[ "$MAKE_ZIP" -eq 1 ]]; then
  ZIP_PATH="$DIST_DIR/BH-V3-${ARCHIVE_LABEL}-macos-${ARCH_LABEL}.zip"
  rm -f "$ZIP_PATH" "$ZIP_PATH.sha256"
  (cd "$DIST_DIR" && ditto -c -k --sequesterRsrc --keepParent "$APP_NAME.app" "$(basename "$ZIP_PATH")")
  (cd "$DIST_DIR" && shasum -a 256 "$(basename "$ZIP_PATH")" > "$(basename "$ZIP_PATH").sha256")
fi

if [[ "$MAKE_DMG" -eq 1 ]]; then
  echo "==> Creating DMG with Applications link and first-run guide"
  DMG_STAGE="$TMP_BUILD/dmg-stage"
  mkdir -p "$DMG_STAGE"
  ditto "$APP_PATH" "$DMG_STAGE/$APP_NAME.app"
  codesign --verify --deep --strict "$DMG_STAGE/$APP_NAME.app"
  ln -s /Applications "$DMG_STAGE/Applications"
  cp "$ROOT/LICENSE" "$DMG_STAGE/LICENSE"
  cp "$ROOT/NOTICE" "$DMG_STAGE/NOTICE"
  cp "$APP_PATH/Contents/Resources/THIRD-PARTY-LICENSES.txt" "$DMG_STAGE/THIRD-PARTY-LICENSES.txt"

  GUIDE_FILE="$DMG_STAGE/README-macOS.txt"
  if [[ "$ARCH_LABEL" == "universal" ]]; then
    GUIDE_ARCH="Universal 2 (arm64 and x86_64)"
  else
    GUIDE_ARCH="$ARCH_LABEL"
  fi
  cat > "$GUIDE_FILE" <<EOF
BH-V3 for macOS - README
========================
Version: $VERSION
Architecture: $GUIDE_ARCH
Minimum macOS: 12.0

ENGLISH
-------
Overview
BH-V3 is a native macOS desktop build for analyzing Android bugreport files. All parsing and report generation run locally on your Mac; no logs are uploaded to any server. No Rust, Python, Node, or Xcode installation is required to run the app.

Installation
- From DMG: drag BH-V3.app onto the Applications shortcut in this disk image.
- From ZIP: extract the archive and move BH-V3.app into your Applications folder.

First launch and Gatekeeper
EOF

  if [[ "$NOTARIZATION_REQUESTED" -eq 1 ]]; then
    cat >> "$GUIDE_FILE" <<'EOF'
This application is signed with an Apple Developer ID certificate and notarized by Apple (stapled). After moving it to Applications, open it normally by double-clicking.
EOF
  else
    cat >> "$GUIDE_FILE" <<'EOF'
This preview build uses an ad-hoc code signature and has not been notarized by Apple. macOS Gatekeeper blocks first launch for applications downloaded from the internet. After placing BH-V3.app in /Applications, use either method below:

1. Terminal command (recommended for this app because it embeds command-line helper binaries):
   xattr -dr com.apple.quarantine /Applications/BH-V3.app
   This removes the quarantine attribute recursively from the main app and its embedded executables. Open BH-V3 normally afterward.

2. System Settings:
   Try opening the app once, then go to System Settings > Privacy & Security and click "Open Anyway" in the Security section.
EOF
  fi

  cat >> "$GUIDE_FILE" <<'EOF'

Desktop scope and CLI
- The desktop interface focuses on main bugreport files (.zip or .txt), including Power Insights, the Battery Historian-style Timeline, history linked to the open report, duplicate-analysis prompts, and HTML export. The report includes its own Chinese/English switch.
- The "Include vendor power data" and "Attach Kernel Trace" options are marked "Coming soon" (disabled). New GUI jobs run with vendor detection disabled and without kernel traces. Previously generated reports containing a Vendor tab remain viewable.
- The full CLI is preserved unchanged with all 29 subcommands at BH-V3.app/Contents/MacOS/bhistorian. CLI report still detects supported vendor power logs by default and supports Power Monitor, kernel trace, and multi-snapshot overlays:
  "/Applications/BH-V3.app/Contents/MacOS/bhistorian" --help
  "/Applications/BH-V3.app/Contents/MacOS/bhistorian" report --input ~/Downloads/bugreport.zip --out ~/Desktop/bh-out --open

Data locations and lifecycle
- Reports: ~/Library/Application Support/BH-V3/reports
- Service log: ~/Library/Logs/BH-V3/serve.log
- Closing the main window leaves the local service in the Dock; click the Dock icon to reopen the window. Pressing Cmd+Q quits the app and stops its embedded server process.
- Privacy: bugreports and generated HTML reports may contain device models, package names, and wakelock names. Review them before sharing externally.

中文
----
概述
BH-V3 是用于分析 Android bugreport 文件的 macOS 原生桌面应用。所有解析与报告生成均在你的电脑上离线完成，不会上传日志。运行本应用无需安装 Rust、Python、Node 或 Xcode。

安装
- DMG 安装：将 BH-V3.app 拖到本镜像中的 Applications 快捷方式。
- ZIP 安装：解压压缩包后，将 BH-V3.app 移入「应用程序」文件夹。

首次运行与 Gatekeeper
EOF

  if [[ "$NOTARIZATION_REQUESTED" -eq 1 ]]; then
    cat >> "$GUIDE_FILE" <<'EOF'
本应用已通过 Apple Developer ID 证书签名并完成 Apple 公证（已写入 staple 票据）。放入「应用程序」文件夹后正常双击即可打开。
EOF
  else
    cat >> "$GUIDE_FILE" <<'EOF'
本预览版采用 ad-hoc 代码签名，未经 Apple 公证。对于从互联网下载的应用，macOS Gatekeeper 默认会在首次启动时拦截。将 BH-V3.app 放入 /Applications 后，可选择以下任一方式：

1. 终端命令（针对本包含子程序的构成推荐）：
   xattr -dr com.apple.quarantine /Applications/BH-V3.app
   该命令会递归清除主程序和内嵌可执行文件的隔离属性，避免主程序放行后子程序再次被拦截。执行后即可正常打开 BH-V3。

2. 系统设置：
   先尝试打开一次应用，然后进入「系统设置 → 隐私与安全性」，在「安全性」区域点击「仍要打开」。
EOF
  fi

  cat >> "$GUIDE_FILE" <<'EOF'

桌面功能范围与 CLI
- 桌面界面聚焦于主 bugreport 文件（.zip 或 .txt），包含耗电洞察、Battery Historian 风格 Timeline、与当前报告关联的历史记录、重复分析提示和 HTML 导出；报告内部保留中英文切换按钮。
- 「附带厂商电源数据」和「附加 Kernel Trace」选项在本版本标记为「后续支持」（禁用态）。新 GUI 任务不会自动附加厂商数据或内核跟踪；此前已生成且带 Vendor 页签的报告仍可正常查看。
- 完整 CLI 原样保留，共 29 个子命令，位于 BH-V3.app/Contents/MacOS/bhistorian。CLI 的 report 命令默认仍会探测支持的厂商电源数据，并支持功耗仪、内核 Trace 和多快照差分参数：
  "/Applications/BH-V3.app/Contents/MacOS/bhistorian" --help
  "/Applications/BH-V3.app/Contents/MacOS/bhistorian" report --input ~/Downloads/bugreport.zip --out ~/Desktop/bh-out --open

数据位置与生命周期
- 报告目录：~/Library/Application Support/BH-V3/reports
- 服务日志：~/Library/Logs/BH-V3/serve.log
- 关闭主窗口后本地服务保留在 Dock 中，点击 Dock 图标可重新打开窗口；按 Cmd+Q 退出应用会同时停止内置服务进程。
- 隐私提醒：bugreport 和生成的 HTML 报告可能包含设备型号、包名、唤醒锁名称等信息，对外分享前请自行确认是否需要脱敏。
EOF
  DMG_PATH="$DIST_DIR/BH-V3-${ARCHIVE_LABEL}-macos-${ARCH_LABEL}.dmg"
  rm -f "$DMG_PATH"
  hdiutil create -volname "$APP_NAME $VERSION" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_PATH"
  if [[ -n "$IDENTITY" ]]; then
    codesign --force --sign "$IDENTITY" --timestamp "$DMG_PATH"
  fi
  if [[ "$NOTARIZATION_REQUESTED" -eq 1 ]]; then
    echo "==> Submitting DMG for Apple notarization and stapling"
    run_notary_submit "$DMG_PATH"
    xcrun stapler staple "$DMG_PATH"
    xcrun stapler validate "$DMG_PATH"
  fi
fi

SUM_FILES=()
[[ -n "$DMG_PATH" ]] && SUM_FILES+=("$(basename "$DMG_PATH")")
[[ -n "$ZIP_PATH" ]] && SUM_FILES+=("$(basename "$ZIP_PATH")")
SUM_PATH="$DIST_DIR/SHA256SUMS.txt"
rm -f "$SUM_PATH"
if [[ "${#SUM_FILES[@]}" -gt 0 ]]; then
  (cd "$DIST_DIR" && shasum -a 256 "${SUM_FILES[@]}" > "$(basename "$SUM_PATH")")
fi

if [[ "$OPEN_APP" -eq 1 ]]; then
  open "$APP_PATH"
fi

echo ""
echo "Build complete:"
echo "  App:      $APP_PATH"
echo "  CLI:      $CLI_DIR/bhistorian"
[[ -n "$ZIP_PATH" ]] && echo "  ZIP:      $ZIP_PATH"
[[ -n "$DMG_PATH" ]] && echo "  DMG:      $DMG_PATH"
echo "  SHA256:   $SUM_PATH"
