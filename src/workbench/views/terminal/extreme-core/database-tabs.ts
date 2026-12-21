import { Activity, FileCode2, History, KeyRound, Plug, Table2, type IconComponent } from "@/components/icons";
import type { DatabaseTab } from "./database-workspace";

export function databaseTabs(redis: boolean): {
  id: DatabaseTab; label: string; shortcut: string; icon: IconComponent;
}[] {
  return [
    { id: "query", label: "查询", shortcut: "查询工作区", icon: FileCode2 },
    { id: "objects", label: redis ? "键" : "对象", shortcut: redis ? "浏览键" : "浏览库表", icon: redis ? KeyRound : Table2 },
    { id: "history", label: "历史", shortcut: "查询历史", icon: History },
    { id: "monitor", label: "监听", shortcut: redis ? "频道订阅" : "只读查询监听", icon: Activity },
    { id: "connection", label: "连接", shortcut: "连接信息", icon: Plug },
  ];
}
