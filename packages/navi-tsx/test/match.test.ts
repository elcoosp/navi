import { describe, expect, test } from "bun:test";
import { buildManifest } from "../src/conventions";
import { computeRank, matchChain, matchRoute, parseSegments } from "../src/match";

const manifest = buildManifest([
  "src/routes/__root.tsx",
  "src/routes/index.tsx",
  "src/routes/users.tsx",
  "src/routes/users/index.tsx",
  "src/routes/users/$id.tsx",
  "src/routes/users/$id/index.tsx",
  "src/routes/users/new.tsx",
  "src/routes/users/{-$lang}.tsx",
  "src/routes/files/$.tsx",
  "src/routes/$.tsx",
]);

describe("segment parsing", () => {
  test("mirrors navi RoutePattern::parse", () => {
    expect(parseSegments("/users/[new]/$id/{$slug}/{-$lang}/$")).toEqual([
      { type: "static", value: "users" },
      { type: "static", value: "new" },
      { type: "dynamic", name: "id" },
      { type: "dynamic", name: "slug" },
      { type: "optional", name: "lang" },
      { type: "splat" },
    ]);
  });

  test("computeRank prefers deeper and static routes", () => {
    expect(computeRank("/users/new")).toBeGreaterThan(computeRank("/users/$id"));
    expect(computeRank("/users/$id")).toBeGreaterThan(computeRank("/users/{-$lang}"));
    expect(computeRank("/files/$")).toBeLessThan(computeRank("/files/$name"));
  });
});

describe("matching", () => {
  test("static beats dynamic, regardless of registration order", () => {
    const match = matchRoute(manifest, "/users/new");
    expect(match?.route.id).toBe("users/new");
    expect(match?.params).toEqual({});
  });

  test("dynamic params are captured and percent-decoded", () => {
    const match = matchRoute(manifest, "/users/42");
    expect(match?.route.id).toBe("users/$id/index");
    expect(match?.params).toEqual({ id: "42" });
    expect(matchRoute(manifest, "/users/a%20b")?.params).toEqual({ id: "a b" });
  });

  test("dynamic beats optional; optional matches when nothing else does", () => {
    expect(matchRoute(manifest, "/users/fr")?.route.id).toBe("users/$id/index");
    const optionalOnly = buildManifest(["__root.tsx", "users/{-$lang}.tsx"]);
    expect(matchRoute(optionalOnly, "/users/fr")).toMatchObject({
      route: { id: "users/{-$lang}" },
      params: { lang: "fr" },
    });
    expect(matchRoute(optionalOnly, "/users")).toMatchObject({
      route: { id: "users/{-$lang}" },
      params: {},
    });
  });

  test("index beats optional-skipped route on the same path", () => {
    expect(matchRoute(manifest, "/users")?.route.id).toBe("users/index");
  });

  test("splat catches unknown nested paths", () => {
    expect(matchRoute(manifest, "/files/reports/2026")?.params).toEqual({
      "*splat": "reports/2026",
    });
    expect(matchRoute(manifest, "/nope/nope")?.route.id).toBe("$");
  });

  test("trailing slashes are normalized", () => {
    expect(matchRoute(manifest, "/users/42/")?.route.id).toBe("users/$id/index");
    expect(matchRoute(manifest, "/")?.route.id).toBe("index");
  });

  test("match returns null when there is no catch-all", () => {
    const bare = buildManifest(["__root.tsx", "index.tsx"]);
    expect(matchRoute(bare, "/missing")).toBeNull();
  });

  test("matchChain follows parents from root to leaf with layout params", () => {
    const leaf = matchRoute(manifest, "/users/42")!;
    const chain = matchChain(manifest, leaf, "/users/42");
    expect(chain.map((m) => m.route.id)).toEqual(["__root", "users", "users/$id", "users/$id/index"]);
    expect(chain[2]!.params).toEqual({ id: "42" });
    expect(chain[3]!.params).toEqual({ id: "42" });
  });
});
