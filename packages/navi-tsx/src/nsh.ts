import { UrlScheme, computed, signal } from "nsh";
import type { Accessor } from "nsh";
import { createNavStack } from "nsh/base";
import { locationFromAppUrl } from "./deep-link";
import { locationToHref } from "./location";
import {
  bindNsh,
  screensForHistory,
  type NavScreen,
  type NavStackLike,
  type UrlHistory,
  type UrlSchemeLike,
} from "./nsh-bind";
import {
  createRouter,
  type GoOptions,
  type NavigateOptions,
  type Router,
  type RouterOptions,
  type RouterState,
} from "./router";
import type {
  HrefOptions,
  Location,
  Match,
  Params,
  RouteEntry,
  RouteIdOf,
  RouteManifest,
} from "./types";

export interface NshRouterOptions<M extends RouteManifest> extends RouterOptions<M> {
  initialUrl?: string;
  toAppUrl?: (location: Location) => string;
  fromAppUrl?: (url: string) => Location;
  urlHistory?: UrlHistory;
  openReplace?: boolean;
}

export interface NshRouter<M extends RouteManifest> {
  router: Router<M>;
  nav: NavStackLike<NavScreen>;
  state: Accessor<RouterState>;
  params: Accessor<Params>;
  matches: Accessor<Match[]>;
  route: Accessor<RouteEntry | null>;
  href(routeId: RouteIdOf<M>, options?: HrefOptions): string;
  go(routeId: RouteIdOf<M>, options?: GoOptions): Promise<RouterState>;
  navigate(to: string, options?: NavigateOptions): Promise<RouterState>;
  onNavChange(routes: readonly NavScreen[]): void;
  dispose(): void;
}

export function createNshRouter<M extends RouteManifest>(
  options: NshRouterOptions<M>,
): NshRouter<M> {
  const fromAppUrl = options.fromAppUrl ?? ((url: string) => locationFromAppUrl(url));
  const launchUrl = UrlScheme.url();
  const initial =
    options.initial ??
    (launchUrl !== null
      ? locationToHref(fromAppUrl(launchUrl))
      : (options.initialUrl ?? "/"));
  const router = createRouter({ ...options, initial });
  const state = signal<RouterState>(router.getState());
  const unsubscribe = router.subscribe((next) => state.set(next));
  const screenCache = new Map<string, NavScreen>();
  const nav = createNavStack<NavScreen>(
    screensForHistory(router.manifest, router.history(), screenCache),
  );
  const binding = bindNsh({
    router,
    nav,
    urlScheme: UrlScheme as unknown as UrlSchemeLike,
    toAppUrl: options.toAppUrl,
    fromAppUrl,
    urlHistory: options.urlHistory,
    screenCache,
    openReplace: options.openReplace,
  });
  const params = computed(() => state().params);
  const matches = computed(() => state().matches);
  const route = computed(() => {
    const current = state().matches;
    return current.length > 0 ? current[current.length - 1]!.route : null;
  });
  return {
    router,
    nav,
    state,
    params,
    matches,
    route,
    href: (routeId, hrefOptions) => router.href(routeId, hrefOptions),
    go: (routeId, goOptions) => router.go(routeId, goOptions),
    navigate: (to, navigateOptions) => router.navigate(to, navigateOptions),
    onNavChange: binding.onNavChange,
    dispose() {
      binding.dispose();
      unsubscribe();
      router.dispose();
    },
  };
}
