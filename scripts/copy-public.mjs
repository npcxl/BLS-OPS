import { cp, mkdir } from "node:fs/promises";

// Keep archived demo footage in the source tree, out of the deployment bundle.
const features = ["ssh", "monitor", "terminal", "sftp", "database"];
const media = [
  "assets/logo.png",
  "videos/ops-scroll.mp4",
  "assets/ops-s6.webp",
  ...["ops-60", "ops-150"].flatMap((name) => ["assets/" + name + ".webp", "videos/" + name + ".mp4"]),
  ...features.flatMap((key) => [
    "assets/feature-" + key + ".webp",
    "videos/feature-" + key + ".mp4",
    "videos/feature-" + key + ".webm",
  ]),
];
await mkdir("dist", { recursive: true });
await cp("public", "dist", {
  recursive: true,
  filter: (source) => !/[/\\](assets|videos)$/.test(source),
});
await Promise.all(media.map((file) => cp("public/" + file, "dist/" + file)));
