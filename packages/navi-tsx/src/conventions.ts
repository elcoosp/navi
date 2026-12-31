import { paramNames } from "./match";
import type { RouteEntry, RouteKind, RouteManifest } from "./types";

export interface ConventionsOptions {
  routesDir?: string;
  indexToken?: string;
  ignorePrefix?: string;
}

const ROUTE_EXTENSION = /\.(tsx|ts)$/;
const TEST_FILE = /\.(test|spec)\.[tj]sx?$/;
const DECLARATION_FILE = /\.d\.ts$/;

function normalizeRouteFile(file: string, options: ConventionsOptions): string | null {
  let normalized = file.replace(/\\/g, "/").replace(/^\.\//, "");
  const routesDir = (options.routesDir ?? "src/routes").replace(/\\/g, "/").replace(/^\.\//, "");
  const prefix = routesDir.endsWith("/") ? routesDir : `${routesDir}/`;
  if (normalized.startsWith(prefix)) normalized = normalized.slice(prefix.length);
  if (!ROUTE_EXTENSION.test(normalized)) return null;
  if (TEST_FILE.test(normalized) || DECLARATION_FILE.test(normalized)) return null;
  return normalized;
}

function stripExtension(file: string): string {
  return file.replace(ROUTE_EXTENSION, "");
}

function folderSegment(folder: string, indexToken: string): string | null {
  if (folder.startsWith("(") || folder.startsWith("_") || folder.startsWith("-")) return null;
  if (folder === "__root" || folder === indexToken) return null;
  return folder;
}

function fileSegment(stem: string, indexToken: string): string | null {
  if (stem === "__root" || stem === indexToken) return null;
  if (stem.startsWith("_")) return null;
  if (stem.startsWith("(") && stem.endsWith(")")) return null;
  return stem;
}

function patternOf(directories: string[], stem: string, indexToken: string): string {
  const segments: string[] = [];
  for (const folder of directories) {
    const segment = folderSegment(folder, indexToken);
    if (segment !== null) segments.push(segment);
  }
  const own = fileSegment(stem, indexToken);
  if (own !== null) segments.push(own);
  return segments.length === 0 ? "/" : `/${segments.join("/")}`;
}

function collectDirectories(files: string[]): Set<string> {
  const dirs = new Set<string>();
  for (const file of files) {
    const parts = file.split("/");
    for (let index = 1; index < parts.length; index++) {
      dirs.add(parts.slice(0, index).join("/"));
    }
  }
  return dirs;
}

export function buildManifest(files: string[], options: ConventionsOptions = {}): RouteManifest {
  const indexToken = options.indexToken ?? "index";
  const ignorePrefix = options.ignorePrefix ?? "-";
  const normalized = Array.from(
    new Set(
      files
        .map((file) => normalizeRouteFile(file, options))
        .filter((file): file is string => file !== null),
    ),
  ).filter((file) => {
    const base = file.split("/").pop() ?? "";
    return !base.startsWith(ignorePrefix);
  });

  const directories = collectDirectories(normalized);
  const routes: RouteEntry[] = [];
  for (const file of normalized) {
    const relative = stripExtension(file);
    const parts = relative.split("/");
    const stem = parts[parts.length - 1]!;
    const parentDirectories = parts.slice(0, -1);
    const isRoot = stem === "__root";
    const hasChildDirectory = directories.has([...parentDirectories, stem].join("/"));
    const isLayout = isRoot || stem.startsWith("_") || hasChildDirectory;
    let kind: RouteKind;
    if (isLayout) kind = "layout";
    else if (stem === indexToken) kind = "index";
    else if (stem === "$") kind = "notFound";
    else kind = "page";
    routes.push({
      id: relative,
      file,
      pattern: patternOf(parentDirectories, stem, indexToken),
      kind,
      parent: null,
    });
  }

  let root = routes.find((route) => route.id === "__root");
  if (!root) {
    root = {
      id: "__root",
      file: "__root.tsx",
      pattern: "/",
      kind: "layout",
      parent: null,
      synthetic: true,
    };
    routes.push(root);
  }
  const rootId = root.id;

  const layoutByDirectory = new Map<string, string>();
  for (const route of routes) {
    if (route.kind === "layout" && route.id !== rootId) {
      layoutByDirectory.set(route.id, route.id);
    }
  }
  for (const route of routes) {
    if (route.id === rootId) continue;
    const directory = route.id.split("/").slice(0, -1).join("/");
    const layout = layoutByDirectory.get(directory);
    route.parent = layout && layout !== route.id ? layout : rootId;
  }

  const byPattern = new Map<string, RouteEntry[]>();
  for (const route of routes) {
    if (route.kind === "layout") continue;
    const group = byPattern.get(route.pattern) ?? [];
    group.push(route);
    byPattern.set(route.pattern, group);
  }
  const conflicts: string[] = [];
  for (const [pattern, group] of byPattern) {
    if (group.length < 2) continue;
    conflicts.push(`  - \`${pattern}\` used by ${group.map((r) => `${r.id} (${r.file})`).join(", ")}`);
  }
  if (conflicts.length > 0) {
    throw new Error(`Duplicate route patterns detected:\n${conflicts.join("\n")}`);
  }

  routes.sort((a, b) => {
    const depth = a.file.split("/").length - b.file.split("/").length;
    return depth !== 0 ? depth : a.file.localeCompare(b.file);
  });
  return { version: 1, routes };
}

export function manifestToJson(manifest: RouteManifest): string {
  return `${JSON.stringify(manifest, null, 2)}\n`;
}

export function parseManifest(json: string): RouteManifest {
  const parsed = JSON.parse(json) as RouteManifest;
  if (parsed.version !== 1 || !Array.isArray(parsed.routes)) {
    throw new Error("Unsupported navi-tsx route manifest");
  }
  return parsed;
}

export function manifestToTs(manifest: RouteManifest): string {
  const params = manifest.routes
    .map((route) => {
      const names = paramNames(route.pattern);
      if (names.length === 0) {
        return `  ${JSON.stringify(route.id)}: Record<string, never>;`;
      }
      const fields = names.map((name) => `    ${JSON.stringify(name)}: string;`).join("\n");
      return `  ${JSON.stringify(route.id)}: {\n${fields}\n  };`;
    })
    .join("\n");
  return `// Generated by navi-tsx. Do not edit by hand.
export const routeManifest = ${JSON.stringify(manifest, null, 2)} as const;
export type RouteId = (typeof routeManifest)["routes"][number]["id"];
export type RouteParams = {
${params}
};
`;
}
