export type RouteKind = "layout" | "index" | "page" | "notFound";

export interface RouteEntry {
  id: string;
  file: string;
  pattern: string;
  kind: RouteKind;
  parent: string | null;
  synthetic?: true;
}

export interface RouteManifest {
  version: 1;
  routes: RouteEntry[];
}

export type Params = Record<string, string>;
export type SearchValue = string | string[];
export type SearchParams = Record<string, SearchValue>;

export interface Location {
  pathname: string;
  /** Raw query string without the leading `?` (`""` when absent). */
  search: string;
  /** Raw fragment including the leading `#` (`""` when absent). */
  hash: string;
  state?: unknown;
}

export interface Match {
  route: RouteEntry;
  params: Params;
}

export type RouteIdOf<M extends RouteManifest> = M["routes"][number]["id"] & string;

export type SearchPrimitive = string | number | boolean;

export interface SearchInput {
  [key: string]: SearchPrimitive | readonly SearchPrimitive[] | undefined | null;
}

export interface HrefOptions {
  params?: Params;
  search?: SearchInput;
  hash?: string;
}
