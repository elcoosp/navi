// navi-codegen/src/main.rs (new file)
use navi_codegen::{NaviConfig, generator::write_route_tree};

fn main() {
    // Config discovery walks up from the cwd (docs/BRAINSTORM.md §6.6): the
    // CLI works from any subdirectory of a project, falls back to the
    // defaults when no candidate exists, and fails loudly when a candidate
    // exists but does not parse.
    let config = NaviConfig::discover(std::path::Path::new("."))
        .expect("a discoverable navi.config.json must parse");
    write_route_tree(&config).expect("Failed to generate route tree");
    println!("Generated {}", config.generated_route_tree);
}
