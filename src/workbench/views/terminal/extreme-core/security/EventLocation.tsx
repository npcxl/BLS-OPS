import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { MapPin } from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import { locateEventIp, type IpLocation } from "./event-location";

const descriptions = {
  private: "本地或内网地址",
  reserved: "保留地址",
  invalid: "地址无效",
  unknown: "暂无归属地数据",
  unavailable: "离线归属地库不可用",
};

export function EventLocation({ ip }: { ip: string }) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const [value, setValue] = useState<{ ip: string; locale: string; location: IpLocation }>();
  useEffect(() => {
    let current = true;
    void locateEventIp(ip, locale).then(location => {
      if (current) setValue({ ip, locale, location });
    });
    return () => { current = false; };
  }, [ip, locale]);
  const result = value?.ip === ip && value.locale === locale ? value.location : undefined;
  return <div className="min-w-0">
    <dt className="text-12 text-fg-muted">
      <Tooltip label={t("离线数据来自 ip2region。归属地可能是代理或机房所在地，无法确定个人位置。")}>
        <span className="inline-flex items-center gap-1.5" tabIndex={0}>
          <MapPin size={15} className="shrink-0 text-teal-600 dark:text-teal-400" aria-hidden="true" />{t("IP 归属地（估算）")}
        </span>
      </Tooltip>
    </dt>
    <dd className="mt-1 select-text break-words text-14 font-medium leading-6" aria-live="polite">
      {!result ? t("正在查询归属地…") : result.kind === "region" ? result.place : t(descriptions[result.kind])}
    </dd>
  </div>;
}

