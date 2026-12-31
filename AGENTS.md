# 项目开发规则（AI 与贡献者必须遵守）

## 1. Git 分支规则：只允许 main 和 develop，禁止额外分支

- 仓库**只允许两个共享长期分支**：`develop`（日常开发集成）和 `main`（稳定发版）。
- **日常开发直接在 `develop` 上进行**；准备发版时由 `develop` 合入 `main`，在 `main` 的干净提交上打 tag。
- **未经用户明确要求，禁止创建任何额外分支**，包括但不限于 `feat/*`、`fix/*`、临时实验分支，以及平台分支 `win_dev`、`macos_dev`、`linux_dev`、`windows/*`、`macos/*`（后两者指分支命名空间，不是目录）。
- 平台差异通过**平行目录隔离、平台条件编译、各平台构建脚本和 GitHub Actions 构建矩阵**解决，不能靠分支隔离或复制核心代码解决。

## 1.1 GitHub 发布与安全规则

- 正式 Release 只能由合并进 `main` 的提交所对应的 tag 生成。通过 `.github/workflows/release-macos.yml` 在 GitHub Actions 干净环境中构建：可手动 `workflow_dispatch`，也可推送 `v*-preview` tag 触发预览发布，两者都执行相同的 `main` 祖先校验；当托管 Mac runner 容量不可用时，允许在本地从该 tag 对应 commit 的 `git archive` 干净导出目录中构建，并通过 `tools/github_release.py` 走 REST API 上传，构建后必须核对 `BUILD-INFO.json` 的 commit 与线上资产 SHA256。
- Actions 中使用 GitHub 自动注入的 `GITHUB_TOKEN` 上传；本地上传时 Token 只能由用户通过 macOS Keychain（`security add-generic-password ... -w` 隐藏输入）保存并由脚本内部读取。**严禁要求用户把个人 Access Token 粘贴到聊天里**，也不得把 Token、证书或 `.p8` 私钥写入仓库、shell 参数或日志。
- 用户真实 bugreport 及其生成的 HTML 报告可能包含设备、包名等隐私信息，**严禁提交进 Git 或作为 Release 资产上传**；CI 冒烟只能使用合成测试数据。

## 2. 平台目录规则：平行目录隔离

- 共享 Rust 核心、CLI、本机网页服务、报告引擎和契约全部放在 `bhistorian/` 下，只维护一份。
- 各平台原生桌面外壳及其专属源码、资源和配置放在平行平台目录：
  - macOS：`macos/`（AppKit + WKWebView 原生外壳）
  - Windows：`windows/`（新增原生壳时使用；现有网页/脚本入口继续保持兼容）
  - Linux：`linux/`（如后续增加原生壳或桌面启动器）
- `tools/` 存放现有构建与便捷脚本；新增平台专属打包脚本放在对应平台目录或 `tools/build_<platform>_*` 中，文件名明确平台，不混写平台逻辑到同一交互脚本里。
- 共享代码中的少量平台差异使用 `#[cfg(target_os = "...")]` 或薄适配层处理，禁止按操作系统复制 engine、pipeline 或报告生成代码。

## 3. 桌面形态与平台边界

- macOS 桌面版 `BH-V3.app` 使用 AppKit 原生外壳（首页、进度、侧栏、菜单、导出等）承载 `bhistorian serve` 子进程，报告主体在 WKWebView 中渲染。
- Windows 继续使用现有浏览器网页版与 `.bat`/`.ps1` 脚本入口；另提供可选桌面启动器 `windows/launcher/`（`bh-desktop.exe`，启动 `bhistorian serve` 并用 Edge 应用窗口打开共享的 `/app` 工作台），不替换现有入口，共享的分析结果和报告能力保持一致。
- Linux 优先复用 `bhistorian serve` 浏览器工作流（无桌面环境支持 `--no-open`）。

## 4. CLI 接口与报告冻结约束（不可破坏）

- `bhistorian` 是完整的独立 CLI 二进制。**禁止用 shell 脚本或 GUI 启动器替换/包装 `bhistorian` 主程序**，从而改变其命令行行为。
- 必须保留全部 CLI 子命令、参数、默认行为、退出码以及 stdout/stderr 的脚本可读契约。GUI 只能作为调用现有接口的额外界面，不能削减 CLI 能力。
- GUI 内部调用 `bhistorian serve` 时须使用 `--no-open` 和绝对路径 `--out-dir`，避免弹出外部浏览器或把数据写到不可控的当前工作目录。
- `serve` 的 `job_id` 必须同时兼容旧两段数字格式 `job-<digits>-<digits>` 与带日志主体的新格式 `job-<digits>-<digits>-<slug>`（`slug` 仅含 ASCII 字母数字/下划线且长度 ≤ 20）。修改 `is_valid_job_id`、路由或目录清理逻辑时不得破坏旧目录，也不得放宽路径安全校验。
- 报告冻结规则以 `bhistorian/crates/bh-output/src/report_v2.rs` 顶部注释为准：v1 默认 HTML 受整页字节/SHA 冻结保护；Timeline 内部块保持同源逐字节继承，v2 外壳使用既有锚点与类名前缀规则。桌面外壳优先在外部原生层做 UI，不为桌面样式破坏冻结约束。

## 5. 构建环境与工具约束

- Rust 要求 >= 1.90（见 `bhistorian/Cargo.toml` 的 `rust-version`）。
- macOS 原生外壳使用 Xcode Command Line Tools 中的 `swiftc`（AppKit + WebKit）直接构建，**不要求完整 Xcode**。未经用户明确同意，不要下载或安装完整 Xcode、大型 SDK 或系统全局软件。
- macOS 本地构建命令：

  ```bash
  bash tools/build_macos_app.sh
  ```

  默认输出 `dist/macos/BH-V3.app` 及独立 CLI 产物 `dist/macos/cli/`；加 `--universal` 构建 arm64 + x86_64 通用包（需提前安装对应 Rust target）。

## 6. 测试现状说明

- 仓库当前未签入 `bhistorian/testdata/`，因此干净克隆上直接运行全量 `cargo test` 会因部分 `include_str!` / 文件读取测试缺少 fixture 而失败（例如 `bh-checkin/src/projection.rs`）。这不是桌面外壳引入的回归。
- 验证桌面改动时至少执行：
  1. `cargo build --release --bin bhistorian --bin bh-vendor-convert`（在 `bhistorian/` 下）；
  2. 构建后的 CLI `--help` / 子命令冒烟；
  3. macOS `.app` 构建、签名验证（`codesign --verify --deep --strict`）、真实 HTTP 任务流程与退出后无残留子进程检查。
