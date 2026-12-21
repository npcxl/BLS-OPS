import { useState } from "react";
import { WORKBENCH_VIDEOS, type WorkbenchKey } from "../data/content";
import { useI18n } from "../i18n";
import { routePath } from "../lib/route";
import { DemoVideo } from "./DemoVideo";
import {
  ActivityIcon,
  ArrowUpRightIcon,
  DatabaseIcon,
  FolderSyncIcon,
  ServerIcon,
  TerminalIcon,
} from "./icons";

const WORKBENCH_ICONS = {
  ssh: ServerIcon,
  terminal: TerminalIcon,
  monitor: ActivityIcon,
  sftp: FolderSyncIcon,
  database: DatabaseIcon,
} as const satisfies Record<WorkbenchKey, typeof ServerIcon>;

/**
 * 第三屏 · 标准工作台统一预览：
 * 将 SSH、终端、监控、SFTP、数据库五个常规模块合为一个标签化预览面板，
 * 不再铺满六张重复卡片，也不再重复展示超能模式。
 */
export function WorkbenchPreview() {
  const { lang, t } = useI18n();
  const [activeKey, setActiveKey] = useState<WorkbenchKey>("ssh");
  const activeMeta = WORKBENCH_VIDEOS.find((v) => v.key === activeKey) ?? WORKBENCH_VIDEOS[0];
  const activeCopy = t.features.items[activeMeta.key];
  const detailHref = activeMeta.route ? routePath(lang, activeMeta.route) : null;

  return (
    <section id="workbench" className="section workbench-section" aria-labelledby="workbench-title">
      <div className="container">
        <header className="section-head">
          <span className="section-kicker">{t.features.kicker}</span>
          <h2 id="workbench-title">
            {lang === "zh" ? "常用工具，一个窗口" : "Your everyday tools in one window"}
          </h2>
        </header>

        <div className="workbench-panel">
          <div
            className="workbench-tabs"
            role="tablist"
            aria-label={t.features.tabsLabel}
            onKeyDown={(event) => {
              const keys = WORKBENCH_VIDEOS.map((v) => v.key);
              const idx = keys.indexOf(activeMeta.key);
              if (event.key === "ArrowDown" || event.key === "ArrowRight") {
                event.preventDefault();
                event.currentTarget.querySelectorAll("button")[(idx + 1) % keys.length].focus();
              } else if (event.key === "ArrowUp" || event.key === "ArrowLeft") {
                event.preventDefault();
                event.currentTarget.querySelectorAll("button")[(idx - 1 + keys.length) % keys.length].focus();
              }
            }}
          >
            {WORKBENCH_VIDEOS.map((item) => {
              const Icon = WORKBENCH_ICONS[item.key];
              const copy = t.features.items[item.key];
              const selected = item.key === activeMeta.key;
              return (
                <button
                  key={item.key}
                  type="button"
                  role="tab"
                  aria-selected={selected}
                  tabIndex={selected ? 0 : -1}
                  onFocus={() => setActiveKey(item.key)}
                  className="workbench-tab"
                  onClick={() => setActiveKey(item.key)}
                >
                  <span className="workbench-tab__head">
                    <span className="workbench-tab__icon">
                      <Icon width={16} height={16} />
                    </span>
                    <span className="workbench-tab__name">{copy.short}</span>
                  </span>
                </button>
              );
            })}
          </div>

          <div className="workbench-stage" role="tabpanel">
            <DemoVideo
              baseName={activeMeta.videoBase}
              ariaLabel={activeCopy.videoAlt}
              expandable
              expandLabel={t.features.expandVideo}
              closeLabel={t.features.closeVideo}
              className="workbench-stage__video"
            />
            <div className="workbench-stage__bar">
              <div>
                <h3 className="workbench-stage__title">{activeCopy.title}</h3>
                <p className="workbench-stage__text">{activeCopy.body}</p>
              </div>
              {detailHref && (
                <a href={detailHref} className="inline-link workbench-stage__link">
                  <span>{t.features.learnMore}</span>
                  <ArrowUpRightIcon width={15} height={15} />
                </a>
              )}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
