import type { Location, SearchInput, SearchParams, SearchValue } from "./types";

const BASE = "https://navi.invalid";

export function normalizePathname(pathname: string): string {
  let normalized = pathname.startsWith("/") ? pathname : `/${pathname}`;
  normalized = normalized.replace(/\/{2,}/g, "/");
  if (normalized.length > 1 && normalized.endsWith("/")) {
    normalized = normalized.slice(0, -1);
  }
  return normalized === "" ? "/" : normalized;
}

export function locationToHref(location: Location): string {
  const search = location.search ? `?${location.search}` : "";
  const hash = location.hash ? (location.hash.startsWith("#") ? location.hash : `#${location.hash}`) : "";
  return `${location.pathname}${search}${hash}`;
}

export function parseLocation(input: string, base?: Location): Location {
  const baseHref = base ? locationToHref(base) : "/";
  const url = new URL(input, `${BASE}${baseHref}`);
  return {
    pathname: normalizePathname(url.pathname),
    search: url.search.replace(/^\?/, ""),
    hash: url.hash,
    state: undefined,
  };
}

export function parseSearch(search: string): SearchParams {
  const params = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  const out: SearchParams = {};
  for (const [key, value] of params) {
    const existing = out[key];
    if (existing === undefined) {
      out[key] = value;
    } else if (typeof existing === "string") {
      out[key] = [existing, value];
    } else {
      existing.push(value);
    }
  }
  return out;
}

function toSearchStrings(value: SearchInput[string]): SearchValue | undefined {
  if (value === undefined || value === null) return undefined;
  if (Array.isArray(value)) {
    return value.map((item) => String(item));
  }
  return String(value as string | number | boolean);
}

export function stringifySearch(input: SearchInput | SearchParams): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(input)) {
    const normalized = toSearchStrings(value as SearchInput[string]);
    if (normalized === undefined) continue;
    if (typeof normalized === "string") {
      params.append(key, normalized);
    } else {
      for (const item of normalized) params.append(key, item);
    }
  }
  return params.toString();
}
