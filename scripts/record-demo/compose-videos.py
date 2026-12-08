"""
Composes the 54s Warp-style BLS-OPS product demo video (1920x1080, 30fps)
and 6 standalone 7-9s silent loop videos (MP4 H.264 + WebM VP9) from the
recorded real-UI frame sequences.

Usage:
  python scripts/record-demo/compose-videos.py --frames <frames_dir> --out <videos_dir>
"""
import argparse
import json
import math
import os
import subprocess
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

W, H = 1920, 1080
FPS = 30

REPO_ROOT = Path(__file__).resolve().parents[2]
LOGO_PATH = REPO_ROOT / "website" / "public" / "assets" / "logo.png"


def load_font(size: int, bold: bool = False) -> ImageFont.FreeTypeFont:
    candidates = (
        [
            r"C:\Windows\Fonts\msyhbd.ttc",
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\segoeuib.ttf",
        ]
        if bold
        else [
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\simhei.ttf",
        ]
    )
    for p in candidates:
        if os.path.exists(p):
            return ImageFont.truetype(p, size)
    return ImageFont.load_default()


def load_mono_font(size: int) -> ImageFont.FreeTypeFont:
    for p in [r"C:\Windows\Fonts\consolab.ttf", r"C:\Windows\Fonts\consola.ttf", r"C:\Windows\Fonts\msyh.ttc"]:
        if os.path.exists(p):
            return ImageFont.truetype(p, size)
    return ImageFont.load_default()


def make_studio_backdrop() -> np.ndarray:
    """Deep Warp-like obsidian-graphite canvas with subtle dot grid & cool blue glow."""
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    # Base vertical dark gradient (#090b10 -> #0d1018)
    t = yy / H
    b = 16 + t * 8
    g = 11 + t * 5
    r = 9 + t * 4

    # Soft radial blue ambient glow top-center
    dx = (xx - W * 0.50) / (W * 0.55)
    dy = (yy - H * 0.14) / (H * 0.55)
    glow = np.exp(-(dx * dx + dy * dy) * 2.2)
    r += glow * 26
    g += glow * 46
    b += glow * 92

    # Secondary subtle glow bottom-center
    dx2 = (xx - W * 0.50) / (W * 0.45)
    dy2 = (yy - H * 0.96) / (H * 0.35)
    glow2 = np.exp(-(dx2 * dx2 + dy2 * dy2) * 2.6)
    r += glow2 * 14
    g += glow2 * 24
    b += glow2 * 52

    img = np.stack([np.clip(b, 0, 255), np.clip(g, 0, 255), np.clip(r, 0, 255)], axis=-1).astype(np.uint8)

    # Subtle 28px dot matrix
    dot_y = np.arange(14, H, 28)
    dot_x = np.arange(14, W, 28)
    yy_d, xx_d = np.meshgrid(dot_y, dot_x, indexing="ij")
    img[yy_d, xx_d] = np.clip(img[yy_d, xx_d].astype(np.int32) + np.array([26, 20, 16]), 0, 255).astype(np.uint8)
    return img


def make_rounded_mask(w: int, h: int, radius: int) -> np.ndarray:
    mask = Image.new("L", (w, h), 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle((0, 0, w - 1, h - 1), radius=radius, fill=255)
    return np.array(mask, dtype=np.float32) / 255.0


def build_bezel_overlay(win_w: int, win_h: int, x0: int, y0: int, radius: int) -> Image.Image:
    """Pre-renders drop shadow + crisp 1px glass bezel border on transparent RGBA canvas."""
    canvas = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    # Soft drop shadow
    shadow = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shadow)
    sd.rounded_rectangle((x0 - 4, y0 + 8, x0 + win_w + 4, y0 + win_h + 18), radius=radius + 4, fill=(0, 0, 0, 165))
    shadow = shadow.filter(ImageFilter.GaussianBlur(22))
    canvas = Image.alpha_composite(canvas, shadow)

    # Subtle blue top rim highlight + crisp 1px slate border
    border = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    bd = ImageDraw.Draw(border)
    bd.rounded_rectangle((x0, y0, x0 + win_w - 1, y0 + win_h - 1), radius=radius, outline=(96, 128, 185, 115), width=2)
    canvas = Image.alpha_composite(canvas, border)
    return canvas


def render_subtitle_layer(subtitle: str, badge: str) -> Image.Image:
    """Renders crisp Warp-style bottom glass subtitle pill + subtle top-right chapter tag."""
    layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    draw = ImageDraw.Draw(layer)

    # Bottom centered subtitle pill
    font_sub = load_font(30, bold=True)
    bbox = draw.textbbox((0, 0), subtitle, font=font_sub)
    tw, th = bbox[2] - bbox[0], bbox[3] - bbox[1]
    pad_x, pad_y = 32, 14
    pw, ph = tw + pad_x * 2, th + pad_y * 2
    px = (W - pw) // 2
    py = H - ph - 20

    # Pill shadow
    sh = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(sh).rounded_rectangle((px, py + 4, px + pw, py + ph + 4), radius=ph // 2, fill=(0, 0, 0, 150))
    sh = sh.filter(ImageFilter.GaussianBlur(10))
    layer = Image.alpha_composite(layer, sh)
    draw = ImageDraw.Draw(layer)

    # Pill glass background + crisp border
    draw.rounded_rectangle(
        (px, py, px + pw, py + ph),
        radius=ph // 2,
        fill=(14, 17, 25, 224),
        outline=(84, 132, 245, 135),
        width=2,
    )
    # Accent dot left of text
    dot_r = 5
    dot_x = px + 18
    dot_y = py + ph // 2
    draw.ellipse((dot_x - dot_r, dot_y - dot_r, dot_x + dot_r, dot_y + dot_r), fill=(77, 130, 255, 255))
    draw.text((px + pad_x + 4, py + pad_y - bbox[1] // 2 - 2), subtitle, font=font_sub, fill=(241, 244, 250, 255))

    # Subtle top-right chapter badge (use CJK-capable font so Chinese renders crisply)
    if badge:
        font_badge = load_font(16, bold=True)
        bb = draw.textbbox((0, 0), badge, font=font_badge)
        bw, bh = bb[2] - bb[0], bb[3] - bb[1]
        bx = W - bw - 82
        by = 14
        draw.rounded_rectangle(
            (bx - 14, by - 5, bx + bw + 14, by + bh + 9),
            radius=12,
            fill=(16, 20, 30, 215),
            outline=(77, 130, 255, 110),
            width=1,
        )
        draw.text((bx, by - bb[1] // 2), badge, font=font_badge, fill=(182, 212, 255, 245))

    return layer


def alpha_blend_bgr(bg_bgr: np.ndarray, overlay_rgba: Image.Image) -> np.ndarray:
    ov = np.array(overlay_rgba)
    alpha = ov[:, :, 3:4].astype(np.float32) / 255.0
    ov_bgr = ov[:, :, [2, 1, 0]].astype(np.float32)
    out = bg_bgr.astype(np.float32) * (1.0 - alpha) + ov_bgr * alpha
    return np.clip(out, 0, 255).astype(np.uint8)


def ease_out_cubic(t: float) -> float:
    t = max(0.0, min(1.0, t))
    return 1.0 - (1.0 - t) ** 3


def render_title_card(
    backdrop: np.ndarray,
    frame_idx: int,
    total_frames: int,
    title: str,
    subtitle: str,
    cta: str | None = None,
    url_line: str | None = None,
    preview_bgr: np.ndarray | None = None,
) -> np.ndarray:
    """Renders Intro or Outro card with smooth Warp-style kinetic reveal."""
    t = frame_idx / max(1, total_frames - 1)
    p_in = ease_out_cubic(min(1.0, t / 0.28))
    p_sub = ease_out_cubic(max(0.0, min(1.0, (t - 0.14) / 0.28)))
    p_cta = ease_out_cubic(max(0.0, min(1.0, (t - 0.26) / 0.28)))
    p_out = 1.0 - ease_out_cubic(max(0.0, (t - 0.85) / 0.15))
    master_a = p_out

    base = backdrop.copy()
    # Optional subtle blurred workbench silhouette peeking at bottom of intro
    if preview_bgr is not None and t > 0.35:
        peek_a = ease_out_cubic(min(1.0, (t - 0.35) / 0.45)) * 0.26 * master_a
        small = cv2.resize(preview_bgr, (1440, 810), interpolation=cv2.INTER_AREA)
        y_off = int(H - 210 - ease_out_cubic(min(1.0, (t - 0.35) / 0.55)) * 45)
        x_off = (W - 1440) // 2
        h_vis = max(0, H - y_off)
        if h_vis > 0:
            roi = base[y_off:H, x_off : x_off + 1440].astype(np.float32)
            src = small[:h_vis, :].astype(np.float32)
            fade_grad = np.linspace(1.0, 0.2, h_vis, dtype=np.float32)[:, None, None]
            base[y_off:H, x_off : x_off + 1440] = np.clip(
                roi * (1.0 - peek_a * fade_grad) + src * (peek_a * fade_grad), 0, 255
            ).astype(np.uint8)

    layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    draw = ImageDraw.Draw(layer)

    # Logo centered above title
    cy = 320 if cta else 345
    if LOGO_PATH.exists():
        logo = Image.open(LOGO_PATH).convert("RGBA").resize((92, 92), Image.Resampling.LANCZOS)
        # Apply alpha fade
        r_c, g_c, b_c, a_c = logo.split()
        a_c = a_c.point(lambda v: int(v * p_in * master_a))
        logo = Image.merge("RGBA", (r_c, g_c, b_c, a_c))
        ly = int(cy - 125 + (1.0 - p_in) * 20)
        # Glow behind logo
        gl = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        ImageDraw.Draw(gl).ellipse((W // 2 - 70, ly - 18, W // 2 + 70, ly + 110), fill=(77, 130, 255, int(90 * p_in * master_a)))
        gl = gl.filter(ImageFilter.GaussianBlur(28))
        layer = Image.alpha_composite(layer, gl)
        layer.paste(logo, (W // 2 - 46, ly), logo)
        draw = ImageDraw.Draw(layer)

    # Main Title
    font_title = load_font(76 if not cta else 82, bold=True)
    tb = draw.textbbox((0, 0), title, font=font_title)
    tw = tb[2] - tb[0]
    ty = int(cy + 10 + (1.0 - p_in) * 28)
    draw.text((W // 2 - tw // 2, ty), title, font=font_title, fill=(244, 247, 252, int(255 * p_in * master_a)))

    # Subtitle
    font_sub = load_font(32, bold=False)
    sb = draw.textbbox((0, 0), subtitle, font=font_sub)
    sw = sb[2] - sb[0]
    sy = int(ty + 114 + (1.0 - p_sub) * 18)
    draw.text((W // 2 - sw // 2, sy), subtitle, font=font_sub, fill=(172, 184, 206, int(245 * p_sub * master_a)))

    # Optional Outro CTA Pill + URL
    if cta:
        font_cta = load_font(30, bold=True)
        cb = draw.textbbox((0, 0), cta, font=font_cta)
        cw, ch = cb[2] - cb[0], cb[3] - cb[1]
        pw, ph = cw + 72, ch + 34
        px = W // 2 - pw // 2
        py = int(sy + 86 + (1.0 - p_cta) * 18)
        a_cta = int(255 * p_cta * master_a)
        draw.rounded_rectangle((px, py, px + pw, py + ph), radius=14, fill=(242, 245, 250, a_cta))
        draw.text((px + 36, py + 15 - cb[1] // 2), cta, font=font_cta, fill=(14, 17, 26, a_cta))

        if url_line:
            font_url = load_mono_font(24)
            ub = draw.textbbox((0, 0), url_line, font=font_url)
            uw = ub[2] - ub[0]
            draw.text((W // 2 - uw // 2, py + ph + 28), url_line, font=font_url, fill=(125, 168, 255, int(235 * p_cta * master_a)))

    return alpha_blend_bgr(base, layer)


class SceneSource:
    def __init__(self, scene_dir: Path):
        self.dir = scene_dir
        manifest = json.loads((scene_dir / "manifest.json").read_text(encoding="utf-8"))
        self.duration = max(0.5, float(manifest["duration"]))
        self.entries = manifest["frames"]
        self.times = [float(e["t"]) for e in self.entries]
        self._cache_idx = -1
        self._cache_img = None

    def frame_at_norm(self, norm_t: float) -> np.ndarray:
        """Returns 1920x1080 BGR frame for normalized time norm_t in [0, 1]."""
        target_t = max(0.0, min(self.duration, norm_t * self.duration))
        # Binary search for latest frame <= target_t
        lo, hi = 0, len(self.times) - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if self.times[mid] <= target_t:
                lo = mid
            else:
                hi = mid - 1
        if lo != self._cache_idx:
            img = cv2.imread(str(self.dir / self.entries[lo]["file"]))
            if img is None:
                raise RuntimeError(f"Failed to read frame {self.entries[lo]['file']}")
            if img.shape[1] != W or img.shape[0] != H:
                img = cv2.resize(img, (W, H), interpolation=cv2.INTER_AREA)
            self._cache_idx = lo
            self._cache_img = img
        return self._cache_img


TRANSCODE_PS1 = Path(__file__).resolve().parent / "transcode-mp4.ps1"


def compress_mp4(raw_path: Path, final_path: Path, bitrate: int):
    cmd = [
        "powershell",
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
        str(TRANSCODE_PS1),
        "-InputPath",
        str(raw_path),
        "-OutputPath",
        str(final_path),
        "-Bitrate",
        str(bitrate),
    ]
    res = subprocess.run(cmd, capture_output=True, text=True, check=True)
    raw_path.unlink(missing_ok=True)
    return res.stdout.strip()


def open_writers(base_path: Path):
    """Opens raw H.264 MP4 (to be web-compressed via WinRT) and fast VP8 WebM writers."""
    raw_mp4_path = base_path.with_name(base_path.name + ".raw.mp4")
    mp4_path = base_path.with_suffix(".mp4")
    webm_path = base_path.with_suffix(".webm")

    w_mp4 = cv2.VideoWriter(str(raw_mp4_path), cv2.CAP_MSMF, cv2.VideoWriter_fourcc(*"avc1"), FPS, (W, H))
    if not w_mp4.isOpened():
        raise RuntimeError(f"Failed to open H.264 MP4 writer for {raw_mp4_path}")

    w_webm = cv2.VideoWriter(str(webm_path), cv2.CAP_FFMPEG, cv2.VideoWriter_fourcc(*"VP80"), FPS, (W, H))
    if not w_webm.isOpened():
        raise RuntimeError(f"Failed to open WebM writer for {webm_path}")

    return (w_mp4, w_webm, raw_mp4_path, mp4_path, webm_path)


def export_loop_video(src: SceneSource, out_base: Path, target_sec: float):
    """Exports a clean full-bleed 1920x1080 seamless silent loop video (MP4 + WebM)."""
    total_frames = int(round(target_sec * FPS))
    xfade = int(round(0.45 * FPS))
    w_mp4, w_webm, raw_mp4_p, mp4_p, webm_p = open_writers(out_base)
    first_frame = src.frame_at_norm(0.0).copy()

    for i in range(total_frames):
        norm_t = i / max(1, total_frames - 1)
        frame = src.frame_at_norm(norm_t)
        if i >= total_frames - xfade:
            a = (i - (total_frames - xfade)) / max(1, xfade)
            a = ease_out_cubic(a)
            frame = cv2.addWeighted(frame, 1.0 - a, first_frame, a, 0.0)
        w_mp4.write(frame)
        w_webm.write(frame)

    w_mp4.release()
    w_webm.release()
    compress_mp4(raw_mp4_p, mp4_p, bitrate=2_200_000)
    print(f"Exported loop: {mp4_p.name} ({mp4_p.stat().st_size // 1024} KB) | {webm_p.name} ({webm_p.stat().st_size // 1024} KB)", flush=True)


def compose_framed_scene(
    backdrop: np.ndarray,
    bezel: Image.Image,
    win_mask: np.ndarray,
    sub_layer: Image.Image,
    raw_frame: np.ndarray,
    win_w: int,
    win_h: int,
    x0: int,
    y0: int,
) -> np.ndarray:
    out = backdrop.copy()
    out = alpha_blend_bgr(out, bezel)
    resized = cv2.resize(raw_frame, (win_w, win_h), interpolation=cv2.INTER_AREA)
    roi = out[y0 : y0 + win_h, x0 : x0 + win_w].astype(np.float32)
    blended = roi * (1.0 - win_mask[:, :, None]) + resized.astype(np.float32) * win_mask[:, :, None]
    out[y0 : y0 + win_h, x0 : x0 + win_w] = np.clip(blended, 0, 255).astype(np.uint8)
    out = alpha_blend_bgr(out, sub_layer)
    return out


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--frames", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--master-only", action="store_true")
    parser.add_argument("--only-loops", default="", help="Comma-separated out_slugs to export (e.g. feature-ai-ops)")
    args = parser.parse_args()

    frames_dir = Path(args.frames)
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)

    SCENES = [
        ("scene1_ssh", "feature-ssh", 7.0, 7.0, "01 / 06 · SSH 连接", "集中管理服务器，一键安全直连 SSH"),
        ("scene2_terminal", "feature-terminal", 8.0, 8.0, "02 / 06 · 终端操作", "智能命令补全，原位执行、输出清晰"),
        ("scene3_monitor", "feature-monitor", 7.0, 7.0, "03 / 06 · 服务器监控", "CPU、内存、磁盘与进程，实时趋势一目了然"),
        ("scene4_sftp", "feature-sftp", 8.0, 8.0, "04 / 06 · SFTP 文件", "同窗管理 SFTP 文件，配置文件直接在线编辑"),
        ("scene5_database", "feature-database", 8.0, 8.0, "05 / 06 · 数据库工作台", "内置 MySQL / PostgreSQL / Redis，查询与编辑一步到位"),
        ("scene6_ai_ops", "feature-ai-ops", 45.0, 45.0, "06 / 06 · 超能模式完整演示", "排查、Diff 确认、文件/日志/终端联动、权限、MCP、记忆与历史"),
    ]

    sources = {}
    for folder, _, _, _, _, _ in SCENES:
        sources[folder] = SceneSource(frames_dir / folder)
        print(f"Loaded {folder}: {len(sources[folder].entries)} frames, {sources[folder].duration:.2f}s")

    # 1. Export standalone silent loop videos (all or filtered by --only-loops)
    only_loops = {s.strip() for s in args.only_loops.split(",") if s.strip()}
    if not args.master_only:
        print("\n--- Exporting Standalone Silent Loop Videos ---")
        for folder, out_slug, _, loop_sec, _, _ in SCENES:
            if only_loops and out_slug not in only_loops:
                continue
            export_loop_video(sources[folder], out_dir / out_slug, loop_sec)

    # 2. Export the 54s Master Product Demo Video (4s intro + 46s scenes + 4s outro = 54s)
    print("\n--- Exporting 54s Master Demo Video ---")
    backdrop = make_studio_backdrop()
    win_w, win_h = 1760, 990  # Clean 16:9 inset leaving top/bottom breathing room for subtitle pill
    x0, y0 = (W - win_w) // 2, 16
    win_mask = make_rounded_mask(win_w, win_h, radius=14)
    bezel = build_bezel_overlay(win_w, win_h, x0, y0, radius=14)

    w_mp4, w_webm, raw_mp4_p, mp4_p, webm_p = open_writers(out_dir / "bls-ops-demo")

    def write_frame(f):
        w_mp4.write(f)
        w_webm.write(f)

    # Pre-build poster from first scene framed nicely
    poster_frame = render_title_card(
        backdrop,
        int(4.0 * FPS * 0.65),
        int(4.0 * FPS),
        title="一个窗口，完成服务器运维",
        subtitle="BLS-OPS · SSH 终端 / 监控 / SFTP / 数据库 / AI 运维助手",
        preview_bgr=sources["scene1_ssh"].frame_at_norm(0.8),
    )
    poster_path = out_dir / "bls-ops-demo-poster.jpg"
    cv2.imwrite(str(poster_path), poster_frame, [cv2.IMWRITE_JPEG_QUALITY, 92])
    print(f"Saved poster: {poster_path.name}")

    # Segment builder with smooth 0.4s cross-dissolve between segments
    XFADE = int(round(0.4 * FPS))
    prev_tail = []

    def emit_segment(frame_list):
        nonlocal prev_tail
        if not prev_tail:
            for f in frame_list[:-XFADE]:
                write_frame(f)
            prev_tail = frame_list[-XFADE:]
        else:
            n = min(len(prev_tail), len(frame_list), XFADE)
            for k in range(n):
                a = ease_out_cubic((k + 1) / (n + 1))
                blended = cv2.addWeighted(prev_tail[k], 1.0 - a, frame_list[k], a, 0.0)
                write_frame(blended)
            for f in frame_list[n:-XFADE]:
                write_frame(f)
            prev_tail = frame_list[-XFADE:]

    # Intro (4.0s + XFADE overlap compensation)
    intro_frames = int(round(4.2 * FPS))
    intro_preview = sources["scene1_ssh"].frame_at_norm(0.8)
    intro_list = [
        render_title_card(
            backdrop,
            i,
            intro_frames,
            title="一个窗口，完成服务器运维",
            subtitle="BLS-OPS · SSH 终端 / 监控 / SFTP / 数据库 / AI 运维助手",
            preview_bgr=intro_preview,
        )
        for i in range(intro_frames)
    ]
    emit_segment(intro_list)

    # 6 Feature Scenes
    for folder, _, master_sec, _, badge, subtitle in SCENES:
        src = sources[folder]
        sub_layer = render_subtitle_layer(subtitle, badge)
        n_frames = int(round((master_sec + 0.4) * FPS))
        seg = []
        for i in range(n_frames):
            raw = src.frame_at_norm(i / max(1, n_frames - 1))
            seg.append(compose_framed_scene(backdrop, bezel, win_mask, sub_layer, raw, win_w, win_h, x0, y0))
        emit_segment(seg)
        print(f"  Composited {folder} ({master_sec:.1f}s)")

    # Outro (4.4s)
    outro_frames = int(round(4.4 * FPS))
    outro_list = [
        render_title_card(
            backdrop,
            i,
            outro_frames,
            title="BLS-OPS",
            subtitle="一个窗口，完成服务器运维",
            cta="免费开源 · 下载 Windows 版",
            url_line="ops.xlcig.cn  ·  github.com/npcxl/BLS-OPS",
        )
        for i in range(outro_frames)
    ]
    emit_segment(outro_list)

    # Flush final tail
    for f in prev_tail:
        write_frame(f)

    w_mp4.release()
    w_webm.release()
    compress_mp4(raw_mp4_p, mp4_p, bitrate=2_600_000)
    print(f"\nDONE Master Video: {mp4_p.name} ({mp4_p.stat().st_size // 1024} KB) | {webm_p.name} ({webm_p.stat().st_size // 1024} KB)", flush=True)


if __name__ == "__main__":
    main()
