//! Packaging and language ownership checks for the Rust script service.

use std::path::{Path, PathBuf};

use diffuse_capability::capability_registry::CapabilityRegistry;
use diffuse_plugin::contract::plugin_package::{PluginPackageLoader, ValidatedPluginPackage};
use diffuse_plugin::contribution::registry::ContributionPointRegistry;
use diffuse_plugin::plugin_authorization::PluginContractDeriver;

use crate::contributions::languages::LanguageCatalog;

fn resources() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Editor/Sources/EditorCore/Resources/Plugins")
}

fn load(name: &str) -> ValidatedPluginPackage {
    PluginPackageLoader::new(
        CapabilityRegistry::default(),
        None,
        ContributionPointRegistry::standard(),
    )
    .load(&resources().join(name))
    .expect("load shipped language package")
}

#[test]
fn the_rust_server_is_private_and_can_only_request_its_declared_process() {
    let package = load("RustSupport.coveplugin");
    assert!(package.runtime.is_some());
    let manifest = &package.manifest;
    assert_eq!(manifest.host.processes.len(), 2);
    let permission = &manifest.host.processes[0];
    assert_eq!(permission.command, "rust-analyzer");
    assert_eq!(permission.entry_points, ["language-server"]);
    assert!(
        permission
            .environment_keys
            .iter()
            .any(|key| key == "RUSTUP_TOOLCHAIN")
    );
    assert!(
        !permission
            .environment_keys
            .iter()
            .any(|key| key == "CARGO_REGISTRIES_CRATES_IO_TOKEN")
    );
    let tasks = &manifest.host.processes[1];
    assert_eq!(tasks.command, "cargo");
    assert_eq!(tasks.entry_points, ["tasks"]);
    assert!(
        !tasks
            .environment_keys
            .iter()
            .any(|key| key == "CARGO_REGISTRIES_CRATES_IO_TOKEN")
    );
    let contracts = PluginContractDeriver::contracts(&package);
    assert_eq!(contracts.len(), 2);
    for entry in ["language-server", "tasks"] {
        assert!(
            contracts
                .iter()
                .any(|contract| contract.id == format!("{}.{entry}", manifest.id))
        );
        assert!(!manifest.exposes_to_ai(entry));
    }
}

#[test]
fn swift_document_contributions_and_rust_script_analysis_coexist() {
    let swift = load("SwiftSupport.coveplugin");
    let rust = load("RustSupport.coveplugin");
    let swift_only = LanguageCatalog::from_packages(vec![swift.clone()]);
    assert!(swift_only.has_language_service());
    assert!(!swift_only.has_script_language_service());

    let rust_id = rust.manifest.id.clone();
    let with_rust = LanguageCatalog::from_packages(vec![swift, rust]);
    let server = with_rust.script_server().expect("Rust script server");
    assert_eq!(server.plugin_id, rust_id);
    assert_eq!(server.language.id, "rust");
    assert_eq!(
        with_rust.descriptor_for_extension("swift").unwrap().title,
        "Swift"
    );
    assert_eq!(
        with_rust.descriptor_for_extension("rs").unwrap().title,
        "Rust"
    );
}
