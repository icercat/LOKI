/** Only parse a manually supplied destination. No lookup or connection here. */
const LABEL = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i;
const ADDRESS = /^(?:(wss?|https?):\/\/)?(\[[a-f\d:]+\]|[a-z\d.-]+)(?::(\d{1,5}))?(?:\/|\/v1\/ws\/?)?$/i;

interface Target {
  short: boolean;
  url: string | null;
  domain?: string;
}

function tailnet(domain: string): boolean {
  const suffix = ".ts.net";
  return domain.endsWith(suffix) && LABEL.test(domain.slice(0, -suffix.length));
}

// Device prefixes and internal services listed at
// https://tailscale.com/docs/reference/reserved-ip-addresses
function deviceIP(host: string): boolean {
  if (host.startsWith("[")) {
    // The URL parser checks and canonicalizes the full IPv6 literal.
    return host.startsWith("[fd7a:115c:a1e0:") && host !== "[fd7a:115c:a1e0::53]";
  }
  if (!/^100\.\d+\.\d+\.\d+$/.test(host)) return false;
  const subnet = Number(host.split(".")[1]);
  if (subnet < 64 || subnet > 127) return false;
  // The last address is reserved for Tailscale's tshello service.
  return !/^100\.(?:100\.(?:0|100)|115\.9[23])\./.test(host) && host !== "100.101.102.103";
}

/** A short name must be qualified before the OS resolves it. Otherwise a
 * LAN search domain could win when MagicDNS is unavailable. */
export function tailscaleTarget(input: string, domain = ""): Target | null {
  const raw = input.trim();
  const literal = /^fd7a:115c:a1e0:[a-f\d:]+$/i.test(raw);
  const match = ADDRESS.exec(literal ? `[${raw}]` : raw);
  if (!match) return null;
  const [, scheme = "ws", name, port] = match;
  if (!name || (port && (Number(port) < 1 || Number(port) > 65535))) return null;
  const protocol = scheme.toLowerCase().replace(/^http/, "ws");
  let host = name.toLowerCase().replace(/\.$/, "");
  const short = LABEL.test(host);
  if (short) {
    if (host === "localhost" || /^(?:\d+|0x[a-f\d]+)$/.test(host)) return null;
    const suffix = domain.trim().toLowerCase().replace(/\.$/, "");
    if (!tailnet(suffix)) return { short, url: null };
    host = `${host}.${suffix}`;
  }
  try {
    const { hostname } = new URL(`${protocol}://${host}`);
    // Do not silently reinterpret abbreviated, octal or hexadecimal IPs.
    if (!host.startsWith("[") && host !== hostname) return null;
    const dot = hostname.indexOf(".");
    const suffix = hostname.slice(dot + 1);
    const magic = dot > 0 && LABEL.test(hostname.slice(0, dot)) && tailnet(suffix);
    if (!magic && !deviceIP(hostname)) return null;
    // URL.href would strip an explicit :80 and change the destination on reopen.
    const service = port ? `:${Number(port)}` : protocol === "ws" ? ":25654" : "";
    return { short, url: `${protocol}://${hostname}${service}/v1/ws`, domain: magic ? suffix : undefined };
  } catch {
    return null;
  }
}
