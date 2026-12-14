use anyhow::{Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use std::fs;

use super::spec::ArktsPackageSpec;

#[derive(Debug, Clone)]
pub(crate) struct GeneratedPackageLayout {
    out_dir: Utf8PathBuf,
    module_file_stem: String,
    native_module_name: String,
    lib_source: Utf8PathBuf,
    spec: ArktsPackageSpec,
}

impl GeneratedPackageLayout {
    pub(crate) fn from_parts(
        out_dir: &Utf8Path,
        lib_source: &Utf8Path,
        spec: &ArktsPackageSpec,
    ) -> Self {
        Self {
            out_dir: out_dir.to_owned(),
            module_file_stem: to_file_stem(&spec.module_name),
            native_module_name: to_native_module_name(&spec.module_name),
            lib_source: lib_source.to_owned(),
            spec: spec.clone(),
        }
    }

    pub(crate) fn ensure_dirs(&self) -> Result<()> {
        fs::create_dir_all(self.runtime_dir())
            .with_context(|| format!("create runtime dir '{}'", self.runtime_dir()))?;
        fs::create_dir_all(self.native_type_package_dir()).with_context(|| {
            format!(
                "create native type package dir '{}'",
                self.native_type_package_dir()
            )
        })?;
        if self.spec.stage_library {
            fs::create_dir_all(self.libs_abi_dir())
                .with_context(|| format!("create libs ABI dir '{}'", self.libs_abi_dir()))?;
        }
        Ok(())
    }

    pub(crate) fn stage_library(&self) -> Result<Option<(Utf8PathBuf, Utf8PathBuf)>> {
        if !self.spec.stage_library {
            return Ok(None);
        }
        let dest = self.libs_abi_dir().join(&self.spec.library_name);
        fs::copy(&self.lib_source, &dest)
            .with_context(|| format!("copy '{}' to '{}'", self.lib_source, dest))?;
        Ok(Some((self.lib_source.clone(), dest)))
    }

    pub(crate) fn package_json_path(&self) -> Utf8PathBuf {
        self.out_dir.join("oh-package.json5")
    }

    pub(crate) fn gitignore_path(&self) -> Utf8PathBuf {
        self.out_dir.join(".gitignore")
    }

    pub(crate) fn module_json_path(&self) -> Utf8PathBuf {
        self.out_dir.join("src").join("main").join("module.json5")
    }

    pub(crate) fn build_profile_json_path(&self) -> Utf8PathBuf {
        self.out_dir.join("build-profile.json5")
    }

    pub(crate) fn hvigorfile_path(&self) -> Utf8PathBuf {
        self.out_dir.join("hvigorfile.ts")
    }

    pub(crate) fn hvigor_config_json_path(&self) -> Utf8PathBuf {
        self.out_dir.join("hvigor").join("hvigor-config.json5")
    }

    pub(crate) fn build_profile_ets_path(&self) -> Utf8PathBuf {
        self.out_dir.join("BuildProfile.ets")
    }

    pub(crate) fn index_ets_path(&self) -> Utf8PathBuf {
        self.out_dir.join("index.ets")
    }

    pub(crate) fn index_dts_path(&self) -> Utf8PathBuf {
        self.out_dir.join("index.d.ts")
    }

    pub(crate) fn component_ets_path(&self) -> Utf8PathBuf {
        self.ets_dir()
            .join(format!("{}.ets", self.module_file_stem))
    }

    pub(crate) fn component_dts_path(&self) -> Utf8PathBuf {
        self.ets_dir()
            .join(format!("{}.d.ts", self.module_file_stem))
    }

    pub(crate) fn native_cargo_toml_path(&self) -> Utf8PathBuf {
        self.out_dir.join("native").join("Cargo.toml")
    }

    pub(crate) fn native_lib_rs_path(&self) -> Utf8PathBuf {
        self.out_dir.join("native").join("src").join("lib.rs")
    }

    pub(crate) fn native_build_rs_path(&self) -> Utf8PathBuf {
        self.out_dir.join("native").join("build.rs")
    }

    pub(crate) fn native_package_name(&self) -> String {
        format!("{}-native", self.module_file_stem)
    }

    pub(crate) fn native_dts_path(&self) -> Utf8PathBuf {
        self.native_type_package_dir().join("Index.d.ts")
    }

    pub(crate) fn native_type_package_json_path(&self) -> Utf8PathBuf {
        self.native_type_package_dir().join("oh-package.json5")
    }

    pub(crate) fn module_name(&self) -> &str {
        &self.native_module_name
    }

    pub(crate) fn runtime_path(&self, name: &str) -> Utf8PathBuf {
        self.runtime_dir().join(format!("{name}.ets"))
    }

    pub(crate) fn module_import_path(&self) -> String {
        format!("./src/main/ets/{}", self.module_file_stem)
    }

    pub(crate) fn package_main_path(&self) -> String {
        "index.ets".to_string()
    }

    pub(crate) fn package_types_path(&self) -> String {
        "index.d.ts".to_string()
    }

    pub(crate) fn native_import_path(&self) -> String {
        format!("{}.so", self.native_type_package_name())
    }

    pub(crate) fn native_type_package_name(&self) -> String {
        format!("lib{}", self.native_module_name)
    }

    fn runtime_dir(&self) -> Utf8PathBuf {
        self.ets_dir().join("runtime")
    }

    fn ets_dir(&self) -> Utf8PathBuf {
        self.out_dir.join("src").join("main").join("ets")
    }

    fn native_type_package_dir(&self) -> Utf8PathBuf {
        self.out_dir
            .join("types")
            .join(self.native_type_package_name())
    }

    pub(crate) fn staged_native_link_search_dir(&self) -> Utf8PathBuf {
        Utf8PathBuf::from("..").join("libs").join(&self.spec.abi)
    }

    pub(crate) fn native_link_lib_name(&self) -> String {
        native_link_lib_name(&self.spec.library_name)
    }

    fn libs_abi_dir(&self) -> Utf8PathBuf {
        self.out_dir.join("libs").join(&self.spec.abi)
    }
}

fn native_link_lib_name(library_name: &str) -> String {
    let stem = library_name
        .strip_suffix(".so")
        .or_else(|| library_name.strip_suffix(".dylib"))
        .or_else(|| library_name.strip_suffix(".dll"))
        .unwrap_or(library_name);
    stem.strip_prefix("lib").unwrap_or(stem).to_string()
}

fn to_file_stem(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn to_native_module_name(value: &str) -> String {
    let mut name = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    if name.is_empty() {
        name.push_str("uniffi");
    }
    if name.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        name.insert(0, '_');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::to_native_module_name;

    #[test]
    fn native_module_names_are_rust_ident_compatible() {
        assert_eq!(to_native_module_name("matrix-sdk"), "matrix_sdk");
        assert_eq!(to_native_module_name("@scope/pkg"), "scope_pkg");
        assert_eq!(to_native_module_name("123-api"), "_123_api");
    }
}
