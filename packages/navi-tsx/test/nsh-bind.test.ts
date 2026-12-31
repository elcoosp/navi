import { beforeAll, describe, expect, mock, test } from "bun:test";
import { buildManifest } from "../src/conventions";
import { bindNsh, type NavScreen, type NavStackLike, type UrlSchemeLike } from "../src/nsh-bind";
import { createRouter } from "../src/router";

type Listener = (...args: any[]) => void;

const openedListeners: Listener[] = [];
const changedListeners: Listener[] = [];
const setUrlCalls: { url: string; history?: string }[] = [];
let currentUrl: string | null = null;

const fakeUrlScheme: UrlSchemeLike = {
  on(event: string, listener: Listener): () => void {
    if (event === "open") openedListeners.push(listener);
    else changedListeners.push(listener);
    return () => {
      const list = event === "open" ? openedListeners : changedListeners;
      const index = list.indexOf(listener);
      if (index >= 0) list.splice(index, 1);
    };
  },
  url: () => currentUrl,
  setUrl(url: string, options?: { history?: "replace" | "push" }) {
    setUrlCalls.push({ url, history: options?.history });
    currentUrl = url;
  },
} as unknown as UrlSchemeLike;

let lastNav: FakeNavStack<NavScreen> | null = null;

class FakeNavStack<R> implements NavStackLike<R> {
  private items: R[];
  onChange: ((routes: readonly R[]) => void) | null = null;

  constructor(routes: R[]) {
    this.items = routes.slice();
    lastNav = this as unknown as FakeNavStack<NavScreen>;
  }

  routes(): readonly R[] {
    return this.items;
  }

  private set(items: R[]): void {
    this.items = items;
    this.onChange?.(this.items);
  }

  push(route: R): void {
    this.set([...this.items, route]);
  }

  pop(count = 1): void {
    this.set(this.items.slice(0, Math.max(1, this.items.length - count)));
  }

  popToRoot(): void {
    this.set(this.items.slice(0, 1));
  }

  replace(route: R): void {
    this.set([...this.items.slice(0, -1), route]);
  }

  setRoutes(routes: R[]): void {
    this.set(routes.slice());
  }

  remove(route: R): void {
    this.set(this.items.filter((item) => item !== route));
  }
}

let fakeNav: FakeNavStack<NavScreen>;
let fakeCreateNavStack: (routes: NavScreen[]) => FakeNavStack<NavScreen>;

mock.module("nsh", () => ({
  UrlScheme: fakeUrlScheme,
  signal<T>(value: T) {
    let current = value;
    const accessor = (() => current) as (() => T) & { set(v: T): void };
    accessor.set = (next: T) => {
      current = next;
    };
    return accessor;
  },
  computed<T>(fn: () => T) {
    return () => fn();
  },
  effect(fn: () => void) {
    fn();
  },
  View: (props: any) => props,
  Text: (props: any) => props,
}));

mock.module("nsh/base", () => ({
  createNavStack: (routes: NavScreen[]) => fakeCreateNavStack(routes),
  NavStack: (props: any) => props,
  NavPage: (props: any) => props,
}));

mock.module("nsh/desktop", () => ({
  Window: (props: any) => props,
  currentWindow: () => null,
}));

const manifest = buildManifest([
  "src/routes/__root.tsx",
  "src/routes/index.tsx",
  "src/routes/orders/$id.tsx",
  "src/routes/$.tsx",
]);

function resetUrlScheme(): void {
  openedListeners.length = 0;
  changedListeners.length = 0;
  setUrlCalls.length = 0;
  currentUrl = null;
}

function makeNav(routes: NavScreen[]): FakeNavStack<NavScreen> {
  fakeNav = new FakeNavStack(routes);
  return fakeNav;
}

beforeAll(() => {
  fakeCreateNavStack = (routes) => makeNav(routes);
  fakeNav = makeNav([]);
});

describe("bindNsh (mocked nsh, nsh/base, nsh/desktop)", () => {
  test("sets the URL on every commit and syncs the NavStack", async () => {
    resetUrlScheme();
    const router = createRouter({ manifest });
    const binding = bindNsh({
      router,
      nav: fakeNav,
      urlScheme: fakeUrlScheme,
    });
    await router.ready();
    await router.go("orders/$id", { params: { id: "42" } });

    expect(setUrlCalls.map((call) => call.url)).toEqual(["/", "/orders/42"]);
    expect(setUrlCalls.every((call) => call.history === "replace")).toBe(true);
    expect(fakeNav.routes().map((screen) => screen.href)).toEqual(["/", "/orders/42"]);
    expect(fakeNav.routes()[1]).toMatchObject({
      routeId: "orders/$id",
      params: { id: "42" },
    });
    binding.dispose();
  });

  test("UrlScheme.on('open') deep-links into the router", async () => {
    resetUrlScheme();
    const router = createRouter({ manifest });
    const binding = bindNsh({ router, nav: fakeNav, urlScheme: fakeUrlScheme });
    await router.ready();
    for (const listener of [...openedListeners]) listener({ url: "cannio://orders/7?tab=live" });
    await router.ready();
    const state = await new Promise((resolve) => setTimeout(resolve, 0)).then(() =>
      router.getState(),
    );
    expect(state.location.pathname).toBe("/orders/7");
    expect(state.params).toEqual({ id: "7" });
    expect(state.search).toEqual({ tab: "live" });
    expect(fakeNav.routes().length).toBe(2);
    binding.dispose();
  });

  test("UrlScheme.on('change') follows external history moves without pushing", async () => {
    resetUrlScheme();
    const router = createRouter({ manifest });
    const binding = bindNsh({ router, nav: fakeNav, urlScheme: fakeUrlScheme });
    await router.ready();
    for (const listener of [...changedListeners]) {
      listener({ url: "/orders/5", reason: "back" });
    }
    await router.ready();
    await new Promise((resolve) => setTimeout(resolve, 0));
    const state = router.getState();
    expect(state.location.pathname).toBe("/orders/5");
    expect(state.lastAction).toBe("external");
    expect(router.history().entries().length).toBe(1);
    binding.dispose();
  });

  test("a native NavStack pop calls router.back()", async () => {
    resetUrlScheme();
    const router = createRouter({ manifest });
    const nav = makeNav([]);
    const binding = bindNsh({ router, nav, urlScheme: fakeUrlScheme });
    await router.ready();
    await router.go("orders/$id", { params: { id: "1" } });
    await router.go("orders/$id", { params: { id: "2" } });
    expect(nav.routes().length).toBe(3);

    const onChange = binding.onNavChange;
    nav.onChange = (routes) => onChange(routes);
    nav.pop();

    await router.ready();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(router.getState().location.pathname).toBe("/orders/1");
    expect(nav.routes().map((screen) => screen.href)).toEqual(["/", "/orders/1"]);
    binding.dispose();
  });

  test("createNshRouter boots from UrlScheme.url() and keeps screen identity", async () => {
    resetUrlScheme();
    currentUrl = "cannio://orders/99";
    const { createNshRouter } = await import("../src/nsh");
    const nav = createNshRouter({
      manifest,
      toAppUrl: (location) =>
        location.pathname === "/" ? "cannio://" : `cannio://${location.pathname.slice(1)}`,
    });
    await nav.router.ready();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(nav.router.getState().location.pathname).toBe("/orders/99");
    expect(nav.params()).toEqual({ id: "99" });
    expect(nav.route()?.id).toBe("orders/$id");
    const stack = nav.nav.routes();
    const firstScreen = stack[0];
    await nav.router.go("orders/$id", { params: { id: "100" } });
    const nextStack = nav.nav.routes();
    expect(nextStack[0]).toBe(firstScreen);
    expect(nextStack.length).toBe(stack.length + 1);
    expect(setUrlCalls[setUrlCalls.length - 1]?.url).toBe("cannio://orders/100");
    nav.dispose();
  });
});
