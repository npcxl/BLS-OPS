import { i18n } from "@/i18n";
import { native, nativeReady, onMac } from "./bridge";

// Platform ownership must not depend on a transient readiness flag.
export function usesMacPresentation() {
  return nativeReady() || onMac();
}

export function presentationFailed() {
  const title = i18n.language.startsWith("zh")
    ? "无法打开原生窗口，请重试"
    : "Could not open the native window. Please try again.";
  void native("toast", { title }).then(shown => {
    if (!shown) console.warn(title);
  });
}
