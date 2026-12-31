# navi-nshm

Native Shell (NSH) native module exposing navi's Rust router engine
(`navi-router-core`) to TSX. No TypeScript router is reimplemented: matching,
params, history and navigation run in Rust; NSH only marshals calls and the
reactive location accessor.

The module is registered under the `#[native_module("navi-router")]`
specifier, so TSX imports from `"navi-router"`. NSH generates the TypeScript
declarations from the Rust signatures into
`.nsh/types/navi-router.d.ts` when the app builds.

## Adding it to a mixed / TSX NSH app

`nsh.json` lists the crate by path (or run `nsh add --path ../navi/navi-nshm`):

```json
{
  "dependencies": {
    "navi-nshm": { "path": "../navi/navi-nshm" }
  }
}
```

Then import `Navi` from the specifier:

```tsx
import { mount, signal, Text, View } from "nsh";
import { Navi } from "navi-router";

await Navi.configure(
  JSON.stringify({
    initial: "/",
    routes: [
      { id: "root", path: "/", layout: true },
      { id: "home", path: "/", parent: "root", index: true },
      { id: "user", path: "/users/$id", parent: "root" },
    ],
  }),
);

const location = await Navi.location(); // Accessor<string>, reactive in JSX

function App() {
  const match = Navi.matchPath(location());
  return (
    <View>
      <Text>{location()}</Text>
      <Text>{match ? `${match.routeId} ${JSON.stringify(match.params)}` : "no match"}</Text>
      <View onPress={() => { void Navi.push("/users/42"); }}><Text>Open user</Text></View>
    </View>
  );
}

mount(() => <App />);
```

The manifest is `{ "initial"?: string, "routes": [{ "id", "path",
"parent"?, "layout"?, "index"?, "hasLoader"? }] }`; bad manifests throw an
error with code `ERR_NAVI_MANIFEST`. A path only commits a navigation when
it matches a route, so add a catch-all route (`/{$rest}` or `/*`) if the app
needs to display unmatched paths.

## API exposed to TSX (`Navi`)

| Member | Signature | Notes |
| --- | --- | --- |
| `configure` | `(manifest: string, initial?: string) => Promise<void>` | Installs the route table from a JSON manifest (await it before `location()`). |
| `matchPath` | `(path: string) => { routeId, params } \| null` | Pure match, query/hash ignored. |
| `current` | `() => string` | Current location (`pathname?query#hash`). |
| `location` | `() => Promise<Accessor<string>>` | Reactive accessor; await once, call in JSX. |
| `onChange` | `(listener: (location: string) => void) => () => void` | Returns the stop function. |
| `navigate` | `(path: string, replace?: boolean) => Promise<boolean>` | Resolves with whether a route matched. |
| `push` / `replace` | `(path: string) => Promise<boolean>` | History push / replace. |
| `back` / `forward` | `() => Promise<boolean>` | Resolves with whether the history moved. |
| `go` | `(delta: number) => void` | Relative history move. |
| `canGoBack` / `canGoForward` | `() => boolean` | History bounds. |
| `syncAddress` | `(enabled?: boolean) => Promise<boolean>` | Publishes the location as the NSH app URL (`UrlScheme`). |

Deep links (`UrlScheme.on("open", ...)`) stay in TSX: parse the URL and call
`Navi.navigate(path)`. Address publication (`UrlScheme.setUrl`) can be turned
on with `Navi.syncAddress(true)`.

## Rust host

A Rust host can install a `navi_router_core::RouteTree` directly with
`navi_nshm::install(tree, "/")`; use the same `RouteTree` types as
`navi-router-core`.
