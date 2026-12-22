import { describe, expect, it } from "vitest";
import { detectMediaKind, formatMediaDuration, inferMimeType } from "../attachments/media";
import { keepAttachmentMedia, dropAttachmentFile } from "../attachments/payload";
import { buildMessages } from "../view/prompt";
import type { ActionScope } from "../action-scope";
import type { ExtremeAttachment, ExtremeMessage } from "@/stores/extreme-store";

function baseScope(attachments: ExtremeAttachment[]): ActionScope {
  return {
    workspaceId: "ws-1",
    serverId: "srv-1",
    server: "prod",
    sessionId: "sess-1",
    requestId: 1,
    home: "/root",
    permission: "ask",
    preflight: null,
    envChecks: [],
    attachments,
    prefs: { context: "session", output: "auto", picked: [] },
    focusId: null,
    selectedAttachmentIds: attachments.map((item) => item.id),
    plan: null,
    planSession: null,
    planTaskId: null,
    candidates: null,
    remoteRoot: null,
  };
}

function userMessage(text: string, attachmentIds: string[]): ExtremeMessage {
  return {
    id: "msg-1",
    role: "user",
    text,
    attachmentIds,
  };
}

describe("multimodal helpers & prompt routing", () => {
  it("detects image and video formats and infers MIME types", () => {
    expect(detectMediaKind("screenshot.png")).toBe("image");
    expect(detectMediaKind("recording.mp4")).toBe("video");
    expect(detectMediaKind("clip.mov")).toBe("video");
    expect(detectMediaKind("vector.svg", "image/svg+xml")).toBeNull();
    expect(detectMediaKind("nginx.conf", "text/plain")).toBeNull();
    expect(inferMimeType("photo.jpg")).toBe("image/jpeg");
    expect(inferMimeType("clip.webm")).toBe("video/webm");
    expect(formatMediaDuration(75)).toBe("1:15");
  });

  it("sends image_url parts for vision models and degrades to metadata for text-only models", () => {
    const attachment: ExtremeAttachment = {
      id: "att-img-1",
      name: "error.png",
      size: 2048,
      state: "ready",
      binary: true,
      mediaKind: "image",
      mimeType: "image/png",
      mediaWidth: 1280,
      mediaHeight: 720,
      remotePath: "/root/.bls-ops/staging/ws-1/att-img-1/error.png",
    };
    keepAttachmentMedia(attachment.id, {
      kind: "image",
      mimeType: "image/png",
      width: 1280,
      height: 720,
      imageDataUrl: "data:image/png;base64,iVBORw0KGgo=",
    });

    try {
      const visionTurns = buildMessages(userMessage("看看报错截图", [attachment.id]), baseScope([attachment]), [], {
        locale: "zh-CN",
        mediaCapabilities: { supportsImage: true, supportsVideo: false },
      });
      const lastVision = visionTurns[visionTurns.length - 1];
      expect(lastVision.parts?.some((p) => p.type === "image_url")).toBe(true);

      const textTurns = buildMessages(userMessage("看看报错截图", [attachment.id]), baseScope([attachment]), [], {
        locale: "zh-CN",
        mediaCapabilities: { supportsImage: false, supportsVideo: false },
      });
      const lastText = textTurns[textTurns.length - 1];
      expect(lastText.parts).toBeUndefined();
      expect(lastText.context).toContain("1280×720");
      expect(lastText.context).toContain("error.png");
    } finally {
      dropAttachmentFile(attachment.id);
    }
  });

  it("uses native video_url when supported and falls back to keyframes on image-only models", () => {
    const attachment: ExtremeAttachment = {
      id: "att-vid-1",
      name: "repro.mp4",
      size: 1024 * 1024,
      state: "ready",
      binary: true,
      mediaKind: "video",
      mimeType: "video/mp4",
      mediaWidth: 1920,
      mediaHeight: 1080,
      durationSec: 12,
    };
    keepAttachmentMedia(attachment.id, {
      kind: "video",
      mimeType: "video/mp4",
      width: 1920,
      height: 1080,
      durationSec: 12,
      videoFrames: [
        { timestamp: "0:02", dataUrl: "data:image/jpeg;base64,/9j/frame1" },
        { timestamp: "0:08", dataUrl: "data:image/jpeg;base64,/9j/frame2" },
      ],
    });

    try {
      const nativeTurns = buildMessages(userMessage("分析录屏", [attachment.id]), baseScope([attachment]), [], {
        locale: "zh-CN",
        mediaCapabilities: { supportsImage: true, supportsVideo: true },
        videoDataUrls: { [attachment.id]: "data:video/mp4;base64,AAAA" },
      });
      expect(nativeTurns[nativeTurns.length - 1].parts?.some((p) => p.type === "video_url")).toBe(true);

      const fallbackTurns = buildMessages(userMessage("分析录屏", [attachment.id]), baseScope([attachment]), [], {
        locale: "zh-CN",
        mediaCapabilities: { supportsImage: true, supportsVideo: false },
      });
      const fallbackParts = fallbackTurns[fallbackTurns.length - 1].parts ?? [];
      const frameImages = fallbackParts.filter((p) => p.type === "image_url");
      expect(frameImages).toHaveLength(2);
    } finally {
      dropAttachmentFile(attachment.id);
    }
  });
});
