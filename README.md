# BLS-OPS 官网

[ops.xlcig.cn](https://ops.xlcig.cn/) 的独立前端，使用 React、TypeScript 和 Vite。

## 本地运行

在官网分支根目录使用 Node.js 22.12+ 和 pnpm 9.15.9。

```sh
pnpm install --frozen-lockfile
pnpm dev
```

## 构建与发布

运行 `pnpm build` 做类型检查、打包并预渲染 10 个中英文页面。使用 `pnpm preview` 预览构建结果。发布时上传 `dist/` 的内容，保留站点根目录下的搜索引擎验证文件。

发布环境的搜索引擎验证信息和提交令牌单独配置。可在本地 `.env.local` 中填写 `GOOGLE_SITE_VERIFICATION`、`BING_SITE_VERIFICATION`、`BAIDU_SITE` 和 `BAIDU_TOKEN`。使用 IndexNow 时，将站点已有的验证文本放入 `public/` 后再次构建。不要把本地环境文件或提交令牌加入 Git。
