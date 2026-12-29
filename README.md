# LiteDB Studio

轻量专注的 **MySQL & Redis 桌面客户端**，基于 **Tauri 2（Rust + Vue 3 / TypeScript）** 构建，面向日常排障与数据查看。

## 功能

- **连接管理**：MySQL / Redis 连接的新增、编辑与分组，连接信息本地加密存储（AES-GCM）。
- **MySQL 工作台**：
  - 数据库 / 表浏览与表数据查看、编辑
  - SQL 查询编辑器（CodeMirror，语法高亮、格式化、执行历史）
  - 表结构查看、存储过程 / 函数（Routine）查看
  - 锁等待排查视图（MysqlLocksView）
- **Redis 工作台**：
  - Key 树浏览与值查看（RedisBrowserView）
  - 命令控制台（RedisConsoleView），默认 DB 可在连接中配置（0–15）
- **多标签工作区**：连接与查询以标签页组织，支持切换与关闭。
- **安全护栏**：危险操作二次确认（ConfirmDialog），后端含 SQL / 命令安全校验模块。
- **自动更新**：内置 GitHub Releases 检查更新与一键重启更新（自动识别单文件便携版 / NSIS 安装版，SHA256 校验后无黑框替换重启）。

## 技术栈

- 前端：Vue 3、TypeScript、Pinia、Tailwind CSS 4、CodeMirror 6、Vite 6
- 后端：Rust、Tauri 2、Tokio、mysql_async、redis（rustls TLS）、aes-gcm
- 包管理：pnpm（`pnpm-lock.yaml` / `pnpm-workspace.yaml`）

## 本地开发与构建

前置环境：Node.js、pnpm、Rust（MSVC 工具链，Windows）、WebView2。

```bash
# 安装依赖
pnpm install

# 开发模式启动（Tauri 会自动执行 pnpm dev 拉起前端）
pnpm exec tauri dev

# 类型检查与前端构建
pnpm run typecheck
pnpm run build

# 构建 Release 可执行文件与 NSIS 安装包
pnpm exec tauri build --bundles nsis
```

便携版主程序位于 `src-tauri/target/release/lite-db-studio.exe`，NSIS 安装包位于 `src-tauri/target/release/bundle/nsis/`。

## 目录结构

```text
src/                  前端（Vue 3）
  components/         界面组件（mysql/、redis/ 为两类工作台视图）
  stores/             Pinia 状态（连接、工作区标签、自动更新）
  api/                与 Rust 后端的桥接调用
src-tauri/            Rust 后端（Tauri 2）
  src/mysql_ops.rs    MySQL 操作
  src/redis_ops.rs    Redis 操作
  src/pool.rs         连接池
  src/crypto.rs       连接信息加密
  src/storage.rs      本地存储
  src/safety.rs       安全校验
  src/updater.rs      GitHub Releases 检查更新与一键重启更新
.github/workflows/    GitHub Actions 云端双产物自动发版流水线
```

## 云端自动发版

推送 `v*` 版本 Tag（与 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 版本号保持一致）后，GitHub Actions（`.github/workflows/release.yml`）会自动构建并上传以下资产至 GitHub Release：

- `lite-db-studio-vX.Y.Z-windows-x64-portable.exe`（Windows 单文件便携版）
- `lite-db-studio-vX.Y.Z-windows-x64-setup.exe`（Windows NSIS 安装包）
- `SHA256SUMS.txt`（完整性校验摘要）
