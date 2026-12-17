# Web 版（HTML）镜像 —— 用于 Docker 部署。
#
# 桌面客户端请使用 Release 里的 ssh-link-native-*（原生，不使用 webview）。
#
# 说明：本镜像目前只构建并托管 React 前端（静态资源）。
# 真正可用的 Web 版还需要一个 HTTP 后端来替代 Tauri 的 invoke 命令
# （SSH 连接、SFTP、系统指标等），该后端尚未实现。

FROM node:20-alpine AS build
WORKDIR /app

# 依赖层（利用缓存）
COPY package.json pnpm-lock.yaml ./
RUN corepack enable && pnpm install --frozen-lockfile

# 构建前端（tsc + vite → dist/）
COPY tsconfig.json vite.config.ts index.html ./
COPY src ./src
RUN pnpm build

FROM nginx:alpine
COPY --from=build /app/dist /usr/share/nginx/html
COPY docker/nginx.conf /etc/nginx/conf.d/default.conf
EXPOSE 8080
