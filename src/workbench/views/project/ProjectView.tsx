import { useCallback, useEffect, useMemo, useState } from "react";
import { Boxes, CircleHelp, Database, FolderSearch, Loader2, RefreshCw, Server, TriangleAlert } from "@/components/icons";
import { useTranslation } from "react-i18next";
import { PageNotice, PageScroll, PageTabs } from "@/workbench/page-layout";
import { Button } from "@/components/ui/button";
import { ErrorState } from "@/components/ui/error-state";
import { LoadingState } from "@/components/ui/loading";
import { useCommandSession } from "@/hooks/use-command-session";
import { useScanTask } from "@/hooks/use-scan-task";
import { opsApi } from "@/api/ops-api";
import { ModuleEmpty, ModuleFrame } from "@/workbench/views/module-frame";
import { RemoteFilePanel } from "@/workbench/views/remote-file/RemoteFilePanel";
import type { FilePanelFollow } from "@/workbench/views/remote-file/utils";
import type {
  ConfirmedProject,
  ProjectCandidate,
  ReviewState,
} from "@/api/ops-api";
import type { WorkspaceTab } from "@/workbench/types";
import {
  mergeApplications,
  mergedChildrenByParent,
  removeConfirmedLocally,
  upsertConfirmedLocally,
  type DisplayCandidate,
} from "./merge-applications";
import { ScanProgress } from "./ScanProgress";
import { TabApplications } from "./tabs/TabApplications";
import { TabNeedsConfirm } from "./tabs/TabNeedsConfirm";
import { TabRuntime } from "./tabs/TabRuntime";
import { TabInfrastructure } from "./tabs/TabInfrastructure";
import { TabBasicInfo } from "./tabs/TabBasicInfo";
import { findDuplicateIds, partitionInstances } from "./classify";
import "./project-view.css";

/** 项目视图里没有配对的终端，文件面板不需要跟随 `cd`。引用必须稳定。 */
const NO_FOLLOW: FilePanelFollow = { nonce: 0, path: "" };

type TabId = "applications" | "needs_confirm" | "runtime" | "infrastructure" | "basic_info";

/** Tab 名存英文 key，渲染处 t()（模块级常量不能调 hook）。 */
const TABS: { id: TabId; labelKey: string }[] = [
  { id: "applications", labelKey: "Projects" },
  { id: "needs_confirm", labelKey: "Needs review" },
  { id: "runtime", labelKey: "App services" },
  { id: "infrastructure", labelKey: "Infrastructure" },
  { id: "basic_info", labelKey: "Basic info" },
];

/** P3 is intentionally discovery-only. Deployment records remain available to P5, but are not exposed here. */
export function ProjectView({ tab }: { tab: WorkspaceTab }) {
  const { t } = useTranslation();
  const session = useCommandSession(tab);
  const [activeTab, setActiveTab] = useState<TabId>("applications");
  // 右侧文件面板：点"查看项目文件 / Docker 配置 / Nginx 配置"时打开到对应路径。
  // `firstPath` 是面板挂载时的落点；`nonce` 每次自增，同一个路径可以被重复请求。
  const [panel, setPanel] = useState<{
    nonce: number;
    firstPath: string;
    path: string;
  } | null>(null);
  const openPath = useCallback((path: string) => {
    setPanel((current) =>
      current
        ? { ...current, nonce: current.nonce + 1, path }
        : { nonce: 1, firstPath: path, path },
    );
  }, []);
  const closePanel = useCallback(() => setPanel(null), []);
  const reveal = useMemo(
    () => ({ nonce: panel?.nonce ?? 0, path: panel?.path ?? "" }),
    [panel],
  );
  // Start/poll/cancel/cleanup of a discovery run lives in the hook.
  const { scan, result, loading, error, retry, discover, cancel, loadSnapshot } = useScanTask(
    tab.serverId,
    session.sessionId,
    session.ready,
  );

  // 进入页面立即回填上次扫描快照（确认过的项目立即可见），后台再增量复核。
  useEffect(() => {
    if (session.ready && tab.serverId) void loadSnapshot();
  }, [session.ready, tab.serverId, loadSnapshot]);

  // 用户在卡片上"确认 / 忽略"后，本地覆盖扫描结果里的 review，避免每次都重扫。
  // 后端扫描时也会从数据库读回 review，所以重扫后这里的状态仍一致。
  const [reviews, setReviews] = useState<Record<string, ReviewState>>({});

  // 持久化已确认项目：即使最新扫描没再发现该路径也必须继续存在。挂载/切换
  // 服务器时从 confirmed_projects 表加载完整快照。
  const [confirmedProjects, setConfirmedProjects] = useState<ConfirmedProject[]>([]);

  /** 从服务端拉取已确认项目并解析候选快照（挂载 / 确认 / 扫描完成后调用）。 */
  const refreshConfirmed = useCallback(async () => {
    if (!tab.serverId) return;
    try {
      const records = await opsApi.projectConfirmedList(tab.serverId);
      const parsed = records.map((r) => {
        try {
          r.candidate = JSON.parse(r.candidate_payload) as ProjectCandidate;
        } catch {
          r.candidate = undefined;
        }
        return r;
      });
      setConfirmedProjects(parsed);
    } catch {
      // 拉取失败保持现状：本地 upsert 已保证刚确认的项目不消失。
    }
  }, [tab.serverId]);

  useEffect(() => {
    if (!tab.serverId) {
      setConfirmedProjects([]);
      return;
    }
    void refreshConfirmed();
  }, [tab.serverId, refreshConfirmed]);

  // 每次扫描完成后重同步：后端把已确认项目标成 active / missing / changed，
  // 前端必须拿到最新的 scan_state，否则"本次未发现/信息有变化"徽标不会出现。
  const scanId = result?.scan_id ?? null;
  useEffect(() => {
    if (scanId) void refreshConfirmed();
  }, [scanId, refreshConfirmed]);

  // 人工合并/拆分的本地覆盖（问题4：后续扫描不得覆盖人工决定）。
  // path -> 父路径；null 表示已拆分。服务端落库后，扫描快照会带同样的标注，
  // 这里的本地值只是为了操作后无需重扫立即生效。
  const [mergeEdits, setMergeEdits] = useState<Record<string, string | null>>({});
  const handleMerge = useCallback(
    (childPath: string, parentPath: string | null) => {
      setMergeEdits((current) => ({ ...current, [childPath]: parentPath }));
      // 已确认快照同步打标（父候选可能不在扫描结果里）。
      setConfirmedProjects((current) =>
        current.map((cp) =>
          cp.canonical_path === childPath && cp.candidate
            ? { ...cp, candidate: { ...cp.candidate, merged_into: parentPath ?? undefined } }
            : cp,
        ),
      );
      void opsApi.projectMergeSet(tab.serverId ?? "", childPath, parentPath);
    },
    [tab.serverId],
  );

  // 统一数据源：所有 tab 与数量徽标都从这份"已合并用户复核结论"的候选里取，
  // 避免确认/忽略后某个徽标不同步。人工合并标注本地优先于扫描快照。
  const resolved = useMemo<ProjectCandidate[]>(() => {
    const list = result?.candidates ?? [];
    return list.map((c) => ({
      ...c,
      review: (reviews[c.path] ?? c.review) ?? "pending",
      merged_into: c.path in mergeEdits ? (mergeEdits[c.path] ?? undefined) : c.merged_into,
    }));
  }, [result, reviews, mergeEdits]);

  /**
   * 复核结论落库后同步本地状态：
   * - 确认 → 用当前候选快照本地 upsert 一条 ConfirmedProject（服务端真相在
   *   project_review_set 里，随后 refreshConfirmed 会覆盖为服务端版本）。
   *   这修掉了"本页确认 → 立即重扫 → 新扫描没发现它 → 项目在当前页面消失"
   *   的窗口：不重进页面也能看到。
   * - 撤销 / 忽略 → 从本地已确认列表移除（服务端已软删除）。
   */
  const handleReview = useCallback(
    (path: string, state: ReviewState) => {
      setReviews((current) => ({ ...current, [path]: state }));
      if (state === "confirmed") {
        const candidate = resolved.find((c) => c.path === path);
        if (candidate) {
          setConfirmedProjects((current) =>
            upsertConfirmedLocally(current, candidate, tab.serverId ?? ""),
          );
        }
      } else {
        setConfirmedProjects((current) => removeConfirmedLocally(current, path));
      }
      // 服务端回读以拿到权威 confirmed_at / 快照（失败无碍，本地版本已正确）。
      void refreshConfirmed();
    },
    [resolved, tab.serverId, refreshConfirmed],
  );

  const instances = result?.instances ?? [];
  const gatewayRoutes = result?.gateway_routes ?? [];

  // 「项目」列表 = 持久化已确认项目 + 本次扫描的高可信候选，按 canonical_path 合并。
  // 人工确认优先级最高：只要 review === "confirmed" 就进「项目」，即使被算法重新
  // 分类为 infrastructure 也先保留（标记 kindChanged 提示复核），不允许自动消失。
  const applications = useMemo<DisplayCandidate[]>(
    () => mergeApplications(confirmedProjects, resolved),
    [confirmedProjects, resolved],
  );
  // 已并入其他项目的子目录，按父路径分组（父卡片展开时展示）。
  const mergedChildren = useMemo(() => mergedChildrenByParent(resolved), [resolved]);

  // 待确认 tab：用户尚未拍板（非确认、非忽略）的目录。
  const needsConfirm = useMemo(
    () => resolved.filter((c) => c.review !== "confirmed" && c.review !== "ignored"),
    [resolved],
  );
  // 并入目标选择列表：除自身外的全部候选（简单起见含已确认项目）。
  const mergeTargets = useMemo(
    () => resolved.filter((c) => c.path).map((c) => ({ path: c.path, name: c.name })),
    [resolved],
  );

  // 顶层互斥划分：应用服务 / 基础设施 / 待归类 / 系统组件。
  // 分类以后端 workload_role 为准；MySQL/Redis/MinIO 只出现在基础设施，
  // 待归类绝不进基础设施。系统组件默认隐藏。
  const partitioned = useMemo(() => partitionInstances(instances), [instances]);
  if (import.meta.env.DEV) {
    const duplicatedIds = findDuplicateIds(partitioned);
    if (duplicatedIds.length > 0) {
      // 从数据模型上保证互斥；这里只是兜底告警，不能替代后端约束。
      console.error("实例分类重复", duplicatedIds);
    }
  }

  // 应用服务 tab：业务应用 + 待归类（待归类作为 tab 内筛选项查看）。
  const runtimeInstances = useMemo(
    () => [...partitioned.applications, ...partitioned.unclassified],
    [partitioned],
  );
  
  // 基础设施 tab：只收 workload_role === infrastructure 的实例。
  const infraInstances = partitioned.infrastructure;

  const tabBadges: Record<TabId, number> = {
    applications: applications.length,
    needs_confirm: needsConfirm.length,
    runtime: runtimeInstances.length,
    infrastructure: infraInstances.length,
    basic_info: 0,
  };
  const categoryIcons = { applications: FolderSearch, needs_confirm: CircleHelp, runtime: Boxes, infrastructure: Database, basic_info: Server };
  const CategoryIcon = categoryIcons[activeTab];
  const descriptions: Record<TabId, string> = {
    applications: "Project directories, deployment files and runtime links in one place.",
    needs_confirm: "Review discovered directories and keep your decisions for future scans.",
    runtime: "Browse application services and their linked project files.",
    infrastructure: "Dependencies grouped by their role on this server.",
    basic_info: "System information, runtimes and available discovery tools.",
  };

  return (
    <ModuleFrame
      contentScroll={false}
      session={session}
      toolbar={
        <Button variant="ghost" size="xs" disabled={loading} onClick={() => void discover()}>
          {loading ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
          {loading ? t("Discovering…") : t("Refresh")}
        </Button>
      }
    >
      <div className="project-view flex min-h-0 min-w-0 flex-1">
        <div className="project-main flex min-h-0 min-w-0 flex-1 flex-col">
          {/* 5 个分类：项目 / 待确认 / 应用服务 / 基础设施 / 基本信息 */}
          <PageTabs
            className="page-tabs--category project-category-tabs"
            value={activeTab}
            onChange={setActiveTab}
            label={t("Project categories")}
            panelId={`project-${tab.id}-content`}
            items={TABS.map((item) => ({
              id: item.id,
              label: t(item.labelKey),
              icon: (() => { const Icon = categoryIcons[item.id]; return <Icon size={14} />; })(),
            }))}
          />

          <PageScroll
            className="project-content"
            role="tabpanel"
            id={`project-${tab.id}-content`}
            aria-label={t(TABS.find((item) => item.id === activeTab)!.labelKey)}
            width="overview"
          >
            <header className="project-page-heading">
              <span className="project-page-symbol" aria-hidden="true"><CategoryIcon size={23} strokeWidth={1.5} /></span>
              <div>
                <div className="project-page-title"><h1>{t(TABS.find(item => item.id === activeTab)!.labelKey)}</h1>
                  {result && activeTab !== "basic_info" && <span className="project-total">{tabBadges[activeTab]}</span>}
                </div>
                <p>{t(descriptions[activeTab])}</p>
              </div>
            </header>
            {/* 扫描状态：异常 / 断开由 ModuleFrame 统一处理，这里只留进度与增量说明 */}
            {error ? <ErrorState error={error} compact onRetry={retry} /> : null}
            {loading && scan && <ScanProgress scan={scan} onCancel={() => void cancel()} />}

            {/* 显示的是上次扫描缓存、后台仍在复核：明确标注，避免用户误以为这是最终结果。 */}
            {result?.incremental && !loading && (
              <PageNotice
                tone="info"
                icon={<Loader2 size={12} className="animate-spin" />}
                className="rounded-[8px] border border-line"
              >
                {t("Loaded the last discovery; re-checking in the background…")}
              </PageNotice>
            )}

            {loading && !result && !scan && <LoadingState label={t("Discovering projects…")} />}

            {!result && !loading && !error && (
              <ModuleEmpty
                icon={Boxes}
                title={t("Discover projects on the server")}
                hint={t(
                  "Identify the OS and installed capabilities first, then enable matching collectors (systemd, Docker, Nginx, PM2…) on demand, and locate projects using Git, processes, ports and config clues. Everything is read-only — nothing is deployed.",
                )}
                action={
                  <Button variant="ghost" size="sm" onClick={() => void discover()}>
                    <RefreshCw size={12} />
                    {t("Start discovery")}
                  </Button>
                }
              />
            )}

              {result && activeTab === "applications" && (
                <TabApplications
                  candidates={applications}
                  serverId={tab.serverId ?? ""}
                  sessionId={session.sessionId}
                  reviews={reviews}
                  onOpenPath={openPath}
                  onClosePath={closePanel}
                  onReview={handleReview}
                  gatewayRoutes={gatewayRoutes}
                  mergedChildren={mergedChildren}
                  mergeTargets={mergeTargets}
                  onMerge={handleMerge}
                />
              )}
              {result && activeTab === "needs_confirm" && (
                <TabNeedsConfirm
                  candidates={needsConfirm}
                  serverId={tab.serverId ?? ""}
                  sessionId={session.sessionId}
                  reviews={reviews}
                  onOpenPath={openPath}
                  onClosePath={closePanel}
                  onReview={handleReview}
                  gatewayRoutes={gatewayRoutes}
                  mergedChildren={mergedChildren}
                  mergeTargets={mergeTargets}
                  onMerge={handleMerge}
                />
              )}
              {result && activeTab === "runtime" && (
                <TabRuntime
                  instances={runtimeInstances}
                  serverId={tab.serverId ?? ""}
                  sessionId={session.sessionId}
                  onOpenPath={openPath}
                />
              )}
              {result && activeTab === "infrastructure" && (
                <TabInfrastructure
                  instances={infraInstances}
                  serverId={tab.serverId ?? ""}
                  sessionId={session.sessionId}
                  onOpenPath={openPath}
                />
              )}
              {result && activeTab === "basic_info" && (
                <TabBasicInfo profile={result.capability} />
              )}

              {result && result.warnings.length > 0 && (
                <PageNotice
                  tone="warning"
                  icon={<TriangleAlert size={12} />}
                  className="rounded-[8px] border border-line"
                >
                  {t("Scan warnings: {{warnings}}", { warnings: result.warnings.join("; ") })}
                </PageNotice>
              )}
          </PageScroll>
        </div>

        {panel && (
          <RemoteFilePanel
            sessionId={session.sessionId}
            connected={session.ready}
            follow={NO_FOLLOW}
            initialPath={panel.firstPath}
            reveal={reveal}
            onClose={closePanel}
          />
        )}
      </div>
    </ModuleFrame>
  );
}
