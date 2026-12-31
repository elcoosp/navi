import { createMemoryHistory, type MemoryHistory } from "./history";
import { locationToHref, parseLocation, parseSearch } from "./location";
import { hrefFor, matchChain, matchRoute } from "./match";
import { isNotFound, isRedirect, notFound, type NotFound, type Redirect } from "./redirect";
import type {
  HrefOptions,
  Location,
  Match,
  Params,
  RouteEntry,
  RouteIdOf,
  RouteManifest,
  SearchParams,
} from "./types";

export interface LoaderContext {
  location: Location;
  params: Params;
  search: SearchParams;
  route: RouteEntry;
  href: string;
  signal: AbortSignal;
}

export type Loader = (context: LoaderContext) => unknown;
export type GuardResult = void | boolean | Redirect | NotFound;
export type Guard = (context: LoaderContext) => GuardResult;

export interface ScrollPort {
  save(key: string): void;
  restore(key: string, options: { skipOnce: boolean }): void;
}

export type RouterAction =
  | "initial"
  | "push"
  | "replace"
  | "back"
  | "forward"
  | "external"
  | "refresh";

export type RouterStatus = "loading" | "ready" | "notFound" | "error";

export interface RouterState {
  status: RouterStatus;
  location: Location;
  href: string;
  entryKey: string;
  matches: Match[];
  params: Params;
  search: SearchParams;
  loaderData: Record<string, unknown>;
  error: unknown;
  lastAction: RouterAction;
}

export interface RouterOptions<M extends RouteManifest = RouteManifest> {
  manifest: M;
  history?: MemoryHistory;
  initial?: string | Location;
  loaders?: Record<string, Loader>;
  guards?: Record<string, Guard>;
  scroll?: ScrollPort;
  maxRedirects?: number;
}

export interface NavigateOptions {
  replace?: boolean;
  state?: unknown;
  external?: boolean;
}

export interface GoOptions extends NavigateOptions, HrefOptions {}

export interface Router<M extends RouteManifest = RouteManifest> {
  readonly manifest: M;
  history(): MemoryHistory;
  getState(): RouterState;
  subscribe(listener: (state: RouterState) => void): () => void;
  ready(): Promise<RouterState>;
  href(routeId: RouteIdOf<M>, options?: HrefOptions): string;
  go(routeId: RouteIdOf<M>, options?: GoOptions): Promise<RouterState>;
  navigate(to: string, options?: NavigateOptions): Promise<RouterState>;
  back(count?: number): Promise<RouterState>;
  forward(count?: number): Promise<RouterState>;
  refresh(): Promise<RouterState>;
  dispose(): void;
}

export function locationKey(location: Location): string {
  return `${location.pathname}${location.search ? `?${location.search}` : ""}`;
}

type Resolution =
  | {
      kind: "ready";
      matches: Match[];
      loaderData: Record<string, unknown>;
      location: Location;
      replace: boolean;
    }
  | { kind: "notFound"; error: NotFound; location: Location }
  | { kind: "error"; error: unknown; location: Location }
  | { kind: "aborted" };

export function createRouter<M extends RouteManifest>(options: RouterOptions<M>): Router<M> {
  const { manifest } = options;
  const maxRedirects = options.maxRedirects ?? 10;
  const history =
    options.history ??
    createMemoryHistory(
      typeof options.initial === "string"
        ? parseLocation(options.initial)
        : (options.initial ?? { pathname: "/", search: "", hash: "" }),
    );

  const initialLocation = history.current().location;
  let state: RouterState = {
    status: "loading",
    location: initialLocation,
    href: locationToHref(initialLocation),
    entryKey: history.current().key,
    matches: [],
    params: {},
    search: parseSearch(initialLocation.search),
    loaderData: {},
    error: undefined,
    lastAction: "initial",
  };

  const listeners = new Set<(state: RouterState) => void>();
  let token = 0;
  let controller: AbortController | null = null;
  let disposed = false;

  const publish = (next: RouterState): void => {
    state = next;
    for (const listener of [...listeners]) listener(state);
  };

  const contextFor = (
    match: Match,
    location: Location,
    signal: AbortSignal,
  ): LoaderContext => ({
    location,
    params: match.params,
    search: parseSearch(location.search),
    route: match.route,
    href: locationToHref(location),
    signal,
  });

  const runResolution = async (input: Location, signal: AbortSignal): Promise<Resolution> => {
    let location = input;
    let forceReplace = false;

    resolution: for (let hop = 0; hop <= maxRedirects; hop++) {
      const leaf = matchRoute(manifest, location.pathname);
      if (!leaf) {
        return { kind: "notFound", error: notFound(), location };
      }
      const matches = matchChain(manifest, leaf, location.pathname);
      const contexts = matches.map((match) => contextFor(match, location, signal));

      for (let index = 0; index < matches.length; index++) {
        const guard = options.guards?.[matches[index]!.route.id];
        if (!guard) continue;
        let result: GuardResult;
        try {
          result = await guard(contexts[index]!);
        } catch (error) {
          return { kind: "error", error, location };
        }
        if (signal.aborted) return { kind: "aborted" };
        if (isRedirect(result)) {
          location = parseLocation(result.to, location);
          if (result.replace) forceReplace = true;
          continue resolution;
        }
        if (isNotFound(result)) {
          return { kind: "notFound", error: result, location };
        }
        if (result === false) {
          return {
            kind: "notFound",
            error: notFound({ routeId: matches[index]!.route.id }),
            location,
          };
        }
      }

      const results = await Promise.all(
        matches.map(async (match, index) => {
          const loader = options.loaders?.[match.route.id];
          if (!loader) return { id: match.route.id, kind: "none" as const };
          try {
            const data = await loader(contexts[index]!);
            return { id: match.route.id, kind: "data" as const, data };
          } catch (error) {
            return { id: match.route.id, kind: "error" as const, error };
          }
        }),
      );
      if (signal.aborted) return { kind: "aborted" };

      for (const result of results) {
        if (result.kind === "error") {
          return { kind: "error", error: result.error, location };
        }
        if (result.kind === "data") {
          if (isRedirect(result.data)) {
            location = parseLocation(result.data.to, location);
            if (result.data.replace) forceReplace = true;
            continue resolution;
          }
          if (isNotFound(result.data)) {
            return { kind: "notFound", error: result.data, location };
          }
        }
      }

      const loaderData: Record<string, unknown> = {};
      for (const result of results) {
        if (result.kind === "data") loaderData[result.id] = result.data;
      }
      return { kind: "ready", matches, loaderData, location, replace: forceReplace };
    }

    return {
      kind: "error",
      error: new Error(`Too many redirects (max ${maxRedirects})`),
      location,
    };
  };

  const commit = (
    result: Resolution,
    action: RouterAction,
    requestedReplace: boolean,
  ): RouterState => {
    const previousKey = locationKey(state.location);
    const target = result.kind === "aborted" ? state.location : result.location;
    let effectiveAction = action;

    if (result.kind === "ready" || result.kind === "notFound") {
      if (action === "push" && !requestedReplace && !(result.kind === "ready" && result.replace)) {
        history.push(target);
        effectiveAction = "push";
      } else if (action === "push" || action === "replace") {
        history.replace(target);
        effectiveAction = "replace";
      } else if (action === "initial" || action === "external") {
        if (locationToHref(history.current().location) !== locationToHref(target)) {
          history.replace(target);
        }
      } else if (action === "back" || action === "forward" || action === "refresh") {
        if (locationToHref(history.current().location) !== locationToHref(target)) {
          history.replace(target);
        }
      }
    }

    const nextKey = locationKey(target);
    if (result.kind === "ready" && options.scroll && previousKey !== nextKey) {
      options.scroll.save(previousKey);
    }

    if (result.kind === "ready") {
      const leaf = result.matches[result.matches.length - 1];
      const status: RouterStatus = leaf?.route.kind === "notFound" ? "notFound" : "ready";
      if (options.scroll) options.scroll.restore(nextKey, { skipOnce: previousKey !== nextKey });
      publish({
        status,
        location: target,
        href: locationToHref(target),
        entryKey: history.current().key,
        matches: result.matches,
        params: leaf?.params ?? {},
        search: parseSearch(target.search),
        loaderData: result.loaderData,
        error: undefined,
        lastAction: effectiveAction,
      });
    } else if (result.kind === "notFound") {
      publish({
        status: "notFound",
        location: target,
        href: locationToHref(target),
        entryKey: history.current().key,
        matches: [],
        params: {},
        search: parseSearch(target.search),
        loaderData: {},
        error: result.error,
        lastAction: effectiveAction,
      });
    } else if (result.kind === "error") {
      publish({
        ...state,
        status: "error",
        location: target,
        href: locationToHref(target),
        matches: [],
        params: {},
        search: parseSearch(target.search),
        loaderData: {},
        error: result.error,
        lastAction: effectiveAction,
      });
    }
    return state;
  };

  const runNavigation = async (
    location: Location,
    action: RouterAction,
    replace: boolean,
  ): Promise<RouterState> => {
    if (disposed) return state;
    const myToken = ++token;
    controller?.abort();
    controller = new AbortController();
    const { signal } = controller;
    if (state.status !== "loading") {
      publish({ ...state, status: "loading", lastAction: action });
    }
    const result = await runResolution(location, signal);
    if (myToken !== token || disposed || result.kind === "aborted") return state;
    return commit(result, action, replace);
  };

  let inflight: Promise<RouterState> = runNavigation(history.current().location, "initial", true);

  const router: Router<M> = {
    manifest,
    history: () => history,
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    ready: () => inflight,
    href(routeId, hrefOptions) {
      return hrefFor(manifest, routeId, hrefOptions);
    },
    go(routeId, goOptions = {}) {
      const href = hrefFor(manifest, routeId, goOptions);
      return router.navigate(href, goOptions);
    },
    navigate(to, navigateOptions = {}) {
      const target = parseLocation(to, state.location);
      if (navigateOptions.state !== undefined) target.state = navigateOptions.state;
      const action: RouterAction = navigateOptions.external
        ? "external"
        : navigateOptions.replace
          ? "replace"
          : "push";
      inflight = runNavigation(target, action, navigateOptions.replace ?? false);
      return inflight;
    },
    back(count = 1) {
      if (!history.back(count)) return Promise.resolve(state);
      inflight = runNavigation(history.current().location, "back", false);
      return inflight;
    },
    forward(count = 1) {
      if (!history.forward(count)) return Promise.resolve(state);
      inflight = runNavigation(history.current().location, "forward", false);
      return inflight;
    },
    refresh() {
      inflight = runNavigation(state.location, "refresh", false);
      return inflight;
    },
    dispose() {
      disposed = true;
      controller?.abort();
      listeners.clear();
    },
  };
  return router;
}
