# navi-tsx

File-based, typed routing for Native Shell (NSH) TSX apps. The route
conventions, manifest format, matching order, loaders, guards, redirects and
scroll hooks mirror navi's Rust router (`navi-codegen` + `navi-router-core`),
so an app written in TSX gets the same routing model as one written in Rust.

```
src/                      packages/navi-tsx/src
  conventions.ts          file -> route manifest (same rules as navi-codegen)
  match.ts                matching: static > dynamic > optional > splat
  history.ts              in-memory history (push / replace / back / forward)
  router.ts               manifest + history + loaders + guards + redirects
  deep-link.ts            app URL <-> router location
  nsh-bind.ts             pure bridge: history -> NavStack, commits -> UrlScheme
  nsh.ts                  NSH concrete wiring (imports "nsh" and "nsh/base")
  components.tsx          Link, Navigate, useParams (NSH JSX)
  node.ts, cli.ts         manifest generator for Node/Bun
```

## Route conventions

Aligned with `navi-codegen` (`src/routes` by default):

| File | Pattern | Kind |
| --- | --- | --- |
| `__root.tsx` | `/` | root layout (synthesised if missing) |
| `_layout.tsx` / `_auth.tsx` | `/` | pathless layout; wraps its directory |
| `users.tsx` next to `users/` | `/users` | layout for the directory |
| `index.tsx` | directory path (or `/`) | index route |
| `users/$id.tsx` | `/users/$id` | dynamic param `id` |
| `users/{-$lang}.tsx` | `/users/{-$lang}` | optional param `lang` |
| `($group)/about.tsx` | `/about` | route group, transparent |
| `$.tsx` | `/$` | splat / not-found route (`params["*splat"]`) |
| `-draft.tsx` | — | ignored (`ignorePrefix`) |

Duplicate patterns among non-layout routes fail manifest generation, like
`RouteTree::validate` does in Rust.

## Generate the manifest

```sh
bun packages/navi-tsx/src/cli.ts src/routes --out src/routes.gen.ts --format ts
# or: pnpm --filter navi-tsx manifest src/routes --out src/routes.gen.ts
```

`--format ts` emits `routeManifest` (`as const`), `RouteId` and `RouteParams`.
`--format json` emits the plain manifest (`{ version: 1, routes: [...] }`).
At runtime, build the same manifest in memory with `buildManifest(files)`.

## Runtime

```ts
import { createRouter, redirect, notFound } from "navi-tsx";

const router = createRouter({
  manifest,
  initial: "/",
  guards: {
    "admin": ({ location }) => (signedIn() ? undefined : redirect("/login", { replace: true })),
  },
  loaders: {
    "orders/$id": async ({ params }) => {
      const order = await api.order(params.id!);
      return order ?? notFound();
    },
  },
  scroll: scrollPort, // { save(key), restore(key, { skipOnce }) }
});

await router.ready();

router.href("orders/$id", { params: { id: "42" }, search: { tab: "live" } });
await router.go("orders/$id", { params: { id: "42" } });
await router.navigate("/login", { replace: true });
await router.back();
```

- `RouterState`: `status` (`loading | ready | notFound | error`), `location`,
  `matches` (root layout -> leaf), `params` (leaf), `search`, `loaderData`
  (by route id), `error`, `lastAction`.
- Guards and loaders run root -> leaf; a returned `redirect(to)` is followed
  (max `maxRedirects`, default 10) and `notFound()` sets `status: "notFound"`.
- Loaders for a navigation run in parallel and are cancelled (AbortSignal)
  when a newer navigation starts; stale results are discarded.
- `scroll.save(previousKey)` / `scroll.restore(nextKey, { skipOnce })` fire on
  commits where `pathname + search` changes (location keys).

## NSH wiring

`src/nsh.ts` imports `UrlScheme`, `signal` and `computed` from `"nsh"` and
`createNavStack` from `"nsh/base"`. It does not need `nsh/desktop`.

```tsx
import { mount, Text, View } from "nsh";
import { NavPage, NavStack } from "nsh/base";
import { createNshRouter } from "navi-tsx/nsh";
import { Link, useParams } from "navi-tsx/components";
import { routeManifest } from "./routes.gen";

const app = createNshRouter({
  manifest: routeManifest,
  loaders: { "orders/$id": ({ params }) => api.order(params.id!) },
  toAppUrl: (location) => `cannio://${location.pathname.slice(1)}${location.search ? `?${location.search}` : ""}`,
});

function App() {
  return (
    <NavStack state={app.nav} style={{ flex: 1 }} onChange={app.onNavChange}>
      {(screen) => {
        const route = screen.routeId;
        const params = useParams(app);
        return (
          <NavPage title={route ?? "Not found"}>
            <View>
              <Link nav={app} to="orders/$id" params={{ id: "42" }}>
                <Text>Order 42</Text>
              </Link>
              <Text>{route === "orders/$id" ? params()["id"] : ""}</Text>
            </View>
          </NavPage>
        );
      }}
    </NavStack>
  );
}

mount(App);
```

What the adapter does:

- **NavStack**: mirrors the router's history stack (one `NavScreen` per
  history entry). Pages keep object identity while their entry stays, so
  `NavStack` keeps their state. A native pop (back button/swipe) calls
  `router.back()` through `onNavChange`.
- **Deep links**: `UrlScheme.on("open")` navigates to the link (host rebased
  into the path: `cannio://orders/42` -> `/orders/42`). The launch URL is
  read from `UrlScheme.url()` before the first commit.
- **Web/external moves**: `UrlScheme.on("change")` follows back/forward/address
  changes with `replace: true, external: true` (no extra history entry).
- **URL sync**: every non-loading commit calls
  `UrlScheme.setUrl(toAppUrl(location), { history })`. `history` defaults to
  `"replace"`; pass `urlHistory: "push"` (or a function of the state) for
  address-only places such as a selected tab.

`bindNsh()` and `screensForHistory()` in `nsh-bind.ts` contain the pure logic
and accept injected `NavStackLike` / `UrlSchemeLike` ports, so they run
without NSH.

## Tests

```sh
cd packages/navi-tsx
bun test
bunx --bun tsc --noEmit -p tsconfig.json
```

`test/nsh-bind.test.ts` mocks `nsh`, `nsh/base` and `nsh/desktop` with
`bun:test` `mock.module`; the other suites cover pure conventions, matching
and router rules. No NSH toolchain is needed. The TSX components
(`components.tsx`) are compiled by NSH's JSX compiler in a real app and are
not executed by these tests.
