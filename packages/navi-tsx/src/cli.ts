#!/usr/bin/env bun
import { writeFileSync } from "node:fs";
import { generateManifestFile } from "./node";

interface CliArgs {
  routesDir: string;
  out?: string;
  format: "json" | "ts";
}

function parseArgs(argv: string[]): CliArgs {
  let routesDir = "src/routes";
  let out: string | undefined;
  let format: "json" | "ts" | undefined;
  for (let index = 0; index < argv.length; index++) {
    const arg = argv[index]!;
    if (arg === "--out" || arg === "-o") {
      out = argv[++index];
    } else if (arg === "--format" || arg === "-f") {
      const value = argv[++index];
      if (value !== "json" && value !== "ts") throw new Error("--format expects json or ts");
      format = value;
    } else if (arg === "--routes" || arg === "-r") {
      routesDir = argv[++index] ?? routesDir;
    } else if (arg === "--help" || arg === "-h") {
      console.log(
        "Usage: navi-tsx [routesDir] [--out file] [--format json|ts] [--routes dir]",
      );
      process.exit(0);
    } else if (!arg.startsWith("-")) {
      routesDir = arg;
    }
  }
  const resolvedFormat = format ?? (out?.endsWith(".ts") ? "ts" : "json");
  return { routesDir, out, format: resolvedFormat };
}

const args = parseArgs(process.argv.slice(2));
const content = generateManifestFile(args.routesDir, { format: args.format });
if (args.out) {
  writeFileSync(args.out, content);
  console.log(`navi-tsx: wrote ${args.out}`);
} else {
  process.stdout.write(content);
}
