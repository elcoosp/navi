import { describe, expect, test } from "bun:test";
import {
  buildManifest,
  manifestToJson,
  manifestToTs,
  parseManifest,
} from "../src/conventions";
import { buildPath, hrefFor, paramNames } from "../src/match";

const FILES = [
  "src/routes/__root.tsx",
  "src/routes/index.tsx",
  "src/routes/_auth.tsx",
  "src/routes/_auth/login.tsx",
  "src/routes/(marketing)/about.tsx",
  "src/routes/users.tsx",
  "src/routes/users/index.tsx",
  "src/routes/users/$id.tsx",
  "src/routes/users/$id/index.tsx",
  "src/routes/users/$id/edit.tsx",
  "src/routes/users/{-$lang}.tsx",
  "src/routes/$.tsx",
  "src/routes/-draft.tsx",
  "src/routes/users/$id.test.tsx",
];

const manifest = buildManifest(FILES);
const byId = new Map(manifest.routes.map((route) => [route.id, route]));

describe("route conventions (aligned with navi-codegen)", () => {
  test("root, index, pathless layout and group", () => {
    expect(byId.get("__root")).toMatchObject({ pattern: "/", kind: "layout", parent: null });
    expect(byId.get("index")).toMatchObject({ pattern: "/", kind: "index", parent: "__root" });
    expect(byId.get("_auth")).toMatchObject({ pattern: "/", kind: "layout", parent: "__root" });
    expect(byId.get("_auth/login")).toMatchObject({
      pattern: "/login",
      kind: "page",
      parent: "_auth",
    });
    expect(byId.get("(marketing)/about")).toMatchObject({
      pattern: "/about",
      kind: "page",
      parent: "__root",
    });
  });

  test("directory layout, index and dynamic params", () => {
    expect(byId.get("users")).toMatchObject({ pattern: "/users", kind: "layout", parent: "__root" });
    expect(byId.get("users/index")).toMatchObject({
      pattern: "/users",
      kind: "index",
      parent: "users",
    });
    expect(byId.get("users/$id")).toMatchObject({
      pattern: "/users/$id",
      kind: "layout",
      parent: "users",
    });
    expect(byId.get("users/$id/index")).toMatchObject({
      pattern: "/users/$id",
      kind: "index",
      parent: "users/$id",
    });
    expect(byId.get("users/$id/edit")).toMatchObject({
      pattern: "/users/$id/edit",
      kind: "page",
      parent: "users/$id",
    });
  });

  test("optional segment and splat not-found", () => {
    expect(byId.get("users/{-$lang}")).toMatchObject({
      pattern: "/users/{-$lang}",
      kind: "page",
      parent: "users",
    });
    expect(paramNames("/users/{-$lang}")).toEqual(["lang"]);
    expect(byId.get("$")).toMatchObject({ pattern: "/$", kind: "notFound", parent: "__root" });
  });

  test("ignores prefixed, test and declaration files", () => {
    expect(byId.has("-draft")).toBe(false);
    expect(byId.has("users/$id.test")).toBe(false);
  });

  test("synthesizes a root layout when __root is missing", () => {
    const synthetic = buildManifest(["index.tsx", "about.tsx"]);
    const root = synthetic.routes.find((route) => route.id === "__root");
    expect(root).toMatchObject({ kind: "layout", pattern: "/", synthetic: true });
    expect(synthetic.routes.find((route) => route.id === "about")?.parent).toBe("__root");
  });

  test("duplicate non-layout patterns fail the build", () => {
    expect(() =>
      buildManifest(["(a)/about.tsx", "(b)/about.tsx", "__root.tsx"]),
    ).toThrow(/Duplicate route patterns/);
    expect(() => buildManifest(["users/index.tsx", "users.tsx", "__root.tsx"])).not.toThrow();
  });

  test("deterministic ordering: shallower files first, then path", () => {
    const ids = manifest.routes.map((route) => route.id);
    expect(ids[0]).toBe("__root");
    expect(ids.indexOf("index")).toBeLessThan(ids.indexOf("_auth/login"));
  });

  test("manifest JSON round-trips", () => {
    const json = manifestToJson(manifest);
    expect(parseManifest(json)).toEqual(manifest);
    expect(JSON.parse(json).version).toBe(1);
  });

  test("typed TS manifest emits RouteParams", () => {
    const ts = manifestToTs(manifest);
    expect(ts).toContain("export const routeManifest =");
    expect(ts).toContain("export type RouteId");
    expect(ts).toContain('"users/$id": {');
    expect(ts).toContain('"id": string;');
    expect(ts).toContain('"*splat": string;');
  });
});

describe("path building", () => {
  test("builds static, dynamic, optional and splat paths", () => {
    expect(buildPath("/users/$id", { id: "42" })).toBe("/users/42");
    expect(buildPath("/users/$id", { id: "a b" })).toBe("/users/a%20b");
    expect(buildPath("/users/{-$lang}", {})).toBe("/users");
    expect(buildPath("/users/{-$lang}", { lang: "fr" })).toBe("/users/fr");
    expect(buildPath("/$", { "*splat": "a/b" })).toBe("/a/b");
    expect(buildPath("/", {})).toBe("/");
    expect(() => buildPath("/users/$id", {})).toThrow(/Missing route param "id"/);
  });

  test("hrefFor adds search and hash", () => {
    expect(
      hrefFor(manifest, "users/$id", {
        params: { id: "42" },
        search: { tab: "live", page: 2, skip: undefined },
        hash: "top",
      }),
    ).toBe("/users/42?tab=live&page=2#top");
    expect(() => hrefFor(manifest, "nope")).toThrow(/Unknown route id/);
  });
});
