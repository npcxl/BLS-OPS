import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { GrantForm } from "@/workbench/GitKeySettings";
import { gitGrantSuggestion, requestsGitGrant } from "./git-grant-request";

export function useGitGrantRequest(workspaceId: string | null, serverId: string | null) {
  const { t } = useTranslation();
  const [review, setReview] = useState<{
    owner: string;
    suggestion: ReturnType<typeof gitGrantSuggestion>;
  }>();
  useEffect(() => {
    setReview((current) =>
      current?.owner === workspaceId && current.suggestion.serverId === serverId ? current : undefined,
    );
  }, [workspaceId, serverId]);

  const capture = useCallback(
    (text: string, sourceId?: string) => {
      if (!requestsGitGrant(text)) return false;
      const state = useExtremeStore.getState();
      const owner = state.workspaceId ?? state.ensureWorkspace();
      if (!owner || !state.serverId || !useDomainStore.getState().servers.some((s) => s.id === state.serverId)) {
        state.setNotice(t("请先添加并连接服务器"));
        return true;
      }
      const index = sourceId ? state.messages.findIndex((m) => m.id === sourceId) : state.messages.length;
      const last = state.messages[index - 1];
      const reply = last?.role === "assistant" ? last.text : "";
      setReview({ owner, suggestion: gitGrantSuggestion(state.serverId, text, reply) });
      return true;
    },
    [t],
  );

  const form = review && review.owner === workspaceId && review.suggestion.serverId === serverId && (
    <GrantForm
      suggestion={review.suggestion}
      onClose={() => setReview(undefined)}
      onSaved={(warning) => {
        setReview(undefined);
        const state = useExtremeStore.getState();
        if (!state.workspaces.some((w) => w.id === review.owner && w.serverId === review.suggestion.serverId)) return;
        state.pushMessageTo(review.owner, {
          id: crypto.randomUUID(),
          role: "assistant",
          local: true,
          text: warning ? t(warning) : t("Git 授权已保存。可在「设置 → Git 密钥」中测试连接，当前尚未验证仓库访问。"),
        });
      }}
    />
  );
  return { capture, form };
}
