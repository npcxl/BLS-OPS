import type { Frequency, Schedule } from "@/api/work-automation";

export const frequencyNames: Record<Frequency, string> = {
  once: "仅一次", interval: "固定间隔", daily: "每天", weekdays: "每周一至周五", weekly: "每周", monthly: "每月",
};
export function frequencyOf(schedule?: Schedule): Frequency {
  return schedule?.frequency || "once";
}
export function upcoming(dueAt: number, rule?: Schedule, limit = 3) {
  if (!Number.isFinite(dueAt) || dueAt <= 0) return [];
  const kind = frequencyOf(rule);
  const times = [dueAt];
  if (kind === "once" || !rule) return times;
  const anchor = new Date(dueAt);
  for (let index = 1; times.length < limit && index < 370; index++) {
    const when = new Date(anchor);
    if (kind === "interval") {
      if (!Number.isInteger(rule.minutes) || rule.minutes < 5 || rule.minutes > 10080) break;
      when.setTime(dueAt + index * rule.minutes * 60_000);
    } else {
      if (kind === "monthly") {
        const last = new Date(anchor.getFullYear(), anchor.getMonth() + index + 1, 0).getDate();
        when.setMonth(anchor.getMonth() + index, Math.min(anchor.getDate(), last));
      } else when.setDate(anchor.getDate() + (kind === "weekly" ? 7 : 1) * index);
      if (kind === "weekdays" && [0, 6].includes(when.getDay())) continue;
      if (when.getHours() !== anchor.getHours() || when.getMinutes() !== anchor.getMinutes()) continue;
    }
    if (rule.until && +when > rule.until) break;
    times.push(+when);
  }
  return times;
}

function num(value: string) {
  if (/^\d+$/.test(value)) return Number(value);
  const digits = "零一二三四五六七八九";
  const normalized = value.replace(/两/g, "二").replace(/〇/g, "零");
  if (normalized.includes("十")) {
    const [a, b] = normalized.split("十");
    return (a ? digits.indexOf(a) : 1) * 10 + (b ? digits.indexOf(b) : 0);
  }
  return Number([...normalized].map((c) => digits.indexOf(c)).join(""));
}
const clock = /(?<![\d:：])(?:(凌晨|早上|上午|中午|下午|傍晚|晚上|今晚|明晚|明早)\s*)?(\d{1,2}|[零一二两三四五六七八九十]{1,3})\s*(?:[:：](\d{2})(?![\d:：])(?:\s*([ap]m)\b)?|[点时](半|一刻|三刻|[零〇一二两三四五六七八九十\d]{1,3}分?)?|([ap]m)\b)/gi;
const offset = /(\d+|[一二两三四五六七八九十]+)\s*(分钟|小时)后|\bin\s+(\d+)\s+(minutes?|hours?)\b/gi;
const weekday = /(?:每|本|这|下)?(?:周|星期)([一二三四五六日天1-7])|\b(mon|tue|wed|thu|fri|sat|sun)(?:day|sday|nesday|rsday|urday)?\b/i;
const interval = /(?:每隔?|every\s*)(\d+|[一二两三四五六七八九十]+)?\s*(分钟|小时|minutes?|hours?)/i;
const date = /(?<![\d./-])(?:(\d{4})[-/年])?(\d{1,2})[-/月](\d{1,2})[日号]?(?![\d./-])/g;

export function parseSchedule(text: string, now: Date) {
  const every = text.match(interval);
  const week = text.match(weekday);
  const frequency: Frequency = every ? "interval" : /每个?工作日|工作日|周一至周五|weekdays/i.test(text) ? "weekdays" :
    /每月|monthly/i.test(text) ? "monthly" : /每(?:周|星期)|weekly|every\s+(?:mon|tue|wed|thu|fri|sat|sun)/i.test(text) ? "weekly" :
    /每天|每日|daily|every day/i.test(text) ? "daily" : "once";
  const minutes = every ? num(every[1] ?? "1") * (/小时|hour/i.test(every[2]) ? 60 : 1) : 60;
  const schedule: Schedule = { frequency, minutes: Number.isSafeInteger(minutes) ? minutes : 0, until: 0 };
  // In “周一九点” the first numeral belongs to the weekday, not the hour.
  const clockText = text.replace(new RegExp(weekday.source, "gi"), " ")
    .replace(/(?:多|少|有|这|那|每|差|(?<!明)早|(?<!明|今)晚)一点(?!半|一刻|三刻|\d)/g, " ");
  const clocks = Array.from(clockText.matchAll(clock));
  const later = Array.from(text.matchAll(offset));
  const dates = Array.from(text.matchAll(date));
  const matched = !!(clocks.length || later.length || week || frequency !== "once" || dates.length);
  const outcome = (dueAt = 0) => ({ schedule, matched, dueAt: Number.isFinite(dueAt) && dueAt > +now && dueAt < 8640000000000000 ? dueAt : 0 });
  if (clocks.length + later.length > 1 || dates.length > 1 || /北京时间|UTC|GMT|纽约时间|东京时间|每年|每季度/i.test(text)) return outcome();
  if (week && (weekday.test(text.replace(weekday, " ")) && frequency !== "weekdays"
      || /明天|后天|明晚|明早|tomorrow/i.test(text))) return outcome();
  if (frequency !== "weekdays" && /(?:周|星期)[一二三四五六日天1-7]\s*[、和到至]\s*[一二三四五六日天1-7]/.test(text)) return outcome();
  if (every && later.length) return outcome();
  if (later.length) {
    if (dates.length || week || /明天|后天|今晚/.test(text)) return outcome();
    const m = later[0];
    return outcome(+now + num(m[1] ?? m[3]) * (/小时|hour/i.test(m[2] ?? m[4]) ? 3600000 : 60000));
  }
  if (!clocks.length) return outcome(every && !dates.length && !week && !/明天|后天|从|开始/.test(text) && minutes >= 5 && minutes <= 10080 ? +now + minutes * 60000 : 0);
  const [,period,hh,mm,am,part,ampm] = clocks[0];
  let hour = num(hh);
  const minute = mm ? +mm : part === "半" ? 30 : part === "一刻" ? 15 : part === "三刻" ? 45 : part ? num(part.replace("分","")) : 0;
  const prefix = period || am || ampm || "";
  if (prefix && hour > 12 || hour > 23 || minute > 59 || minute < 0 || hour < 0) return outcome();
  if (/下午|傍晚|晚上|今晚|明晚|pm/i.test(prefix) && hour < 12) hour += 12;
  if (period === "中午" && hour < 6) hour += 12;
  if (/凌晨|早上|上午|am/i.test(prefix) && hour === 12) hour = 0;
  if (/晚上|今晚|明晚/.test(prefix) && hour === 12) return outcome();
  const when = new Date(now);
  const monthDay = text.match(/每月(\d{1,2}|[一二三四五六七八九十]+)[日号]/);
  if (dates.length) {
    const [, year, month, day] = dates[0];
    if (week || /明天|后天|今晚|明早|明晚|tomorrow/i.test(text)) return outcome();
    when.setFullYear(year ? +year : now.getFullYear(), +month - 1, +day);
    if (when.getMonth() !== +month-1 || when.getDate() !== +day) return outcome();
  } else if (monthDay) {
    const day = num(monthDay[1]);
    if (!(day >= 1 && day <= 31)) return outcome();
    when.setDate(1);
    for (let i=0;i<3;i++) {
      const d = new Date(when.getFullYear(),when.getMonth()+i,day,hour,minute);
      if (d.getDate()===day && d.getHours()===hour && +d>+now) return outcome(+d);
    }
    return outcome();
  } else if (week && frequency !== "weekdays") {
    const day = week[1] ? ("一二三四五六日天".indexOf(week[1]) < 0 ? +week[1] : Math.min(7,"一二三四五六日天".indexOf(week[1])+1)) :
      1 + ["mon","tue","wed","thu","fri","sat","sun"].indexOf(week[2].toLowerCase());
    let delta = day - (now.getDay() || 7);
    if (/下周|下星期/.test(text) || (delta<0 && !/本周|这周/.test(text))) delta += 7;
    when.setDate(now.getDate()+delta);
  } else {
    if (frequency==="weekly" || frequency==="monthly") return outcome();
    when.setDate(now.getDate()+(/后天/.test(text) ? 2 : /明天|明早|明晚|tomorrow/i.test(text) ? 1 : 0));
  }
  when.setHours(hour,minute,0,0);
  if (+when<=+now && !dates.length && !/今天|今晚|本周|这周/.test(text)) {
    if (frequency==="daily" || frequency==="weekdays") when.setDate(when.getDate()+1);
    else if (frequency==="weekly" || week) when.setDate(when.getDate()+7);
  }
  if (frequency==="weekdays") while ([0,6].includes(when.getDay())) when.setDate(when.getDate()+1);
  if (when.getHours()!==hour || when.getMinutes()!==minute) return outcome();
  return outcome(+when);
}
