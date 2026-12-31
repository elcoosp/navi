import { appUrlFromLocation, locationFromAppUrl } from "./deep-link";
import type { MemoryHistory } from "./history";
import { locationToHref, parseSearch } from "./location";
import { matchRoute } from "./match";
import type { Router, RouterState } from "./router";
import type { Location, Params, RouteManifest, SearchParams } from "./types";

export interface NavScreen {
  key: string;
  href: string;
  routeId: string | null;
  params: Params;
  search: SearchParams;
  location: Location;
}

export interface NavStackLike<R> {
  routes(): readonly R[];
  push(route: R): void;
  pop(count?: number): void;
  popToRoot(): void;
  replace(route: R): void;
  setRoutes(routes: R[]): void;
  remove(route: R): void;
}

export interface UrlSchemeLike {
  on(event: "open", listener: (event: { url: string }) => void): () => void;
  on(
    event: "change",
    listener: (event: { url: string; reason: "back" | "forward" | "address" }) => void,
  ): () => void;
  url(): string | null;
  setUrl(url: string, options?: { history?: "replace" | "push" }): void;
}

export type UrlHistory = "replace" | "push" | ((state: RouterState) => "replace" | "push");

export function screensForHistory(
  manifest: RouteManifest,
  history: MemoryHistory,
  cache: Map<string, NavScreen> = new Map(),
): NavScreen[] {
  return history
    .entries()
    .slice(0, history.index() + 1)
    .map((entry) => {
      const href = locationToHref(entry.location);
      const cacheKey = `${entry.key}|${href}`;
      const cached = cache.get(cacheKey);
      if (cached) return cached;
      const match = matchRoute(manifest, entry.location.pathname);
      const screen: NavScreen = {
        key: cacheKey,
        href,
        routeId: match?.route.id ?? null,
        params: match?.params ?? {},
        search: parseSearch(entry.location.search),
        location: entry.location,
      };
      cache.set(cacheKey, screen);
      return screen;
    });
}

export function screensForRouter<M extends RouteManifest>(
  router: Router<M>,
  cache: Map<string, NavScreen> = new Map(),
): NavScreen[] {
  return screensForHistory(router.manifest, router.history(), cache);
}

export interface BindNshOptions<M extends RouteManifest> {
  router: Router<M>;
  nav?: NavStackLike<NavScreen>;
  urlScheme?: UrlSchemeLike;
  toAppUrl?: (location: Location) => string;
  fromAppUrl?: (url: string) => Location;
  urlHistory?: UrlHistory;
  screenCache?: Map<string, NavScreen>;
  openReplace?: boolean;
}

export interface NshBinding<M extends RouteManifest> {
  router: Router<M>;
  nav: NavStackLike<NavScreen> | undefined;
  onNavChange(routes: readonly NavScreen[]): void;
  screens(): NavScreen[];
  dispose(): void;
}

export function bindNsh<M extends RouteManifest>(options: BindNshOptions<M>): NshBinding<M> {
  const { router, nav, urlScheme } = options;
  const cache = options.screenCache ?? new Map<string, NavScreen>();
  const toAppUrl = options.toAppUrl ?? ((location: Location) => appUrlFromLocation(location));
  const fromAppUrl = options.fromAppUrl ?? ((url: string) => locationFromAppUrl(url));
  const urlHistory: UrlHistory = options.urlHistory ?? "replace";

  const sameScreens = (left: readonly NavScreen[], right: readonly NavScreen[]): boolean =>
    left.length === right.length && left.every((screen, index) => screen.key === right[index]!.key);

  const syncNav = (): void => {
    if (!nav) return;
    const desired = screensForHistory(router.manifest, router.history(), cache);
    if (sameScreens(nav.routes(), desired)) return;
    nav.setRoutes(desired);
  };

  const onNavChange = (routes: readonly NavScreen[]): void => {
    const desired = screensForHistory(router.manifest, router.history(), cache);
    if (sameScreens(routes, desired)) return;
    if (
      routes.length < desired.length &&
      routes.every((screen, index) => screen.key === desired[index]!.key)
    ) {
      void router.back(desired.length - routes.length);
      return;
    }
    const top = routes[routes.length - 1];
    if (top) void router.navigate(top.href, { replace: true });
  };

  const unsubscribe = router.subscribe((state) => {
    if (state.status === "loading") return;
    syncNav();
    if (!urlScheme) return;
    const history =
      typeof urlHistory === "function" ? urlHistory(state) : urlHistory;
    urlScheme.setUrl(toAppUrl(state.location), { history });
  });

  const disposers: (() => void)[] = [];
  if (urlScheme) {
    disposers.push(
      urlScheme.on("open", ({ url }) => {
        const location = fromAppUrl(url);
        void router.navigate(locationToHref(location), {
          replace: options.openReplace ?? false,
        });
      }),
    );
    disposers.push(
      urlScheme.on("change", ({ url }) => {
        const location = fromAppUrl(url);
        void router.navigate(locationToHref(location), { replace: true, external: true });
      }),
    );
  }

  return {
    router,
    nav,
    onNavChange,
    screens: () => screensForHistory(router.manifest, router.history(), cache),
    dispose() {
      unsubscribe();
      for (const dispose of disposers) dispose();
    },
  };
}
