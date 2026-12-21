import { useState } from "react";
import { useI18n } from "../i18n";
import {
  ActivityIcon,
  ChevronDownIcon,
  CircleCheckIcon,
  HistoryIcon,
  PlayIcon,
  ServerIcon,
  SparklesIcon,
  TerminalIcon,
  BoxesIcon,
  DatabaseIcon,
} from "./icons";
import type { Launch } from "./Films";

export const cases = [
  {
    name: ["订单导出超时排查", "Order export timeout"],
    icon: ActivityIcon,
    host: "web-shanghai-01",
    question: ["帮我排查订单导出接口的 504 错误", "Why is order export returning a 504?"],
    intro: ["我先核对网关日志和上游服务的响应时间。", "I’ll compare gateway logs with upstream latency."],
    steps: [
      ["检查 Nginx 日志", "Inspect Nginx logs", "upstream timed out · /api/orders/export"],
      ["核对生效配置", "Read active config", "proxy_read_timeout 15s;"],
      ["复测导出接口", "Retest export", "200 OK · 23.41 s"],
    ],
    result: [
      "导出耗时 23 秒，超过了网关的 15 秒限制。经确认，已将该接口的超时调到 60 秒，复测返回 200。",
      "The export took 23 s, exceeding the 15 s limit. After approval, I raised this route’s timeout to 60 s. The retest returned 200.",
    ],
    metric: ["接口响应时间", "Response time"],
    value: "23.02 s",
    points:
      "0,79 8,78 16,76 22,78 31,72 38,75 44,73 52,75 59,68 66,71 74,67 81,73 88,69 94,74 105,71 112,65 120,69 129,67 138,52 144,58 151,41 159,47 164,34 171,38 180,23 188,29 196,15 202,23 209,13 218,19 226,10 233,20 241,11 251,14 260,9",
    lines: ["GET /api/orders/export", "504 Gateway Timeout", "proxy_read_timeout 60s", "200 OK · 23.41s"],
    cmd: "curl -I /api/orders/export",
    output: "HTTP/1.1 200 OK",
  },
  {
    name: ["容器健康检查", "Container health"],
    icon: BoxesIcon,
    host: "prod-api-02",
    question: ["检查 API 容器的健康状态", "Check the health of the API containers."],
    intro: ["我会检查容器状态和最近一次健康探测。", "I’ll check container status and the latest probes."],
    steps: [
      ["列出 API 容器", "List API containers", "api-1 · api-2 · api-3"],
      ["查看健康检查结果", "Read health checks", "3 healthy · 0 unhealthy"],
    ],
    result: [
      "三个容器均已通过健康检查，最近一轮探测耗时在 12 到 18 毫秒之间。",
      "All three containers passed. The latest probes took 12 to 18 ms.",
    ],
    metric: ["健康探测耗时", "Probe time"],
    value: "18 ms",
    points:
      "0,80 10,65 20,73 30,29 40,34 50,40 60,53 70,32 80,37 90,62 100,57 110,61 120,24 130,15 140,27 150,66 160,55 170,59 180,44 190,51 200,38 210,50 220,44 230,32 240,45 250,29 260,36",
    lines: ["api-1 · 12 ms", "api-2 · 16 ms", "api-3 · 18 ms", "3 healthy"],
    cmd: "docker ps --filter name=api",
    output: "api-1  Up (healthy)\napi-2  Up (healthy)\napi-3  Up (healthy)",
  },
  {
    name: ["磁盘空间分析", "Disk usage"],
    icon: DatabaseIcon,
    host: "prod-db-01",
    question: ["看看数据盘的空间都用在哪了", "What is filling up the data volume?"],
    intro: ["我先看挂载点，再对比各目录的占用。", "I’ll inspect the mount and compare directory sizes."],
    steps: [
      ["核对数据盘", "Check mount", "/data · 200 GB"],
      ["统计目录占用", "Compare sizes", "/data/backups · 120 GB"],
    ],
    result: [
      "数据盘已用 168 GB，其中备份占了 120 GB。建议先核对备份保留周期，目前没有删除文件。",
      "Backups account for 120 of the 168 GB in use. Check retention before cleanup. No files were deleted.",
    ],
    metric: ["磁盘使用率", "Disk usage"],
    value: "84%",
    points:
      "0,74 16,73 21,74 34,71 48,70 55,59 69,57 75,58 88,58 94,50 104,49 115,48 130,45 144,46 155,44 162,31 171,27 181,29 200,27 204,19 226,18 236,16 246,16 251,14 260,13",
    lines: ["/data · 200 GB", "backups · 120 GB", "mysql · 48 GB", "32 GB free"],
    cmd: "du -sh /data/*",
    output: "120G  /data/backups\n48G   /data/mysql",
  },
];

export function Preview({ launch }: { launch: Launch }) {
  const lang = useI18n().lang === "zh" ? 0 : 1;
  const [index, select] = useState(0);
  const [terminal, setTerminal] = useState(false);
  const item = cases[index];
  return (
    <div className="preview-wrap">
      <div className="glass">
        <div className="window">
          <div className="winbar">
            <div className="lights">
              <i />
              <i />
              <i />
            </div>
            <span className="mode">
              <SparklesIcon width="15" height="15" />
              {lang ? "Extreme Mode" : "超能模式"}
            </span>
            <b>
              <i />
              {item.host}
            </b>
            <span className="sample">{lang ? "Interactive sample" : "交互示例"}</span>
          </div>
          <div className="workspace">
            <div className="tasks">
              <strong>
                <HistoryIcon width="16" height="16" />
                {lang ? "Task history" : "任务历史"}
              </strong>
              {cases.map((c, i) => (
                <button
                  key={i}
                  onClick={() => {
                    select(i);
                    setTerminal(false);
                  }}
                  aria-pressed={i === index}
                >
                  <c.icon width="16" height="16" />
                  {c.name[lang]}
                </button>
              ))}
            </div>
            <div className="thread" key={index} aria-live="polite">
              <div className="prompt">{item.question[lang]}</div>
              <div className="bot">
                <img src="/assets/logo.png" width="24" height="24" alt="BLS-OPS" />
                {item.intro[lang]}
              </div>
              <div className="trace">
                {item.steps.map((step) => (
                  <details key={step[0]}>
                    <summary>
                      <CircleCheckIcon width="16" height="16" />
                      {step[lang]}
                      <ChevronDownIcon width="14" height="14" />
                    </summary>
                    <code>{step[2]}</code>
                  </details>
                ))}
              </div>
              <p>{item.result[lang]}</p>
              <button className="watch" onClick={() => launch("ops-60")}>
                <PlayIcon width="14" height="14" />
                {lang ? "Watch the 504 demo" : "看 504 排查实录"}
              </button>
            </div>
            <div className="inspector">
              <div className="ins-tabs">
                <button aria-pressed={!terminal} onClick={() => setTerminal(false)}>
                  <ServerIcon width="15" height="15" />
                  {lang ? "Monitor" : "监控"}
                </button>
                <button aria-pressed={terminal} onClick={() => setTerminal(true)}>
                  <TerminalIcon width="15" height="15" />
                  {lang ? "Terminal" : "终端"}
                </button>
              </div>
              {terminal ? (
                <pre>
                  <span>{item.host} ~ $</span>
                  {"\n" + item.cmd + "\n\n" + item.output}
                </pre>
              ) : (
                <div className="metric">
                  {item.metric[lang]}
                  <strong>{item.value}</strong>
                  <svg
                    viewBox="0 0 260 100"
                    width="260"
                    height="100"
                    preserveAspectRatio="none"
                    aria-hidden="true"
                  >
                    <defs>
                      <linearGradient id="fill" x2="0" y2="1">
                        <stop stopColor="#5594ff" stopOpacity=".36" />
                        <stop offset="1" stopColor="#5594ff" stopOpacity=".02" />
                      </linearGradient>
                    </defs>
                    <path d="M0 22h260M0 49h260M0 76h260" stroke="#dae3ef" strokeDasharray="4 3" />
                    <polygon points={item.points + " 260,100 0,100"} fill="url(#fill)" />
                    <polyline
                      points={item.points}
                      fill="none"
                      stroke="#3679ff"
                      strokeWidth="2.2"
                      strokeLinejoin="round"
                    />
                  </svg>
                  <div className="readout">
                    {item.lines.map((l, i) => (
                      <div key={l}>
                        <time>14:0{i}</time>
                        <code>{l}</code>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
