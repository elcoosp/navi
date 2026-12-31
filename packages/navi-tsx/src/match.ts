import { normalizePathname, parseSearch, stringifySearch } from "./location";
import type {
  HrefOptions,
  Match,
  Params,
  RouteEntry,
  RouteManifest,
  SearchParams,
} from "./types";

export type Segment =
  | { type: "static"; value: string }
  | { type: "dynamic"; name: string }
  | { type: "optional"; name: string }
  | { type: "splat" };

function parseSegment(part: string): Segment {
  if (part.length > 2 && part.startsWith("[") && part.endsWith("]")) {
    return { type: "static", value: part.slice(1, -1) };
  }
  if (part.startsWith("{-$") && part.endsWith("}")) {
    const name = part.slice(3, -1);
    if (name !== "" && !name.includes("$")) return { type: "optional", name };
  }
  if (part.startsWith("{$") && part.endsWith("}")) {
    const name = part.slice(2, -1);
    if (name !== "") return { type: "dynamic", name };
  }
  if (part === "$") return { type: "splat" };
  if (part.startsWith("$") && part.length > 1) {
    return { type: "dynamic", name: part.slice(1) };
  }
  return { type: "static", value: part };
}

export function parseSegments(pattern: string): Segment[] {
  return pattern
    .split("/")
    .filter((part) => part !== "")
    .map(parseSegment);
}

export function computeRank(pattern: string | Segment[]): number {
  const segments = typeof pattern === "string" ? parseSegments(pattern) : pattern;
  const depth = segments.length;
  const staticCount = segments.filter((s) => s.type === "static").length;
  const dynamicCount = segments.filter((s) => s.type === "dynamic").length;
  const optionalCount = segments.filter((s) => s.type === "optional").length;
  const hasSplat = segments.some((s) => s.type === "splat");
  let rank = depth * 10_000;
  rank += staticCount * 100;
  rank += dynamicCount * 10;
  rank += optionalCount * 5;
  if (hasSplat) rank -= 5_000;
  return rank;
}

export function paramNames(pattern: string): string[] {
  return parseSegments(pattern).flatMap((segment) => {
    if (segment.type === "dynamic" || segment.type === "optional") return [segment.name];
    if (segment.type === "splat") return ["*splat"];
    return [];
  });
}

const PRIORITY_STATIC = 3;
const PRIORITY_DYNAMIC = 2;
const PRIORITY_OPTIONAL = 1;
const PRIORITY_SPLAT = 0;

interface InternalMatch {
  params: Params;
  kinds: number[];
  skippedOptional: number;
}

function decodeSegment(segment: string): string {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

export function pathSegments(pathname: string): string[] {
  return normalizePathname(pathname)
    .split("/")
    .filter((segment) => segment !== "")
    .map(decodeSegment);
}

function matchPattern(
  segments: Segment[],
  path: string[],
  allowTrailing: boolean,
): InternalMatch | null {
  const visit = (
    index: number,
    position: number,
    params: Params,
    kinds: number[],
    skippedOptional: number,
  ): InternalMatch | null => {
    if (index === segments.length) {
      if (position === path.length || allowTrailing) {
        return { params, kinds, skippedOptional };
      }
      return null;
    }
    const segment = segments[index]!;
    switch (segment.type) {
      case "static": {
        if (position < path.length && path[position] === segment.value) {
          return visit(index + 1, position + 1, params, [...kinds, PRIORITY_STATIC], skippedOptional);
        }
        return null;
      }
      case "dynamic": {
        if (position >= path.length) return null;
        return visit(
          index + 1,
          position + 1,
          { ...params, [segment.name]: path[position]! },
          [...kinds, PRIORITY_DYNAMIC],
          skippedOptional,
        );
      }
      case "optional": {
        if (position < path.length) {
          const consumed = visit(
            index + 1,
            position + 1,
            { ...params, [segment.name]: path[position]! },
            [...kinds, PRIORITY_OPTIONAL],
            skippedOptional,
          );
          if (consumed) return consumed;
        }
        return visit(index + 1, position, params, kinds, skippedOptional + 1);
      }
      case "splat": {
        if (position >= path.length) return null;
        const rest = path.slice(position);
        return {
          params: { ...params, "*splat": rest.join("/") },
          kinds: [...kinds, ...rest.map(() => PRIORITY_SPLAT)],
          skippedOptional,
        };
      }
    }
  };
  return visit(0, 0, {}, [], 0);
}

function compareCandidates(a: InternalMatch, b: InternalMatch): number {
  const length = Math.max(a.kinds.length, b.kinds.length);
  for (let index = 0; index < length; index++) {
    const left = a.kinds[index] ?? -1;
    const right = b.kinds[index] ?? -1;
    if (left !== right) return right - left;
  }
  if (a.skippedOptional !== b.skippedOptional) {
    return a.skippedOptional - b.skippedOptional;
  }
  return 0;
}

export function matchRoute(manifest: RouteManifest, pathname: string): Match | null {
  const path = pathSegments(pathname);
  let best: { route: RouteEntry; params: Params; score: InternalMatch } | null = null;
  for (const route of manifest.routes) {
    if (route.kind === "layout") continue;
    const result = matchPattern(parseSegments(route.pattern), path, false);
    if (!result) continue;
    if (!best || compareCandidates(result, best.score) < 0) {
      best = { route, params: result.params, score: result };
    }
  }
  return best ? { route: best.route, params: best.params } : null;
}

export function matchChain(manifest: RouteManifest, leaf: Match, pathname: string): Match[] {
  const byId = new Map(manifest.routes.map((route) => [route.id, route]));
  const path = pathSegments(pathname);
  const chain: Match[] = [];
  let current: RouteEntry | undefined = leaf.route;
  let guard = 0;
  while (current && guard++ <= manifest.routes.length) {
    const params =
      current.id === leaf.route.id
        ? leaf.params
        : (matchPattern(parseSegments(current.pattern), path, true)?.params ?? {});
    chain.push({ route: current, params });
    if (current.parent === null) break;
    current = byId.get(current.parent);
  }
  return chain.reverse();
}

export function buildPath(pattern: string, params: Params = {}): string {
  const segments = parseSegments(pattern);
  const out: string[] = [];
  for (const segment of segments) {
    switch (segment.type) {
      case "static":
        out.push(encodeURIComponent(segment.value));
        break;
      case "dynamic": {
        const value = params[segment.name];
        if (value === undefined) {
          throw new Error(`Missing route param "${segment.name}" for pattern "${pattern}"`);
        }
        out.push(encodeURIComponent(value));
        break;
      }
      case "optional": {
        const value = params[segment.name];
        if (value !== undefined && value !== "") out.push(encodeURIComponent(value));
        break;
      }
      case "splat": {
        const value = params["*splat"] ?? params["splat"];
        if (value === undefined) {
          throw new Error(`Missing splat param "*splat" for pattern "${pattern}"`);
        }
        for (const part of value.split("/").filter((p) => p !== "")) {
          out.push(encodeURIComponent(part));
        }
        break;
      }
    }
  }
  return `/${out.join("/")}`;
}

export function hrefFor(manifest: RouteManifest, routeId: string, options: HrefOptions = {}): string {
  const route = manifest.routes.find((entry) => entry.id === routeId);
  if (!route) throw new Error(`Unknown route id "${routeId}"`);
  const path = buildPath(route.pattern, options.params);
  const search = options.search ? stringifySearch(options.search) : "";
  const rawHash = options.hash ?? "";
  const hash = rawHash ? (rawHash.startsWith("#") ? rawHash : `#${rawHash}`) : "";
  return `${path}${search ? `?${search}` : ""}${hash}`;
}

export function parseSearchOf(location: { search: string }): SearchParams {
  return parseSearch(location.search);
}
