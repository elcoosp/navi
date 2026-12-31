declare namespace JSX {
  type Element = unknown;
  interface ElementChildrenAttribute {
    children: {};
  }
  interface IntrinsicElements {
    [name: string]: any;
  }
}

declare module "nsh" {
  export interface Accessor<T> {
    (): T;
  }
  export interface Signal<T> extends Accessor<T> {
    set(value: T): void;
    update(fn: (value: T) => T): void;
  }
  export function signal<T>(value: T): Signal<T>;
  export function computed<T>(fn: (previous?: T) => T): Accessor<T>;
  export function effect(fn: () => void | (() => void)): void;
  export function View(props: any): JSX.Element;
  export function Text(props: any): JSX.Element;
  export const UrlScheme: {
    on(event: "open", listener: (event: { url: string }) => void): () => void;
    on(
      event: "change",
      listener: (event: { url: string; reason: "back" | "forward" | "address" }) => void,
    ): () => void;
    url(): string | null;
    setUrl(url: string, options?: { history?: "replace" | "push" }): void;
  };
}

declare module "nsh/base" {
  export interface NavStackState<R> {
    routes: () => readonly R[];
    push(route: R): void;
    pop(count?: number): void;
    popToRoot(): void;
    replace(route: R): void;
    setRoutes(routes: R[]): void;
    remove(route: R): void;
  }
  export function createNavStack<R>(routes: R[]): NavStackState<R>;
  export function NavStack<R>(props: any): JSX.Element;
  export function NavPage(props: any): JSX.Element;
}

declare module "nsh/desktop" {
  export function Window(props: any): JSX.Element;
  export function currentWindow(): unknown;
}
