import { gunzipSync } from "fflate";
import ipv4 from "./event-ipv4.bin?url";
import ipv6 from "./event-ipv6.bin?url";

// The only requests are for two bundled assets. No address is added to the URL.
const assets = new Map<string, Promise<Uint8Array>>();
function loadIndex(url: string) {
  let pending = assets.get(url);
  if (!pending) {
    pending = fetch(url).then(async response => {
      if (!response.ok) throw new Error("IP index unavailable");
      return new Uint8Array(await response.arrayBuffer());
    }).catch(error => {
      assets.delete(url);
      throw error;
    });
    assets.set(url, pending);
  }
  return pending;
}

const hex = (value: number) => value.toString(16).padStart(2, "0");

function addressKey(raw: string) {
  const ip = raw.trim();
  if (/^\d{1,3}(?:\.\d{1,3}){3}$/.test(ip)) {
    const parts = ip.split(".");
    if (parts.some(part => Number(part) > 255 || String(Number(part)) !== part)) return "";
    return parts.map(part => hex(Number(part))).join("");
  }
  if (!ip.includes(":") || !/^[a-f0-9:.]{2,45}$/i.test(ip)) return "";
  // URL validates the literal and normalizes embedded IPv4 without a DNS lookup.
  try {
    const literal = new URL("http://[" + ip + "]/").hostname.slice(1, -1);
    const [left, right] = literal.split("::").map(side => side ? side.split(":") : []);
    const key = [...left, ...Array(8 - left.length - (right?.length ?? 0)).fill("0"), ...(right ?? [])]
      .map(part => part.padStart(4, "0")).join("");
    return key.startsWith("00000000000000000000ffff") ? key.slice(24) : key;
  } catch { return ""; }
}

function floorIndex(length: number, key: string, read: (i: number) => string) {
  let lo = 0, hi = length;
  while (lo < hi) {
    const mid = Math.floor((lo + hi) / 2);
    if (read(mid) <= key) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

// See scripts/security/build-event-regions.py. Each sorted range extends up
// to the next start. Only inflate the block containing this address.
function findRegion(bytes: Uint8Array, key: string) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const blocks = view.getUint32(0);
  const width = key.length / 2;
  const offset = (i: number) => 4 + (width + 4) * i;
  const index = floorIndex(blocks, key, i =>
    Array.from(bytes.subarray(offset(i), offset(i) + width), hex).join(""));
  if (index < 0) return "";
  const start = (i: number) => i === blocks ? bytes.length :
    offset(blocks) + view.getUint32(offset(i) + width);
  const chunk = gunzipSync(bytes.subarray(start(index), start(index + 1)));
  const ranges: [string, string][] = JSON.parse(new TextDecoder().decode(chunk));
  return ranges[floorIndex(ranges.length, key, i => ranges[i][0])]?.[1] ?? "";
}

// ip2region supplies non-Chinese subdivisions in English. Use conventional
// Chinese names for common network hubs and keep the original elsewhere.
const localNames: Record<string, Record<string, string>> = {
  DE: { Hesse: "黑森州", Hessen: "黑森州", "Frankfurt am Main": "法兰克福", Berlin: "柏林", Bavaria: "巴伐利亚州", Munich: "慕尼黑", Hamburg: "汉堡" },
  US: { California: "加利福尼亚州", "Mountain View": "山景城", "San Jose": "圣何塞", "Los Angeles": "洛杉矶", "San Francisco": "旧金山",
    Virginia: "弗吉尼亚州", Ashburn: "阿什本", "New York": "纽约", Washington: "华盛顿州", Seattle: "西雅图", Texas: "得克萨斯州", Dallas: "达拉斯" },
  GB: { England: "英格兰", London: "伦敦" },
  FR: { "Île-de-France": "法兰西岛大区", Paris: "巴黎" },
  NL: { "North Holland": "北荷兰省", Amsterdam: "阿姆斯特丹" },
  JP: { Tokyo: "东京", Osaka: "大阪" },
  KR: { Seoul: "首尔" },
  HK: { "Hong Kong": "香港" },
  SG: { Singapore: "新加坡" },
  AU: { Queensland: "昆士兰州", Brisbane: "布里斯班", "New South Wales": "新南威尔士州", Sydney: "悉尼" },
};

export type IpLocation = { kind: "private" | "reserved" | "invalid" | "unknown" | "unavailable" } |
  { kind: "region"; place: string };

export async function locateEventIp(ip: string, locale: string): Promise<IpLocation> {
  const key = addressKey(ip);
  if (!key) return { kind: "invalid" };
  if (key.length === 8) {
    if (/^(0a|ac1[\da-f]|c0a8|7f|a9fe|64[4-7])/.test(key)) return { kind: "private" };
    if (/^(00|c00002|c63364|cb0071|c61[23]|[ef])/.test(key)) return { kind: "reserved" };
  } else {
    if (/^(f[cd]|fe[89ab]|0{31}1$)/.test(key)) return { kind: "private" };
    if (!/^[23]/.test(key) || key.startsWith("20010db8")) return { kind: "reserved" };
  }
  try {
    const location = findRegion(await loadIndex(key.length === 8 ? ipv4 : ipv6), key);
    if (!location) return { kind: "unknown" };
    const [code, country, province, city] = location.split("|");
    let name = country;
    if (/^[A-Z]{2}$/.test(code) && typeof Intl.DisplayNames === "function") {
      name = new Intl.DisplayNames([locale], { type: "region", fallback: "none" }).of(code) || country;
    }
    const names = locale.startsWith("zh") ? localNames[code] : undefined;
    const parts = [name, province, city].filter(value => value && value !== "0" && value !== "Reserved")
      .map(value => names?.[value] || value);
    return { kind: "region", place: [...new Set(parts)].join(" · ") };
  } catch { return { kind: "unavailable" }; }
}

