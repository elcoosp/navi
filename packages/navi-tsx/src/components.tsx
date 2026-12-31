import { View, effect } from "nsh";
import type { NshRouter } from "./nsh";
import type { HrefOptions, Params, RouteIdOf, RouteManifest } from "./types";

export interface LinkProps<M extends RouteManifest> extends HrefOptions {
  nav: NshRouter<M>;
  to: RouteIdOf<M>;
  replace?: boolean;
  class?: string;
  style?: Record<string, unknown>;
  children?: JSX.Element;
}

export function Link<M extends RouteManifest>(props: LinkProps<M>): JSX.Element {
  const onPress = (): void => {
    const href = props.nav.href(props.to, {
      params: props.params,
      search: props.search,
      hash: props.hash,
    });
    void props.nav.router.navigate(href, { replace: props.replace });
  };
  return (
    <View role="link" class={props.class} style={props.style} onPress={onPress}>
      {props.children}
    </View>
  );
}

export interface NavigateProps<M extends RouteManifest> extends HrefOptions {
  nav: NshRouter<M>;
  to: RouteIdOf<M>;
  replace?: boolean;
}

export function Navigate<M extends RouteManifest>(props: NavigateProps<M>): JSX.Element {
  effect(() => {
    const href = props.nav.href(props.to, {
      params: props.params,
      search: props.search,
      hash: props.hash,
    });
    void props.nav.router.navigate(href, { replace: props.replace ?? true });
  });
  return null;
}

export function useParams<M extends RouteManifest>(nav: NshRouter<M>): () => Params {
  return nav.params;
}
