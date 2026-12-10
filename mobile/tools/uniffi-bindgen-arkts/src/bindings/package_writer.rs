use super::layout::GeneratedPackageLayout;
use super::render::RenderedPackage;
use super::spec::ArktsPackageSpec;
use super::templates;
use anyhow::{Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use std::fs;
use uniffi_bindgen::ComponentInterface;

pub(crate) fn write_generated_package(
    out_dir: &Utf8Path,
    lib_source: &Utf8Path,
    ci: &ComponentInterface,
    spec: &ArktsPackageSpec,
) -> Result<()> {
    let layout = GeneratedPackageLayout::from_parts(out_dir, lib_source, spec);
    layout.ensure_dirs()?;
    layout.stage_library()?;

    let rendered = RenderedPackage::render(ci, spec, &layout)?;
    let mut files = vec![
        (
            layout.gitignore_path(),
            ".hvigor/\noh_modules/\nbuild/\ndist/\nexample/\n.preview/\n.idea/\n**/oh-package-lock.json5\n"
                .to_string(),
        ),
        (layout.package_json_path(), rendered.package_json),
        (layout.module_json_path(), templates::module_json(&layout)?),
        (
            layout.build_profile_json_path(),
            templates::build_profile_json(),
        ),
        (layout.hvigorfile_path(), templates::hvigorfile()),
        (
            layout.hvigor_config_json_path(),
            templates::hvigor_config_json(),
        ),
        (
            layout.build_profile_ets_path(),
            templates::build_profile_ets(),
        ),
        (layout.index_ets_path(), templates::index_ets(&layout)),
        (layout.index_dts_path(), templates::index_dts(&layout)),
        (layout.component_ets_path(), rendered.component_ets),
        (layout.component_dts_path(), rendered.component_dts),
        (
            layout.native_cargo_toml_path(),
            render_native_cargo_toml(&layout, rendered.native_has_async),
        ),
        (
            layout.native_lib_rs_path(),
            render_native_lib_rs(rendered.native_adapter_rs),
        ),
        (
            layout.native_type_package_json_path(),
            rendered.native_type_package_json,
        ),
        (layout.native_dts_path(), rendered.native_dts),
        (
            layout.native_build_rs_path(),
            render_native_build_rs(&layout)?,
        ),
    ];
    for runtime in rendered.runtime_files {
        files.push((layout.runtime_path(runtime.name), runtime.contents));
    }
    files.sort_by(|(left, _), (right, _)| left.cmp(right));
    for (path, contents) in files {
        write_file(&path, &contents)?;
    }
    Ok(())
}

fn render_native_cargo_toml(layout: &GeneratedPackageLayout, has_async: bool) -> String {
    templates::native_cargo_toml(templates::NativeCargoTomlArgs {
        package_name: layout.native_package_name(),
        lib_name: layout
            .native_type_package_name()
            .trim_start_matches("lib")
            .to_string(),
        has_async,
    })
}

fn render_native_build_rs(layout: &GeneratedPackageLayout) -> Result<String> {
    let link_search_dir = layout.staged_native_link_search_dir().to_string();
    Ok(templates::native_build_rs(templates::NativeBuildRsArgs {
        link_search_dir,
        link_lib_name: layout.native_link_lib_name(),
    }))
}

fn render_native_lib_rs(adapter_body: String) -> String {
    templates::native_lib_rs(adapter_body, None)
}

fn write_file(path: &Utf8PathBuf, contents: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create dir '{parent}'"))?;
    }
    fs::write(path, contents).with_context(|| format!("write generated file '{path}'"))
}
