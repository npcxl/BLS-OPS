import { native } from "./bridge";
import { pushToast } from "@/components/ui/toast";

export async function printSnapshot(zh: boolean) {
  const selection = window.getSelection()?.toString().trim();
  const log = Array.from(document.querySelectorAll<HTMLElement>("[data-mac-log]")).find(node => node.clientHeight);
  const chat = Array.from(document.querySelectorAll<HTMLElement>(".extreme-core-chat-content [data-message-id]"))
    .filter(node => node.clientHeight);
  const text = selection || log?.innerText || chat.map(node => node.innerText).join("\n\n");
  if (!text.trim() || text.length > 2_000_000) {
    pushToast(zh ? "请选择要打印的报告或日志片段" : "Select a report or log excerpt to print");
    return;
  }
  if (!await native("print", {text, title:zh ? "工作台快照" : "Workbench Snapshot"})) {
    pushToast(zh ? "无法打开打印面板" : "Unable to open the print panel");
  }
}
