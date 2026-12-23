import { useTransferStore } from "@/stores/transfer-store";
import type { TransferTask } from "@/api/types/transfer";
import { native } from "./bridge";

type Transfer = Pick<TransferTask, "state" | "size_known" | "total" | "transferred">;
export function transferSummary(tasks: Transfer[]) {
  let count = 0, total = 0, completed = 0, unknown = false;
  for (const task of tasks) {
    if (task.state !== "running" && task.state !== "finalizing") continue;
    count++;
    if (!task.size_known) unknown = true;
    total += task.total;
    completed += Math.min(task.total, task.transferred);
  }
  const progress = !count ? -1 : unknown ? 0 : total ? completed / total : 1;
  return { progress, unknown, count };
}

// Consume the existing transfer events. No network polling or file paths in IPC.
export function watchTransfers(zh: boolean) {
  let frame = 0;
  let previous = "";
  function update() {
    frame = 0;
    const summary = transferSummary(Object.values(useTransferStore.getState().tasks));
    const key = JSON.stringify(summary);
    if (previous === key) return;
    previous = key;
    const label = zh ? `正在传输 ${summary.count} 个文件` : `Files transferring: ${summary.count}`;
    void native("transferProgress", { ...summary, label });
  }
  update();
  const unsubscribe = useTransferStore.subscribe((next, prior) => {
    if (next.tasks !== prior.tasks && !frame) frame = requestAnimationFrame(update);
  });
  return () => {
    unsubscribe();
    cancelAnimationFrame(frame);
  };
}
