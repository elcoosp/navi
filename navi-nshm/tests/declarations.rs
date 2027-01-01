//! The TypeScript declarations `nsh` writes for the module
//! (`.nsh/types/navi-router.d.ts`), as TSX reads them.

fn declarations() -> String {
    nsh_core::element::declarations(&navi_nshm::registry(), &[])
}

#[test]
fn exposes_the_router_api_with_generated_types() {
    let ts = declarations();
    for line in [
        "export interface MatchedRoute {",
        "  routeId: string;",
        "  params: Record<string, string>;",
        "export interface NaviModule {",
        "  configure(manifest: string, initial?: string | null): Promise<void>;",
        "  matchPath(path: string): MatchedRoute | null;",
        "  current(): string;",
        "  location(): Promise<Accessor<string>>;",
        "  onChange(listener: (location: string) => void): () => void;",
        "  navigate(path: string, replace?: boolean | null): Promise<boolean>;",
        "  push(path: string): Promise<boolean>;",
        "  replace(path: string): Promise<boolean>;",
        "  back(): Promise<boolean>;",
        "  forward(): Promise<boolean>;",
        "  canGoBack(): boolean;",
        "  canGoForward(): boolean;",
        "  go(delta: number): void;",
        "  syncAddress(enabled?: boolean | null): Promise<boolean>;",
    ] {
        assert!(ts.contains(line), "missing {line:?} in\n{ts}");
    }
}

#[test]
fn every_export_is_documented() {
    let ts = declarations();
    assert!(
        ts.contains("/** The app's router: navi's Rust route matching and history, exposed to"),
        "{ts}"
    );
    assert_eq!(navi_nshm::registry().undocumented(), Vec::<String>::new());
}
