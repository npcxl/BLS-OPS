import { useCallback } from "react";
import { useTranslation } from "react-i18next";

export function useOpsLanguage() {
  const { i18n } = useTranslation();
  const english = (i18n.resolvedLanguage || i18n.language || "zh").startsWith("en");
  return useCallback((zh: string, en: string) => (english ? en : zh), [english]);
}
