export interface Redirect {
  readonly __naviRedirect: true;
  readonly to: string;
  readonly replace: boolean;
}

export interface RedirectOptions {
  replace?: boolean;
}

export function redirect(to: string, options: RedirectOptions = {}): Redirect {
  return { __naviRedirect: true, to, replace: options.replace ?? false };
}

export function isRedirect(value: unknown): value is Redirect {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as { __naviRedirect?: unknown }).__naviRedirect === true &&
    typeof (value as { to?: unknown }).to === "string"
  );
}

export interface NotFound {
  readonly __naviNotFound: true;
  readonly routeId?: string;
  readonly data?: unknown;
}

export interface NotFoundOptions {
  routeId?: string;
  data?: unknown;
}

export function notFound(options: NotFoundOptions = {}): NotFound {
  return { __naviNotFound: true, routeId: options.routeId, data: options.data };
}

export function isNotFound(value: unknown): value is NotFound {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as { __naviNotFound?: unknown }).__naviNotFound === true
  );
}
