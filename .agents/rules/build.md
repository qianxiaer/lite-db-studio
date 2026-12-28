# 构建与打包规则

- 本项目为非 Git 管理的 Tauri 桌面客户端，用户直接运行 `src-tauri\target\release\lite-db-studio.exe`。
- 每次完成前端（`src/`）或 Rust 后端（`src-tauri/`）改动并通过校验（`pnpm run typecheck` / `pnpm run build` 等）后，**必须自动执行 Release 打包**以更新桌面端可执行文件：
  1. 先精准检查并结束占用当前项目 `c:\Users\Administrator\Documents\antigravity\lite-db-studio\20261217_090500\src-tauri\target\release\lite-db-studio.exe` 的运行中进程（避免 Windows `os error 5` 文件覆盖锁死）；
  2. 在项目根目录执行 `pnpm exec tauri build --no-bundle`（日志重定向至独立文件避免终端刷屏）；
  3. 确认产物 `src-tauri\target\release\lite-db-studio.exe` 已更新，并在最终回复中给出产物绝对路径、`file://` URL 与更新时间。
