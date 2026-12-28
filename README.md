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

# 构建 Release 可执行文件（--no-bundle 只出 exe、不打安装包）
pnpm exec tauri build --no-bundle
```

产物位于 `src-tauri/target/release/lite-db-studio.exe`。

## 目录结构

```text
src/                  前端（Vue 3）
  components/         界面组件（mysql/、redis/ 为两类工作台视图）
  stores/             Pinia 状态（连接、工作区标签）
  api/                与 Rust 后端的桥接调用
src-tauri/            Rust 后端（Tauri 2）
  src/mysql_ops.rs    MySQL 操作
  src/redis_ops.rs    Redis 操作
  src/pool.rs         连接池
  src/crypto.rs       连接信息加密
  src/storage.rs      本地存储
  src/safety.rs       安全校验
```

## 迁移说明（2026-12-28）

本仓库由自建 Gitea 迁移至 GitHub，仅迁移了文本文件快照，**二进制图标（`src-tauri/icons/` 下的 png/ico）尚未补齐**，补齐前 Tauri 打包会因缺图标失败。原 git 历史保留在 Gitea 备份中。
