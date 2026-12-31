import { describe, expect, test } from "bun:test";
import { buildManifest } from "../src/conventions";
import { appUrlFromLocation, locationFromAppUrl } from "../src/deep-link";
import { createMemoryHistory } from "../src/history";
import { isNotFound, notFound, redirect } from "../src/redirect";
import { createRouter, locationKey, type ScrollPort } from "../src/router";

const manifest = buildManifest([
  "src/routes/__root.tsx",
  "src/routes/index.tsx",
  "src/routes/login.tsx",
  "src/routes/private.tsx",
  "src/routes/private/index.tsx",
  "src/routes/users/$id.tsx",
  "src/routes/$.tsx",
]);

describe("memory history", () => {
  test("push, replace, back and forward", () => {
    const history = createMemoryHistory({ pathname: "/", search: "", hash: "" });
    history.push({ pathname: "/a", search: "", hash: "" });
    history.push({ pathname: "/b", search: "", hash: "" });
    expect(history.entries().map((e) => e.location.pathname)).toEqual(["/", "/a", "/b"]);
    expect(history.back()).toBe(true);
    expect(history.location().pathname).toBe("/a");
    history.push({ pathname: "/c", search: "", hash: "" });
    expect(history.entries().map((e) => e.location.pathname)).toEqual(["/", "/a", "/c"]);
    expect(history.forward()).toBe(false);
    history.replace({ pathname: "/d", search: "", hash: "" });
    expect(history.location().pathname).toBe("/d");
  });
});

describe("router navigation", () => {
  test("initial route resolves to ready with matches and search", async () => {
    const router = createRouter({ manifest, initial: "/users/42?tab=live" });
    const state = await router.ready();
    expect(state.status).toBe("ready");
    expect(state.params).toEqual({ id: "42" });
    expect(state.search).toEqual({ tab: "live" });
    expect(state.matches.map((m) => m.route.id)).toEqual(["__root", "users/$id"]);
  });

  test("typed go() / href() navigate and push history", async () => {
    const router = createRouter({ manifest });
    await router.ready();
    const href = router.href("users/$id", { params: { id: "7" }, search: { tab: "x" } });
    expect(href).toBe("/users/7?tab=x");
    const state = await router.go("users/$id", { params: { id: "7" } });
    expect(state.status).toBe("ready");
    expect(state.params).toEqual({ id: "7" });
    expect(state.lastAction).toBe("push");
    expect(router.history().entries().length).toBe(2);
    const back = await router.back();
    expect(back.location.pathname).toBe("/");
    expect(back.lastAction).toBe("back");
  });

  test("replace does not grow history", async () => {
    const router = createRouter({ manifest });
    await router.ready();
    const state = await router.navigate("/login", { replace: true });
    expect(state.lastAction).toBe("replace");
    expect(router.history().entries().length).toBe(1);
  });

  test("async loaders run for the whole chain and expose data", async () => {
    const calls: string[] = [];
    const router = createRouter({
      manifest,
      initial: "/users/9",
      loaders: {
        __root: async () => {
          calls.push("root");
          await Promise.resolve();
          return { shell: true };
        },
        "users/$id": async ({ params }) => {
          calls.push(`user:${params.id}`);
          return { name: `User ${params.id}` };
        },
      },
    });
    const state = await router.ready();
    expect(state.status).toBe("ready");
    expect(state.loaderData).toEqual({
      __root: { shell: true },
      "users/$id": { name: "User 9" },
    });
    expect(calls.sort()).toEqual(["root", "user:9"]);
  });

  test("a guard redirects before loaders run", async () => {
    const loaderCalls: string[] = [];
    const router = createRouter({
      manifest,
      initial: "/private",
      guards: {
        private: ({ location }) =>
          location.pathname === "/private" ? redirect("/login", { replace: true }) : undefined,
      },
      loaders: {
        private: () => {
          loaderCalls.push("private");
          return { ok: true };
        },
        login: () => ({ form: true }),
      },
    });
    const state = await router.ready();
    expect(state.status).toBe("ready");
    expect(state.location.pathname).toBe("/login");
    expect(state.loaderData.login).toEqual({ form: true });
    expect(loaderCalls).toEqual([]);
    expect(router.history().entries().length).toBe(1);
  });

  test("a loader returned redirect replaces the target", async () => {
    const router = createRouter({
      manifest,
      initial: "/users/1",
      loaders: {
        "users/$id": ({ params }) =>
          params.id === "missing" ? redirect("/login", { replace: true }) : { id: params.id },
        login: () => "login",
      },
    });
    await router.ready();
    const state = await router.go("users/$id", { params: { id: "missing" } });
    expect(state.location.pathname).toBe("/login");
    expect(state.lastAction).toBe("replace");
  });

  test("redirect loops stop with an error", async () => {
    const router = createRouter({
      manifest,
      initial: "/private",
      maxRedirects: 3,
      guards: { private: () => redirect("/private") },
    });
    const state = await router.ready();
    expect(state.status).toBe("error");
    expect(String((state.error as Error).message)).toContain("Too many redirects");
  });

  test("guard or loader returning notFound sets notFound status", async () => {
    const router = createRouter({
      manifest,
      initial: "/users/1",
      loaders: { "users/$id": () => notFound({ routeId: "users/$id" }) },
    });
    const state = await router.ready();
    expect(state.status).toBe("notFound");
    expect(isNotFound(state.error)).toBe(true);
  });

  test("unknown path without catch-all is notFound", async () => {
    const bare = buildManifest(["__root.tsx", "index.tsx"]);
    const router = createRouter({ manifest: bare, initial: "/nowhere" });
    const state = await router.ready();
    expect(state.status).toBe("notFound");
    expect(isNotFound(state.error)).toBe(true);
  });

  test("splat catch-all route renders as notFound with its matches", async () => {
    const router = createRouter({ manifest, initial: "/does-not-exist" });
    const state = await router.ready();
    expect(state.status).toBe("notFound");
    expect(state.matches[state.matches.length - 1]?.route.id).toBe("$");
    expect(state.params).toEqual({ "*splat": "does-not-exist" });
  });

  test("stale loaders are discarded when a newer navigation starts", async () => {
    let resolveSlow: ((value: unknown) => void) | undefined;
    const router = createRouter({
      manifest,
      initial: "/",
      loaders: {
        "users/$id": ({ params }) =>
          params.id === "slow"
            ? new Promise((resolve) => {
                resolveSlow = resolve;
              })
            : { id: params.id },
      },
    });
    await router.ready();
    const slow = router.go("users/$id", { params: { id: "slow" } });
    const fast = router.go("users/$id", { params: { id: "fast" } });
    const fastState = await fast;
    expect(fastState.params).toEqual({ id: "fast" });
    resolveSlow?.({ id: "slow" });
    await slow;
    expect(router.getState().params).toEqual({ id: "fast" });
  });

  test("loader errors set error status and keep the location out of history", async () => {
    const router = createRouter({
      manifest,
      initial: "/",
      loaders: {
        "users/$id": () => {
          throw new Error("boom");
        },
      },
    });
    await router.ready();
    const before = router.history().entries().length;
    const state = await router.go("users/$id", { params: { id: "1" } });
    expect(state.status).toBe("error");
    expect((state.error as Error).message).toBe("boom");
    expect(router.history().entries().length).toBe(before);
  });

  test("scroll port saves previous and restores next location", async () => {
    const events: string[] = [];
    const scroll: ScrollPort = {
      save: (key) => events.push(`save:${key}`),
      restore: (key, { skipOnce }) => events.push(`restore:${key}:${skipOnce}`),
    };
    const router = createRouter({ manifest, initial: "/", scroll });
    await router.ready();
    events.length = 0;
    await router.go("users/$id", { params: { id: "3" }, search: { tab: "a" } });
    expect(events).toEqual([
      "save:/",
      "restore:/users/3?tab=a:true",
    ]);
    expect(locationKey({ pathname: "/users/3", search: "tab=a", hash: "" })).toBe(
      "/users/3?tab=a",
    );
  });
});

describe("deep links", () => {
  test("rebases scheme host into the pathname", () => {
    expect(locationFromAppUrl("cannio://orders/42")).toEqual({
      pathname: "/orders/42",
      search: "",
      hash: "",
      state: undefined,
    });
    expect(locationFromAppUrl("cannio:///orders/42?tab=live#top")).toMatchObject({
      pathname: "/orders/42",
      search: "tab=live",
      hash: "#top",
    });
    expect(locationFromAppUrl("https://example.com/orders/42")).toMatchObject({
      pathname: "/orders/42",
    });
  });

  test("renders app URLs with the scheme convention", () => {
    const location = { pathname: "/orders/42", search: "x=1", hash: "" };
    expect(appUrlFromLocation(location, { scheme: "cannio" })).toBe("cannio://orders/42?x=1");
    expect(appUrlFromLocation(location)).toBe("/orders/42?x=1");
    expect(appUrlFromLocation({ pathname: "/", search: "", hash: "" }, { scheme: "cannio" })).toBe(
      "cannio://",
    );
  });
});
