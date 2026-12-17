/** A text selection is less explicit than an address bar. Avoid treating ordinary words as hosts. */
export function selectedWebsite(raw: string): string | null {
  const value = raw.trim().replace(/[，。；！？、）》」】”’]+$/u, "");
  if (!value || /[\s\\<>"`\u0000-\u001f]/u.test(value)) return null;
  if (
    !/^https?:\/\//i.test(value) &&
    !/^(?:localhost|(?:[a-z\d-]+\.)+[a-z]{2,63}|(?:\d{1,3}\.){3}\d{1,3})(?::\d+)?(?:[/?#]|$)/i.test(value)
  )
    return null;
  return normalizeBrowserAddress(value);
}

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
