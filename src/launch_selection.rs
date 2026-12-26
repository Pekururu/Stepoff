use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

use crate::addon_groups::AddonGroup;

/// What Start Game will use. Addon entries are catalog IDs: `path:…` or `dlc:…`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct LaunchSelection {
    /// Armasync's single active group. Only read, to migrate imported settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_addon_group_id: Option<String>,
    pub selected_server_id: Option<String>,
    pub player_profile: Option<String>,
    pub active_group_ids: Vec<String>,
    /// DLC enabled independently of any group.
    pub dlcs: Vec<String>,
    /// Explicit `-mod=` priority. Addons not listed follow in group order.
    pub load_order: Vec<String>,
    /// Addons unticked inside a group, by group ID.
    pub disabled: BTreeMap<String, Vec<String>>,
}

impl LaunchSelection {
    pub fn is_enabled(&self, group: &str, addon: &str) -> bool {
        !self
            .disabled
            .get(group)
            .is_some_and(|ids| ids.iter().any(|id| id == addon))
    }

    pub fn set_enabled(&mut self, group: &str, addon: &str, enabled: bool) {
        let ids = self.disabled.entry(group.to_owned()).or_default();
        ids.retain(|id| id != addon);
        if !enabled {
            ids.push(addon.to_owned());
        }
        self.disabled.retain(|_, ids| !ids.is_empty());
    }

    pub fn set_active(&mut self, group: &str, active: bool) {
        self.active_group_ids.retain(|id| id != group);
        if active {
            self.active_group_ids.push(group.to_owned());
        }
    }

    pub fn set_dlc(&mut self, groups: &[AddonGroup], id: &str, enabled: bool) {
        self.dlcs.retain(|dlc| dlc != id);
        let mut in_group = false;
        for group in groups {
            if self.active_group_ids.contains(&group.id) && group.addon_ids.iter().any(|a| a == id)
            {
                in_group = true;
                self.set_enabled(&group.id, id, enabled);
            }
        }
        if enabled && !in_group {
            self.dlcs.push(id.to_owned());
        }
    }

    /// Every enabled addon once, in the order `-mod=` receives them.
    pub fn modline(&self, groups: &[AddonGroup]) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut addons = self
            .dlcs
            .iter()
            .chain(
                groups
                    .iter()
                    .filter(|group| self.active_group_ids.contains(&group.id))
                    .flat_map(|group| {
                        group
                            .addon_ids
                            .iter()
                            .filter(|id| self.is_enabled(&group.id, id))
                    }),
            )
            .filter(|id| seen.insert(id.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        addons.sort_by_key(|id| {
            self.load_order
                .iter()
                .position(|item| item == id)
                .unwrap_or(usize::MAX)
        });
        addons
    }

    /// Moves an addon to `to` in the current modline and pins the whole order.
    pub fn prioritize(&mut self, groups: &[AddonGroup], from: usize, to: usize) {
        let mut order = self.modline(groups);
        if from >= order.len() || to >= order.len() {
            return;
        }
        let addon = order.remove(from);
        order.insert(to, addon);
        // Keep priorities of addons that are merely inactive right now.
        for id in std::mem::take(&mut self.load_order) {
            if !order.contains(&id) {
                order.push(id);
            }
        }
        self.load_order = order;
    }
}

pub fn load() -> Result<LaunchSelection, String> {
    let mut selection: LaunchSelection = crate::persistence::load(&config_path()?)?;
    if let Some(group) = selection.active_addon_group_id.take() {
        selection.set_active(&group, true);
    }
    Ok(selection)
}

pub fn save(selection: LaunchSelection) -> Result<LaunchSelection, String> {
    validate(&selection)?;
    let path = config_path()?;
    let _lock = crate::persistence::lock(&path)?;
    crate::persistence::save(&path, &selection)?;
    Ok(selection)
}

fn validate(selection: &LaunchSelection) -> Result<(), String> {
    let fields = [
        ("server", &selection.selected_server_id),
        ("player profile", &selection.player_profile),
    ];
    for (label, value) in fields {
        if let Some(value) = value
            && (value.is_empty()
                || value.chars().count() > 200
                || value.chars().any(char::is_control))
        {
            return Err(format!("invalid saved launch bar {label} selection"));
        }
    }
    Ok(())
}

fn config_path() -> Result<PathBuf, String> {
    crate::persistence::config_path("launch-selection.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, addons: &[&str]) -> AddonGroup {
        AddonGroup {
            id: id.into(),
            name: id.into(),
            addon_ids: addons.iter().map(|id| (*id).into()).collect(),
            source: None,
        }
    }

    #[test]
    fn modline_merges_active_groups_and_honours_priority() {
        let groups = [
            group("a", &["path:cba", "path:ace"]),
            group("b", &["path:ace", "path:rhs"]),
            group("c", &["path:off"]),
        ];
        let mut selection = LaunchSelection::default();
        selection.set_active("b", true);
        selection.set_active("a", true);
        assert_eq!(
            selection.modline(&groups),
            ["path:cba", "path:ace", "path:rhs"]
        );
        selection.prioritize(&groups, 2, 0);
        assert_eq!(
            selection.modline(&groups),
            ["path:rhs", "path:cba", "path:ace"]
        );
        selection.set_enabled("b", "path:rhs", false);
        assert_eq!(selection.modline(&groups), ["path:cba", "path:ace"]);
        selection.prioritize(&groups, 1, 0);
        selection.set_enabled("b", "path:rhs", true);
        // The unticked addon kept a priority entry, after the pinned ones.
        assert_eq!(
            selection.modline(&groups),
            ["path:ace", "path:cba", "path:rhs"]
        );
    }

    #[test]
    fn dlc_toggles_through_the_group_that_contains_it() {
        let groups = [group("a", &["dlc:gm"])];
        let mut selection = LaunchSelection::default();
        selection.set_active("a", true);
        selection.set_dlc(&groups, "dlc:gm", false);
        assert!(selection.modline(&groups).is_empty());
        selection.set_dlc(&groups, "dlc:gm", true);
        selection.set_dlc(&groups, "dlc:ws", true);
        assert_eq!(selection.modline(&groups), ["dlc:ws", "dlc:gm"]);
        assert_eq!(selection.dlcs, ["dlc:ws"]);
    }

    #[test]
    fn selection_survives_toml() {
        let mut selection = LaunchSelection::default();
        selection.set_active("a", true);
        selection.set_enabled("a", "path:x", false);
        let text = toml::to_string_pretty(&selection).unwrap();
        assert_eq!(toml::from_str::<LaunchSelection>(&text).unwrap(), selection);
    }
}
