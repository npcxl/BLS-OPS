import { act, type ReactElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type {
  ServiceActionDecision,
  ServiceActionResult,
  ServiceDetailPayload,
  ServiceListItem,
  ServiceListPayload,
} from "@/api/types/agent";
import { opsApi } from "@/api/ops-api";
import { useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { useExtremeStore, type ExtremeMessage } from "@/stores/extreme-store";
import { MessageList } from "../MessageList";
import { ServiceDetailPane } from "../ServiceDetailPane";
import { ServiceListCard } from "../ServiceListCard";
import { stripDuplicateServiceTables } from "../service-list-dedup";
import { WorkspacePanel } from "../WorkspacePanel";

vi.mock("@/api/ops-api", () => ({
  opsApi: {
    sftpStat: vi.fn().mockRejectedValue(new Error("not mocked")),
    extremeServiceReverify: vi.fn(),
    extremeServiceActionPrepare: vi.fn(),
    extremeServiceActionExecute: vi.fn(),
    extremeServiceDetail: vi.fn(),
  },
}));

const mockedApi = vi.mocked(opsApi);

let mountedRoots: { holder: HTMLElement; root: Root }[] = [];

async function mount(node: ReactElement) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  mountedRoots.push({ holder, root });
  await act(async () => {
    root.render(node);
  });
  return {
    holder,
    rerender: async (next: ReactElement) => {
      await act(async () => {
        root.render(next);
      });
    },
  };
}

async function flushMicrotasks() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

function byTestId(root: ParentNode, id: string): HTMLElement {
  const el = root.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  if (!el) throw new Error(`Element not found: [data-testid="${id}"]`);
  return el;
}

function queryTestId(root: ParentNode, id: string): HTMLElement | null {
  return root.querySelector<HTMLElement>(`[data-testid="${id}"]`);
}

function makeItem(overrides: Partial<ServiceListItem> = {}): ServiceListItem {
  return {
    serviceId: "svc_docker_01",
    workspaceId: "ws-1",
    serverId: "srv-a",
    serverName: "prod-a",
    sessionId: "sess-a",
    kind: "docker",
    name: "api-gateway",
    status: "running",
    statusText: "Up 3 hours",
    summary: "ghcr.io/bls/api:1.2 · 8080->8080/tcp",
    target: {
      kind: "docker",
      containerId: "c123456789ab",
      containerName: "api-gateway",
      image: "ghcr.io/bls/api:1.2",
    },
    actions: [
      { action: "detail", risk: "read", enabled: true },
      { action: "restart", risk: "write", enabled: true },
      { action: "stop", risk: "danger", enabled: true },
      { action: "view_logs", risk: "read", enabled: true },
    ],
    verifiedAt: 1730000000000,
    fromHistory: false,
    ...overrides,
  };
}

function makeList(
  items: ServiceListItem[],
  overrides: Partial<ServiceListPayload> = {},
): ServiceListPayload {
  return {
    type: "service-list.v1",
    listId: "svclist_01",
    taskId: "task-1",
    title: "当前服务器的服务",
    workspaceId: "ws-1",
    serverId: "srv-a",
    serverName: "prod-a",
    sessionId: "sess-a",
    verifiedAt: 1730000000000,
    items,
    ...overrides,
  };
}

beforeEach(async () => {
  await i18n.changeLanguage("zh-CN");
  vi.clearAllMocks();
  vi.stubGlobal("IntersectionObserver", undefined);
  useExtremePermissionsStore.setState({
    defaultMode: "ask",
    byWorkspace: {},
  });
  useExtremeStore.setState({
    workspaceId: "ws-1",
    sessionId: "sess-a",
    serverId: "srv-a",
    server: "prod-a",
    messages: [],
    serviceDetailTargetByWorkspace: {},
  });
});

afterEach(async () => {
  for (const entry of mountedRoots) {
    await act(async () => entry.root.unmount());
    entry.holder.remove();
  }
  mountedRoots = [];
  vi.unstubAllGlobals();
});

describe("结构化服务列表与右侧服务详情（service-list.v1 / service-detail.v1）", () => {
  it("只为实时新增的服务卡片播放入场，刷新和重进对话时不重复", async () => {
    const width = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(720);
    const animate = vi.spyOn(HTMLElement.prototype, "animate").mockImplementation(() => ({
      cancel: vi.fn(), finished: Promise.resolve(),
    } as unknown as Animation));
    const list = makeList(Array.from({ length: 10 }, (_, i) => makeItem({ serviceId: "row-" + i })));
    const reply = (withCard: boolean, key = "turn") => (
      <MessageList
        key={key}
        messages={[{
          id: "answer", role: "assistant", text: "服务状态",
          parts: withCard
            ? [{ kind: "service-list", id: "list-part", taskId: "task-1", list: { ...list } }]
            : [{ kind: "text", id: "intro", text: "服务状态" }],
        }]}
        asking attachments={[]} tasks={{}} sessionId="sess-a" onPreview={vi.fn()}
      />
    );
    try {
      const { holder, rerender } = await mount(reply(false));
      animate.mockClear();
      await rerender(reply(true));
      const rowDelays = () => animate.mock.calls.flatMap(([, options]) =>
        typeof options === "object" && options.delay ? [options.delay] : []);
      expect(rowDelays()).toEqual([40, 62, 84, 106, 128, 150]);
      expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(6);
      animate.mockClear();
      await rerender(reply(true));
      await rerender(reply(true, "return"));
      expect(rowDelays()).toEqual([]);
      await rerender(<div data-motion="reduced"><ServiceListCard list={list} revealFresh /></div>);
      expect(rowDelays()).toEqual([]);
    } finally {
      animate.mockRestore();
      width.mockRestore();
    }
  });

  it("普通 Markdown 表格与结构化服务列表共存：普通表格不出现操作列，服务列表带可操作按钮", async () => {
    const list = makeList([makeItem()]);
    const messages: ExtremeMessage[] = [
      {
        id: "m-1",
        role: "assistant",
        text: "| 指标 | 当前值 |\n| --- | --- |\n| CPU | 12% |\n| 内存 | 41% |",
        parts: [
          {
            id: "p-text",
            kind: "text",
            text: "| 指标 | 当前值 |\n| --- | --- |\n| CPU | 12% |\n| 内存 | 41% |",
          },
          {
            id: "p-svc",
            kind: "service-list",
            taskId: "task-1",
            list,
          },
        ],
      },
    ];

    const { holder } = await mount(
      <MessageList
        messages={messages}
        asking={false}
        attachments={[]}
        tasks={{}}
        sessionId="sess-a"
        onPreview={vi.fn()}
      />,
    );

    const mdTable = byTestId(holder, "reply-table");
    expect(mdTable.textContent).toContain("41%");
    expect(mdTable.textContent).not.toContain("操作");
    expect(mdTable.querySelector("button")).toBeNull();

    const card = byTestId(holder, "service-list-card");
    expect(card.textContent).toContain("api-gateway");
    expect(byTestId(card, "service-detail-btn-svc_docker_01")).toBeTruthy();
    expect(byTestId(card, "service-action-svc_docker_01-restart")).toBeTruthy();
    expect(byTestId(card, "service-action-svc_docker_01-stop")).toBeTruthy();
    expect(queryTestId(card, "service-more-btn-svc_docker_01")).toBeNull();
  });

  it("按类型能力矩阵渲染动作：Docker/systemd/Nginx/K8s Deployment/K8s Pod/未知服务各只显示支持操作", async () => {
    const items: ServiceListItem[] = [
      makeItem({ serviceId: "svc_docker", name: "web-docker" }),
      makeItem({
        serviceId: "svc_systemd",
        kind: "systemd",
        name: "postgresql.service",
        target: { kind: "systemd", unit: "postgresql.service" },
        actions: [
          { action: "detail", risk: "read", enabled: true },
          { action: "restart", risk: "write", enabled: true },
          { action: "stop", risk: "danger", enabled: true },
          { action: "reload", risk: "write", enabled: true },
        ],
      }),
      makeItem({
        serviceId: "svc_nginx_site_ro",
        kind: "nginx_site",
        name: "docs.example.com",
        status: "enabled",
        statusText: "enabled",
        target: {
          kind: "nginx_site",
          siteName: "docs",
          configPath: "/etc/nginx/conf.d/docs.conf",
          enabled: true,
          managedBy: "unknown",
          serverNames: ["docs.example.com"],
          listenPorts: [443],
        },
        actions: [
          { action: "detail", risk: "read", enabled: true },
          { action: "view_config", risk: "read", enabled: true },
          { action: "test_config", risk: "read", enabled: true },
        ],
      }),
      makeItem({
        serviceId: "svc_k8s_deploy",
        kind: "k8s",
        name: "prod/checkout",
        target: {
          kind: "k8s",
          context: "prod-cluster",
          namespace: "prod",
          resourceKind: "Deployment",
          resourceName: "checkout",
        },
        actions: [
          { action: "detail", risk: "read", enabled: true },
          { action: "restart", risk: "write", enabled: true },
          { action: "view_logs", risk: "read", enabled: true },
        ],
      }),
      makeItem({
        serviceId: "svc_k8s_pod",
        kind: "k8s",
        name: "prod/checkout-7f9b",
        target: {
          kind: "k8s",
          context: "prod-cluster",
          namespace: "prod",
          resourceKind: "Pod",
          resourceName: "checkout-7f9b",
        },
        actions: [
          { action: "detail", risk: "read", enabled: true },
          { action: "view_logs", risk: "read", enabled: true },
        ],
      }),
      makeItem({
        serviceId: "svc_unknown",
        kind: "unknown",
        name: "legacy-daemon",
        target: { kind: "unknown", identifier: "legacy-daemon" },
        actions: [{ action: "detail", risk: "read", enabled: true }],
      }),
    ];

    const { holder } = await mount(<ServiceListCard list={makeList(items)} sessionId="sess-a" />);

    // K8s Deployment 有重启但绝不能有停止；其 view_logs 无实时日志源只回退详情，自动去重不产生 ⋯ 菜单
    expect(byTestId(holder, "service-action-svc_k8s_deploy-restart")).toBeTruthy();
    expect(queryTestId(holder, "service-action-svc_k8s_deploy-stop")).toBeNull();
    expect(queryTestId(holder, "service-more-btn-svc_k8s_deploy")).toBeNull();

    // K8s Pod 与未定位管理实例的 Nginx 站点不提供重启/停止；Pod 有真实日志流，Nginx 站点有独立配置文件
    expect(queryTestId(holder, "service-action-svc_k8s_pod-restart")).toBeNull();
    expect(queryTestId(holder, "service-action-svc_k8s_pod-stop")).toBeNull();
    expect(byTestId(holder, "service-action-svc_k8s_pod-view_logs")).toBeTruthy();
    expect(queryTestId(holder, "service-action-svc_nginx_site_ro-reload")).toBeNull();
    expect(byTestId(holder, "service-action-svc_nginx_site_ro-view_config")).toBeTruthy();

    // 未知服务只保留详情
    expect(byTestId(holder, "service-detail-btn-svc_unknown")).toBeTruthy();
    expect(queryTestId(holder, "service-action-svc_unknown-restart")).toBeNull();
    expect(queryTestId(holder, "service-more-btn-svc_unknown")).toBeNull();
  });

  it("Compose/Docker 等「查看配置」仅回退详情时自动去重，不出现多余的 ⋯ 菜单", async () => {
    const composeItem = makeItem({
      serviceId: "svc_compose_nginx",
      kind: "compose",
      name: "neventec-nginx",
      target: {
        kind: "compose",
        project: "opt",
        service: "nginx",
        workingDir: "/opt",
      },
      actions: [
        { action: "detail", risk: "read", enabled: true },
        { action: "restart", risk: "write", enabled: true },
        { action: "stop", risk: "write", enabled: true },
        { action: "view_config", risk: "read", enabled: true },
        { action: "view_logs", risk: "read", enabled: true },
      ],
    });
    const { holder } = await mount(
      <ServiceListCard list={makeList([composeItem])} sessionId="sess-a" />,
    );
    expect(byTestId(holder, "service-detail-btn-svc_compose_nginx")).toBeTruthy();
    expect(byTestId(holder, "service-action-svc_compose_nginx-restart")).toBeTruthy();
    expect(byTestId(holder, "service-action-svc_compose_nginx-stop")).toBeTruthy();
    // view_config 与详情功能重复、view_logs 已由详情页提供：都不再生成多余的 ⋯ 菜单
    expect(queryTestId(holder, "service-more-btn-svc_compose_nginx")).toBeNull();
    expect(queryTestId(holder, "service-action-svc_compose_nginx-view_config")).toBeNull();
  });

  it("支持展示 K8s StatefulSet/CronJob/Ingress、Helm、Podman、Swarm、Caddy、HAProxy、Cron 等主流服务类型", async () => {
    const onOpenRemotePath = vi.fn();
    const items = [
      makeItem({
        serviceId: "svc_k8s_sts",
        kind: "k8s",
        name: "db/mysql",
        statusText: "3/3 Ready",
        target: {
          kind: "k8s",
          namespace: "db",
          resourceKind: "StatefulSet",
          resourceName: "mysql",
        },
        actions: [
          { action: "detail", risk: "read", enabled: true },
          { action: "restart", risk: "write", enabled: true },
        ],
      }),
      makeItem({
        serviceId: "svc_k8s_cj",
        kind: "k8s",
        name: "ops/nightly-backup",
        status: "enabled",
        statusText: "已启用",
        target: {
          kind: "k8s",
          namespace: "ops",
          resourceKind: "CronJob",
          resourceName: "nightly-backup",
        },
        actions: [{ action: "detail", risk: "read", enabled: true }],
      }),
      makeItem({
        serviceId: "svc_helm_redis",
        kind: "helm",
        name: "cache/redis-ha",
        statusText: "deployed",
        target: {
          kind: "helm",
          release: "redis-ha",
          namespace: "cache",
          chart: "redis-18.0.0",
        },
        actions: [{ action: "detail", risk: "read", enabled: true }],
      }),
      makeItem({
        serviceId: "svc_caddy",
        kind: "caddy",
        name: "caddy",
        target: {
          kind: "caddy",
          managedBy: "systemd",
          unit: "caddy.service",
          configPath: "/etc/caddy/Caddyfile",
        },
        actions: [
          { action: "detail", risk: "read", enabled: true },
          { action: "view_config", risk: "read", enabled: true },
          { action: "test_config", risk: "read", enabled: true },
          { action: "reload", risk: "write", enabled: true },
        ],
      }),
      makeItem({
        serviceId: "svc_podman",
        kind: "podman",
        name: "pg16",
        target: {
          kind: "podman",
          containerId: "podman123456",
          containerName: "pg16",
          image: "postgres:16",
        },
        actions: [
          { action: "detail", risk: "read", enabled: true },
          { action: "restart", risk: "write", enabled: true },
          { action: "stop", risk: "danger", enabled: true },
        ],
      }),
      makeItem({
        serviceId: "svc_cron_cert",
        kind: "cron",
        name: "certbot",
        status: "enabled",
        statusText: "已启用",
        target: {
          kind: "cron",
          name: "certbot",
          schedule: "0 3 * * *",
          sourcePath: "/etc/cron.d/certbot",
        },
        actions: [
          { action: "detail", risk: "read", enabled: true },
          { action: "view_config", risk: "read", enabled: true },
        ],
      }),
    ];

    const { holder } = await mount(
      <ServiceListCard
        list={makeList(items)}
        sessionId="sess-a"
        onOpenRemotePath={onOpenRemotePath}
      />,
    );

    // K8s 卡片清晰区分 StatefulSet / CronJob 子类型，Helm / Caddy / Podman / 定时任务 统一徽章样式
    expect(holder.textContent).toContain("K8s · StatefulSet");
    expect(holder.textContent).toContain("K8s · CronJob");
    expect(holder.textContent).toContain("Helm");
    expect(holder.textContent).toContain("Caddy");
    expect(holder.textContent).toContain("Podman");
    expect(holder.textContent).toContain("定时任务");

    // Caddy 与 /etc/cron.d 均有独立宿主机配置文件，点「查看配置」直达远端文件编辑器
    await act(async () => {
      byTestId(holder, "service-action-svc_caddy-view_config").click();
      byTestId(holder, "service-action-svc_cron_cert-view_config").click();
    });
    expect(onOpenRemotePath).toHaveBeenCalledWith("/etc/caddy/Caddyfile", "sess-a");
    expect(onOpenRemotePath).toHaveBeenCalledWith("/etc/cron.d/certbot", "sess-a");
  });

  it("跨服务器同名服务精确指向各自目标，点击详情或操作不串台", async () => {
    const onOpenDetail = vi.fn();
    mockedApi.extremeServiceActionPrepare.mockResolvedValue({
      kind: "confirm",
      approval: {
        approvalId: "svc_apr_b",
        serviceId: "svc_b",
        serviceName: "nginx.service",
        serviceKind: "systemd",
        server: "prod-b",
        serverId: "srv-b",
        sessionId: "sess-b",
        action: "restart",
        risk: "write",
        command: "systemctl restart nginx.service",
        summary: "重启 systemd 服务 nginx.service",
        impact: "服务将短暂中断",
        deadline: Date.now() + 60_000,
      },
    } satisfies ServiceActionDecision);

    const itemA = makeItem({
      serviceId: "svc_a",
      serverId: "srv-a",
      serverName: "prod-a",
      sessionId: "sess-a",
      kind: "systemd",
      name: "nginx.service",
      target: { kind: "systemd", unit: "nginx.service" },
    });
    const itemB = makeItem({
      serviceId: "svc_b",
      serverId: "srv-b",
      serverName: "prod-b",
      sessionId: "sess-b",
      kind: "systemd",
      name: "nginx.service",
      target: { kind: "systemd", unit: "nginx.service" },
    });

    const { holder } = await mount(
      <ServiceListCard
        list={makeList([itemA, itemB], { serverName: "prod-b", sessionId: "sess-b" })}
        sessionId="sess-b"
        onOpenDetail={onOpenDetail}
      />,
    );

    await act(async () => {
      byTestId(holder, "service-detail-btn-svc_a").click();
    });
    expect(onOpenDetail).toHaveBeenCalledWith(
      expect.objectContaining({
        serviceId: "svc_a",
        serverId: "srv-a",
        serverName: "prod-a",
        sessionId: "sess-a",
      }),
    );

    await act(async () => {
      byTestId(holder, "service-action-svc_b-restart").click();
    });
    await flushMicrotasks();
    expect(mockedApi.extremeServiceActionPrepare).toHaveBeenCalledTimes(1);
    expect(mockedApi.extremeServiceActionPrepare).toHaveBeenCalledWith(
      expect.objectContaining({
        serviceId: "svc_b",
        serverId: "srv-b",
        sessionId: "sess-b",
        action: "restart",
      }),
    );
  });

  it("防连点重复触发 + 确认卡允许/拒绝 + 执行后复查与 unverified（结果待核实）", async () => {
    let resolvePrepare!: (d: ServiceActionDecision) => void;
    mockedApi.extremeServiceActionPrepare.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolvePrepare = resolve;
        }),
    );

    const item = makeItem({ serviceId: "svc_01" });
    const list = makeList([item]);
    useExtremeStore.setState({
      workspaceId: "ws-1",
      messages: [
        {
          id: "m1",
          role: "assistant",
          text: "",
          parts: [{ id: "p1", kind: "service-list", taskId: "task-1", list }],
        },
      ],
      serviceDetailTargetByWorkspace: {
        "ws-1": { service: item, nonce: 1 },
      },
    });

    const { holder } = await mount(<ServiceListCard list={list} sessionId="sess-a" />);
    const restartBtn = byTestId(holder, "service-action-svc_01-restart");

    // 连续双击：仅发起一次 prepare
    await act(async () => {
      restartBtn.click();
      restartBtn.click();
    });
    expect(mockedApi.extremeServiceActionPrepare).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolvePrepare({
        kind: "confirm",
        approval: {
          approvalId: "apr-1",
          serviceId: "svc_01",
          serviceName: "api-gateway",
          serviceKind: "docker",
          server: "prod-a",
          serverId: "srv-a",
          sessionId: "sess-a",
          action: "restart",
          risk: "write",
          command: "docker restart c123456789ab",
          summary: "重启 Docker 容器 api-gateway",
          impact: "容器将短暂重启",
          deadline: Date.now() + 60_000,
        },
      });
    });

    const approvalDialog = byTestId(document.body, "service-approval-svc_01");
    expect(approvalDialog.closest('[role="dialog"]')).toBeTruthy();
    expect(approvalDialog.textContent).toContain("docker restart c123456789ab");

    // 场景 A：拒绝
    mockedApi.extremeServiceActionExecute.mockResolvedValueOnce({
      state: "denied",
      message: "已拒绝：重启 Docker 容器 api-gateway",
      detailInvalidated: false,
    } satisfies ServiceActionResult);
    await act(async () => {
      byTestId(document.body, "service-approval-deny-svc_01").click();
    });
    await flushMicrotasks();
    expect(byTestId(holder, "service-row-phase-svc_01").textContent).toContain("已拒绝");
    expect(mockedApi.extremeServiceActionExecute).toHaveBeenCalledWith(
      expect.objectContaining({ approvalId: "apr-1", approved: false }),
    );

    // 场景 B：再次点击 -> 确认 -> 后端返回 unverified（「结果待核实」）并推进详情 nonce
    mockedApi.extremeServiceActionPrepare.mockResolvedValueOnce({
      kind: "confirm",
      approval: {
        approvalId: "apr-2",
        serviceId: "svc_01",
        serviceName: "api-gateway",
        serviceKind: "docker",
        server: "prod-a",
        serverId: "srv-a",
        sessionId: "sess-a",
        action: "restart",
        risk: "write",
        command: "docker restart c123456789ab",
        summary: "重启 Docker 容器 api-gateway",
        impact: "容器将短暂重启",
        deadline: Date.now() + 60_000,
      },
    });
    mockedApi.extremeServiceActionExecute.mockResolvedValueOnce({
      state: "unverified",
      message: "命令已执行但复查连接超时",
      updatedItem: { ...item, status: "restarting", statusText: "Restarting" },
      detailInvalidated: true,
    } satisfies ServiceActionResult);

    await act(async () => {
      byTestId(holder, "service-action-svc_01-restart").click();
    });
    await flushMicrotasks();
    await act(async () => {
      byTestId(document.body, "service-approval-allow-svc_01").click();
    });
    await flushMicrotasks();

    expect(byTestId(holder, "service-row-phase-svc_01").textContent).toContain("结果待核实");
    // 执行结果与状态核查分开显示，未完成时不能写成已成功
    const restartFeedback = byTestId(holder, "service-restart-result-svc_01");
    expect(restartFeedback.textContent).toContain("执行结果：待核实");
    expect(restartFeedback.textContent).toContain("状态核查：重启中");
    expect(useExtremeStore.getState().serviceDetailTargetByWorkspace["ws-1"]?.nonce).toBe(2);
  });

  it("重启成功：分别展示命令执行结果与重启后的状态核查", async () => {
    const item = makeItem({ serviceId: "svc_ok" });
    mockedApi.extremeServiceActionPrepare.mockResolvedValueOnce({
      kind: "confirm",
      approval: {
        approvalId: "apr-ok",
        serviceId: "svc_ok",
        serviceName: "api-gateway",
        serviceKind: "docker",
        server: "prod-a",
        serverId: "srv-a",
        sessionId: "sess-a",
        action: "restart",
        risk: "write",
        command: "docker restart c123456789ab",
        summary: "重启 Docker 容器 api-gateway",
        impact: "容器将短暂重启",
        deadline: Date.now() + 60_000,
      },
    });
    mockedApi.extremeServiceActionExecute.mockResolvedValueOnce({
      state: "succeeded",
      message: "重启 Docker 容器 api-gateway完成（当前状态：Up 1 second）",
      updatedItem: { ...item, status: "running", statusText: "Up 1 second" },
      detailInvalidated: true,
    } satisfies ServiceActionResult);
    useExtremeStore.setState({
      workspaceId: "ws-1",
      serviceDetailTargetByWorkspace: { "ws-1": { service: item, nonce: 1 } },
    });

    const { holder } = await mount(
      <ServiceListCard list={makeList([item])} sessionId="sess-a" />,
    );
    await act(async () => {
      byTestId(holder, "service-action-svc_ok-restart").click();
    });
    await flushMicrotasks();
    await act(async () => {
      byTestId(document.body, "service-approval-allow-svc_ok").click();
    });
    await flushMicrotasks();

    expect(byTestId(holder, "service-row-phase-svc_ok").textContent).toContain("已成功");
    const feedback = byTestId(holder, "service-restart-result-svc_ok");
    expect(feedback.textContent).toContain("重启命令：已执行");
    expect(feedback.textContent).toContain("状态核查：Up 1 second");
  });

  it("重启失败：显示命令执行失败，不伪装成成功", async () => {
    const item = makeItem({ serviceId: "svc_bad" });
    mockedApi.extremeServiceActionPrepare.mockResolvedValueOnce({
      kind: "confirm",
      approval: {
        approvalId: "apr-bad",
        serviceId: "svc_bad",
        serviceName: "api-gateway",
        serviceKind: "docker",
        server: "prod-a",
        serverId: "srv-a",
        sessionId: "sess-a",
        action: "restart",
        risk: "write",
        command: "docker restart c123456789ab",
        summary: "重启 Docker 容器 api-gateway",
        impact: "容器将短暂重启",
        deadline: Date.now() + 60_000,
      },
    });
    mockedApi.extremeServiceActionExecute.mockResolvedValueOnce({
      state: "failed",
      message: "no such container: c123456789ab",
      detailInvalidated: false,
    } satisfies ServiceActionResult);

    const { holder } = await mount(
      <ServiceListCard list={makeList([item])} sessionId="sess-a" />,
    );
    await act(async () => {
      byTestId(holder, "service-action-svc_bad-restart").click();
    });
    await flushMicrotasks();
    await act(async () => {
      byTestId(document.body, "service-approval-allow-svc_bad").click();
    });
    await flushMicrotasks();

    expect(byTestId(holder, "service-row-phase-svc_bad").textContent).toContain("失败");
    const feedback = byTestId(holder, "service-restart-result-svc_bad");
    expect(feedback.textContent).toContain("重启命令：执行失败");
    expect(feedback.textContent).toContain("no such container");
  });

  it("只读模式受限 & 历史记录重开不自动触发操作且需要重新核验", async () => {
    useExtremePermissionsStore.setState({ defaultMode: "readonly", byWorkspace: {} });
    const liveItem = makeItem({ serviceId: "svc_ro" });
    const onOpenDetail = vi.fn();

    const { holder, rerender } = await mount(
      <ServiceListCard list={makeList([liveItem])} sessionId="sess-a" onOpenDetail={onOpenDetail} />,
    );

    const restartBtn = byTestId(holder, "service-action-svc_ro-restart") as HTMLButtonElement;
    expect(restartBtn.disabled).toBe(true);
    expect(restartBtn.title).toContain("只读模式");
    await act(async () => {
      byTestId(holder, "service-detail-btn-svc_ro").click();
    });
    expect(onOpenDetail).toHaveBeenCalledTimes(1);

    // 切回 ask 模式并挂载历史记录：写按钮禁用且出现「重新核验」按钮，且不会自动触发任何命令
    await act(async () => {
      useExtremePermissionsStore.setState({ defaultMode: "ask", byWorkspace: {} });
    });
    const histItem = makeItem({ serviceId: "svc_hist", fromHistory: true });
    await rerender(<ServiceListCard list={makeList([histItem])} sessionId="sess-a" />);

    expect(mockedApi.extremeServiceActionPrepare).not.toHaveBeenCalled();
    expect(mockedApi.extremeServiceActionExecute).not.toHaveBeenCalled();
    expect((byTestId(holder, "service-action-svc_hist-restart") as HTMLButtonElement).disabled).toBe(
      true,
    );

    mockedApi.extremeServiceReverify.mockResolvedValueOnce({
      ...histItem,
      fromHistory: false,
      statusText: "Up 5 minutes",
    });
    await act(async () => {
      byTestId(holder, "service-reverify-btn-svc_hist").click();
    });
    await flushMicrotasks();
    expect(mockedApi.extremeServiceReverify).toHaveBeenCalledTimes(1);
  });

  it("重新核验只使用服务自己那台服务器的连接，不借用当前会话", async () => {
    /*
     * 页面当前连接是 sess-a（prod-a），卡片里的服务属于 prod-b（sess-b）。
     * 用页面会话去核验会把动作发到另一台机器上 —— 这里必须用 sess-b。
     */
    useExtremeStore.setState({
      connections: { "srv-a": { sessionId: "sess-a", host: "prod-a" } },
    });
    const other = makeItem({
      serviceId: "svc_other",
      serverId: "srv-b",
      serverName: "prod-b",
      sessionId: "sess-b",
      fromHistory: true,
    });
    mockedApi.extremeServiceReverify.mockResolvedValueOnce({
      ...other,
      fromHistory: false,
    });
    const { holder } = await mount(
      <ServiceListCard
        list={makeList([other], { serverId: "srv-b", serverName: "prod-b", sessionId: "sess-b" })}
        sessionId="sess-a"
      />,
    );

    await act(async () => {
      byTestId(holder, "service-reverify-btn-svc_other").click();
    });
    await flushMicrotasks();
    expect(mockedApi.extremeServiceReverify).toHaveBeenCalledWith(
      expect.objectContaining({ sessionId: "sess-b" }),
    );

    // 那台服务器重连过：用最新的连接，而不是记录里的旧会话或页面会话。
    await act(async () => {
      useExtremeStore.setState({
        connections: {
          "srv-a": { sessionId: "sess-a", host: "prod-a" },
          "srv-b": { sessionId: "sess-b2", host: "prod-b" },
        },
      });
    });
    mockedApi.extremeServiceReverify.mockResolvedValueOnce({
      ...other,
      fromHistory: false,
    });
    await act(async () => {
      byTestId(holder, "service-reverify-btn-svc_other").click();
    });
    await flushMicrotasks();
    expect(mockedApi.extremeServiceReverify).toHaveBeenLastCalledWith(
      expect.objectContaining({ sessionId: "sess-b2" }),
    );
    await act(async () => {
      useExtremeStore.setState({ connections: {} });
    });
  });

  it("窄窗口优先保留「详情」，其余操作收进更多菜单", async () => {
    const callbacks: ResizeObserverCallback[] = [];
    class MockRO {
      constructor(cb: ResizeObserverCallback) {
        callbacks.push(cb);
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }
    vi.stubGlobal("ResizeObserver", MockRO);

    const { holder } = await mount(
      <ServiceListCard list={makeList([makeItem({ serviceId: "svc_narrow" })])} sessionId="sess-a" />,
    );
    await act(async () => {
      callbacks.forEach((cb) =>
        cb([{ contentRect: { width: 420 } } as ResizeObserverEntry], {} as ResizeObserver),
      );
    });

    expect(byTestId(holder, "service-detail-btn-svc_narrow")).toBeTruthy();
    expect(queryTestId(holder, "service-action-svc_narrow-restart")).toBeNull();

    await act(async () => {
      byTestId(holder, "service-more-btn-svc_narrow").click();
    });
    expect(byTestId(holder, "service-menu-action-svc_narrow-restart")).toBeTruthy();
    expect(byTestId(holder, "service-menu-action-svc_narrow-stop")).toBeTruthy();
  });

  it("右侧服务详情：切换服务忽略迟到响应、展示脱敏配置与远程文件入口、挂入 WorkspacePanel 标签", async () => {
    let resolveA!: (payload: ServiceDetailPayload) => void;
    let resolveB!: (payload: ServiceDetailPayload) => void;

    const svcA = makeItem({
      serviceId: "svc_a",
      name: "svc-alpha",
      serverName: "prod-a",
      sessionId: "sess-a",
    });
    const svcB = makeItem({
      serviceId: "svc_b",
      name: "svc-beta",
      serverName: "prod-b",
      sessionId: "sess-b",
    });

    mockedApi.extremeServiceDetail
      .mockImplementationOnce(() => new Promise((r) => { resolveA = r; }))
      .mockImplementationOnce(() => new Promise((r) => { resolveB = r; }));

    const onOpenRemotePath = vi.fn();
    const makePanel = (target: { service: ServiceListItem; nonce: number }) => (
      <WorkspacePanel
        sessionId="sess-b"
        serverName="prod-b"
        view="split"
        width={420}
        tab="services"
        tabs={["files", "services"]}
        terminalTab="output"
        onTabChange={vi.fn()}
        onOpenPaneTab={vi.fn()}
        onCloseTab={vi.fn()}
        onTerminalTabChange={vi.fn()}
        onWidthChange={vi.fn()}
        onOuterDragStart={vi.fn()}
        onDraggingChange={vi.fn()}
        onCollapse={vi.fn()}
        onExpand={vi.fn()}
        onRestore={vi.fn()}
        files={<div />}
        output={<div />}
        manual={<div />}
        logs={<div />}
        changes={<div />}
        browser={<div />}
        attachments={[]}
        selectedIds={[]}
        onSelectedChange={vi.fn()}
        onPreviewAttachment={vi.fn()}
        onRetryAttachment={vi.fn()}
        onRemoveAttachment={vi.fn()}
        onOpenRemotePath={onOpenRemotePath}
        runLabel="空闲"
        steps={[]}
        onFocusStep={vi.fn()}
        outputCount={0}
        services={
          <ServiceDetailPane
            target={target}
            fallbackSessionId={target.service.sessionId}
            onOpenRemotePath={onOpenRemotePath}
          />
        }
      />
    );

    const { holder, rerender } = await mount(makePanel({ service: svcA, nonce: 1 }));
    // 切换到服务 B，服务 A 的请求仍在飞行中
    await rerender(makePanel({ service: svcB, nonce: 2 }));

    // 服务 B 先返回
    await act(async () => {
      resolveB({
        type: "service-detail.v1",
        serviceId: "svc_b",
        serverName: "prod-b",
        serverId: "srv-b",
        sessionId: "sess-b",
        kind: "nginx_site",
        name: "svc-beta",
        status: "running",
        statusText: "active (running)",
        fetchedAt: Date.now(),
        sections: [
          {
            kind: "overview",
            title: "基本信息",
            state: "ok",
            fields: [{ label: "所属服务器", value: "prod-b" }],
          },
          {
            kind: "config-files",
            title: "配置文件",
            state: "ok",
            items: [
              {
                label: "主配置",
                path: "/etc/nginx/conf.d/beta.conf",
                redacted: true,
                content:
                  "server_name beta.example.com;\nproxy_set_header Authorization [REDACTED];",
              },
            ],
          },
          {
            kind: "logs",
            title: "最近日志",
            state: "unread",
            reason: "当前未拉取日志",
          },
        ],
      });
    });

    // 服务 A 迟到返回：必须被忽略，不能覆盖服务 B
    await act(async () => {
      resolveA({
        type: "service-detail.v1",
        serviceId: "svc_a",
        serverName: "prod-a",
        serverId: "srv-a",
        sessionId: "sess-a",
        kind: "docker",
        name: "svc-alpha",
        status: "running",
        statusText: "Up 1h",
        fetchedAt: Date.now(),
        sections: [
          {
            kind: "overview",
            title: "基本信息",
            state: "ok",
            fields: [{ label: "所属服务器", value: "prod-a" }],
          },
        ],
      });
    });
    await flushMicrotasks();

    const pane = byTestId(holder, "service-detail-pane");
    expect(pane.getAttribute("data-service-id")).toBe("svc_b");
    expect(pane.textContent).toContain("svc-beta");
    expect(pane.textContent).not.toContain("svc-alpha");
    expect(pane.textContent).toContain("已脱敏");
    expect(pane.textContent).toContain("未读取");

    // 展开脱敏配置预览并点击打开远程文件
    const buttons = Array.from(pane.querySelectorAll("button"));
    const expandBtn = buttons.find((b) => b.textContent?.includes("主配置"));
    expect(expandBtn).toBeTruthy();
    await act(async () => {
      expandBtn!.click();
    });
    expect(pane.textContent).toContain("[REDACTED]");

    const openFileBtn = buttons.find((b) => b.textContent?.includes("打开文件"));
    expect(openFileBtn).toBeTruthy();
    await act(async () => {
      openFileBtn!.click();
    });
    expect(onOpenRemotePath).toHaveBeenCalledWith("/etc/nginx/conf.d/beta.conf");
  });

  it("opens the host mount, project directory and unread config at their exact paths", async () => {
    const service = makeItem({ serviceId: "svc_paths", kind: "compose" });
    const open = vi.fn();
    mockedApi.extremeServiceDetail.mockResolvedValueOnce({
      type: "service-detail.v1",
      serviceId: service.serviceId,
      serverName: service.serverName,
      sessionId: service.sessionId,
      kind: service.kind,
      name: service.name,
      status: "running",
      statusText: "running",
      fetchedAt: Date.now(),
      sections: [
        { kind: "overview", title: "概览", fields: [{ label: "项目目录", value: "/opt/project" }] },
        { kind: "mounts", title: "挂载", fields: [{ label: "bind", value: "/opt/dist → /usr/share/nginx/html" }] },
        { kind: "config-files", title: "配置", items: [
          { label: "Compose 配置", path: "/opt/docker-compose.yml", state: "unread" },
          { label: "未定位的配置", path: "../unknown.yml", state: "unavailable" },
        ] },
      ],
    });
    const { holder } = await mount(<ServiceDetailPane target={{ service, nonce: 1 }} fallbackSessionId={null} onOpenRemotePath={open} />);
    await flushMicrotasks();
    const button = (label: string) => [...holder.querySelectorAll("button")].find((item) => item.textContent?.trim() === label);
    expect(button("/usr/share/nginx/html")).toBeUndefined();
    expect(button("未定位的配置")).toBeUndefined();
    await act(async () => {
      button("/opt/dist")!.click();
      button("/opt/project")!.click();
      button("Compose 配置")!.click();
    });
    expect(open.mock.calls).toEqual([["/opt/dist"], ["/opt/project"], ["/opt/docker-compose.yml"]]);
  });

  it("英文界面：后端生成的分组标题、字段名与空状态说明跟随语言", async () => {
    await i18n.changeLanguage("en");
    const service = makeItem({
      serviceId: "svc_en",
      kind: "compose",
      name: "bls-db",
      statusText: "Up 5 minutes",
    });
    mockedApi.extremeServiceDetail.mockResolvedValueOnce({
      type: "service-detail.v1",
      serviceId: "svc_en",
      serverName: "prod-a",
      serverId: "srv-a",
      sessionId: "sess-a",
      kind: "compose",
      name: "bls-db",
      status: "running",
      statusText: "Up 5 minutes",
      fetchedAt: Date.now(),
      sections: [
        {
          kind: "overview",
          title: "概览",
          state: "ok",
          fields: [
            { label: "Compose 项目", value: "bls" },
            { label: "镜像 (mysql)", value: "mysql:8.4" },
            { label: "重启策略", value: "无" },
          ],
        },
        {
          kind: "ports",
          title: "端口",
          state: "unavailable",
          reason: "未暴露宿主机端口",
        },
        {
          kind: "config-files",
          title: "配置",
          state: "unread",
          reason: "安全摘要已隐藏环境变量与启动命令；可查看挂载路径中的配置文件",
        },
      ],
    } as ServiceDetailPayload);

    const { holder } = await mount(
      <ServiceDetailPane
        target={{ service, nonce: 1 }}
        fallbackSessionId="sess-a"
        onOpenRemotePath={vi.fn()}
      />,
    );
    await flushMicrotasks();

    const pane = byTestId(holder, "service-detail-pane");
    expect(pane.textContent).toContain("Overview");
    expect(pane.textContent).toContain("Ports");
    expect(pane.textContent).toContain("Configuration");
    expect(pane.textContent).toContain("Compose project");
    // 复合字段名只翻译前缀，镜像名保持真实值。
    expect(pane.textContent).toContain("Image (mysql)");
    expect(pane.textContent).toContain("mysql:8.4");
    expect(pane.textContent).toContain("None");
    expect(pane.textContent).toContain("No host ports exposed");
    expect(pane.textContent).toContain(
      "The safe summary hides environment variables and the start command",
    );
    expect(pane.textContent).not.toContain("概览");
    expect(pane.textContent).not.toContain("未暴露宿主机端口");
  });

  it("重复服务表兜底去重：仅省略同轮同批服务且无新增字段的 Markdown 表，保留结论/检测表/对比表与无服务卡时的表格", async () => {
    const fourContainers = [
      makeItem({
        serviceId: "svc_1",
        kind: "compose",
        name: "bls-web",
        target: { kind: "compose", project: "bls", service: "web", containerId: "aaa111222333" },
      }),
      makeItem({
        serviceId: "svc_2",
        kind: "compose",
        name: "bls-api",
        target: { kind: "compose", project: "bls", service: "api", containerId: "bbb111222333" },
      }),
      makeItem({
        serviceId: "svc_3",
        kind: "compose",
        name: "bls-redis",
        target: { kind: "compose", project: "bls", service: "redis", containerId: "ccc111222333" },
      }),
      makeItem({
        serviceId: "svc_4",
        kind: "compose",
        name: "bls-db",
        target: { kind: "compose", project: "bls", service: "db", containerId: "ddd111222333" },
      }),
    ];
    const list = makeList(fourContainers);

    const dupMarkdown = [
      "| 容器 | 类型 | 运行状态 | 镜像 / 端口 |",
      "| --- | --- | --- | --- |",
      "| bls-web | Compose | running | nginx:1.25 · 80->80 |",
      "| bls-api | Compose | running | node:20 · 8080->8080 |",
      "| bls-redis | Compose | running | redis:7 |",
      "| bls-db | Compose | running | postgres:16 |",
      "",
      "4 个容器均在运行，属于同一个 Compose 项目。业务接口和证书有效期尚未验证。",
    ].join("\n");

    // 1. 同一轮存在服务卡且表格重复列这 4 个容器：省略重复表格，保留下方结论
    const { holder } = await mount(
      <MessageList
        messages={[
          {
            id: "m-dup",
            role: "assistant",
            text: dupMarkdown,
            parts: [
              { id: "p-svc", kind: "service-list", taskId: "task-1", list },
              { id: "p-text", kind: "text", text: dupMarkdown },
            ],
          },
        ]}
        asking={false}
        attachments={[]}
        tasks={{}}
        sessionId="sess-a"
        onPreview={vi.fn()}
      />,
    );
    expect(byTestId(holder, "service-list-card")).toBeTruthy();
    expect(queryTestId(holder, "reply-table")).toBeNull();
    expect(holder.textContent).toContain("4 个容器均在运行，属于同一个 Compose 项目");

    // 2. 带新增检测字段（HTTP 探测 / 证书剩余天数）的表格必须保留
    const checkTable = [
      "| 容器 | 运行状态 | HTTP 探测 | 证书剩余天数 |",
      "| --- | --- | --- | --- |",
      "| bls-web | running | 200 OK | 68 天 |",
      "| bls-api | running | 200 OK | — |",
    ].join("\n");
    expect(stripDuplicateServiceTables(checkTable, [list])).toBe(checkTable);

    // 3. 普通对比表必须保留
    const compareTable = [
      "| 配置项 | 变更前 | 变更后 |",
      "| --- | --- | --- |",
      "| worker_connections | 1024 | 4096 |",
    ].join("\n");
    expect(stripDuplicateServiceTables(compareTable, [list])).toBe(compareTable);

    // 4. 服务卡未生成时（serviceLists 为空），Markdown 服务表必须保留
    expect(stripDuplicateServiceTables(dupMarkdown, [])).toBe(dupMarkdown);
  });

  it("服务卡分开统计运行、启用和未知，搜索与列表缩短后仍能清除筛选", async () => {
    const items = (["running", "running", "failed", "unknown", "enabled", "restarting"] as const)
      .map((status, index) => makeItem({ serviceId: "demo-" + index, name: "demo-" + index, status, statusText: status }));
    const list = makeList(items);
    const { holder, rerender } = await mount(<ServiceListCard list={list} />);
    const filter = (key: string) => byTestId(holder, "service-filter-" + key);
    await act(async () => filter("running").click());
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(2);
    expect(filter("running").textContent).toContain("2");
    expect(filter("enabled").textContent).toContain("1");
    expect(filter("restarting").textContent).toContain("1");
    const input = holder.querySelector<HTMLInputElement>('input[aria-label="搜索服务"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "demo-3");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(filter("all").textContent).toContain("1");
    expect(filter("unknown").textContent).toContain("1");
    expect(filter("running").textContent).toContain("0");
    await act(async () => filter("unknown").click());
    expect(holder.querySelector('[role="listitem"]')?.getAttribute("data-service-id")).toBe("demo-3");
    await rerender(<ServiceListCard list={{ ...list, items: items.slice(0, 2) }} />);
    expect(filter("unknown").getAttribute("aria-pressed")).toBe("true");
    await act(async () => byTestId(holder, "service-filter-clear").click());
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(2);
    expect(mockedApi.extremeServiceActionPrepare).not.toHaveBeenCalled();
    expect(mockedApi.extremeServiceActionExecute).not.toHaveBeenCalled();
  });

  it("服务卡列表缩短时仍能退出原来的异常筛选", async () => {
    const items = Array.from({ length: 6 }, (_, i) => makeItem({ serviceId: "demo-" + i, status: i ? "running" : "failed" }));
    const { holder, rerender } = await mount(<ServiceListCard list={makeList(items)} />);
    await act(async () => byTestId(holder, "service-filter-issue").click());
    await rerender(<ServiceListCard list={makeList(items.slice(1))} />);
    expect(byTestId(holder, "service-filter-issue").getAttribute("aria-pressed")).toBe("true");
    await act(async () => byTestId(holder, "service-filter-all").click());
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(5);
  });

  it("从新标签查看服务详情时高亮正确的服务器，切走便取消高亮", async () => {
    const item = makeItem();
    useExtremeStore.setState({
      paneView: "split", paneTab: "services:00000000-0000-4000-8000-000000000002",
      serviceDetailTargetByWorkspace: { "ws-1": { service: item, nonce: 1 } },
    });
    const { holder } = await mount(<ServiceListCard list={makeList([item])} />);
    const selected = () => holder.querySelector('[role="listitem"]')?.getAttribute("data-selected");
    expect(selected()).toBe("true");
    act(() => useExtremeStore.setState({
      paneTab: "services", serviceDetailTargetByWorkspace: {
        "ws-1": { service: { ...item, serverId: "srv-b" }, nonce: 2 },
      },
    }));
    expect(selected()).toBeNull();
    act(() => useExtremeStore.setState({
      paneTab: "files", serviceDetailTargetByWorkspace: { "ws-1": { service: item, nonce: 3 } },
    }));
    expect(selected()).toBeNull();
  });

  it("服务操作菜单只响应当前行，按 Esc 还原焦点，点击卡内其他区域或过滤后不残留", async () => {
    const items = Array.from({ length: 7 }, (_, i) => makeItem({
      serviceId: "svc-" + i, name: "row-" + i, kind: "systemd",
      target: { kind: "systemd", unit: "demo-" + i + ".service" },
    }));
    const { holder } = await mount(<ServiceListCard list={makeList(items)} sessionId="sess-a" />);
    const more = byTestId(holder, "service-more-btn-svc-0");
    const menu = () => holder.querySelector<HTMLElement>('[role="menu"]');
    const search = holder.querySelector<HTMLInputElement>('input[aria-label="搜索服务"]')!;
    await act(async () => more.click());
    expect(menu()).toBeTruthy();
    await act(async () => {
      search.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    });
    expect(menu()).toBeNull();
    await act(async () => more.click());
    await act(async () => search.focus());
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(search);
    more.focus();
    const key = (target: Element, value: string) => act(async () => {
      target.dispatchEvent(new KeyboardEvent("keydown", { key: value, bubbles: true, cancelable: true }));
    });
    await key(more, "ArrowDown");
    const actions = holder.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)');
    expect(actions.length).toBeGreaterThan(1);
    expect(document.activeElement).toBe(actions[0]);
    await key(actions[0], "ArrowUp");
    expect(document.activeElement).toBe(actions[actions.length - 1]);
    await key(document.activeElement!, "Escape");
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(more);
    await act(async () => more.click());
    await act(async () => byTestId(holder, "service-filter-issue").click());
    await act(async () => byTestId(holder, "service-filter-all").click());
    expect(menu()).toBeNull();
    expect(mockedApi.extremeServiceActionPrepare).not.toHaveBeenCalled();
    expect(mockedApi.extremeServiceActionExecute).not.toHaveBeenCalled();
  });

  it("长列表支持搜索与状态筛选、右栏当前选中行高亮，以及「查看日志」直达日志标签", async () => {
    const items = Array.from({ length: 6 }, (_, i) =>
      makeItem({
        serviceId: `svc_0${i + 1}`,
        kind: i === 0 ? "systemd" : "docker",
        name: i === 5 ? "failed-worker" : i === 0 ? "mysql.service" : `app-service-${i + 1}`,
        status: i === 5 ? "failed" : "running",
        statusText: i === 5 ? "Exited (1)" : "Up 2 hours",
        target:
          i === 0
            ? { kind: "systemd", unit: "mysql.service" }
            : {
                kind: "docker",
                containerId: `cid00000000${i + 1}`,
                containerName: i === 5 ? "failed-worker" : `app-service-${i + 1}`,
              },
      }),
    );
    const list = makeList(items);
    useExtremeStore.setState({
      workspaceId: "ws-1",
      paneView: "split",
      paneTab: "services",
      serviceDetailTargetByWorkspace: {
        "ws-1": { service: items[0], nonce: 1 },
      },
    });

    const { holder } = await mount(<ServiceListCard list={list} sessionId="sess-a" />);

    // 1. 超过 6 条展示轻量筛选栏，且当前在右栏查看的行有 data-selected="true"
    expect(byTestId(holder, "service-list-filter-bar")).toBeTruthy();
    const firstRow = holder.querySelector('[data-service-id="svc_01"]')!;
    expect(firstRow.getAttribute("data-selected")).toBe("true");

    // 2. 切到「异常/停止」只剩 failed-worker
    await act(async () => {
      byTestId(holder, "service-filter-issue").click();
    });
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(1);
    expect(holder.textContent).toContain("failed-worker");

    // 3. 切回「全部」，通过菜单点「查看日志」直达右栏 logs 标签并写入 journald logSource
    await act(async () => {
      byTestId(holder, "service-filter-all").click();
    });
    await act(async () => {
      byTestId(holder, "service-more-btn-svc_01").click();
    });
    await act(async () => {
      byTestId(holder, "service-menu-action-svc_01-view_logs").click();
    });
    const state = useExtremeStore.getState();
    expect(state.paneTab).toBe("logs");
    expect(state.logSourceByWorkspace["ws-1"]).toMatchObject({
      kind: "journal",
      unit: "mysql.service",
    });
  });

  it("右侧服务详情：Docker bind(rw) 挂载可点击、单配置默认展开、提供快捷操作条与实时日志入口", async () => {
    const svc = makeItem({
      serviceId: "svc_docker_1",
      name: "bls-nginx",
      target: { kind: "docker", containerId: "abc123def456", containerName: "bls-nginx" },
    });
    mockedApi.extremeServiceDetail.mockResolvedValueOnce({
      type: "service-detail.v1",
      serviceId: "svc_docker_1",
      workspaceId: "ws-1",
      serverId: "srv-a",
      serverName: "prod-a",
      sessionId: "sess-a",
      name: "bls-nginx",
      kind: "docker",
      status: "running",
      statusText: "running",
      fetchedAt: Date.now(),
      sections: [
        {
          kind: "mounts",
          title: "挂载",
          state: "ok",
          fields: [
            { label: "bind (rw)", value: "/opt/nginx/conf.d → /etc/nginx/conf.d", mono: true },
          ],
          items: [],
        },
        {
          kind: "config-files",
          title: "配置",
          state: "ok",
          fields: [],
          items: [
            {
              label: "挂载配置 (/etc/nginx/nginx.conf)",
              path: "/opt/nginx/nginx.conf",
              readable: true,
              content: "worker_processes auto;",
              redacted: false,
              state: "ok",
            },
          ],
        },
        {
          kind: "logs",
          title: "日志",
          state: "ok",
          fields: [{ label: "来源", value: "docker logs bls-nginx", mono: true }],
          items: [],
        },
      ],
    } satisfies ServiceDetailPayload);

    const onOpenRemotePath = vi.fn();
    const onOpenLogs = vi.fn();
    const { holder } = await mount(
      <ServiceDetailPane
        target={{ service: svc, nonce: 1, focusSection: "config" }}
        fallbackSessionId="sess-a"
        onOpenRemotePath={onOpenRemotePath}
        onOpenLogs={onOpenLogs}
      />,
    );
    await flushMicrotasks();

    // 快捷操作条存在重启/停止/实时日志
    expect(byTestId(holder, "service-detail-quick-actions")).toBeTruthy();
    expect(byTestId(holder, "service-detail-action-restart")).toBeTruthy();
    await act(async () => {
      byTestId(holder, "service-detail-open-logs").click();
    });
    expect(onOpenLogs).toHaveBeenCalledWith({
      kind: "docker",
      container: "bls-nginx",
      label: "bls-nginx",
    });

    // Docker 的 `bind (rw)` 宿主机路径可点击打开远程文件
    const mountBtn = Array.from(holder.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("/opt/nginx/conf.d"),
    );
    expect(mountBtn).toBeTruthy();
    await act(async () => mountBtn!.click());
    expect(onOpenRemotePath).toHaveBeenCalledWith("/opt/nginx/conf.d");

    // 仅有一份可读配置时自动展开预览内容，且有复制按钮
    expect(holder.textContent).toContain("worker_processes auto;");
    expect(holder.querySelector('button[aria-label="复制配置内容"]')).toBeTruthy();
  });

  it("未确认管理方式的服务：只提供「检查」，重启禁用并说明目标待确认", async () => {
    const unknownItem = makeItem({
      serviceId: "svc_minio_1",
      kind: "unknown",
      name: "minio",
      status: "running",
      statusText: "检测到进程",
      summary: "监听 9000、9001 端口",
      managedLabel: "进程 · 待确认",
      configPaths: ["/etc/minio/minio.conf"],
      ports: ["9000/tcp", "9001/tcp"],
      evidence: ["ps aux", "ss -tlnp"],
      target: { kind: "unknown", identifier: "minio", detail: "进程运行中，尚未确认服务管理器" },
      actions: [{ action: "detail", risk: "read", enabled: true }],
    });

    let resolveCheck!: (value: unknown) => void;
    const onAskServiceIntent = vi.fn(
      (_prompt: string) =>
        new Promise<unknown>((resolve) => {
          resolveCheck = resolve;
        }),
    );
    const { holder, rerender } = await mount(
      <ServiceListCard
        list={makeList([unknownItem])}
        sessionId="sess-a"
        onAskServiceIntent={onAskServiceIntent}
      />,
    );

    // 已取得的路径 / 端口 / 证据照常展示
    expect(holder.textContent).toContain("进程 · 待确认");
    expect(holder.textContent).toContain("/etc/minio/minio.conf");
    expect(holder.textContent).toContain("9000/tcp, 9001/tcp");
    expect(holder.textContent).toContain("ps aux · ss -tlnp");
    expect(byTestId(holder, "service-detail-btn-svc_minio_1").textContent).toContain("详情");

    const inspectBtn = byTestId(holder, "service-ai-inspect-svc_minio_1") as HTMLButtonElement;
    const restartBtn = byTestId(holder, "service-ai-restart-svc_minio_1") as HTMLButtonElement;
    expect(inspectBtn.textContent).toContain("检查");
    expect(restartBtn.textContent).toContain("重启");
    // 目标未确认：不能直接重启，按钮说明原因
    expect(restartBtn.disabled).toBe(true);
    expect(restartBtn.title).toContain("重启目标待确认");
    // 目标未确认的文字引导不依赖 disabled 按钮的 tooltip
    expect(byTestId(holder, "service-target-hint-svc_minio_1").textContent).toContain(
      "重启目标待确认",
    );

    // 检查：点击后进入「检查中」，等这一轮结束后收敛为「检查完成」
    await act(async () => {
      inspectBtn.click();
    });
    expect(onAskServiceIntent).toHaveBeenCalledTimes(1);
    expect(onAskServiceIntent.mock.calls[0][0]).toContain("只读检查");
    expect(onAskServiceIntent.mock.calls[0][0]).toContain("prod-a");
    expect(onAskServiceIntent.mock.calls[0][0]).toContain("minio");
    expect(byTestId(holder, "service-row-phase-svc_minio_1").textContent).toContain("检查中");

    await act(async () => {
      restartBtn.click();
    });
    expect(onAskServiceIntent).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveCheck(true);
    });
    await flushMicrotasks();
    expect(byTestId(holder, "service-row-phase-svc_minio_1").textContent).toContain("检查完成");

    // 只读模式：「检查」仍可用，「重启」仍因目标未确认而禁用
    await act(async () => {
      useExtremePermissionsStore.setState({ defaultMode: "readonly", byWorkspace: {} });
    });
    await rerender(
      <ServiceListCard
        list={makeList([unknownItem])}
        sessionId="sess-a"
        onAskServiceIntent={onAskServiceIntent}
      />,
    );
    expect(
      (byTestId(holder, "service-ai-inspect-svc_minio_1") as HTMLButtonElement).disabled,
    ).toBe(false);
    expect(
      (byTestId(holder, "service-ai-restart-svc_minio_1") as HTMLButtonElement).disabled,
    ).toBe(true);

    // 服务器断开：检查也不给"看似可点但无反应"的按钮，并说明连接状态
    await rerender(
      <ServiceListCard
        list={makeList([{ ...unknownItem, sessionId: "" }])}
        sessionId=""
        onAskServiceIntent={onAskServiceIntent}
      />,
    );
    const offlineCheck = byTestId(holder, "service-ai-inspect-svc_minio_1") as HTMLButtonElement;
    expect(offlineCheck.disabled).toBe(true);
    expect(offlineCheck.title).toContain("连接已断开");
  });

  it("检查失败：保留可理解的原因，不把失败写成成功", async () => {
    const unknownItem = makeItem({
      serviceId: "svc_fail",
      kind: "unknown",
      name: "worker",
      status: "unknown",
      statusText: "待确认",
      managedLabel: "待确认",
      target: { kind: "unknown", identifier: "worker" },
      actions: [{ action: "detail", risk: "read", enabled: true }],
    });
    const onAskServiceIntent = vi.fn((_prompt: string) =>
      Promise.reject(new Error("连接中断，检查未完成")),
    );
    const { holder } = await mount(
      <ServiceListCard
        list={makeList([unknownItem])}
        sessionId="sess-a"
        onAskServiceIntent={onAskServiceIntent}
      />,
    );

    // 状态胶囊说明"待确认"的是运行状态，而不是整个服务不可用
    expect(holder.textContent).toContain("运行状态待确认");

    await act(async () => {
      byTestId(holder, "service-ai-inspect-svc_fail").click();
    });
    await flushMicrotasks();

    expect(byTestId(holder, "service-row-phase-svc_fail").textContent).toContain("失败");
    expect(holder.textContent).toContain("连接中断，检查未完成");
    // 失败后仍能打开详情
    expect(byTestId(holder, "service-detail-btn-svc_fail")).toBeTruthy();
  });

  it("右侧服务详情：未适配服务展示待确认运行方式、验证来源与脱敏配置，并支持点击交给 AI 核查", async () => {
    const unknownItem = makeItem({
      serviceId: "svc_frps_1",
      kind: "unknown",
      name: "frps",
      status: "running",
      statusText: "检测到进程",
      summary: "内网穿透服务",
      managedLabel: "待确认",
      configPaths: ["/opt/frp/frps.toml"],
      ports: ["7000/tcp"],
      evidence: ["ss -tlnp", "进程启动参数"],
      target: { kind: "unknown", identifier: "frps" },
      actions: [{ action: "detail", risk: "read", enabled: true }],
    });
    const frpsDetail = {
      type: "service-detail.v1",
      serviceId: "svc_frps_1",
      workspaceId: "ws-1",
      serverId: "srv-a",
      serverName: "prod-a",
      sessionId: "sess-a",
      name: "frps",
      kind: "unknown",
      status: "running",
      statusText: "检测到进程",
      fetchedAt: Date.now(),
      sections: [
        {
          kind: "overview",
          title: "概览",
          state: "ok",
          fields: [
            { label: "运行方式", value: "待确认", state: "ok", mono: false },
            { label: "验证来源", value: "ss -tlnp · 进程启动参数", state: "ok", mono: false },
          ],
          items: [],
        },
        {
          kind: "config-files",
          title: "配置",
          state: "ok",
          fields: [],
          items: [
            {
              label: "frps.toml",
              path: "/opt/frp/frps.toml",
              source: "已核验配置",
              readable: true,
              content: "bindPort = 7000",
              redacted: false,
              state: "ok",
            },
          ],
        },
      ],
    } satisfies ServiceDetailPayload;
    // 首次打开和检查结束后的自动刷新各读取一次。
    mockedApi.extremeServiceDetail.mockResolvedValueOnce(frpsDetail).mockResolvedValueOnce(frpsDetail);

    const onOpenRemotePath = vi.fn();
    const onAskServiceIntent = vi.fn();
    const { holder } = await mount(
      <ServiceDetailPane
        target={{ service: unknownItem, nonce: 1, focusSection: "config" }}
        fallbackSessionId="sess-a"
        onOpenRemotePath={onOpenRemotePath}
        onAskServiceIntent={onAskServiceIntent}
      />,
    );
    await flushMicrotasks();

    expect(holder.textContent).toContain("待确认");
    expect(holder.textContent).toContain("ss -tlnp · 进程启动参数");
    expect(holder.textContent).toContain("bindPort = 7000");

    const openFileBtn = Array.from(holder.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("打开文件"),
    );
    expect(openFileBtn).toBeTruthy();
    await act(async () => openFileBtn!.click());
    expect(onOpenRemotePath).toHaveBeenCalledWith("/opt/frp/frps.toml");

    // 检查 / 重启都按操作本身命名；重启在目标确认前不可用
    const checkBtn = byTestId(holder, "service-detail-ai-inspect") as HTMLButtonElement;
    const restartBtn = byTestId(holder, "service-detail-ai-restart") as HTMLButtonElement;
    expect(checkBtn.textContent).toContain("检查");
    expect(restartBtn.textContent).toContain("重启");
    expect(restartBtn.disabled).toBe(true);
    expect(restartBtn.title).toContain("重启目标待确认");

    await act(async () => {
      checkBtn.click();
    });
    await flushMicrotasks();
    expect(onAskServiceIntent).toHaveBeenCalledTimes(1);
    expect(onAskServiceIntent.mock.calls[0][0]).toContain("只读检查");
    expect(onAskServiceIntent.mock.calls[0][0]).toContain("frps");
    expect(holder.textContent).toContain("检查完成");
    expect(mockedApi.extremeServiceDetail).toHaveBeenCalledTimes(2);
  });

  it("服务详情：服务器未连接时检查与重启都禁用并说明连接状态", async () => {
    const offline = makeItem({
      serviceId: "svc_off",
      kind: "unknown",
      name: "offline-svc",
      sessionId: "",
      target: { kind: "unknown", identifier: "offline-svc" },
      actions: [{ action: "detail", risk: "read", enabled: true }],
    });
    mockedApi.extremeServiceDetail.mockResolvedValueOnce({
      type: "service-detail.v1",
      serviceId: "svc_off",
      workspaceId: "ws-1",
      serverId: "srv-a",
      serverName: "prod-a",
      sessionId: "",
      name: "offline-svc",
      kind: "unknown",
      status: "unknown",
      statusText: "待确认",
      fetchedAt: Date.now(),
      sections: [],
    } satisfies ServiceDetailPayload);

    const { holder } = await mount(
      <ServiceDetailPane
        target={{ service: offline, nonce: 1 }}
        fallbackSessionId={null}
        onOpenRemotePath={() => undefined}
        onAskServiceIntent={vi.fn()}
      />,
    );
    await flushMicrotasks();

    const checkBtn = byTestId(holder, "service-detail-ai-inspect") as HTMLButtonElement;
    const restartBtn = byTestId(holder, "service-detail-ai-restart") as HTMLButtonElement;
    expect(checkBtn.disabled).toBe(true);
    expect(checkBtn.title).toContain("连接已断开");
    expect(restartBtn.disabled).toBe(true);
    expect(restartBtn.title).toContain("连接已断开");
  });

  it("服务详情：重启后分别显示命令执行结果与状态核查", async () => {
    const svc = makeItem({ serviceId: "svc_detail_restart" });
    mockedApi.extremeServiceDetail.mockResolvedValue({
      type: "service-detail.v1",
      serviceId: "svc_detail_restart",
      workspaceId: "ws-1",
      serverId: "srv-a",
      serverName: "prod-a",
      sessionId: "sess-a",
      name: "api-gateway",
      kind: "docker",
      status: "running",
      statusText: "Up 2 hours",
      fetchedAt: Date.now(),
      sections: [],
    } satisfies ServiceDetailPayload);
    mockedApi.extremeServiceActionPrepare.mockResolvedValueOnce({
      kind: "confirm",
      approval: {
        approvalId: "apr-detail",
        serviceId: "svc_detail_restart",
        serviceName: "api-gateway",
        serviceKind: "docker",
        server: "prod-a",
        serverId: "srv-a",
        sessionId: "sess-a",
        action: "restart",
        risk: "write",
        command: "docker restart c123456789ab",
        summary: "重启 Docker 容器 api-gateway",
        impact: "容器将短暂重启",
        deadline: Date.now() + 60_000,
      },
    });
    mockedApi.extremeServiceActionExecute.mockResolvedValueOnce({
      state: "succeeded",
      message: "重启 Docker 容器 api-gateway完成（当前状态：Up 2 seconds）",
      updatedItem: { ...svc, status: "running", statusText: "Up 2 seconds" },
      detailInvalidated: true,
    } satisfies ServiceActionResult);

    const { holder } = await mount(
      <ServiceDetailPane
        target={{ service: svc, nonce: 1 }}
        fallbackSessionId="sess-a"
        onOpenRemotePath={() => undefined}
      />,
    );
    await flushMicrotasks();

    await act(async () => {
      byTestId(holder, "service-detail-action-restart").click();
    });
    await flushMicrotasks();
    const dialog = document.body.querySelector('[role="dialog"]');
    const allow = Array.from(dialog?.querySelectorAll("button") ?? []).find((btn) =>
      btn.textContent?.includes("允许执行"),
    );
    expect(allow).toBeTruthy();
    await act(async () => allow!.click());
    await flushMicrotasks();

    expect(holder.textContent).toContain("重启命令：已执行");
    expect(holder.textContent).toContain("状态核查：Up 2 seconds");
  });

  it("服务详情：没有取得的路径 / 端口 / 日志 / 证据明确显示「未获取」", async () => {
    const sparse = makeItem({
      serviceId: "svc_sparse",
      kind: "unknown",
      name: "mystery",
      status: "unknown",
      statusText: "待确认",
      summary: "",
      managedLabel: "待确认",
      configPaths: [],
      ports: [],
      evidence: [],
      target: { kind: "unknown", identifier: "mystery" },
      actions: [{ action: "detail", risk: "read", enabled: true }],
    });
    mockedApi.extremeServiceDetail.mockResolvedValueOnce({
      type: "service-detail.v1",
      serviceId: "svc_sparse",
      workspaceId: "ws-1",
      serverId: "srv-a",
      serverName: "prod-a",
      sessionId: "sess-a",
      name: "mystery",
      kind: "unknown",
      status: "unknown",
      statusText: "待确认",
      fetchedAt: Date.now(),
      sections: [],
    } satisfies ServiceDetailPayload);

    const { holder } = await mount(
      <ServiceDetailPane
        target={{ service: sparse, nonce: 1 }}
        fallbackSessionId="sess-a"
        onOpenRemotePath={() => undefined}
      />,
    );
    await flushMicrotasks();

    // 状态胶囊说明"待确认"的是什么，而不是让人以为整台服务不可用
    expect(holder.textContent).toContain("运行状态待确认");
    const facts = byTestId(holder, "service-detail-facts");
    expect(facts.textContent).toContain("配置路径");
    expect(facts.textContent).toContain("未获取");
    expect(facts.textContent).toContain("日志入口");
  });
});
