import { readdirSync, statSync } from "node:fs";
import { join, relative, sep } from "node:path";
import {
  buildManifest,
  manifestToJson,
  manifestToTs,
  type ConventionsOptions,
} from "./conventions";
import type { RouteManifest } from "./types";

export function listRouteFiles(routesDir: string): string[] {
  const files: string[] = [];
  const walk = (directory: string): void => {
    for (const name of readdirSync(directory).sort()) {
      const full = join(directory, name);
      if (statSync(full).isDirectory()) walk(full);
      else files.push(relative(routesDir, full).split(sep).join("/"));
    }
  };
  walk(routesDir);
  return files;
}

export function scanRoutesDirectory(
  routesDir: string,
  options: ConventionsOptions = {},
): RouteManifest {
  return buildManifest(listRouteFiles(routesDir), { ...options, routesDir });
}

export interface GenerateOptions extends ConventionsOptions {
  format?: "json" | "ts";
}

export function generateManifestFile(routesDir: string, options: GenerateOptions = {}): string {
  const manifest = scanRoutesDirectory(routesDir, options);
  return options.format === "ts" ? manifestToTs(manifest) : manifestToJson(manifest);
}
