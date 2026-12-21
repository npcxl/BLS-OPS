/** 静态图片放在 public/assets 下；base 为根路径（`/`），子目录页面也能取到。 */
export const asset = (file: string) => `${import.meta.env.BASE_URL}assets/${file}`;

/** 视频素材修订号：避免浏览器沿用旧版 MP4/WebM 缓存。 */
const VIDEO_REV = "20261127-2";

/** 演示视频与封面放在 public/videos 下。 */
export const videoAsset = (file: string) =>
  `${import.meta.env.BASE_URL}videos/${file}?v=${VIDEO_REV}`;
