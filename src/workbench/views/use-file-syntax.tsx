import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { defaultHighlightStyle, HighlightStyle, syntaxHighlighting, type LanguageDescription, type LanguageSupport } from "@codemirror/language";
import { tags } from "@lezer/highlight";
import { Select } from "@/components/ui/select";
import { detectFileLanguage, fileLanguages } from "@/lib/cm-language";
import type { EditorLanguage } from "@/lib/file-kind";

// Leave the application's One Dark palette in charge in dark mode.
const lightSyntax = syntaxHighlighting(HighlightStyle.define([
  ...defaultHighlightStyle.specs,
  { tag: tags.comment, color: "#64748b", fontStyle: "italic" },
  { tag: [tags.keyword, tags.modifier], color: "#7c3aad" },
  { tag: [tags.string, tags.url], color: "#137054" },
  { tag: [tags.number, tags.bool, tags.atom], color: "#b44b13" },
  { tag: [tags.propertyName, tags.tagName, tags.function(tags.variableName)], color: "#075db5" },
  { tag: [tags.standard(tags.variableName), tags.definition(tags.variableName)], color: "#006e94" },
  { tag: [tags.regexp, tags.escape], color: "#aa305c" },
  { tag: [tags.operator, tags.brace], color: "#506581" },
], { themeType: "light" }));

const choices = fileLanguages.map(({ name }) => ({ value: name, label: name }))
  .sort((a, b) => a.label.localeCompare(b.label, "en"));

/** A language change reconfigures the current editor without replacing its document or history. */
export function useFileSyntax(path: string, text: string, hint?: EditorLanguage) {
  const { t } = useTranslation();
  const [selection, setSelection] = useState<{ path: string; value: string }>();
  const value = selection?.path === path ? selection.value : "auto";
  const sample = text.slice(0, 4096);
  const detected = useMemo(() => detectFileLanguage(path, sample, hint), [path, sample, hint]);
  const language = value === "auto" ? detected : fileLanguages.find((item) => item.name === value);
  const [loaded, setLoaded] = useState<{ language: LanguageDescription; support: LanguageSupport | null }>();

  useEffect(() => {
    if (!language || language.support) return;
    let current = true;
    language.load().then(
      (support) => { if (current) setLoaded({ language, support }); },
      () => { if (current) setLoaded({ language, support: null }); },
    );
    return () => { current = false; };
  }, [language]);

  const support = language?.support ?? (loaded?.language === language ? loaded?.support : undefined);
  const syntax = useMemo(() => support ? [lightSyntax, support] : [], [support]);
  const plain = t("Plain text");
  const options = useMemo(() => [
    { value: "auto", label: t("Auto detect"), hint: detected?.name ?? plain },
    { value: "plain", label: plain },
    ...choices,
  ], [detected, plain, t]);

  const picker = (
    <Select
      variant="menu"
      size="sm"
      className="max-w-36"
      ariaLabel={t("Syntax highlighting")}
      title={t("Syntax highlighting")}
      menuMinWidth={220}
      value={value}
      options={options}
      renderValue={() => <span className="truncate">{support === null ? plain : language?.name ?? plain}</span>}
      onChange={(next) => setSelection({ path, value: next })}
    />
  );
  return { syntax, picker };
}
