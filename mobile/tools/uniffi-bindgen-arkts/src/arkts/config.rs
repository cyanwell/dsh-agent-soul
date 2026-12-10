use super::{GenerateArktsPackageOptions, require_config_value};
use anyhow::{Result, bail};
use serde::Deserialize;
use std::collections::BTreeMap;
use uniffi_bindgen::ComponentInterface;

#[derive(Debug, Clone, Default)]
pub(crate) struct ArktsPackageCliOverrides {
    package_name: Option<String>,
    module_name: Option<String>,
    manual_load: bool,
    stage_library: Option<bool>,
    abi: Option<String>,
}

impl ArktsPackageCliOverrides {
    pub(crate) fn from_options(options: &GenerateArktsPackageOptions) -> Result<Self> {
        Ok(Self {
            package_name: normalize_optional("package_name", options.package_name.clone())?,
            module_name: normalize_optional("module_name", options.module_name.clone())?,
            manual_load: options.manual_load,
            stage_library: Some(options.stage_library),
            abi: Some(normalize_required("abi", &options.abi)?),
        })
    }

    fn apply_to(&self, config: &mut ArktsPackageConfig) {
        if let Some(package_name) = &self.package_name {
            config.package_name = Some(package_name.clone());
        }
        if let Some(module_name) = &self.module_name {
            config.module_name = Some(module_name.clone());
        }
        config.manual_load |= self.manual_load;
        if let Some(stage_library) = self.stage_library {
            config.stage_library = stage_library;
        }
        if let Some(abi) = &self.abi {
            config.abi = abi.clone();
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ArktsPackageConfig {
    pub(crate) package_name: Option<String>,
    pub(crate) module_name: Option<String>,
    pub(crate) manual_load: bool,
    pub(crate) stage_library: bool,
    pub(crate) abi: String,
    #[serde(default)]
    pub(crate) rename: toml::Table,
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
    #[serde(default)]
    pub(crate) external_packages: BTreeMap<String, ArktsExternalPackageConfig>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ArktsExternalPackageConfig {
    pub(crate) package_name: Option<String>,
    pub(crate) dependency: Option<String>,
}

impl Default for ArktsPackageConfig {
    fn default() -> Self {
        Self {
            package_name: None,
            module_name: None,
            manual_load: false,
            stage_library: true,
            abi: "arm64-v8a".to_string(),
            rename: toml::Table::new(),
            exclude: Vec::new(),
            external_packages: BTreeMap::new(),
        }
    }
}

impl ArktsPackageConfig {
    pub(crate) fn finalize(
        &mut self,
        ci: &ComponentInterface,
        cli_overrides: &ArktsPackageCliOverrides,
    ) -> Result<()> {
        self.package_name
            .get_or_insert_with(|| ci.namespace().to_string());
        self.module_name
            .get_or_insert_with(|| ci.namespace().to_string());
        cli_overrides.apply_to(self);
        self.validate()
    }

    fn validate(&self) -> Result<()> {
        validate_optional_non_empty("package_name", self.package_name.as_deref())?;
        validate_optional_non_empty("module_name", self.module_name.as_deref())?;
        validate_non_empty("abi", &self.abi)?;
        if !self.exclude.is_empty() {
            bail!("bindings.arkts.exclude is not supported by the UniFFI 0.31 ArkTS generator");
        }
        for (crate_name, package) in &self.external_packages {
            validate_non_empty("external_packages key", crate_name)?;
            validate_optional_non_empty(
                &format!("external_packages.{crate_name}.package_name"),
                package.package_name.as_deref(),
            )?;
            validate_optional_non_empty(
                &format!("external_packages.{crate_name}.dependency"),
                package.dependency.as_deref(),
            )?;
        }
        Ok(())
    }

    pub(crate) fn resolved_package_name(&self) -> Result<String> {
        require_config_value(self.package_name.clone(), "package_name")
    }

    pub(crate) fn resolved_module_name(&self) -> Result<String> {
        require_config_value(self.module_name.clone(), "module_name")
    }

    pub(crate) fn external_package_for_crate(
        &self,
        crate_name: &str,
    ) -> Option<&ArktsExternalPackageConfig> {
        self.external_packages
            .get(crate_name)
            .or_else(|| self.external_packages.get(&crate_name.replace('-', "_")))
            .or_else(|| self.external_packages.get(&crate_name.replace('_', "-")))
    }
}

pub(crate) fn parse_arkts_package_config(
    _ci: &ComponentInterface,
    root_toml: &toml::Value,
) -> Result<ArktsPackageConfig> {
    let Some(arkts_toml) = root_toml
        .get("bindings")
        .and_then(|bindings| bindings.get("arkts"))
    else {
        return Ok(ArktsPackageConfig::default());
    };
    Ok(arkts_toml.clone().try_into()?)
}

fn normalize_optional(field: &str, value: Option<String>) -> Result<Option<String>> {
    value
        .map(|value| normalize_required(field, &value))
        .transpose()
}

fn normalize_required(field: &str, value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        bail!("{field} cannot be empty");
    }
    Ok(trimmed.to_string())
}

fn validate_optional_non_empty(field: &str, value: Option<&str>) -> Result<()> {
    value
        .map(|value| validate_non_empty(field, value))
        .transpose()?;
    Ok(())
}

fn validate_non_empty(field: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        bail!("bindings.arkts.{field} cannot be empty");
    }
    Ok(())
}
