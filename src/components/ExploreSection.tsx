import { useI18n } from "../i18n";
import { ChevronDownIcon } from "./icons";

/** 常见问题：语义化 details/summary，天然支持无 JS 预渲染与 FAQPage JSON-LD。 */
export function FaqSection() {
  const { t } = useI18n();

  return (
    <section id="faq" className="section faq-section" aria-labelledby="faq-title">
      <div className="container faq-layout">
        <div className="faq-head">
          <span className="section-kicker">FAQ</span>
          <h2 id="faq-title">{t.faq.title}</h2>
        </div>

        <div className="faq-list">
          {t.faq.items.map((item) => (
            <details key={item.q} className="faq-item">
              <summary className="faq-item__q">
                <span>{item.q}</span>
                <ChevronDownIcon width={18} height={18} className="faq-item__chev" />
              </summary>
              <p className="faq-item__a">{item.a}</p>
            </details>
          ))}
        </div>
      </div>
    </section>
  );
}
