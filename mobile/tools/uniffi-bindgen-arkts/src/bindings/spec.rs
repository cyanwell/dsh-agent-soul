use crate::arkts::config::ArktsPackageConfig;
use anyhow::{Context, Result};
use camino::Utf8Path;
use std::collections::BTreeMap;
use uniffi_bindgen::Component;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArktsPackageSpec {
    pub(crate) package_name: String,
    pub(crate) module_name: String,
    pub(crate) library_name: String,
    pub(crate) manual_load: bool,
    pub(crate) stage_library: bool,
    pub(crate) abi: String,
    pub(crate) external_packages: BTreeMap<String, ArktsExternalPackageSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArktsExternalPackageSpec {
    pub(crate) package_name: String,
    pub(crate) dependency: Option<String>,
}

impl ArktsPackageSpec {
    pub(crate) fn from_component(
        component: &Component<ArktsPackageConfig>,
        lib_source: &Utf8Path,
    ) -> Result<Self> {
        Ok(Self {
            package_name: component.config.resolved_package_name()?,
            module_name: component.config.resolved_module_name()?,
            library_name: default_library_name(lib_source)?,
            manual_load: component.config.manual_load,
            stage_library: component.config.stage_library,
            abi: component.config.abi.clone(),
            external_packages: component
                .config
                .external_packages
                .iter()
                .map(|(crate_name, package)| {
                    (
                        crate_name.clone(),
                        ArktsExternalPackageSpec {
                            package_name: package
                                .package_name
                                .clone()
                                .unwrap_or_else(|| crate_name.clone()),
                            dependency: package.dependency.clone(),
                        },
                    )
                })
                .collect(),
        })
    }

    pub(crate) fn external_package_for_crate(
        &self,
        crate_name: &str,
    ) -> Option<&ArktsExternalPackageSpec> {
        self.external_packages
            .get(crate_name)
            .or_else(|| self.external_packages.get(&crate_name.replace('-', "_")))
            .or_else(|| self.external_packages.get(&crate_name.replace('_', "-")))
    }
}

fn default_library_name(lib_source: &Utf8Path) -> Result<String> {
    lib_source
        .file_name()
        .map(ToOwned::to_owned)
        .with_context(|| format!("library path '{lib_source}' has no file name"))
}
