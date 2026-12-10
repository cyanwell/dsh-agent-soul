use anyhow::{Result, bail};
use heck::ToSnakeCase;

use super::ArktsComponent;

pub(crate) fn normalize_crate_name_selector(crate_name: &str) -> String {
    crate_name.to_snake_case()
}

pub(crate) fn select_component(
    components: Vec<ArktsComponent>,
    crate_name: Option<&str>,
) -> Result<ArktsComponent> {
    if let Some(crate_name) = crate_name {
        let mut matches = components
            .into_iter()
            .filter(|component| component.ci.crate_name() == crate_name)
            .collect::<Vec<_>>();
        return match matches.len() {
            1 => Ok(matches.remove(0)),
            0 => bail!("No UniFFI metadata found for crate {crate_name}"),
            _ => bail!("Multiple UniFFI components found for crate {crate_name}"),
        };
    }

    match components.len() {
        1 => Ok(components.into_iter().next().expect("len checked")),
        0 => bail!("No UniFFI components found"),
        _ => bail!("Multiple UniFFI components found; pass --crate-name"),
    }
}
