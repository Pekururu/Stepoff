use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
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
    /// Local `mission.sqm` path to open directly in Eden Editor (mutually exclusive
    /// with `selected_server_id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_mission: Option<String>,
    pub player_profile: Option<String>,
    pub active_group_ids: Vec<String>,
    /// The DLC switches of 0.2.2 and older. Accepted so that those settings still
    /// load, but not used: DLC belongs in a group.
    #[serde(skip_serializing)]
    pub dlcs: Vec<String>,
    /// Explicit `-mod=` priority. Addons not listed follow in group order.
    pub load_order: Vec<String>,
    /// Addons unticked inside a group, by group ID.
    pub disabled: BTreeMap<String, Vec<String>>,
}

impl LaunchSelection {
    /// Ticked addons of a group. A group that is off has none.
    pub fn enabled_count(&self, group: &AddonGroup) -> usize {
        group
            .addon_ids
            .iter()
            .filter(|id| self.is_enabled(&group.id, id))
            .count()
    }

    pub fn is_active(&self, group: &AddonGroup) -> bool {
        self.active_group_ids.contains(&group.id)
            && (group.addon_ids.is_empty() || self.enabled_count(group) > 0)
    }

    pub fn is_enabled(&self, group: &str, addon: &str) -> bool {
        self.active_group_ids.iter().any(|id| id == group)
            && !self
                .disabled
                .get(group)
                .is_some_and(|ids| ids.iter().any(|id| id == addon))
    }

    /// Ticking an addon in a group that is off turns on that addon alone;
    /// unticking the last one turns the group off.
    pub fn set_enabled(&mut self, group: &AddonGroup, addon: &str, enabled: bool) {
        let unticked = group
            .addon_ids
            .iter()
            .filter(|id| {
                if *id == addon {
                    !enabled
                } else {
                    !self.is_enabled(&group.id, id)
                }
            })
            .cloned()
            .collect::<Vec<_>>();
        self.set_active(&group.id, unticked.len() < group.addon_ids.len());
        if !unticked.is_empty() && unticked.len() < group.addon_ids.len() {
            self.disabled.insert(group.id.clone(), unticked);
        }
    }

    /// Follows addons moved from one group to another: unticked ones stay so.
    pub fn change_group(&mut self, from: &str, to: &str, addons: &[String]) {
        for addon in addons {
            let mut untick = |group: &str| {
                let ids = self.disabled.get_mut(group)?;
                let index = ids.iter().position(|id| id == addon)?;
                Some(ids.remove(index))
            };
            let unticked = untick(from);
            untick(to);
            if let Some(id) = unticked {
                self.disabled.entry(to.to_owned()).or_default().push(id);
            }
        }
        self.disabled.retain(|_, ids| !ids.is_empty());
    }

    /// Follows addons that got another ID. `moved` maps old to new ones, `groups`
    /// are the groups they changed in; `kept` are the old IDs still in others.
    pub fn move_addons(
        &mut self,
        moved: &HashMap<String, String>,
        groups: &HashSet<String>,
        kept: &HashSet<String>,
    ) {
        for (group, ids) in &mut self.disabled {
            if groups.contains(group) {
                for id in ids {
                    if let Some(new) = moved.get(id) {
                        id.clone_from(new);
                    }
                }
            }
        }
        self.load_order = std::mem::take(&mut self.load_order)
            .into_iter()
            .flat_map(|id| {
                let new = moved.get(&id).cloned();
                let old = (new.is_none() || kept.contains(&id)).then_some(id);
                [new, old]
            })
            .flatten()
            .collect();
    }

    /// Ticks or unticks a whole group.
    pub fn set_active(&mut self, group: &str, active: bool) {
        self.disabled.remove(group);
        self.active_group_ids.retain(|id| id != group);
        if active {
            self.active_group_ids.push(group.to_owned());
        }
    }

    /// Every enabled addon once, in the order `-mod=` receives them.
    pub fn modline(&self, groups: &[AddonGroup]) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut addons = groups
            .iter()
            .filter(|group| self.active_group_ids.contains(&group.id))
            .flat_map(|group| {
                group
                    .addon_ids
                    .iter()
                    .filter(|id| self.is_enabled(&group.id, id))
            })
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
    if let Some(mission) = &selection.selected_mission
        && (mission.is_empty()
            || mission.chars().count() > 1024
            || mission.chars().any(char::is_control))
    {
        return Err("invalid saved launch bar mission selection".into());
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
        selection.set_enabled(&groups[1], "path:rhs", false);
        assert_eq!(selection.modline(&groups), ["path:cba", "path:ace"]);
        selection.prioritize(&groups, 1, 0);
        selection.set_enabled(&groups[1], "path:rhs", true);
        // The unticked addon kept a priority entry, after the pinned ones.
        assert_eq!(
            selection.modline(&groups),
            ["path:ace", "path:cba", "path:rhs"]
        );
    }

    #[test]
    fn group_and_addon_ticks_stay_in_step() {
        let groups = [group("a", &["path:x", "path:y", "path:z"])];
        let a = &groups[0];
        let mut selection = LaunchSelection::default();
        assert_eq!(selection.enabled_count(a), 0);
        // One addon out of a group that is off.
        selection.set_enabled(a, "path:y", true);
        assert_eq!(selection.modline(&groups), ["path:y"]);
        // Ticking the group takes everything, unticking it nothing.
        selection.set_active("a", true);
        assert_eq!(selection.enabled_count(a), 3);
        selection.set_enabled(a, "path:x", false);
        selection.set_active("a", false);
        assert_eq!(selection.enabled_count(a), 0);
        selection.set_active("a", true);
        assert_eq!(selection.enabled_count(a), 3);
        // Unticking the last addon turns the group off.
        for id in &a.addon_ids {
            selection.set_enabled(a, id, false);
        }
        assert_eq!(selection, LaunchSelection::default());
    }

    #[test]
    fn ticks_follow_an_addon_to_another_group() {
        let mut selection = LaunchSelection::default();
        selection.set_active("a", true);
        selection.set_active("b", true);
        selection.set_enabled(&group("a", &["path:x", "path:y"]), "path:x", false);
        let moved = ["path:x".to_owned(), "path:y".to_owned()];
        selection.change_group("a", "b", &moved);
        assert!(!selection.is_enabled("b", "path:x"));
        assert!(selection.is_enabled("b", "path:y"));
        // Nothing is left behind for when it comes back ticked.
        assert!(!selection.disabled.contains_key("a"));
    }

    #[test]
    fn selection_survives_toml() {
        let mut selection = LaunchSelection::default();
        selection.set_active("a", true);
        selection.set_enabled(&group("a", &["path:x", "path:y"]), "path:x", false);
        assert!(!selection.disabled.is_empty());
        let text = toml::to_string_pretty(&selection).unwrap();
        assert_eq!(toml::from_str::<LaunchSelection>(&text).unwrap(), selection);
    }
}
