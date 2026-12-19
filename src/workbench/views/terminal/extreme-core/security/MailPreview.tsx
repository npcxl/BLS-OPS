import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi } from "@/api/security-center";
import { Button } from "@/components/ui/button";
import { Modal } from "@/components/ui/modal";

export function MailPreview({ incidentId }: { incidentId?: string }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [message, setMessage] = useState<{ subject: string; html: string }>();
  const [error, setError] = useState("");
  const title = incidentId ? t("通知预览") : t("预览测试邮件");

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    securityApi.previewMail(incidentId).then(
      (data) => { if (!cancelled) setMessage(data); },
      (cause) => { if (!cancelled) setError(String(cause)); },
    );
    return () => { cancelled = true; };
  }, [open, incidentId]);

  return <>
    <Button size="sm" aria-haspopup="dialog" onClick={() => {
      setMessage(undefined);
      setError("");
      setOpen(true);
    }}>{title}</Button>
    <Modal open={open} width={660} title={title} onClose={() => setOpen(false)}
      description={t("本地预览，不会发送邮件。")}>
      {error ? <p role="alert" className="break-all text-13 text-danger">{error}</p> : message ? <>
        <h3 className="mb-3 break-words text-13 font-medium">{message.subject}</h3>
        <iframe sandbox="" title={title} srcDoc={message.html}
          className="block h-[min(60vh,620px)] w-full rounded-xl border border-line bg-white" />
      </> : <p role="status" className="text-13 text-fg-muted">{t("正在生成邮件预览…")}</p>}
    </Modal>
  </>;
}
