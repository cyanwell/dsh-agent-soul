pub(crate) mod config;
mod selection;
mod validation;

use crate::bindings::{ArktsPackageSpec, write_generated_package};
use anyhow::{Context, Result, anyhow};
use camino::Utf8PathBuf;
use config::{ArktsPackageCliOverrides, ArktsPackageConfig, parse_arkts_package_config};
use selection::{normalize_crate_name_selector, select_component};
use uniffi_bindgen::cargo_metadata::CrateConfigSupplier;
use uniffi_bindgen::interface::rename;
use uniffi_bindgen::{BindgenLoader, BindgenPaths, CargoMetadataOptions, Component, GlobalConfig};

type ArktsComponent = Component<ArktsPackageConfig>;

#[derive(Debug, Clone)]
pub struct GenerateArktsPackageOptions {
    pub lib_source: Utf8PathBuf,
    pub manifest_path: Option<Utf8PathBuf>,
    pub crate_name: Option<String>,
    pub out_dir: Utf8PathBuf,
    pub package_name: Option<String>,
    pub module_name: Option<String>,
    pub manual_load: bool,
    pub stage_library: bool,
    pub abi: String,
}

pub fn generate_arkts_package(options: GenerateArktsPackageOptions) -> Result<()> {
    validation::validate_generate_options(&options)?;

    let cli_overrides = ArktsPackageCliOverrides::from_options(&options)?;
    let components = load_arkts_components(&options)?;
    let mut component = prepare_selected_component(components, &options, &cli_overrides)?;
    component.ci.derive_ffi_funcs().with_context(|| {
        format!(
            "failed to derive FFI functions for crate '{}'",
            component.ci.crate_name()
        )
    })?;
    validation::validate_supported_features(&component.ci, &component.config)?;

    let package_spec = ArktsPackageSpec::from_component(&component, &options.lib_source)?;
    write_generated_package(
        &options.out_dir,
        &options.lib_source,
        &component.ci,
        &package_spec,
    )
}

fn build_bindgen_loader(options: &GenerateArktsPackageOptions) -> Result<BindgenLoader> {
    let mut paths = BindgenPaths::default();
    if let Some(manifest_path) = &options.manifest_path {
        let metadata = cargo_metadata::MetadataCommand::new()
            .manifest_path(manifest_path)
            .exec()
            .with_context(|| format!("failed to run cargo metadata for '{manifest_path}'"))?;
        paths.add_layer(CrateConfigSupplier::from_cargo_metadata(
            metadata,
            CargoMetadataOptions::default(),
        ));
    } else {
        paths
            .add_cargo_metadata_layer(CargoMetadataOptions::default())
            .context("failed to add cargo metadata layer")?;
    }
    Ok(BindgenLoader::new(paths, GlobalConfig::default()))
}

fn load_arkts_components(options: &GenerateArktsPackageOptions) -> Result<Vec<ArktsComponent>> {
    let loader = build_bindgen_loader(options)?;
    let metadata = loader.load_metadata(&options.lib_source).with_context(|| {
        format!(
            "failed to load UniFFI metadata from '{}'",
            options.lib_source
        )
    })?;
    let cis = loader
        .load_cis(&options.lib_source, metadata)
        .with_context(|| format!("failed to load UniFFI CIs from '{}'", options.lib_source))?;
    loader
        .load_components(cis, |ci, root_toml| {
            parse_arkts_package_config(ci, &root_toml)
        })
        .with_context(|| {
            format!(
                "failed to load ArkTS UniFFI component configs from '{}'",
                options.lib_source
            )
        })
}

fn prepare_selected_component(
    mut components: Vec<ArktsComponent>,
    options: &GenerateArktsPackageOptions,
    cli_overrides: &ArktsPackageCliOverrides,
) -> Result<ArktsComponent> {
    finalize_component_configs(&mut components, cli_overrides)?;
    apply_component_filters_and_renames(&mut components);

    let normalized_crate_name = options
        .crate_name
        .as_deref()
        .map(normalize_crate_name_selector);
    select_component(components, normalized_crate_name.as_deref())
}

fn finalize_component_configs(
    components: &mut [ArktsComponent],
    cli_overrides: &ArktsPackageCliOverrides,
) -> Result<()> {
    for component in components {
        component.config.finalize(&component.ci, cli_overrides)?;
    }
    Ok(())
}

fn apply_component_filters_and_renames(components: &mut [ArktsComponent]) {
    let renames = components
        .iter()
        .filter(|component| !component.config.rename.is_empty())
        .map(|component| {
            (
                component.ci.crate_name().to_string(),
                component.config.rename.clone(),
            )
        })
        .collect::<std::collections::HashMap<_, _>>();

    if renames.is_empty() {
        return;
    }

    for component in components {
        rename(&mut component.ci, &renames);
    }
}

pub(crate) fn require_config_value<T>(value: Option<T>, name: &str) -> Result<T> {
    value.ok_or_else(|| anyhow!("resolved ArkTS config is missing {name}"))
}
