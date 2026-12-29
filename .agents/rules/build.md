# 构建与发版规则

- 本项目已托管于 GitHub（`qianxiaer/lite-db-studio`），Windows 正式双产物（单文件便携版 + NSIS 安装包 + `SHA256SUMS.txt`）默认通过 `.github/workflows/release.yml` 在 **GitHub Actions 云端自动构建并发布 GitHub Release**。
- 日常改动推送前，在本机仅执行低开销静态与单元测试校验：
  1. `pnpm run typecheck`
  2. `cargo check --manifest-path src-tauri/Cargo.toml`
  3. `cargo test --manifest-path src-tauri/Cargo.toml`
- 正式发版流程：
  1. 同步更新 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 中的版本号；
  2. 提交代码并推送 `main` 分支；
  3. 创建并推送版本 Tag（如 `git tag -a v0.2.0 -m "Release v0.2.0" && git push origin v0.2.0`）触发云端自动打包发版。
