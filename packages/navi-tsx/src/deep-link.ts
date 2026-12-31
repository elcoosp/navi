import { normalizePathname, parseLocation } from "./location";
import type { Location } from "./types";

export interface AppUrlOptions {
  scheme?: string;
}

/**
 * Maps an app URL to a router location.
 *
 * `cannio://orders/42` becomes `/orders/42` (the host is the first path
 * segment), `cannio:///orders/42` and `https://example.com/orders/42` both
 * become `/orders/42` as well.
 */
export function locationFromAppUrl(input: string, relativeTo?: Location): Location {
  let url: URL;
  try {
    url = new URL(input);
  } catch {
    return parseLocation(input, relativeTo);
  }
  const isWeb = url.protocol === "http:" || url.protocol === "https:";
  const rawPath = !isWeb && url.host ? `/${url.host}${url.pathname}` : url.pathname || "/";
  return {
    pathname: normalizePathname(rawPath),
    search: url.search.replace(/^\?/, ""),
    hash: url.hash,
    state: undefined,
  };
}

/**
 * Renders a router location as an app URL: `/orders/42?x=1` becomes
 * `cannio://orders/42?x=1` with a scheme, or stays a relative href without
 * one (what `UrlScheme.setUrl` takes on the web).
 */
export function appUrlFromLocation(location: Location, options: AppUrlOptions = {}): string {
  const suffix = `${location.search ? `?${location.search}` : ""}${location.hash || ""}`;
  if (!options.scheme) return `${location.pathname}${suffix}`;
  const parts = location.pathname.split("/").filter((part) => part !== "");
  const [first, ...rest] = parts;
  if (first === undefined) return `${options.scheme}://${suffix}`;
  return `${options.scheme}://${first}${rest.length > 0 ? `/${rest.join("/")}` : ""}${suffix}`;
}
