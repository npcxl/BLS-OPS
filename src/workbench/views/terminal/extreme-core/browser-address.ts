const HTTP_PROTOCOL = /^https?:\/\//i;
const EXPLICIT_SCHEME = /^[a-z][a-z\d+.-]*:/i;
const HOST_WITH_PORT = /^(?:localhost|[^:/?#]+\.[^:/?#]+):\d+(?=[/?#]|$)/i;

export function normalizeBrowserAddress(raw: string): string | null {
  const address = raw.trim();
  if (!address || /^[/?#]/.test(address) || /[\s\\]/.test(address)) return null;

  const explicitHttp = HTTP_PROTOCOL.test(address);
  if (!explicitHttp && EXPLICIT_SCHEME.test(address) && !HOST_WITH_PORT.test(address)) {
    return null;
  }

  try {
    const url = new URL(explicitHttp ? address : `https://${address}`);
    if (!url.hostname || url.username || url.password) return null;
    return url.href;
  } catch {
    return null;
  }
}
