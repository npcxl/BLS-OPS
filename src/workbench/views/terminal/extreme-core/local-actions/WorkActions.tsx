import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { opsApi } from "@/api/ops-api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { useExtremeStore } from "@/stores/extreme-store";
import {
  effectivePermission,
  normalizeProtectedPath,
  useExtremePermissionsStore,
} from "@/stores/extreme-permissions-store";
import { explicitMemory } from "../memory-intent";
import { useSettingsNavigation } from "@/workbench/settings-navigation";
import type { ProviderChoice } from "../model-choice";
import { automationRequest, scriptRoute } from "../automation/request";
import type { McpCapabilityState } from "../view/use-mcp-capabilities";
import {
  forbidden,
  memoryDraft,
  parseFields,
  proposedValue,
  routineEdits,
  surfaceFor,
  type Edit,
  type Surface,
} from "./intent";
import { canSuggest, suggestSettings } from "./suggest";
import { valueText, workFields, type Field } from "./settings";

type Pending = { owner: string | null; server: string | null; edits: Edit[]; model: string; error?: string };
export type SidebarAction = { id: string; action: "pin" | "unpin" | "delete" | "clear" };
export type Editor = Extract<Surface, { page: "settings" | "mcp" | "new-task" | "memory" | "permissions" }>;

export function useWorkActions(
  providers: ProviderChoice[],
  mcp: McpCapabilityState,
  open: (target: Surface) => void,
) {
  const { t } = useTranslation();
  const owner = useExtremeStore((s) => s.workspaceId);
  const server = useExtremeStore((s) => s.serverId);
  const model = useExtremeStore((s) => JSON.stringify([s.chatPrefs.providerId, s.chatPrefs.providerModel]));
  const [pending, setPending] = useState<Pending>();
  const [panel, setPanel] = useState<Editor>();
  const [sidebar, setSidebar] = useState<SidebarAction>();
  const [picker, setPicker] = useState(false);
  const [thinking, setThinking] = useState(false);
  const request = useRef<string | undefined>(undefined);
  function cancelLookup() {
    const id = request.current;
    request.current = undefined;
    if (id) void opsApi.aiChatCancel(id).catch(() => {});
  }
  useEffect(() => () => cancelLookup(), [server, owner, model]);
  useEffect(() => {
    setThinking(false);
  }, [server, owner, model]);
  const busy = useRef(false);
  function dismissReview() {
    cancelLookup();
    setThinking(false);
    setPicker(false);
    setPending(undefined);
  }
  const current = pending && pending.owner === owner && pending.server === server ? pending : undefined;
  useEffect(() => {
    setPanel(undefined);
    setPending((prev) => (prev?.owner === owner && prev.server === server ? prev : undefined));
    setPicker(false);
    setSidebar(undefined);
  }, [owner, server]);
  const fields = () => workFields(providers, mcp);
  function reply(text: string, target = owner) {
    const state = useExtremeStore.getState();
    if (state.workspaceId !== target || state.serverId !== server) return;
    const id = target ?? state.ensureWorkspace();
    if (id) state.pushMessageTo(id, { id: crypto.randomUUID(), role: "assistant", local: true, text });
    else state.setNotice(text);
  }
  function show(target: Surface) {
    if (target.page === "settings") useSettingsNavigation.getState().setExtremeCategory(target.category);
    if (target.page === "clear" || target.page === "delete" || target.page === "pin" || target.page === "unpin") {
      if (owner) setSidebar({ id: owner, action: target.page });
      else reply(t("请先选择对话"));
    } else if (
      target.page === "settings" ||
      target.page === "mcp" ||
      target.page === "memory" ||
      target.page === "permissions" ||
      target.page === "new-task"
    ) {
      setPanel(target);
    } else open(target);
  }
  const fullAccess = (id: string | null) =>
    effectivePermission(useExtremePermissionsStore.getState(), id, server) === "full";
  async function apply(current: Pending) {
    const state = useExtremeStore.getState();
    if (busy.current || state.workspaceId !== current.owner || state.serverId !== current.server) return;
    const fail = (error: string) => setPending((prev) => (prev === current ? { ...current, error } : prev));
    const all = fields();
    const operations: { field: Field; value: Field["current"] }[] = [];
    if (
      current.edits.length > 1 &&
      current.edits.some((e) => e.id === "defaultProvider" || e.id === "provider" || e.id === "childProviderId")
    ) {
      fail(t("请先单独确认模型切换，再调整其他设置。"));
      return;
    }
    for (const edit of current.edits) {
      const field = all.find((f) => f.id === edit.id);
      if (!field || field.current !== edit.from || model !== current.model) {
        fail(t("设置已变化，请重新发送请求。"));
        return;
      }
      const value = edit.next;
      if (
        value === undefined ||
        !(field.input
          ? typeof value === "string" &&
            value.trim() &&
            (field.input === "path" ? normalizeProtectedPath(value) : value.trim().length <= 80)
          : field.choices.some((c) => c.value === value))
      ) {
        fail(t("请先补充要设置的值。"));
        return;
      }
      operations.push({ field, value });
    }
    busy.current = true;
    const changed: string[] = [];
    try {
      for (const { field, value } of operations) {
        const receipt = field.apply(value);
        if (receipt) await receipt;
        const paths = useExtremePermissionsStore.getState().protectedPaths;
        const ok =
          field.id === "defaultProvider"
            ? !!receipt
            : field.id === "protect"
              ? paths.includes(normalizeProtectedPath(String(value)) ?? "")
              : field.id === "unprotect"
                ? !paths.includes(String(value))
                : fields().find((f) => f.id === field.id)?.current === value;
        if (!ok) throw new Error(t("设置已变化，请重新发送请求。"));
        changed.push(field.label + " · " + valueText(field, value));
      }
      setPending((prev) => (prev === current ? undefined : prev));
      reply(t("已应用设置") + "\n" + changed.join("\n"), current.owner);
    } catch {
      if (changed.length) reply(t("已应用设置") + "\n" + changed.join("\n"), current.owner);
      fail(t("设置未能全部应用，请核对当前值。"));
    } finally {
      busy.current = false;
    }
  }
  async function saveMemory(content: string, id: string) {
    const report = (text: string) => {
      const state = useExtremeStore.getState();
      if (state.workspaces.some((w) => w.id === id && w.serverId === server))
        state.pushMessageTo(id, { id: crypto.randomUUID(), role: "assistant", local: true, text });
    };
    try {
      const items = await opsApi.extremeMemoryList();
      if (
        !fullAccess(id) ||
        !useExtremeStore.getState().workspaces.some((w) => w.id === id && w.serverId === server)
      ) {
        report(t("这条记忆未保存，请检查内容和范围后在设置中重试。"));
        return;
      }
      if (
        !items.some(
          (item) => item.scope === "global" && !item.serverId && !item.workspaceId && item.content.trim() === content,
        )
      ) {
        await opsApi.extremeMemorySave({
          id: crypto.randomUUID(),
          scope: "global",
          serverId: null,
          workspaceId: null,
          source: "user",
          content,
          updatedAt: Date.now(),
        });
      }
      report(t("用户表达的长期记忆已保存。"));
    } catch {
      report(t("这条记忆未保存，请检查内容和范围后在设置中重试。"));
    }
  }
  function capture(raw: string) {
    const text = raw.trim();
    if (!text) return false;
    if (busy.current) return /^(?:确认(?:修改|应用|保存)?|应用设置|保存设置|confirm|apply)[。！! ]*$/i.test(text);
    if (request.current) {
      cancelLookup();
      setThinking(false);
    }
    if (current || picker) {
      if (/^(?:取消|算了|先不改|cancel)[。！! ]*$/i.test(text)) {
        setPicker(false);
        setPending(undefined);
        return true;
      }
      if (current && /^(?:确认(?:修改|应用|保存)?|应用设置|保存设置|confirm|apply)[。！! ]*$/i.test(text)) {
        void apply(current);
        return true;
      }
    }
    const state = useExtremeStore.getState();
    // Text after an explicit memory command is data, including any settings
    // or shell commands it mentions. Do not parse it as another instruction.
    const draft = memoryDraft(text);
    if (draft) {
      setPending(undefined);
      setPicker(false);
      const memory = draft.create && explicitMemory("记住：" + draft.create);
      if (memory && fullAccess(owner) && !/预览|确认后|暂不保存|先不保存|preview|confirm first/i.test(text)) {
        const id = owner ?? state.ensureWorkspace();
        if (id && fullAccess(id)) {
          void saveMemory(memory.content, id);
          return true;
        }
      }
      show(draft);
      return true;
    }
    if (
      /^\/(?:work|设置|settings)$|^(?:管理|查看|打开)(?:工作台|Work\s*(?:模式)?)(?:的)?(?:全部|所有)?(?:设置和)?内容[。！! ]*$|^Work\s*(?:模式)?(?:能|可以)(?:修改|设置|管理)哪些(?:内容|设置)[？? ]*$/i.test(
        text,
      )
    ) {
      setPending(undefined);
      setPicker(true);
      return true;
    }
    if (
      (state.messages[state.messages.length - 1]?.automation &&
        /这个任务|当前任务|该任务|这条任务|自动化任务/.test(text)) ||
      (/(?:定时|自动化|预约|部署|发布|schedule|deploy|publish)/i.test(text) &&
        (automationRequest(text, []) || scriptRoute(text) === "ask"))
    ) {
      dismissReview();
      return false;
    }
    if (
      !owner &&
      server &&
      !forbidden.test(text) &&
      /(?:当前|本|这个)(?:对话|会话|聊天)(?:改名|重命名|模型|权限|名称|标题)|切换模型|模型(?:改为|切换到|换成)|上下文范围|回复详略|思考强度|上下文预算/.test(
        text,
      )
    )
      state.ensureWorkspace();
    const all = fields();
    const picking = picker && !forbidden.test(text) && text.length < 60;
    const parsed = parseFields(text, all) ?? (picking ? parseFields("修改" + text, all) : undefined);
    if (parsed) {
      setPicker(false);
      const { edits, read } = parsed;
      setPending(undefined);
      if (read)
        reply(
          edits
            .map((edit) => {
              const f = all.find((f) => f.id === edit.id)!;
              return f.label + " · " + valueText(f, f.current);
            })
            .join("\n"),
        );
      else {
        const next = { owner: useExtremeStore.getState().workspaceId, server, model, edits };
        setPending(next);
        if (fullAccess(next.owner) && routineEdits(text, edits, all)) void apply(next);
      }
      return true;
    }
    const target = surfaceFor(text) ?? (picking ? surfaceFor("打开" + text) : undefined);
    if (target) {
      setPicker(false);
      setPending(undefined);
      show(target);
      return true;
    }
    if (
      current &&
      current.edits.length === 1 &&
      text.length <= 40 &&
      !/[?？]|不要|别|不用|检查|查看|分析|服务器|服务|部署|文件|运行|执行|数据库|任务|脚本|[，,。；;\n]/.test(text)
    ) {
      const edit = current.edits[0],
        field = all.find((f) => f.id === edit.id);
      if (field && !field.input) {
        const next = proposedValue(field, text);
        if (next !== undefined) {
          setPending({ ...current, error: undefined, edits: [{ ...edit, next }] });
          return true;
        }
      }
    }
    if (
      !forbidden.test(text) &&
      /^(?:(?:帮我|请|给我|把|将|让|在|调整|修改|更新|配置|设置|打开|管理)\s*)*(?:Work\b\s*(?:模式)?|客户端|应用内|本机)(?:的|里|中)?[^。？?]{0,40}(?:设置|偏好|选项|参数|配置|内容|权限|回复|回答|提示音|声音|界面|动效|重连|通知|快捷键|发送方式|模型|输出)|^(?:修改|调整|更改|管理)(?:一下)?设置[。！! ]*$|^(?:请|帮我|给我|把|将|在|到)*[^。？?]{0,30}(?:添加到|保存到|存到|加入到?|写入|放到|在)设置(?:里面?|中|的)/i.test(
        text,
      )
    ) {
      setPending(undefined);
      setPicker(true);
      if (providers.length && canSuggest(text)) {
        const id = crypto.randomUUID();
        request.current = id;
        setThinking(true);
        void suggestSettings(text, all, id, state.chatPrefs.providerId, state.chatPrefs.providerModel ?? "")
          .then((edits) => {
            if (request.current !== id || !edits.length) return;
            setPicker(false);
            setPending({ owner, server, model, edits });
          })
          .catch(() => {})
          .finally(() => {
            if (request.current === id) {
              request.current = undefined;
              setThinking(false);
            }
          });
      }
      return true;
    }
    if (current || picker) {
      setPending(undefined);
      setPicker(false);
    }
    return false;
  }
  const choose = (id: string) => {
    cancelLookup();
    setThinking(false);
    const f = fields().find((item) => item.id === id);
    if (f) {
      setPicker(false);
      setPending({ owner, server, model, edits: [{ id, from: f.current }] });
    }
  };
  const available = current || picker ? fields() : [];
  const destinations: [string, Surface][] = picker
    ? [
        [t("设置"), { page: "settings", category: "conversation" }],
        [t("模型"), { page: "settings", category: "models" }],
        [t("Git 密钥"), { page: "settings", category: "keys" }],
        [t("权限"), { page: "permissions" }],
        [t("记忆"), { page: "memory" }],
        ["MCP", { page: "mcp", tab: "connections" }],
        [t("新建服务器"), { page: "new-task", form: "server" }],
        [t("数据库连接"), { page: "new-task", form: "list" }],
        [t("任务历史"), { page: "history" }],
        [t("自动化任务"), { page: "automations" }],
        [t("安全中心"), { page: "security", tab: "watch" }],
        [t("通知渠道"), { page: "security", tab: "mail" }],
      ]
    : [];
  const review = (current || picker) && (
    <div
      role="region"
      aria-label={t("确认 Work 设置")}
      className="mx-auto mb-2 max-h-[38vh] w-full max-w-[54rem] space-y-2 overflow-auto rounded-xl border border-line bg-content p-3 text-13"
    >
      {picker ? (
        <>
          <p>{thinking ? t("正在识别 Work 设置…") : t("你想修改哪项 Work 设置？")}</p>
          <Select
            ariaLabel={t("设置")}
            value=""
            placeholder={t("请选择")}
            onChange={choose}
            options={available.map((f) => ({ value: f.id, label: f.label }))}
          />
          <Select
            ariaLabel={t("管理 Work 内容")}
            value=""
            placeholder={t("或者选择要管理的内容")}
            options={destinations.map(([label], index) => ({ value: String(index), label }))}
            onChange={(value) => {
              const destination = destinations[Number(value)];
              if (!destination) return;
              cancelLookup();
              setPicker(false);
              setThinking(false);
              show(destination[1]);
            }}
          />
          <Button
            size="sm"
            onClick={() => {
              cancelLookup();
              setPicker(false);
              setThinking(false);
            }}
          >
            {t("取消")}
          </Button>
        </>
      ) : (
        current && (
          <>
            <div className="font-semibold">
              {t("确认 Work 设置")} · {useExtremeStore.getState().server}
            </div>
            {current.edits.map((edit) => {
              const f = available.find((item) => item.id === edit.id);
              if (!f) return <p key={edit.id}>{t("设置已变化，请重新发送请求。")}</p>;
              const update = (next: Field["current"] | undefined) =>
                setPending({
                  ...current,
                  error: undefined,
                  edits: current.edits.map((e) => (e.id === edit.id ? { ...e, next } : e)),
                });
              return (
                <div key={f.id} className="flex flex-wrap items-center gap-2">
                  <div className="min-w-0 flex-1 basis-40 break-all">
                    {f.label}
                    <span className="ml-2 text-12 text-fg-muted">{valueText(f, edit.from) || "—"} →</span>
                  </div>
                  <div className="w-56 max-w-full">
                    {f.input ? (
                      <Input
                        aria-label={f.label}
                        value={String(edit.next ?? "")}
                        maxLength={f.input === "path" ? 512 : 80}
                        onChange={(e) => update(e.target.value)}
                      />
                    ) : (
                      <Select
                        ariaLabel={f.label}
                        value={
                          edit.next === undefined ? "" : String(f.choices.findIndex((c) => c.value === edit.next))
                        }
                        placeholder={t("请选择")}
                        options={f.choices.map((c, i) => ({ value: String(i), label: c.label }))}
                        onChange={(key) => update(f.choices[Number(key)]?.value)}
                      />
                    )}
                  </div>
                </div>
              );
            })}
            {current.edits.some((e) => e.next === undefined) && (
              <p className="text-12 text-fg-muted">{t("请先补充要设置的值。")}</p>
            )}
            {current.edits.some((e) => available.find((f) => f.id === e.id)?.protected) && (
              <p className="text-12 text-warning">{t("涉及权限、数据或工具访问，请核对作用范围。")}</p>
            )}
            {current.error && (
              <p role="alert" className="text-danger">
                {current.error}
              </p>
            )}
            <div className="flex justify-end gap-2">
              <Button size="sm" onClick={() => setPending(undefined)}>
                {t("取消")}
              </Button>
              <Button
                size="sm"
                variant="contrast"
                disabled={current.edits.some((e) => e.next === undefined)}
                onClick={() => void apply(current)}
              >
                {t("应用设置")}
              </Button>
            </div>
          </>
        )
      )}
    </div>
  );
  return { capture, review, panel, setPanel, dismissReview, sidebar, setSidebar };
}
