//! End-to-end CLI test: invokes the real `navi-codegen` binary (the seam
//! the build scripts and CI artifacts use) against on-disk fixtures, both
//! with an explicit `navi.config.json` and through the no-config defaults
//! fallback (`src/main.rs`).

use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A self-owned fixture directory removed on drop.
struct Fixture {
    path: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "navi-codegen-cli-test-{}-{}",
            std::process::id(),
            n
        ));
        fs::create_dir_all(&path).expect("mkdir fixture");
        Self { path }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

const INDEX_ROUTE: &str = r#"
use navi_macros::define_route;

fn index_node() -> quoin_ui::Node {
    Node::text("Welcome!")
}

define_route!(IndexRoute, path: "/", is_index: true, node: index_node);
"#;

fn run_codegen(dir: &std::path::Path) {
    let bin = env!("CARGO_BIN_EXE_navi-codegen");
    let output = Command::new(bin)
        .current_dir(dir)
        .output()
        .expect("the navi-codegen binary ran");
    assert!(
        output.status.success(),
        "codegen exited ok: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn cli_generates_the_route_tree_from_navi_config_json() {
    let fixture = Fixture::new();
    let routes = fixture.path.join("src/routes");
    fs::create_dir_all(routes.join("users")).expect("mkdir nested routes");
    fs::write(routes.join("index.rs"), INDEX_ROUTE).expect("write route");
    fs::write(routes.join("users").join("$id.rs"), INDEX_ROUTE).expect("write nested route");
    // A cfg-gated dedicated not-found route: both its registrations are
    // emitted under the feature gate.
    fs::write(
        routes.join("$.rs"),
        "#[cfg(feature = \"beta\")]\ndefine_route!(NotFoundRoute, path: \"/*\");",
    )
    .expect("write not-found route");
    // A file whose stem is not valid UTF-8 is skipped, not fatal.
    let odd = std::ffi::OsStr::from_bytes(b"\xFFbad.rs");
    fs::write(routes.join(odd), INDEX_ROUTE).expect("write odd file");
    fs::write(
        fixture.path.join("navi.config.json"),
        r#"{
  "routes_directory": "./src/routes",
  "generated_route_tree": "./src/route_tree.gen.rs"
}
"#,
    )
    .expect("write config");

    run_codegen(&fixture.path);

    let generated = fixture.path.join("src/route_tree.gen.rs");
    let content = fs::read_to_string(&generated).expect("the route tree was written");
    assert!(
        content.contains("pub fn build_route_tree()"),
        "the generated tree exposes build_route_tree"
    );
    assert!(
        content.contains("pub fn try_build_route_tree()"),
        "the generated tree exposes the fallible builder"
    );
    assert!(
        content.contains("tree.validate()?;"),
        "the generated builder structurally validates the tree"
    );
    assert!(
        content.contains("pub fn register_routes()"),
        "the generated tree exposes register_routes"
    );
    assert!(
        content.contains("#[cfg(feature = \"beta\")]"),
        "the gated not-found registrations are emitted"
    );
}

#[test]
fn cli_falls_back_to_defaults_without_navi_config_json() {
    let fixture = Fixture::new();
    // The defaults expect `./src/routes` next to the working directory and
    // write `./src/route_tree.gen.rs`; no `navi.config.json` is present, so
    // the binary takes the documented fallback.
    fs::create_dir_all(fixture.path.join("src/routes")).expect("mkdir routes");
    fs::write(fixture.path.join("src/routes/index.rs"), INDEX_ROUTE).expect("write route");

    run_codegen(&fixture.path);

    let generated = fixture.path.join("src/route_tree.gen.rs");
    let content = fs::read_to_string(&generated).expect("the default output path was written");
    assert!(content.contains("pub fn build_route_tree()"));
}

#[test]
fn cli_discovers_the_config_from_a_subdirectory() {
    // docs/BRAINSTORM.md §6.6: config discovery walks up from the cwd, and
    // the discovered config's relative paths resolve against the config's
    // own directory — running from `nested/deeper` still generates the
    // project root's tree.
    let fixture = Fixture::new();
    let routes = fixture.path.join("src/routes");
    fs::create_dir_all(&routes).expect("mkdir routes");
    fs::write(routes.join("index.rs"), INDEX_ROUTE).expect("write route");
    fs::write(
        fixture.path.join("navi.config.json"),
        r#"{
  "routes_directory": "./src/routes",
  "generated_route_tree": "./src/route_tree.gen.rs"
}
"#,
    )
    .expect("write config");
    let nested = fixture.path.join("nested/deeper");
    fs::create_dir_all(&nested).expect("mkdir nested cwd");

    run_codegen(&nested);

    let generated = fixture.path.join("src/route_tree.gen.rs");
    let content = fs::read_to_string(&generated)
        .expect("the project root's route tree was written from a subdirectory cwd");
    assert!(content.contains("pub fn build_route_tree()"));
    assert!(
        !nested.join("src/route_tree.gen.rs").exists(),
        "the tree must not be written relative to the cwd"
    );
}
