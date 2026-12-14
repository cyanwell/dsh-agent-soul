use super::GenerateArktsPackageOptions;
use super::config::ArktsPackageConfig;
use anyhow::{Result, bail};
use camino::Utf8PathBuf;
use std::collections::BTreeSet;
use uniffi_bindgen::ComponentInterface;

pub(crate) fn validate_generate_options(options: &GenerateArktsPackageOptions) -> Result<()> {
    validate_path_arg("LIB_SOURCE", &options.lib_source)?;
    if !options.lib_source.exists() {
        bail!(
            "built UniFFI cdylib '{}' does not exist",
            options.lib_source
        );
    }
    if !options.lib_source.is_file() {
        bail!("built UniFFI cdylib '{}' is not a file", options.lib_source);
    }
    if !uniffi_bindgen::is_cdylib(&options.lib_source) {
        bail!(
            "built UniFFI cdylib '{}' must end in .so, .dylib, or .dll",
            options.lib_source
        );
    }
    validate_path_arg("OUT_DIR", &options.out_dir)?;
    if options.out_dir.exists() && !options.out_dir.is_dir() {
        bail!(
            "--out-dir '{}' exists but is not a directory",
            options.out_dir
        );
    }
    if let Some(crate_name) = &options.crate_name
        && crate_name.trim().is_empty()
    {
        bail!("--crate-name cannot be empty");
    }
    Ok(())
}

pub(crate) fn validate_supported_features(
    ci: &ComponentInterface,
    config: &ArktsPackageConfig,
) -> Result<()> {
    let mut issues = Vec::new();

    let unmapped_external_types = collect_unmapped_external_type_names(ci, config);
    if !unmapped_external_types.is_empty() {
        issues.push(format!(
            "external types require bindings.arkts.external_packages mappings: {}",
            unmapped_external_types
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    if issues.is_empty() {
        Ok(())
    } else {
        bail!(
            "unsupported ArkTS binding features:\n- {}",
            issues.join("\n- ")
        )
    }
}

fn validate_path_arg(label: &str, path: &Utf8PathBuf) -> Result<()> {
    if path.as_str().trim().is_empty() {
        bail!("{label} cannot be empty");
    }
    Ok(())
}

fn collect_unmapped_external_type_names(
    ci: &ComponentInterface,
    config: &ArktsPackageConfig,
) -> BTreeSet<String> {
    ci.iter_external_types()
        .filter(|type_| {
            type_
                .crate_name()
                .is_none_or(|crate_name| config.external_package_for_crate(crate_name).is_none())
        })
        .map(|type_| {
            type_.module_path().zip(type_.name()).map_or_else(
                || format!("{type_:?}"),
                |(module_path, name)| format!("{module_path}::{name}"),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uniffi_bindgen::ComponentInterface;

    #[test]
    fn allows_non_exhaustive_enums() {
        let ci = ComponentInterface::from_webidl(
            r#"
            [NonExhaustive]
            enum Flavor {
                "vanilla",
                "chocolate"
            };

            namespace fixture {};
            "#,
            "fixture",
        )
        .expect("UDL should parse");

        validate_supported_features(&ci, &ArktsPackageConfig::default())
            .expect("non-exhaustive enums should be supported");
    }

    #[test]
    fn rejects_unmapped_external_types() {
        let ci = ComponentInterface::from_webidl(
            r#"
            [External="other-crate"]
            typedef enum ExternalThing;

            namespace fixture {
                ExternalThing get_thing();
            };
            "#,
            "fixture",
        )
        .expect("UDL should parse");

        let error = validate_supported_features(&ci, &ArktsPackageConfig::default())
            .expect_err("unmapped external types must be rejected");

        assert!(
            error
                .to_string()
                .contains("external types require bindings.arkts.external_packages mappings: other-crate::ExternalThing"),
            "unexpected error: {error:#}"
        );
    }

    #[test]
    fn allows_mapped_external_types() {
        let ci = ComponentInterface::from_webidl(
            r#"
            [External="other-crate"]
            typedef enum ExternalThing;

            namespace fixture {
                ExternalThing get_thing();
            };
            "#,
            "fixture",
        )
        .expect("UDL should parse");

        let mut config = ArktsPackageConfig::default();
        config.external_packages.insert(
            "other-crate".to_string(),
            crate::arkts::config::ArktsExternalPackageConfig {
                package_name: Some("@fixture/other".to_string()),
                dependency: Some("file:../other".to_string()),
            },
        );

        validate_supported_features(&ci, &config).expect("mapped external types should be allowed");
    }

    #[test]
    fn allows_uniffi_trait_methods() {
        let ci = ComponentInterface::from_webidl(
            r#"
            [Traits=(Debug, Hash)]
            dictionary Profile {
                string name;
            };

            [Traits=(Display), Enum]
            interface Flavor {
                Vanilla();
                Chocolate();
            };

            [Traits=(Display)]
            interface Store {
                constructor();
            };

            namespace fixture {};
            "#,
            "fixture",
        )
        .expect("UDL should parse");

        validate_supported_features(&ci, &ArktsPackageConfig::default())
            .expect("UniFFI trait helpers should be supported");
    }
}
